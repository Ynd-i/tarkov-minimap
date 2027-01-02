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
    reusable_size: Option<Point>,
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
    fn can_reuse(&self, previous: Option<Point>, size: Point, opened: bool) -> bool {
        previous == Some(size) && !opened && self.notice.is_none() && self.snapshot.is_none()
    }

    fn tooltip<'a>(&self, chrome: &'a Chrome, hover: Option<Point>) -> Option<chrome::Tip<'a>> {
        hover
            .filter(|_| self.notice.is_none() && self.time - self.pointer.since >= 500)
            .and_then(|p| chrome.tooltip(p))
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
            reusable_size: None,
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
        self.reusable_size = None;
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
        let window_area = Rect::new(0., 0., size.x, size.y);
        let opened = panels.open().is_some();
        let area = panels.open().map_or(window_area, |p| p.area(size));
        let origin = Point::new(area.x0, area.y0);
        // A list or a panel takes the pointer from what lies underneath.
        let inside = pointer.relative(area).filter(|p| panels.contains(*p));
        let hover = pointer.at.filter(|_| inside.is_none());
        let sheet = panels
            .open()
            .filter(|p| matches!(p, Panel::Quests | Panel::Settings))
            .map(|_| area);
        // A large window keeps the map beside the panel.
        let beside = sheet.is_some_and(|r| r.x0 > 0.);
        view.resize(size.x, size.y);
        view.set_cover(sheet);
        let timer = timings::start(Step::Frame);
        let frame = view.frame(time, opened && !beside, hover, |s, f| {
            self.device.measure(s, f)
        });
        timer.stop();
        let drawing = timings::start(Step::Draw);
        let same_map = presentation.can_reuse(self.reusable_size, size, opened)
            && self.scene.ready()
            && !self.scene.retry_due(time)
            && frame.camera == self.frame.camera
            && frame.alert == self.frame.alert
            && frame.paint == self.frame.paint
            && frame.tooltip == self.frame.tooltip;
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
        // A locked window usually shows none of the controls.
        let same_map = same_map && self.scene.ready();
        if same_map
            && self.frame.hud.controls.parts.is_empty()
            && self.chrome.paint.is_empty()
            && self.chrome.focus.is_none()
        {
            return Ok(false);
        }
        // Compare the actual clipped text, icons and focus ring. Keep updating
        // hit regions and cursor state even when their pixels have not changed.
        let previous_chrome = same_map.then(|| std::mem::take(&mut self.chrome.paint));
        self.chrome
            .render(&session.ui, &self.frame.hud, hover, |s, f| {
                self.device.measure(s, f)
            });
        self.panels = panels.frame(
            &session.ui,
            view,
            Point::new(area.width(), area.height()),
            time,
            pointer.relative(area),
            |s, f| self.device.measure(s, f),
        );
        self.panel_images(session, window, time)?;
        let hand = match (inside, hover) {
            (Some(p), _) => self.panels.hit(p).is_some(),
            (_, Some(p)) => {
                self.chrome.hit(p).is_some() || ((!opened || beside) && self.frame.hit(p).is_some())
            }
            _ => false,
        };
        let mut grips = self.chrome.grips.clone();
        grips.extend(self.panels.grip.map(|r| offset(r, origin)));
        // An open list lies above the controls.
        if matches!(panels.open(), Some(Panel::Map | Panel::Floor)) {
            grips.retain(|r| !panels.covers(offset(*r, Point::new(-origin.x, -origin.y))));
        }
        window.grips(&grips, hand);

        let tooltip = presentation.tooltip(&self.chrome, hover);
        let plain = notice.is_none() && tooltip.is_none();
        if plain && previous_chrome.as_ref() == Some(&self.chrome.paint) {
            return Ok(false);
        }

        self.device.begin();
        if sheet.is_some() && !beside {
            // The panel fills the window. Consume the map layer without
            // drawing the map or any of the markers underneath.
            self.device.paint(&[], Point::default())?;
        } else {
            if let Some(camera) = self.frame.camera {
                self.device.background(&self.scene, &camera, window_area)?;
            }
            self.device.paint(&self.frame.paint, Point::default())?;
            self.device.paint(&self.chrome.paint, Point::default())?;
            self.device.paint(&self.frame.tooltip, Point::default())?;
        }
        if opened {
            self.device.push_clip(area);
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
            self.device.pop_clip();
        }
        if let Some(border) = self.frame.alert_border(size) {
            self.device.paint(&[border], Point::default())?;
        }
        let above = match (notice, tooltip) {
            (Some(text), _) => chrome::notice(size, text, |s, f| self.device.measure(s, f)),
            (_, Some(tip)) => chrome::tooltip(size, tip, |s, f| self.device.measure(s, f)),
            _ => Vec::new(),
        };
        self.device.paint(&above, Point::default())?;
        self.device.finish(snapshot)?;
        drawing.stop();
        self.device.present()?;
        self.reusable_size = (!opened && plain).then_some(size);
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
    use crate::layout::{Control, Font};

    fn measure(s: &str, font: Font) -> f64 {
        s.chars().count() as f64 * font.size / 2.
    }

    fn state(locked: bool, compact: bool) -> Value {
        json!({
            "settings":{"locked":locked,"compact":compact},
            "map":{"key":"city","detectedKey":"city"},
            "bundle":{"name":"City","def":{"bounds":[[-100,-100],[100,100]]}},
            "player":{"x":0,"z":0,"t":1000}
        })
    }

    #[test]
    fn fix_age_changes_only_the_visible_status_at_the_minute_boundary() {
        for (locked, compact) in [(false, true), (true, false), (true, true)] {
            let ui = state(locked, compact);
            let mut view = MapView::default();
            view.resize(340., 372.);
            view.sync(&ui, 60_000);
            let mut render = |time| {
                let frame = view.frame(time, false, None, measure);
                let mut chrome = Chrome::default();
                chrome.render(&ui, &frame.hud, None, measure);
                (frame, chrome.paint)
            };
            let (before, old) = render(60_000);
            let (minute, new) = render(61_000);
            let (idle, same) = render(62_000);
            assert_eq!(before.hud.age, "59s ago");
            assert_eq!(minute.hud.age, "1m ago");
            assert_eq!(old == new, locked && compact);
            assert_eq!(new.is_empty(), locked && compact);
            assert_eq!(minute.camera, idle.camera);
            assert_eq!(minute.paint, idle.paint);
            assert_eq!(minute.alert, idle.alert);
            assert_eq!(new, same);
        }
    }

    #[test]
    fn hover_focus_and_delayed_tooltips_survive_idle_ticks() {
        let size = Point::new(340., 372.);
        let ui = state(false, true);
        let mut view = MapView::default();
        view.resize(size.x, size.y);
        view.sync(&ui, 2000);
        let hud = view.frame(2000, false, None, measure).hud;
        let settings = hud
            .controls
            .parts
            .iter()
            .find(|p| p.control == Control::Settings)
            .map(|p| p.rect.center());
        let mut chrome = Chrome::default();
        chrome.render(&ui, &hud, None, measure);
        let normal = std::mem::take(&mut chrome.paint);
        let mut pointer = Pointer::new();
        pointer.at = settings;
        chrome.render(&ui, &hud, pointer.at, measure);
        assert_ne!(normal, chrome.paint);
        let hovered = std::mem::take(&mut chrome.paint);
        chrome.focus = Some(Control::Settings);
        chrome.render(&ui, &hud, pointer.at, measure);
        assert_ne!(hovered, chrome.paint);

        let mut request = Presentation {
            pointer: &pointer,
            time: 499,
            notice: None,
            snapshot: None,
        };
        let wider = size.offset(1., 0.);
        assert!(request.can_reuse(Some(size), size, false));
        assert!(!request.can_reuse(None, size, false));
        assert!(!request.can_reuse(Some(size), wider, false));
        assert!(!request.can_reuse(Some(size), size, true));
        assert!(request.tooltip(&chrome, pointer.at).is_none());
        request.time = 500;
        assert_eq!(request.tooltip(&chrome, pointer.at).unwrap().0, "Settings");
        assert!(request.tooltip(&chrome, None).is_none());
        request.notice = Some("Saved");
        assert!(request.tooltip(&chrome, pointer.at).is_none());
        assert!(!request.can_reuse(Some(size), size, false));
        request.notice = None;
        request.snapshot = Some(Path::new("map.png"));
        assert!(!request.can_reuse(Some(size), size, false));
    }
}
