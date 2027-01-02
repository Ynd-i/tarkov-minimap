//! Blocking file scans, image recognition, and reference downloads stay off
//! the window thread. Each watcher owns its own receiver, so changing a folder
//! also retires any old results still in transit.
use super::{
    now, system, ticks,
    update::{self, Update},
};
use crate::{
    content::{update_plan, Answer, DataStore, Errand, Paths},
    crash::spawn,
    extract,
    imagery::{
        scene::{offline_jobs, Wake},
        tiles::Cache,
        Pixels,
    },
    ingest::{LogWatcher, Photo, Photos},
    ocr,
    tracking::Library,
};
use serde_json::Value;
use std::collections::HashMap;
use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, SyncSender},
    Arc, Mutex,
};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

pub(super) struct Mail<T> {
    pub read: Receiver<T>,
    pub post: Post<T>,
}
pub(super) struct Post<T> {
    sender: SyncSender<T>,
    wake: Wake,
}

impl<T> Clone for Post<T> {
    fn clone(&self) -> Self {
        Self {
            sender: self.sender.clone(),
            wake: self.wake.clone(),
        }
    }
}
impl<T> Post<T> {
    pub fn send(&self, t: T) -> bool {
        if self.sender.send(t).is_err() {
            return false;
        }
        (self.wake)();
        true
    }
}
impl<T> Mail<T> {
    pub fn new(wake: Wake) -> Self {
        let (sender, read) = mpsc::sync_channel(16);
        Self {
            read,
            post: Post { sender, wake },
        }
    }
}

pub(super) enum Files {
    Replay {
        dir: Option<PathBuf>,
        count: usize,
        events: Vec<Value>,
    },
    Logs {
        events: Vec<Value>,
        count: usize,
    },
    Screens {
        valid: bool,
        first: Option<Photo>,
        latest: Option<Photo>,
    },
    Photo(Photo),
    /// Walls being prepared, as maps done and maps to do.
    Preparing(usize, usize),
    /// Finished looking. Holds the number of maps if there is something to load.
    Walls(Option<usize>),
    /// The walls of a map being read from the game, as scenes done and in all.
    Reading(String, usize, usize),
    /// A map without readable walls, and whether its format is unknown.
    Unreadable(String, bool),
}

/// The game's folder and the maps that need walls, the most important first.
#[derive(Clone, Default, PartialEq)]
pub(super) struct Wanted {
    pub game: Option<PathBuf>,
    pub maps: Vec<String>,
}

pub(super) type Target = Arc<Mutex<Wanted>>;

pub(super) struct Watcher {
    pub read: Receiver<Files>,
    stop: mpsc::Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Watcher {
    fn drop(&mut self) {
        let _ = self.stop.send(());
    }
}

impl Watcher {
    fn start(
        name: &str,
        wake: Wake,
        run: impl FnOnce(Post<Files>, Receiver<()>) + Send + 'static,
    ) -> Self {
        let Mail { read, post } = Mail::new(wake);
        let (stop, rx) = mpsc::channel();
        let thread = Some(spawn(name, move || run(post, rx)));
        Self { read, stop, thread }
    }

    pub fn died(&mut self) -> bool {
        died(&mut self.thread)
    }

    pub fn logs(
        wake: Wake,
        dir: Option<PathBuf>,
        root: PathBuf,
        force: bool,
        isolated: bool,
    ) -> Self {
        Self::start("log watcher", wake, move |post, quit| {
            let mut reader: Option<LogWatcher> = None;
            let mut path = dir.clone();
            let mut count = 0;
            let mut announced = false;
            loop {
                if reader.is_none() {
                    if dir.is_none() && !isolated {
                        path = system::logs();
                    }
                    let mut events = vec![];
                    if let Some(logs) = path.as_ref().filter(|d| d.is_dir()) {
                        let (watch, history) = LogWatcher::replay(logs, &root, force);
                        count = watch.count;
                        reader = Some(watch);
                        events = history;
                    }
                    if !announced || reader.is_some() {
                        if !post.send(Files::Replay {
                            dir: path.clone(),
                            count,
                            events,
                        }) {
                            break;
                        }
                        announced = true;
                    }
                }
                let timeout = Duration::from_secs(if reader.is_some() { 1 } else { 5 });
                if quit.recv_timeout(timeout) != Err(mpsc::RecvTimeoutError::Timeout) {
                    break;
                }
                if let Some(reader) = reader.as_mut() {
                    let events = reader.poll();
                    if !events.is_empty() || count != reader.count {
                        count = reader.count;
                        if !post.send(Files::Logs { events, count }) {
                            break;
                        }
                    }
                } else if isolated && dir.is_none() {
                    break;
                }
            }
        })
    }

