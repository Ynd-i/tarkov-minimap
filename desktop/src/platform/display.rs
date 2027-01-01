use super::{
    background::Icons,
    chrome::{self, Chrome},
    graphics::{Device, MapScene},
    window::Window,
};
use crate::{
    imagery::tiles::Cache,
    layout::{Frame, Kind, MapView, Point, Rect},
    panels::{Panel, PanelFrame, Panels},
    session::Session,
    timings::{self, Step},
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use windows::{core::Result, Win32::Graphics::Direct2D::ID2D1Bitmap};

fn offset(area: Rect, p: Point) -> Rect {
    Rect::new(area.x0 + p.x, area.y0 + p.y, area.x1 + p.x, area.y1 + p.y)
}

fn map_scene(
    bundle: &Value,
    cache: &Cache,
    window: &Window,
    missing: &mut Vec<String>,
) -> MapScene {
    if !bundle["svg"].is_string() {
        if let Some(key) = bundle["key"].as_str() {
            missing.push(key.to_owned());
        }
    }
    MapScene::new(bundle, cache.clone(), window.repaint())
}

struct Preview {
    map: String,
    bundle: Value,
    scene: MapScene,
    view: MapView,
    frame: Frame,
}

pub(super) struct Display {
    // Only a successfully presented frame without panels or notices is reusable.
    reusable_stage: Option<Rect>,
    pub device: Device,
    pub scene: MapScene,
    pub missing_drawings: Vec<String>,
    pub chrome: Chrome,
    pub frame: Frame,
    pub panels: PanelFrame,
    preview: Option<Preview>,
    icons: HashMap<String, Option<ID2D1Bitmap>>,
    loader: Option<Icons>,
    cache: Cache,
}

pub(super) struct Pointer {
    pub at: Option<Point>,
    pub since: i64,
    pub panel_down: bool,
    pub map_down: bool,
}

pub(super) struct Presentation<'a> {
    pub pointer: &'a Pointer,
    pub notice: Option<&'a str>,
    pub time: i64,
    pub snapshot: Option<&'a Path>,
}

impl Presentation<'_> {
    fn can_reuse(&self, previous_stage: Option<Rect>, stage: Rect, opened: bool) -> bool {
        previous_stage == Some(stage) && !opened && self.notice.is_none() && self.snapshot.is_none()
    }

    fn message<'a>(&'a self, chrome: &'a Chrome) -> Option<&'a str> {
        self.notice.or_else(|| {
            self.pointer
                .at
                .filter(|_| self.time - self.pointer.since >= 500)
                .and_then(|p| chrome.tooltip(p))
        })
    }
}

impl Pointer {
    pub fn new() -> Self {
        Self {
            at: None,
            since: 0,
            panel_down: false,
            map_down: false,
        }
    }
    pub fn relative(&self, area: Rect) -> Option<Point> {
        self.at
            .filter(|p| area.contains(*p))
            .map(|p| p.offset(-area.x0, -area.y0))
    }
}

impl Display {
    pub fn new(window: &Window, cache: Cache, ui: &Value, on_cpu: bool) -> Result<Self> {
        let device = unsafe {
            Device::new(
                window.hwnd,
                window.width,
                window.height,
                window.dpi as f32,
                on_cpu,
            )
        }?;
        let mut missing_drawings = Vec::new();
        let scene = map_scene(&ui["bundle"], &cache, window, &mut missing_drawings);
        Ok(Self {
            reusable_stage: None,
            device,
            cache,
            scene,
            missing_drawings,
            chrome: Chrome::default(),
            frame: Frame::default(),
            panels: PanelFrame::default(),
            preview: None,
            icons: HashMap::new(),
            loader: None,
        })
    }

    pub fn invalidate(&mut self) {
        self.reusable_stage = None;
    }

    pub fn reset_map(&mut self, window: &Window, ui: &Value) {
        self.invalidate();
        self.scene = map_scene(
            &ui["bundle"],
            &self.cache,
            window,
            &mut self.missing_drawings,
        );
        self.preview = None;
    }

