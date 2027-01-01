//! Sample on the input thread. A Direct2D frame, window resize or modal
//! dialog on the UI thread must not change when a turn or tap happened.
use super::{Motion, Sample};
use crate::imagery::scene::Wake;
use crate::platform::background::died;
use crate::tracking::Groups;
use std::io::{self, Write};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver},
    Arc,
};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::{
    core::w,
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        System::Threading::GetCurrentThreadId,
        UI::WindowsAndMessaging::*,
    },
};

struct Source {
    hwnd: HWND,
    facing: bool,
}

fn changed(last: &mut (bool, u32), sample: &mut Sample, facing: bool) -> bool {
    if !last.0 || !facing {
        // A pointer movement over another window cannot turn the player.
        sample.dx = 0;
    }
    let held = (sample.active, sample.mask);
    let send = held != *last || sample.dx != 0;
    *last = held;
    send
}

impl Source {
    fn open(facing: bool) -> Option<Self> {
        unsafe {
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                None,
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                None,
                None,
                None,
            )
            .ok()?;
            // Key polling works without receiving every mouse packet.
            if facing && !Motion::register(hwnd, true) {
                let _ = DestroyWindow(hwnd);
                return None;
            }
            Some(Self { hwnd, facing })
        }
    }

    fn listen(
        &self,
        groups: &Groups,
        stop: &AtomicBool,
        mut receive: impl FnMut(Sample, bool) -> bool,
    ) {
        let mut motion = Motion::default();
        let mut next = Instant::now();
        let mut last = (false, 0);
        while !stop.load(Ordering::Acquire) {
            let delay = next
                .saturating_duration_since(Instant::now())
                .as_micros()
                .div_ceil(1000);
            unsafe {
                if delay > 0 {
                    MsgWaitForMultipleObjectsEx(
                        None,
                        delay as u32,
                        QS_ALLINPUT,
                        MWMO_INPUTAVAILABLE,
                    );
                }
                let mut msg = MSG::default();
                for _ in 0..256 {
                    if !PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        break;
                    }
                    if msg.message == WM_QUIT {
                        return;
                    }
                    // Read the packet while its handle is valid, then allow
                    // the default window procedure to clean up the message.
                    if msg.message == WM_INPUT && msg.hwnd == self.hwnd {
                        motion.input(msg.lParam);
                    }
                    DispatchMessageW(&msg);
                }
            }
            let at = Instant::now();
            if at < next {
                continue;
            }
            let mut sample = motion.sample(groups);
            next = at + Duration::from_millis(if sample.game { 25 } else { 100 });
            let send = changed(&mut last, &mut sample, self.facing);
            if !receive(sample, send) {
                return;
            }
        }
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        if self.facing {
            Motion::register(self.hwnd, false);
        }
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

pub(in crate::platform) struct Listener {
    samples: Option<Receiver<(i64, Sample)>>,
    stop: Arc<AtomicBool>,
    thread: u32,
    worker: Option<JoinHandle<()>>,
}

impl Listener {
    pub fn start(groups: Groups, facing: bool, wake: Wake) -> Option<Self> {
        let (ready, start) = mpsc::sync_channel(0);
        let (send, samples) = mpsc::sync_channel(256);
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        let worker = std::thread::Builder::new()
            .name("minimap controls".into())
            .spawn(move || {
                let Some(source) = Source::open(facing) else {
                    return;
                };
                if ready.send(unsafe { GetCurrentThreadId() }).is_err() {
                    return;
                }
                source.listen(&groups, &done, |sample, changed| {
                    if changed {
                        if send.send((crate::platform::ticks(), sample)).is_err() {
                            return false;
                        }
                        wake();
                    }
                    true
                });
            })
            .ok()?;
        let thread = start.recv().ok()?;
        Some(Self {
            samples: Some(samples),
            stop,
            thread,
            worker: Some(worker),
        })
    }