    /// Get the walls of the maps in `target` from the game, one at a time, and
    /// announce all walls as soon as they are ready. Also picks up maps that
    /// something else puts in one of the folders.
    pub fn walls(wake: Wake, folders: Vec<PathBuf>, target: Target) -> Self {
        Self::start("wall reader", wake, move |post, quit| {
            step_aside();
            let running = || quit.try_recv() == Err(mpsc::TryRecvError::Empty);
            let first = folders[0].clone();
            let mut library = Library::new(folders);
            // Each map gets one try, until the game changes.
            let mut tried = HashMap::new();
            loop {
                let mut busy = false;
                let changed = library.refresh(|done, total| {
                    busy = true;
                    running() && post.send(Files::Preparing(done, total))
                });
                if (busy || changed) && !post.send(Files::Walls(changed.then(|| library.len()))) {
                    break;
                }
                let Wanted { game, maps } = &target.lock().unwrap().clone();
                let root = library.root().unwrap_or(&first).to_owned();
                let next = game.as_ref().and_then(|game| {
                    let version = extract::version(game).ok()?;
                    let map = maps.iter().find(|map| {
                        tried.get(*map) != Some(&version)
                            && (extract::wanted(game, &root, map) || library.damaged(&root, map))
                    })?;
                    Some((game, map, version))
                });
                if let Some((game, map, version)) = next {
                    tried.insert(map.clone(), version);
                    let result = extract::export(game, map, &root, |done, total| {
                        running() && post.send(Files::Reading(map.clone(), done, total))
                    });
                    match result {
                        Ok(_) => continue,
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => break,
                        Err(e) => {
                            eprintln!("Could not read the walls of {map}: {e}");
                            let unknown = e.kind() == io::ErrorKind::Unsupported;
                            if !post.send(Files::Unreadable(map.clone(), unknown)) {
                                break;
                            }
                        }
                    }
                }
                if quit.recv_timeout(Duration::from_secs(2)) != Err(mpsc::RecvTimeoutError::Timeout)
                {
                    break;
                }
            }
        })
    }

    pub fn screens(wake: Wake, dir: PathBuf, start: Option<i64>) -> Self {
        Self::start("screenshot watcher", wake, move |post, quit| {
            let valid = dir.is_dir();
            if !valid
                && !post.send(Files::Screens {
                    valid: false,
                    first: None,
                    latest: None,
                })
            {
                return;
            }
            while !dir.is_dir() {
                if quit.recv_timeout(Duration::from_secs(1)) != Err(mpsc::RecvTimeoutError::Timeout)
                {
                    return;
                }
            }
            let mut modified = dir.metadata().and_then(|m| m.modified()).ok();
            let (mut photos, first, latest) = Photos::start(&dir, start, now());
            if !post.send(Files::Screens {
                valid: true,
                first,
                latest,
            }) {
                return;
            }
            let mut check = Instant::now();
            while quit.recv_timeout(Duration::from_millis(200))
                == Err(mpsc::RecvTimeoutError::Timeout)
            {
                let current = dir.metadata().and_then(|m| m.modified()).ok();
                if current.is_some()
                    && current == modified
                    && check.elapsed() < Duration::from_secs(2)
                {
                    continue;
                }
                check = Instant::now();
                modified = current;
                for photo in photos.poll(now()) {
                    if !post.send(Files::Photo(photo)) {
                        return;
                    }
                }
            }
        })
    }
}

pub(super) enum Background {
    /// The catalogue, or None if its refresh panicked.
    Data {
        store: Option<DataStore>,
        complete: bool,
    },
    Offline {
        tiles: usize,
        done: bool,
    },
    Panel(Inspection),
    Retry(Recycle),
    Drawing(String),
    Plan(io::Result<bool>),
    /// A way on foot, or None if the search panicked.
    Way(Option<Answer>),
    Update(Result<Option<Update>, String>),
}

/// Run a job on its own thread. The app waits for an answer before it starts the
/// same job again, so one that panics still sends `lost`.
fn job(
    name: &str,
    post: Post<Background>,
    lost: Background,
    run: impl FnOnce(&Post<Background>) + Send + 'static,
) {
    spawn(name, move || {
        if panic::catch_unwind(AssertUnwindSafe(|| run(&post))).is_err() {
            post.send(lost);
        }
    });
}

/// Whether a thread panicked since the last call. One that ended by itself is fine.
pub(super) fn died(thread: &mut Option<JoinHandle<()>>) -> bool {
    thread
        .take_if(|thread| thread.is_finished())
        .is_some_and(|thread| thread.join().is_err())
}

pub(super) fn refresh(
    mut store: DataStore,
    cache: Cache,
    map: String,
    update: bool,
    items: bool,
    post: Post<Background>,
) {
    let lost = Background::Data {
        store: None,
        complete: true,
    };
    job("data download", post, lost, move |post| {
        let fetch = |url: &str| cache.downloads.fetch(url);
        if update {
            let _ = store.refresh(now(), &fetch);
        }
        if !map.is_empty() {
            let _ = store.get_svg(&map, &fetch);
        }
        if !post.send(Background::Data {
            store: Some(store.clone()),
            complete: false,
        }) {
            return;
        }
        store.prefetch_svgs(&fetch);
        if items && store.meta["lang"] == store.lang {
            let _ = store.refresh_items(now(), &fetch);
        }
        post.send(Background::Data {
            store: Some(store),
            complete: true,
        });
    });
}

/// Reading a whole map takes some seconds. The game goes first.
/// Only use the processor and the disk while the game leaves them idle.
fn step_aside() {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
    };
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
}