    pub fn preview_drawing(&mut self, session: &Session, win: &Window) -> bool {
        if let Some(preview) = &mut self.preview {
            if session
                .data
                .attach_drawing(&mut preview.bundle, &preview.map)
            {
                preview.scene = MapScene::new(&preview.bundle, self.cache.clone(), win.repaint());
                return true;
            }
        }
        false
    }

    pub fn ready(&self) -> bool {
        self.scene.ready()
            && self.preview.as_ref().is_none_or(|m| m.scene.ready())
            && !self.frame.animating
    }

    fn panel_images(&mut self, session: &Session, win: &Window, t: i64) -> Result<()> {
        if let Some(loader) = &self.loader {
            for (id, pixels) in loader.replies.try_iter() {
                if let Some(slot) = self.icons.get_mut(&id) {
                    *slot = pixels.and_then(|p| self.device.upload(p).ok());
                }
            }
        }
        for icon in &self.panels.icons {
            if self.icons.contains_key(&icon.id) {
                continue;
            }
            if self.icons.len() >= 96 {
                self.icons
                    .retain(|id, _| self.panels.icons.iter().any(|i| i.id == *id));
            }
            let loader = self
                .loader
                .get_or_insert_with(|| Icons::start(self.cache.clone(), win.repaint()));
            if loader.request(&icon.id) {
                self.icons.insert(icon.id.clone(), None);
            }
        }
        let Some(m) = &self.panels.mini else {
            self.preview = None;
            return Ok(());
        };
        let same = session.map_key() == m.key;
        let route = if same {
            &session.ui["route"]
        } else {
            &session.ui["planRoute"]
        };
        if self.preview.as_ref().is_none_or(|p| p.map != m.key) {
            let bundle = if same {
                session.ui["bundle"].clone()
            } else {
                session.data.map_bundle(&m.key, session.mode(), "")
            };
            let scene = map_scene(&bundle, &self.cache, win, &mut self.missing_drawings);
            self.preview = Some(Preview {
                map: m.key.clone(),
                bundle,
                scene,
                view: MapView::default(),
                frame: Frame::default(),
            });
        }
        let preview = self.preview.as_mut().unwrap();
        preview.view.resize(m.rect.width(), m.rect.height());
        let style = session.profile.settings["style"].as_str().unwrap_or("svg");
        preview
            .view
            .sync_mini(&preview.bundle, route, m.selected.as_deref(), style);
        preview.frame = preview
            .view
            .frame(t, false, None, |s, f| self.device.measure(s, f));
        if let Some(camera) = preview.frame.camera {
            preview.scene.update(
                &preview.view,
                &camera,
                win.scale(),
                t,
                |p| self.device.upload(p),
                |m| self.device.upload_mesh(m),
            )?;
        }
        Ok(())
    }