    pub fn next(&self) -> Option<(i64, Sample)> {
        self.samples.as_ref()?.try_recv().ok()
    }

    pub fn died(&mut self) -> bool {
        died(&mut self.worker)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // Unblock a full channel before joining. Only one window in a
        // process may own the raw mouse registration at a time.
        self.samples.take();
        if let Some(worker) = self.worker.take() {
            if !worker.is_finished() {
                unsafe {
                    let _ = PostThreadMessageW(self.thread, WM_NULL, WPARAM(0), LPARAM(0));
                }
            }
            let _ = worker.join();
        }
    }
}

/// Troubleshooting only. No minimap, network, player profile or file writes.
pub(in crate::platform) fn probe(seconds: u64) -> io::Result<()> {
    let source = Source::open(true)
        .ok_or_else(|| io::Error::other("Could not register the mouse listener"))?;
    let mut output = io::stdout().lock();
    writeln!(output, "ready")?;
    let start = Instant::now();
    let mut next = Duration::ZERO;
    let (mut counts, mut raw) = (0, 0);
    let mut result = Ok(());
    source.listen(&Default::default(), &AtomicBool::new(false), |sample, _| {
        let elapsed = start.elapsed();
        counts += sample.dx;
        raw += sample.raw;
        if elapsed >= next {
            let (pointer, offset) = sample.pointer.as_ref().map_or_else(
                || ("-".to_owned(), "-".to_owned()),
                |p| (u8::from(p.visible).to_string(), format!("{},{}", p.dx, p.dy))
            );
            result = writeln!(
                output,
                "game-in-front={} pointer-visible={pointer} off-centre={offset} turning={} counted={counts} raw={raw} free-look={} keys={}",
                u8::from(sample.game), u8::from(sample.active), u8::from(sample.free_look), sample.mask
            ).and_then(|_| output.flush());
            next = elapsed + Duration::from_millis(250);
            counts = 0;
            raw = 0;
        }
        result.is_ok() && elapsed < Duration::from_secs(seconds)
    });
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renderer_backlog_keeps_every_changed_sample_and_its_original_time() {
        let (send, read) = mpsc::sync_channel(256);
        let mut last = (false, 0);
        let events = [
            (1000, false, 0, 0),
            (1100, true, 314, 0),
            (1125, true, 0, 1),
            (1150, true, 0, 1),
            (1175, true, 17, 1),
            (1200, true, -17, 1),
            (1225, false, 0, 0),
            (1325, false, 0, 0),
            (1425, true, 87, 0),
        ];
        for (t, active, dx, mask) in events {
            let mut sample = Sample {
                active,
                dx,
                mask,
                ..Sample::default()
            };
            if changed(&mut last, &mut sample, true) {
                send.send((t, sample)).unwrap();
            }
        }
        let got: Vec<_> = read
            .try_iter()
            .map(|(t, s)| (t, s.active, s.dx, s.mask))
            .collect();
        assert_eq!(
            got,
            [
                (1100, true, 0, 0),
                (1125, true, 0, 1),
                (1175, true, 17, 1),
                (1200, true, -17, 1),
                (1225, false, 0, 0),
                (1425, true, 0, 0),
            ]
        );
    }

    #[test]
    fn key_only_listener_ignores_turns_but_delivers_both_edges() {
        let mut last = (true, 0);
        for (mask, send) in [(0, false), (1, true), (1, false), (0, true)] {
            let mut sample = Sample {
                active: true,
                dx: 120,
                mask,
                ..Sample::default()
            };
            assert_eq!(changed(&mut last, &mut sample, false), send);
            assert_eq!((sample.dx, sample.mask), (0, mask));
        }
    }

    #[test]
    fn listener_unregisters_before_another_listener_starts() {
        for facing in [true, false, true] {
            let listener = Listener::start(Default::default(), facing, Arc::new(|| {})).unwrap();
            assert!(!listener.worker.as_ref().unwrap().is_finished());
            drop(listener);
        }
    }
}