fn yield_to_game() {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
    };
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
}

pub(super) fn plan(root: PathBuf, cache: PathBuf, def: Value, post: Post<Background>) {
    let lost = Background::Plan(Err(io::Error::other("it stopped")));
    job("floor plan", post, lost, move |post| {
        yield_to_game();
        post.send(Background::Plan(update_plan(&root, &cache, &def)));
    });
}

/// Look for a way on foot. The first search of a map reads its file.
pub(super) fn way(errand: Errand, paths: Arc<Paths>, post: Post<Background>) {
    job("way", post, Background::Way(None), move |post| {
        yield_to_game();
        post.send(Background::Way(Some(errand.run(&paths))));
    });
}

pub(super) fn find_update(exe: PathBuf, post: Post<Background>) {
    let lost = Background::Update(Err("The check stopped. Try again later.".into()));
    job("update check", post, lost, move |post| {
        yield_to_game();
        post.send(Background::Update(update::find(
            &exe,
            env!("CARGO_PKG_VERSION"),
        )));
    });
}

pub(super) fn prefetch(cache: Cache, defs: Arc<Vec<Value>>, post: Post<Background>) {
    let lost = Background::Offline {
        tiles: 0,
        done: false,
    };
    job("tile download", post, lost, move |post| {
        let mut saved = 0;
        let done = cache.prefetch(&offline_jobs(&defs), |n| saved = n);
        post.send(Background::Offline { tiles: saved, done });
    });
}

pub(super) fn drawing(store: DataStore, cache: Cache, key: String, post: Post<Background>) {
    let lost = Background::Drawing(key.clone());
    job("drawing download", post, lost, move |post| {
        let _ = store.get_svg(&key, &|url| cache.downloads.fetch(url));
        post.send(Background::Drawing(key));
    });
}

pub(super) struct Icons {
    request: SyncSender<String>,
    pub replies: Receiver<(String, Option<Pixels>)>,
    stopped: Arc<AtomicBool>,
}
impl Icons {
    pub fn start(cache: Cache, wake: Wake) -> Self {
        Self::spawn(wake, move |id| {
            let url = format!("https://assets.tarkov.dev/{id}-icon.webp");
            cache.load(&url).ok().flatten()
        })
    }

    fn spawn(wake: Wake, load: impl Fn(&str) -> Option<Pixels> + Send + 'static) -> Self {
        // A display owns both sides of the work queue. A late download
        // cannot overwrite a bitmap on a newly created graphics device.
        let Mail {
            read: replies,
            post,
        } = Mail::new(wake);
        let (request, rx) = mpsc::sync_channel::<String>(32);
        let stopped = Arc::new(AtomicBool::new(false));
        let quit = stopped.clone();
        spawn("icons", move || {
            while let Ok(id) = rx.recv() {
                if quit.load(Ordering::Acquire) {
                    break;
                }
                let pixels = load(&id);
                if quit.load(Ordering::Acquire) || !post.send((id, pixels)) {
                    break;
                }
            }
        });
        Self {
            request,
            replies,
            stopped,
        }
    }
    pub fn request(&self, id: &str) -> bool {
        id.len() == 24
            && id.bytes().all(|c| c.is_ascii_hexdigit())
            && self.request.try_send(id.into()).is_ok()
    }
}

impl Drop for Icons {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
    }
}

pub(super) struct Inspection {
    pub identity: Value,
    pub asked: bool,
    pub result: Option<Result<Value, String>>,
    pub recycle: Option<Recycle>,
}

pub(super) struct Recycle {
    file: PathBuf,
    created: SystemTime,
    pub own: bool,
    pub due: i64,
    retries: u8,
}