    /// The overlay and the map use the same clipping rectangle and DPI, with
    /// separate cameras for the main map and the route preview.
    pub fn draw(
        &mut self,
        window: &Window,
        session: &Session,
        view: &mut MapView,
        panels: &mut Panels,
        presentation: Presentation<'_>,
    ) -> Result<bool> {
        let Presentation {
            pointer,
            notice,
            time,
            snapshot,
        } = presentation;
        let size = window.dimensions();
        let stage = chrome::stage(size, &session.profile.settings);
        let origin = Point::new(stage.x0, stage.y0);
        let hover = pointer.relative(stage);
        let opened = panels.open().is_some();
        view.resize(stage.width(), stage.height());
        let timer = timings::start(Step::Frame);
        let frame = view.frame(time, opened, hover, |s, f| self.device.measure(s, f));
        timer.stop();
        let drawing = timings::start(Step::Draw);
        let same_map = presentation.can_reuse(self.reusable_stage, stage, opened)
            && self.scene.ready()
            && !self.scene.retry_due(time)
            && frame.camera == self.frame.camera
            && frame.alert == self.frame.alert
            && frame.paint == self.frame.paint;
        self.frame = frame;
        if let Some(camera) = self.frame.camera {
            self.scene.update(
                view,
                &camera,
                window.scale(),
                time,
                |p| self.device.upload(p),
                |m| self.device.upload_mesh(m),
            )?;
        }
        // A compact locked window has no visible toolbar or footer.
        let same_map = same_map && self.scene.ready();
        if same_map
            && stage.height() == size.y
            && self.chrome.paint.is_empty()
            && self.chrome.focus.is_none()
        {
            return Ok(false);
        }
        // Compare the actual clipped text, icons and focus ring. Keep updating
        // hit regions and cursor state even when their pixels have not changed.
        let previous_chrome = same_map.then(|| std::mem::take(&mut self.chrome.paint));
        self.chrome
            .render(&session.ui, &self.frame.hud, size, pointer.at, |s, f| {
                self.device.measure(s, f)
            });
        let floor = self
            .frame
            .hits
            .iter()
            .find(|h| h.action == crate::layout::Action::Floor)
            .map(|h| offset(h.rect, origin));
        self.chrome.finish(floor, opened);
        window.footer(
            (stage.y1 < size.y).then_some(Rect::new(0., stage.y1, size.x, size.y)),
            self.chrome.area(chrome::Button::Side),
        );
        self.panels = panels.frame(
            &session.ui,
            view,
            Point::new(stage.width(), stage.height()),
            time,
            hover,
            |s, f| self.device.measure(s, f),
        );
        self.panel_images(session, window, time)?;
        let hand = pointer.at.is_some_and(|p| self.chrome.hit(p).is_some())
            || hover.is_some_and(|p| {
                if opened {
                    self.panels.hit(p).is_some()
                } else {
                    self.frame.hit(p).is_some()
                }
            });
        window.grip(self.chrome.grip, hand);

        let message = presentation.message(&self.chrome);
        if message.is_none() && previous_chrome.as_ref() == Some(&self.chrome.paint) {
            return Ok(false);
        }

        self.device.begin();
        self.device.push_clip(stage);
        if matches!(panels.open(), Some(Panel::Quests | Panel::Settings)) {
            // These panels fill the stage. Consume the map layer without
            // drawing the map or any of the markers underneath.
            self.device.paint(&[], origin)?;
        } else {
            if let Some(camera) = self.frame.camera {
                self.device.background(&self.scene, &camera, stage)?;
            }
            self.device.paint(&self.frame.paint, origin)?;
        }
        if opened {
            self.device.paint(&self.panels.paint, origin)?;
            for icon in &self.panels.icons {
                if let Some(Some(bitmap)) = self.icons.get(&icon.id) {
                    self.device.push_clip(offset(icon.clip, origin));
                    self.device.image(bitmap, offset(icon.rect, origin));
                    self.device.pop_clip();
                }
            }
            if let (Some(m), Some(preview)) = (&self.panels.mini, &self.preview) {
                let area = offset(m.rect, origin);
                self.device.push_clip(offset(m.clip, origin));
                self.device.push_clip(area);
                if let Some(camera) = preview.frame.camera {
                    self.device.background(&preview.scene, &camera, area)?;
                }
                self.device
                    .paint(&preview.frame.paint, Point::new(area.x0, area.y0))?;
                self.device.pop_clip();
                self.device.pop_clip();
            }
            self.device.paint(&self.panels.overlay, origin)?;
        }
        self.device.pop_clip();
        self.device.paint(&self.chrome.paint, Point::default())?;
        if let Some(border) = self.frame.alert_border(size) {
            self.device.paint(&[border], Point::default())?;
        }
        if let Some(text) = message {
            let overlay = chrome::notice(stage, text, notice.is_none(), |s, f| {
                self.device.measure(s, f)
            });
            self.device.paint(&overlay, Point::default())?;
        }
        self.device.finish(snapshot)?;
        drawing.stop();
        self.device.present()?;
        self.reusable_stage = (!opened && message.is_none()).then_some(stage);
        Ok(true)
    }

    pub fn engine(&self) -> Value {
        json!({"arch":if cfg!(target_arch="x86_64"){"x64"}else{std::env::consts::ARCH},
            "adapter":self.device.adapter,"luid":self.device.luid,"featureLevel":self.device.feature,
            "features":{"gpu_compositing":if self.device.software {"software"}else{"enabled"}},
            "processes":[{"pid":std::process::id(),"type":"Rust"}]})
    }

    pub fn debug(&self, session: &Session, window: &Window) -> Value {
        let ui = &session.ui;
        let markers = &self.frame.markers;
        let exits = markers
            .iter()
            .filter(|m| m.kind == Kind::Extract)
            .map(|m| &m.text)
            .collect::<Vec<_>>();
        let count = markers
            .iter()
            .filter(|m| !matches!(m.kind, Kind::Friend | Kind::Player))
            .count();
        let bundle = &ui["bundle"];
        json!({"map":ui["map"],"raid":ui["raid"],"items":count,"exits":exits,
            "player":ui["player"],"errors":ui["errors"],"size":[window.width,window.height],
            "bundle":{"key":bundle["key"],"svg":bundle["svg"].is_string()},
            "compact":ui["settings"]["locked"]==true && ui["settings"]["compact"]==true,
            "floor":self.frame.camera.map(|c|c.floor),"hud":self.frame.hud,"ready":self.ready()})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{Font, Hud};

    fn measure(s: &str, font: Font) -> f64 {
        s.chars().count() as f64 * font.size / 2.
    }

    #[test]
    fn fix_age_changes_only_the_visible_footer_at_the_minute_boundary() {
        let size = Point::new(340., 372.);
        for (locked, compact) in [(false, true), (true, false), (true, true)] {
            let ui = json!({
                "settings":{"locked":locked,"compact":compact},
                "map":{"key":"city","detectedKey":"city"},
                "bundle":{"name":"City","def":{"bounds":[[-100,-100],[100,100]]}},
                "player":{"x":0,"z":0,"t":1000}
            });
            let stage = chrome::stage(size, &ui["settings"]);
            let mut view = MapView::default();
            view.resize(stage.width(), stage.height());
            view.sync(&ui, 60_000);
            let mut render = |time| {
                let frame = view.frame(time, false, None, measure);
                let mut chrome = Chrome::default();
                chrome.render(&ui, &frame.hud, size, None, measure);
                chrome.finish(None, false);
                (frame, chrome.paint)
            };
            let (before, old) = render(60_000);
            let (minute, new) = render(61_000);
            let (idle, same) = render(62_000);
            assert_eq!(before.hud.age, "59s ago");
            assert_eq!(minute.hud.age, "1m ago");
            assert_eq!(old == new, locked && compact);
            assert_eq!(minute.camera, idle.camera);
            assert_eq!(minute.paint, idle.paint);
            assert_eq!(minute.alert, idle.alert);
            assert_eq!(new, same);
        }
    }

    #[test]
    fn hover_focus_and_delayed_tooltips_survive_idle_ticks() {
        let size = Point::new(340., 372.);
        let stage = chrome::stage(size, &Value::Null);
        let mut chrome = Chrome::default();
        let hud = Hud::default();
        chrome.render(&Value::Null, &hud, size, None, measure);
        chrome.finish(None, false);
        let normal = std::mem::take(&mut chrome.paint);
        let mut pointer = Pointer::new();
        pointer.at = chrome.area(chrome::Button::Settings).map(|r| r.center());
        chrome.render(&Value::Null, &hud, size, pointer.at, measure);
        chrome.finish(None, false);
        assert_ne!(normal, chrome.paint);
        let hovered = std::mem::take(&mut chrome.paint);
        chrome.focus = Some(chrome::Button::Settings);
        chrome.render(&Value::Null, &hud, size, pointer.at, measure);
        chrome.finish(None, false);
        assert_ne!(hovered, chrome.paint);

        let mut request = Presentation {
            pointer: &pointer,
            time: 499,
            notice: None,
            snapshot: None,
        };
        assert!(request.can_reuse(Some(stage), stage, false));
        assert!(!request.can_reuse(None, stage, false));
        assert!(!request.can_reuse(Some(stage), stage.expand(1.), false));
        assert!(!request.can_reuse(Some(stage), stage, true));
        assert_eq!(request.message(&chrome), None);
        request.time = 500;
        assert_eq!(request.message(&chrome), Some("Settings"));
        request.notice = Some("Saved");
        assert_eq!(request.message(&chrome), Some("Saved"));
        assert!(!request.can_reuse(Some(stage), stage, false));
        request.notice = None;
        request.snapshot = Some(Path::new("map.png"));
        assert!(!request.can_reuse(Some(stage), stage, false));
    }
}