impl Recycle {
    fn new(path: &Path, own: bool) -> Option<Self> {
        let meta = path.symlink_metadata().ok()?;
        if !meta.file_type().is_file() {
            return None;
        }
        Some(Self {
            file: path.into(),
            created: meta.created().ok()?,
            own,
            due: ticks() + 6000,
            retries: 4,
        })
    }
    pub fn launch(mut self, post: Post<Background>) {
        spawn("recycle bin", move || {
            use windows::Win32::System::Com::{
                CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
            };
            if unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_err() {
                return;
            }
            let retry = self.retry();
            unsafe {
                CoUninitialize();
            }
            if retry {
                post.send(Background::Retry(self));
            }
        });
    }
    fn retry(&mut self) -> bool {
        if !self
            .file
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_file() && m.created().ok() == Some(self.created))
        {
            return false;
        }
        if system::recycle(&self.file).is_ok() || self.retries == 0 {
            return false;
        }
        self.retries -= 1;
        self.due = ticks() + 6000;
        true
    }
}

pub(super) fn inspect(
    file: PathBuf,
    read: bool,
    own: bool,
    discard: bool,
    asked: bool,
    identity: Value,
    post: Post<Background>,
) {
    let lost = Background::Panel(Inspection {
        identity: identity.clone(),
        asked,
        result: read.then(|| Err("The text recognition stopped.".into())),
        recycle: None,
    });
    job("screenshot reader", post, lost, move |post| {
        let mut recycle = if discard {
            Recycle::new(&file, own)
        } else {
            None
        };
        let result = read.then(|| ocr::read_panel(&file));
        if let Some(item) = &mut recycle {
            item.due = ticks() + 6000;
        }
        post.send(Background::Panel(Inspection {
            identity,
            asked,
            result,
            recycle,
        }));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, FileTimes, OpenOptions};
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_WRITE_ATTRIBUTES};

    #[test]
    fn a_job_that_panics_still_sends_an_answer() {
        for (broken, answers) in [(false, vec!["first"]), (true, vec!["first", "lost"])] {
            let Mail { read, post } = Mail::new(Arc::new(|| {}));
            let lost = Background::Drawing("lost".into());
            job("test", post, lost, move |post| {
                post.send(Background::Drawing("first".into()));
                assert!(!broken, "broken on purpose");
            });
            // The job drops its end of the queue when it is over.
            let sent = read.iter().map(|answer| match answer {
                Background::Drawing(key) => key,
                _ => unreachable!(),
            });
            assert_eq!(sent.collect::<Vec<_>>(), answers);
        }
    }

    #[test]
    fn a_watcher_that_panicked_has_died_and_one_that_ended_has_not() {
        for broken in [true, false] {
            let mut watcher = Watcher::start("test", Arc::new(|| {}), move |_, _| {
                assert!(!broken, "broken on purpose")
            });
            while watcher.thread.as_ref().is_some_and(|t| !t.is_finished()) {
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(watcher.died(), broken);
            assert!(!watcher.died());
        }
    }

    #[test]
    fn discarding_the_display_stops_queued_icon_loads_and_late_paints() {
        let (seen, requests) = mpsc::channel();
        let (resume, wait) = mpsc::channel::<()>();
        let (signal, paints) = mpsc::channel();
        let icons = Icons::spawn(
            Arc::new(move || {
                let _ = signal.send(());
            }),
            move |id| {
                seen.send(id.to_owned()).unwrap();
                let _ = wait.recv();
                None
            },
        );
        let first = "a".repeat(24);
        assert!(icons.request(&first));
        assert!(icons.request(&"b".repeat(24)));
        assert_eq!(
            requests.recv_timeout(Duration::from_secs(3)).unwrap(),
            first
        );
        drop(icons);
        drop(resume);
        let disconnected = Err(mpsc::RecvTimeoutError::Disconnected);
        assert_eq!(requests.recv_timeout(Duration::from_secs(3)), disconnected);
        assert_eq!(
            paints.recv_timeout(Duration::from_secs(3)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
    }

    #[test]
    fn detects_a_new_screenshot_even_when_directory_time_is_unchanged() {
        let dir = std::env::temp_dir().join(format!("mm-stale-{}-{}", std::process::id(), now()));
        fs::create_dir(&dir).unwrap();
        let modified = dir.metadata().unwrap().modified().unwrap();
        let watcher = Watcher::screens(Arc::new(|| {}), dir.clone(), None);
        let wait = Duration::from_secs(5);
        assert!(matches!(
            watcher.read.recv_timeout(wait),
            Ok(Files::Screens {
                valid: true,
                latest: None,
                ..
            })
        ));
        let name = "2026-12-30[10-15]_180, 4, -40_0, 0, 0, 1_0.png";
        fs::write(dir.join(name), []).unwrap();
        OpenOptions::new()
            .access_mode(FILE_WRITE_ATTRIBUTES.0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
            .open(&dir)
            .unwrap()
            .set_times(FileTimes::new().set_modified(modified))
            .unwrap();
        assert_eq!(dir.metadata().unwrap().modified().unwrap(), modified);
        assert!(matches!(watcher.read.recv_timeout(wait), Ok(Files::Photo(p)) if p.file == name));
        drop(watcher);
        fs::remove_dir_all(dir).unwrap();
    }
}
