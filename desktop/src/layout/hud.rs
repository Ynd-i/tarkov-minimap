//! Status text and map controls share one geometry pass. Draw the controls
//! last, but reserve their actual measured bounds before placing any tags.
use super::controls::{Controls, Sizes, MARGIN};
use super::items::Item;
use super::paint::*;
use super::{
    array, distance, exit_label, number, rounded, started, text, Camera, MapView, Point, Rect,
    Target,
};
use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Hud {
    /// The name of the map.
    pub map: String,
    pub mode: String,
    pub exits: String,
    pub friends: String,
    pub age: String,
    pub age_color: Color,
    pub status_tip: String,
    pub exits_tip: String,
    pub friends_tip: String,
    pub side_choice: bool,
    pub likely: bool,
    pub in_raid: bool,
    pub waiting_for_map: bool,
    pub hint: String,
    pub hint_bad: bool,
    pub clock: String,
    pub clock_color: Color,
    pub fix: String,
    /// How far it is on foot, in words, and shorter for a small window.
    pub way: [String; 2],
    pub floor_name: String,
    pub floor_tip: &'static str,
    pub quest_count: usize,
    pub near: bool,
    pub blink: bool,
    pub follow: bool,
    pub overview: bool,
    pub indoor: bool,
    pub span: f64,
    pub target: Option<Target>,
    pub raid_info: Option<Rect>,
    pub panels: Vec<Rect>,
    pub controls: Controls,
    pub inset_bottom: f64,
    pub exit_strip: Vec<String>,
    pub exit_list: Vec<String>,
    pub card: Vec<String>,
}

fn hotkey<'a>(state: &'a Value, action: &str) -> &'a str {
    if state["status"]["hotkeys"][action] == "ok" {
        text(&state["settings"]["hotkeys"][action])
    } else {
        ""
    }
}

fn exits_text(r: &Value, enabled: bool) -> String {
    if !enabled || r.is_null() || super::ended(r) {
        return String::new();
    }
    let side = text(&r["side"]);
    if r["listed"] == true {
        let prefix = match side {
            "pmc" => "PMC · ",
            "scav" => "Scav · ",
            "" => "",
            _ => "Unknown · ",
        };
        return format!("{prefix}Exits read from game");
    }
    let zone = text(&r["zone"]);
    match side {
        "" if started(r).is_some() => "Character unknown · All exits".into(),
        "" => String::new(),
        "scav" => "Scav · Possible exits".into(),
        _ if r["transit"] == true => "PMC · Transit arrival".into(),
        _ if number(&r["zones"]) < 2. => "PMC exits".into(),
        _ if zone.is_empty() && r["by"] == "user" => "PMC · All sides".into(),
        _ if zone.is_empty() => "PMC · Spawn side unknown".into(),
        _ => format!(
            "PMC · {zone}{}",
            if r["by"] == "near" { " (likely)" } else { "" }
        ),
    }
}

pub(crate) fn screenshot_action(status: &Value) -> String {
    let key = text(&status["key"]);
    if key.is_empty() || status["consoleConflict"] == true {
        "Take a Tarkov screenshot".into()
    } else {
        format!("Press {key}")
    }
}

pub(crate) fn shot_error(state: &str) -> Option<&'static str> {
    Some(match state {
        "missing" => "Control.ini not found. Save your controls in Tarkov.",
        "invalid" => "Cannot parse Control.ini. Save your controls again in Tarkov.",
        "unreadable" => "Cannot read Tarkov Control.ini. Check file access.",
        "no key" => "Bind Screenshot to one keyboard key in Tarkov.",
        "failed" => "Could not run the screenshot helper.",
        "key" => "Could not press the screenshot key.",
        "unconfirmed" => "No position received. Check the Screenshots folder and take a Tarkov screenshot in raid to resume.",
        _ => return None,
    })
}

fn hint(
    state: &Value,
    raid: &Value,
    waiting: bool,
    bundle: bool,
    has_player: bool,
) -> (String, bool) {
    let st = &state["status"];
    let data = &st["data"];
    let paths = &st["paths"];
    let map = &state["map"];
    let detected = text(&map["detectedKey"]);
    if data.is_object() && data["has"] != true {
        if data["offline"] == true {
            return (
                "No saved map data. Start without --offline to download it.".into(),
                true,
            );
        }
        if (!text(&data["error"]).is_empty() || data["error"] == true) && data["loading"] != true {
            return (
                "Could not download map data. Check your connection, then use Settings › Advanced › Data › Update now."
                    .into(),
                true,
            );
        }
        return ("Downloading map data…".into(), false);
    }
    if st["ready"] == false {
        return ("Reading game logs…".into(), false);
    }
    if paths["logsOk"] == false {
        return (
            "Game folder not found. Choose its Logs folder under Settings › Advanced › Game logs."
                .into(),
            true,
        );
    }
    if waiting {
        return (
            "Raid map unknown. Choose a map to browse its exits.".into(),
            false,
        );
    }
    if paths.is_object() && paths["screensOk"] != true {
        return ("Take a screenshot in game to create the folder or choose it under Settings › Advanced › Screenshots.".into(), true);
    }
    if bundle && !detected.is_empty() && map["key"] != detected {
        let name = array(&state["maps"])
            .iter()
            .find(|m| m["key"] == detected)
            .and_then(|m| m["name"].as_str())
            .unwrap_or(detected);
        return (
            format!(
                "Browsing {}. Your position shows on {name}.",
                text(&state["bundle"]["name"])
            ),
            false,
        );
    }
    if st["autoShot"]["on"] == true {
        return match shot_error(text(&st["autoShot"]["state"])) {
            Some(message) => {
                let key = text(&st["autoShot"]["key"]);
                (
                    if key.is_empty() {
                        message.to_owned()
                    } else {
                        format!("{key} · {message}")
                    },
                    true,
                )
            }
            None => (String::new(), false),
        };
    }
    if bundle && !has_player {
        let need_spawn = number(&raid["zones"]) > 1.
            && text(&raid["zone"]).is_empty()
            && raid["transit"] != true
            && raid["side"] == "pmc"
            && state["settings"]["myExits"] != false;
        let action = screenshot_action(&st["autoShot"]);
        let target = if need_spawn {
            "at spawn to locate yourself and narrow down your exits"
        } else {
            "in raid to show where you are"
        };
        return (format!("{action} {target}"), false);
    }
    let facing = &st["facing"];
    if bundle
        && facing["on"] == true
        && facing["helper"] == "listening"
        && facing["calibrated"] != true
    {
        return (
            "Live facing: turn a quarter turn, then take a second screenshot".into(),
            false,
        );
    }
    (String::new(), false)
}

impl Hud {
    pub(super) fn read(
        state: &Value,
        r: &Value,
        waiting: bool,
        bundle: bool,
        player: bool,
    ) -> Self {
        let mode = match text(&state["status"]["mode"]) {
            "Regular" => "PvP",
            "Pve" => "PvE",
            "PvpSeason" => "PvP season",
            other => other,
        };
        let in_raid = started(r).is_some();
        let enabled = bundle && state["settings"]["myExits"] != false;
        let side_choice = in_raid
            && enabled
            && r["side"] == "pmc"
            && number(&r["zones"]) > 1.
            && r["transit"] != true
            && r["listed"] != true;
        let likely = side_choice && (r["by"] == "near" || text(&r["zone"]).is_empty());
        let mut exits_tip = String::new();
        if side_choice {
            if r["by"] == "near" {
                exits_tip.push_str("You did not start at a spawn point I know: this is the side of the nearest ones.\n");
            } else if text(&r["zone"]).is_empty() {
                exits_tip.push_str(
                    "Could not tell which side you started on, so every PMC exit is shown.\n",
                );
            }
            exits_tip.push_str("Click to switch side");
            let key = hotkey(state, "side");
            if !key.is_empty() {
                exits_tip.push_str(&format!(" ({key})"));
            }
            exits_tip.push_str(", or right-click an exit you do not have. What you choose is remembered for this spawn place.");
        }
        let (hint, hint_bad) = hint(state, r, waiting, bundle, player);
        Self {
            map: state["bundle"]["name"].as_str().unwrap_or("Loading").into(),
            mode: mode.into(),
            exits: exits_text(r, enabled),
            exits_tip,
            side_choice,
            likely,
            in_raid,
            waiting_for_map: waiting,
            hint,
            hint_bad,
            ..Default::default()
        }
    }

    pub(super) fn lock_key(state: &Value) -> String {
        match hotkey(state, "lock") {
            "" => "tray icon",
            key => key,
        }
        .into()
    }

    pub(super) fn done_key(state: &Value) -> String {
        hotkey(state, "done").into()
    }

    /// The keys to remind of while the map ignores the mouse, most useful first.
    pub(super) fn keys(state: &Value) -> Vec<(String, &'static str)> {
        let s = &state["settings"];
        if s["locked"] != true || s["show"]["keys"] == false {
            return Vec::new();
        }
        let split = |action| {
            let key = hotkey(state, action);
            let (held, last) = key.split_at(key.rfind('+').map_or(0, |i| i + 1));
            let last = match last {
                "Up" => "↑",
                "Down" => "↓",
                "Left" => "←",
                "Right" => "→",
                other => other,
            };
            (held, last)
        };
        let full = |action| {
            let (held, last) = split(action);
            format!("{held}{last}")
        };
        let mut keys = vec![(full("nextTarget"), "next stop")];
        let ((held, closer), (other, wider)) = (split("zoomIn"), split("zoomOut"));
        if held == other && !closer.is_empty() && !wider.is_empty() {
            keys.push((format!("{held}{closer}/{wider}"), "zoom"));
        } else {
            keys.push((full("zoomOut"), "zoom out"));
            keys.push((full("zoomIn"), "zoom in"));
        }
        keys.push((full("lock"), "unlock"));
        keys.push((full("done"), "done"));
        keys.push((full("toggle"), "hide"));
        keys.retain(|(key, _)| !key.is_empty());
        keys
    }

    pub(super) fn refresh(&mut self, view: &MapView, now: i64) {
        self.follow = view.following();
        self.overview = view.overview();
        self.span = view.span();
        self.indoor = view.zoom.inside.is_some();
        self.quest_count = view.contents.count;
        self.floor_name = view.floor_name(view.nav.floor).to_owned();
        self.floor_tip = if view.nav.auto_floor {
            "Floor (follows your height)"
        } else {
            "Floor (chosen by hand)"
        };
        self.clock_color = TEXT;
        if self.in_raid {
            if let Some(end) = view.opts.clock_end {
                let left = end.saturating_sub(now);
                if left > -60_000 && left < 10_800_000 {
                    let s = left.max(0) / 1000;
                    self.clock = format!("{}:{:02}", s / 60, s % 60);
                    if s < 300 {
                        self.clock_color = 0xffff6b5e;
                    } else if s < 600 {
                        self.clock_color = QUEST;
                    }
                }
            }
        }
        if let Some((lead, next, all)) = view.left().filter(|_| self.in_raid) {
            let next = distance(next);
            let n = lead.stop;
            self.way = if n > 0 {
                let end = if lead.exit { "Exit" } else { "Last stop" };
                let whole = format!("Stop {n} {next} · {end} {}", distance(all));
                [whole, format!("{n}: {next}")]
            } else {
                [format!("Exit {next}"), next]
            };
            if view.opts.pace > 0. {
                let minutes = rounded(all / view.opts.pace).max(1);
                self.way[0].push_str(&format!(" · {minutes} min"));
            }
        }
        self.age_color = MUTED;
        let Some(p) = view.player else {
            return;
        };
        let point = p.place.pos;
        let whole = |n: f64| {
            if n.is_sign_negative() && n != 0. {
                format!("-{}", rounded(n.abs()))
            } else {
                rounded(n).to_string()
            }
        };
        self.status_tip = format!(
            "X {}  Y {}  Z {}",
            whole(point.x),
            whole(p.place.height.unwrap_or_default()),
            whole(point.y)
        );
        if p.r > 0. {
            self.status_tip
                .push_str(&format!("  (estimated, within about {} m)", rounded(p.r)));
        }
        if p.t <= 0 || p.t > now {
            return;
        }
        let sec = (now - p.t) / 1000;
        self.age = if sec < 60 {
            format!("{sec}s ago")
        } else if sec < 3600 {
            format!("{}m ago", sec / 60)
        } else {
            format!("{}h ago", sec / 3600)
        };
        self.age_color = if sec < 45 {
            PMC
        } else if sec < 180 {
            SCAV
        } else {
            BAD
        };
        if !self.in_raid || !view.opts.compact || (sec < 45 && p.r < 10.) {
            return;
        }
        let age = if sec < 60 {
            format!("{sec}s")
        } else {
            format!("{}m {}s", sec / 60, sec % 60)
        };
        self.fix = format!("Fix {age} ago");
        if p.r >= 0.5 {
            self.fix.push_str(&format!(" · ring {} m", rounded(p.r)));
        }
    }
}

fn wrap(text: &str, width: f64, font: Font, measure: &mut Measure<'_>) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let prev = line.len();
        if prev != 0 {
            line.push(' ');
        }
        line.push_str(word);
        if measure(&line, font) <= width {
            continue;
        }
        line.truncate(prev);
        if prev != 0 {
            lines.push(std::mem::take(&mut line));
        }
        if measure(word, font) <= width {
            line.push_str(word);
            continue;
        }
        for ch in word.chars() {
            line.push(ch);
            if line.len() > ch.len_utf8() && measure(&line, font) > width {
                line.pop();
                lines.push(std::mem::take(&mut line));
                line.push(ch);
            }
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

pub(super) fn ellipsize(text: &str, width: f64, font: Font, measure: &mut Measure<'_>) -> String {
    if measure(text, font) <= width {
        return text.into();
    }
    let mut s = text.to_owned();
    while s.pop().is_some() {
        s.push('…');
        if measure(&s, font) <= width {
            return s;
        }
        s.pop();
    }
    String::new()
}

const INFO: Font = Font::new(10.5, 600);
const HINT: Font = Font::new(11., 400);
/// The line with the keys, below the map and its hint.
const KEYS: f64 = 16.;

pub(super) fn prepare_hint(view: &mut MapView, measure: &mut Measure<'_>) -> Vec<String> {
    // The unlocked map has buttons at the right.
    let inset = if view.opts.compact {
        22.
    } else if view.opts.locked {
        38.
    } else {
        MARGIN + Sizes::of(view.size).side() + 22.
    };
    let width = view.open_width() - inset;
    let lines = wrap(&view.hud.hint, width.max(1.), HINT, measure);
    let mut height = if !lines.is_empty() && view.opts.compact {
        (lines.len() as f64 * 14.85 + 10.).ceil()
    } else {
        0.
    };
    if !view.opts.keys.is_empty() {
        height += KEYS;
    }
    if height != view.hint_height {
        view.hint_height = height;
        view.rescale();
    }
    lines
}

/// The width of a text in the line at the top.
fn block(text: &str, measure: &mut Measure<'_>) -> f64 {
    if text.is_empty() {
        0.
    } else {
        measure(text, INFO) + 12.
    }
}

pub(super) fn controls(
    view: &MapView,
    frame: &mut Frame,
    lines: &[String],
    panels_open: bool,
    now: i64,
    measure: &mut Measure<'_>,
) {
    if view.opts.mini {
        return;
    }
    let hud = &mut frame.hud;
    let cmd = &mut frame.paint;
    let Point { y: h, .. } = view.viewport();
    let w = view.open_width();
    // The status at the bottom stays below the texts.
    let foot = if view.opts.compact {
        0.
    } else {
        Sizes::of(view.size).bottom()
    };
    if !lines.is_empty() {
        let height = (lines.len() as f64 * 14.85 + 10.).ceil();
        let width = if view.opts.compact {
            w
        } else {
            (lines.iter().map(|s| measure(s, HINT)).fold(0., f64::max) + 22.)
                .min(w - 16.)
                .max(1.)
        };
        let top = if view.opts.compact {
            h
        } else {
            h - foot - height
        };
        let left = if view.opts.locked {
            (w - width) / 2.
        } else {
            MARGIN
        };
        let rect = Rect::new(left, top, left + width, top + height);
        hud.panels.push(rect);
        cmd.push(Paint::Rect {
            rect,
            radius: if view.opts.compact { 0. } else { 9. },
            fill: Some(GLASS),
            stroke: Some(Stroke::new(
                if hud.hint_bad { 0x80ff7b6b } else { EDGE },
                1.,
            )),
        });
        for (i, line) in lines.iter().enumerate() {
            let y = top + 5. + i as f64 * 14.85;
            cmd.push(Paint::label(
                Rect::new(rect.x0, y, rect.x1, y + 14.85),
                line,
                HINT,
                if hud.hint_bad { 0xffffd0c9 } else { MUTED },
                false,
            ));
        }
    }
    key_line(view, cmd, measure);
    // Unlocked, the clock stands beside the name of the map.
    let blocks = [&hud.clock, &hud.fix, &hud.way[0]];
    if view.opts.locked && blocks.iter().any(|s| !s.is_empty()) {
        let mut right = w;
        let taken: f64 = blocks[..2].iter().map(|s| block(s, measure)).sum();
        let fits = |s: &&String| taken + block(s, measure) <= w;
        let way = hud.way.iter().find(fits).cloned().unwrap_or_default();
        for (s, color, bg) in [
            (
                &hud.clock,
                hud.clock_color,
                if hud.clock_color == 0xffff6b5e {
                    0xbf280806
                } else {
                    GLASS
                },
            ),
            (&hud.fix, 0xffffce90, 0xe6261b10),
            (&way, QUEST, GLASS),
        ] {
            if s.is_empty() {
                continue;
            }
            let width = block(s, measure);
            let rect = Rect::new(right - width, 0., right, 16.);
            cmd.push(Paint::block(rect, 0., bg));
            cmd.push(Paint::label(rect, s, INFO, color, false));
            right -= width;
        }
        hud.raid_info = Some(Rect::new(right, 0., w, 16.));
    }
    // The card would cover the upper half, where the next stop may be.
    if view.contents.near_active && !panels_open && view.nav.peek.is_none() {
        frame.hits.extend(arrival(view, hud, cmd, measure));
    }
    if let Some(camera) = frame.camera {
        if hud.in_raid && view.opts.exit_list && hud.hint.is_empty() && !panels_open {
            exit_panel(view, &camera, foot, hud, cmd, measure);
        }
    }
    let mut corner = w;
    if !view.opts.compact {
        let named = view.opts.keys.iter().any(|(_, does)| *does == "unlock");
        if view.opts.locked && !named {
            let font = Font::new(10., 400);
            let width = measure(&view.opts.lock_key, font) + 26.;
            let rect = Rect::new(w - MARGIN - width, h - 24., w - MARGIN, h - MARGIN);
            corner = rect.x0;
            hud.panels.push(rect);
            cmd.push(Paint::block(rect, full_corner(rect.height()), GLASS));
            let center = Point::new(rect.x0 + 10., rect.center().y);
            let ink = Stroke::new(MUTED, 1.);
            cmd.push(Paint::Rect {
                rect: Rect::at(center.offset(0., 1.7), 7., 5.),
                radius: 1.,
                fill: None,
                stroke: Some(ink),
            });
            cmd.push(Paint::line(
                rotated(
                    center,
                    0.,
                    1.,
                    &[
                        (-2., -1.),
                        (-2., -3.),
                        (-1., -4.),
                        (1., -4.),
                        (2., -3.),
                        (2., -1.),
                    ],
                ),
                ink,
            ));
            cmd.push(Paint::label(
                Rect::new(rect.x0 + 20., rect.y0, rect.x1 - 6., rect.y1),
                &view.opts.lock_key,
                font,
                MUTED,
                false,
            ));
        }
    }
    let controls = Controls::place(view, hud, corner, measure);
    hud.panels.extend(&controls.groups);
    hud.panels.extend(controls.bar());
    hud.panels.extend(view.cover.filter(|r| r.x0 > 0.));
    hud.controls = controls;
    if hud.near {
        let color = if hud.blink && !view.reduced_motion {
            let t = now.saturating_sub(view.near.since).rem_euclid(900) as f64 / 450.;
            fade(QUEST, 0.54 + 0.46 * (std::f64::consts::PI * t).cos())
        } else {
            QUEST
        };
        frame.alert = Some(Stroke::new(color, if hud.blink { 6. } else { 3. }));
    }
}

/// As many keys as fit, in full, because a letter alone does something else in
/// the game.
fn key_line(view: &MapView, cmd: &mut Vec<Paint>, measure: &mut Measure<'_>) {
    const KEY: Font = Font::new(10., 600);
    const DOES: Font = Font::new(10., 400);
    const GAP: f64 = 12.;
    let Point { x: w, y: h } = view.size;
    if view.opts.keys.is_empty() {
        return;
    }
    let mut shown = Vec::new();
    let mut total = 0.;
    for (key, does) in &view.opts.keys {
        let (key_w, does_w) = (measure(key, KEY), measure(does, DOES));
        let gap = if shown.is_empty() { 0. } else { GAP };
        let next = total + gap + key_w + 4. + does_w;
        if next > w - 12. {
            break;
        }
        total = next;
        shown.push((key, does, key_w, does_w));
    }
    cmd.push(Paint::block(Rect::new(0., h - KEYS, w, h), 0., GLASS));
    let mut x = (w - total) / 2.;
    for (key, does, key_w, does_w) in shown {
        for (s, font, color, width, after) in [
            (key.as_str(), KEY, TEXT, key_w, 4.),
            (*does, DOES, MUTED, does_w, GAP),
        ] {
            let rect = Rect::new(x, h - KEYS, x + width, h);
            cmd.push(Paint::label(rect, s, font, color, false));
            x += width + after;
        }
    }
}

/// On arrival, say what to do here, with what, and how to tick it off. It stays
/// in the upper part of the map so the player's marker remains visible.
fn arrival(
    view: &MapView,
    hud: &mut Hud,
    cmd: &mut Vec<Paint>,
    measure: &mut Measure<'_>,
) -> Option<Hit> {
    const HEAD: Font = Font::new(10.5, 600);
    const WHAT: Font = Font::new(12., 700);
    const NOTE: Font = Font::new(10.5, 400);
    let h = view.viewport().y;
    // Below the buttons and beside them, or below the clock of a locked map.
    let (top, side) = if view.opts.locked {
        (21., MARGIN)
    } else {
        let sizes = Sizes::of(view.size);
        (sizes.top(), sizes.quests(hud, measure))
    };
    let w = view.open_width() - side + MARGIN;
    let it = &view.contents.items[*view.near.items.first()?];
    let q = it.quest.as_ref()?;
    let player = view.player?.place;
    let limit = h / 2. - 12.;
    if w < 170. || limit < top + 44. {
        return None;
    }
    let what = &q.task;
    let width = (w - 12.).min(310.);
    let inner = width - 36.;
    // Name the next place to look, if the player has been at the nearest one.
    let far = |it: &&Item| player.pos.distance(it.pos());
    let spot = view
        .contents
        .items
        .iter()
        .filter(|o| what.any && it.faded && !o.faded)
        .filter(|o| o.quest.as_ref().is_some_and(|o| o.objective == q.objective))
        .min_by(|a, b| far(a).total_cmp(&far(b)))
        .unwrap_or(it);
    let mut place = distance(far(&spot));
    match spot.level(player.height, true, true) {
        "▲" => place.push_str(" · above"),
        "▼" => place.push_str(" · below"),
        _ => {}
    }
    let place_w = measure(&place, HEAD);
    let quest = ellipsize(&what.quest, inner - place_w - 8., HEAD, measure);
    let mut action = wrap(&what.action, inner, WHAT, measure);
    if action.len() > 3 {
        action.truncate(3);
        action[2].push('…');
        action[2] = ellipsize(&action[2], inner, WHAT, measure);
    }
    let mut rows: Vec<(String, Font, Color)> =
        action.into_iter().map(|s| (s, WHAT, TEXT)).collect();
    let mut notes = vec![(what.needs.clone(), 0xffffce90)];
    if what.count > 1 {
        let done = format!("{} of {} done", what.got, what.count);
        notes.push((done, QUEST));
    }
    if what.any && what.places > 1 {
        let many = format!("In one of {} places", what.places);
        notes.push((many, MUTED));
    }
    if !view.opts.done_key.is_empty() {
        let verb = if what.count > 1 {
            "add one"
        } else {
            "mark done"
        };
        notes.push((format!("{}: {verb}", view.opts.done_key), MUTED));
    }
    for &i in view.near.items.iter().skip(1).take(2) {
        if let Some(q) = &view.contents.items[i].quest {
            let also = format!("Also here: {}", q.task.action);
            let also = ellipsize(&also, inner, NOTE, measure);
            notes.push((also, TEXT));
        }
    }
    for (note, color) in notes {
        let lines = wrap(&note, inner, NOTE, measure);
        rows.extend(lines.into_iter().map(|s| (s, NOTE, color)));
    }
    let line = |font: Font| font.size * 1.35;
    let mut height = 10. + line(HEAD);
    let mut shown = 0;
    for (_, font, _) in &rows {
        if top + height + line(*font) > limit {
            break;
        }
        height += line(*font);
        shown += 1;
    }
    rows.truncate(shown);
    let rect = Rect::new(MARGIN, top, MARGIN + width, top + height);
    hud.panels.push(rect);
    cmd.push(Paint::Rect {
        rect,
        radius: 9.,
        fill: Some(GLASS),
        stroke: Some(Stroke::new(fade(QUEST, 0.6), 1.)),
    });
    cmd.push(Paint::Rect {
        rect: Rect::at(Point::new(rect.x0 + 15., rect.y0 + 28.), 13., 13.),
        radius: 3.,
        fill: None,
        stroke: Some(Stroke::new(QUEST, 1.4)),
    });
    let left = rect.x0 + 28.;
    let right = rect.x1 - 8.;
    let mut y = rect.y0 + 5.;
    let mut label = |s: &str, x: f64, y: f64, font: Font, color: Color, width: f64| {
        cmd.push(Paint::label(
            Rect::new(x, y, x + width, y + line(font)),
            s,
            font,
            color,
            false,
        ));
    };
    let quest_w = measure(&quest, HEAD);
    label(&quest, left, y, HEAD, QUEST, quest_w);
    label(&place, right - place_w, y, HEAD, TEXT, place_w);
    y += line(HEAD);
    hud.card = vec![quest, place];
    for (s, font, color) in rows {
        let w = measure(&s, font);
        label(&s, left, y, font, color, w);
        y += line(font);
        hud.card.push(s);
    }
    Some(Hit {
        rect,
        action: Action::Done(q.objective.clone(), it.part()),
        title: what.action.clone(),
        detail: what.needs.clone(),
        tip: "Click to mark it done".into(),
    })
}

fn exit_panel(
    view: &MapView,
    camera: &Camera,
    foot: f64,
    hud: &mut Hud,
    cmd: &mut Vec<Paint>,
    measure: &mut Measure<'_>,
) {
    let (w, h) = (view.open_width(), camera.height);
    let player = view.player.map(|p| p.place.pos);
    let mut exits = Vec::new();
    for it in &view.contents.items {
        let Some(exit) = &it.exit else {
            continue;
        };
        if exit.number > 0 {
            return;
        }
        exits.push((it, exit, player.map_or(0., |p| p.distance(it.pos()))));
    }
    if exits.is_empty() {
        return;
    }
    exits.sort_by(|a, b| {
        a.1.conditional
            .cmp(&b.1.conditional)
            .then_with(|| a.2.total_cmp(&b.2))
            .then_with(|| crate::content::compare_name(&a.0.label, &b.0.label))
    });
    let font = |it: &Item| Font::new(10.5, if it.conditional() { 400 } else { 600 });
    let count = Font::new(10.5, 500);
    if view.opts.exit_box {
        let header = hud.exits.to_uppercase();
        let head = Font::new(9.5, 400);
        let mut width = measure(&header, head) + 0.38 * header.chars().count() as f64;
        let mut labels = Vec::new();
        for (it, exit, d) in exits.iter().take(8) {
            let name = exit_label(&it.label, &exit.tag);
            let dist = player.map_or_else(String::new, |_| distance(*d));
            let dw = measure(&dist, count);
            width = width.max(measure(&name, font(it)) + dw + 6.);
            labels.push((it, name, dist, dw));
        }
        let width = (width + 12.).min(w * 0.62);
        let height = 6. + 13.775 + labels.len() as f64 * 15.225;
        let bottom = h - foot.max(MARGIN);
        let rect = Rect::new(MARGIN, bottom - height, MARGIN + width, bottom);
        let x = (w / 2. - rect.x1).max(rect.x0 - w / 2.).max(0.);
        let y = (h / 2. - rect.y1).max(rect.y0 - h / 2.).max(0.);
        if width * height / (w * h).max(1.) <= 0.12 && x.hypot(y) >= 90. {
            hud.panels.push(rect);
            cmd.push(Paint::block(rect, 9., GLASS));
            let mut y = rect.y0 + 3.;
            hud.exit_list.push(hud.exits.clone());
            let left = rect.x0 + 6.;
            let right = rect.x1 - 6.;
            let header = ellipsize(&header, right - left, head, measure);
            cmd.push(Paint::label(
                Rect::new(left, y, left + measure(&header, head), y + 13.775),
                header,
                head,
                MUTED,
                false,
            ));
            y += 13.775;
            for (it, name, dist, dw) in labels {
                hud.exit_list.push(format!("{name}{dist}"));
                let name = ellipsize(&name, right - left - dw - 6., font(it), measure);
                let color = if it.conditional() {
                    fade(it.color, 0.78)
                } else {
                    it.color
                };
                cmd.push(Paint::label(
                    Rect::new(left, y, left + measure(&name, font(it)), y + 15.225),
                    name,
                    font(it),
                    color,
                    false,
                ));
                if !dist.is_empty() {
                    cmd.push(Paint::label(
                        Rect::new(right - dw, y, right, y + 15.225),
                        dist,
                        count,
                        TEXT,
                        false,
                    ));
                }
                y += 15.225;
            }
            return;
        }
    }
    let bottom = h - foot;
    let top = bottom - 16.;
    // Over the whole width, or as wide as its texts and clear of the buttons.
    let area = if view.opts.compact {
        Rect::new(0., top, w, bottom)
    } else if view.opts.locked {
        Rect::new(MARGIN, top, w - MARGIN, bottom)
    } else {
        let side = Sizes::of(view.size).side();
        Rect::new(MARGIN, top, w - side, bottom)
    };
    hud.inset_bottom = (h - top).ceil();
    let below = cmd.len();
    let mut x = area.x0 + 5.;
    for (it, exit, d) in exits {
        let name = if exit.short.is_empty() {
            &it.label
        } else {
            &exit.short
        };
        let dist = player.map_or_else(String::new, |_| distance(d));
        let nw = measure(name, font(it));
        let dw = measure(&dist, count);
        let total = nw + if player.is_some() { 14. + 3. + dw } else { 0. };
        if x + total + 5. > area.x1 + 1. {
            break;
        }
        let alpha = if exit.conditional { 0.8 } else { 1. };
        let color = fade(it.color, alpha);
        if let Some(p) = player {
            let angle = camera.game(p).angle_to(camera.game(it.pos()));
            let center = Point::new(x + 5.5, top + 8.);
            cmd.push(Paint::polygon(
                arrow(center, angle, 11. / 18.),
                Some(color),
                None,
            ));
            x += 14.;
        }
        cmd.push(Paint::label(
            Rect::new(x, top, x + nw, bottom),
            name,
            font(it),
            color,
            false,
        ));
        x += nw;
        if !dist.is_empty() {
            x += 3.;
            cmd.push(Paint::label(
                Rect::new(x, top, x + dw, bottom),
                &dist,
                count,
                fade(TEXT, alpha),
                false,
            ));
            x += dw;
        }
        hud.exit_strip.push(format!("{name} {dist}"));
        x += 10.;
    }
    let strip = if view.opts.compact {
        Paint::block(area, 0., GLASS)
    } else {
        Paint::block(Rect::new(area.x0, top, x - 5., bottom), 6., GLASS)
    };
    cmd.insert(below, strip);
}

pub(super) fn tooltip(frame: &mut Frame, p: Point, size: Point, measure: &mut Measure<'_>) {
    let Some(hit) = frame.hit(p) else {
        return;
    };
    let max = (size.x - 8.).clamp(20., 240.) - 18.;
    let mut lines = Vec::new();
    let mut width: f64 = 0.;
    let mut height = 12.;
    for (s, font, color) in [
        (&hit.title, Font::new(12., 700), TEXT),
        (&hit.detail, Font::new(11., 400), MUTED),
        (&hit.tip, Font::new(11., 400), MUTED),
    ] {
        for line in wrap(s, max, font, measure) {
            let w = measure(&line, font);
            let h = font.size * 1.35;
            if height + h > size.y - 8. {
                break;
            }
            height += h;
            width = width.max(w);
            lines.push((line, font, color, w, h));
        }
    }
    if lines.is_empty() {
        return;
    }
    width += 18.;
    let mut x = p.x + 12.;
    let mut y = p.y + 14.;
    if x + width > size.x - 4. {
        x = (p.x - width - 10.).max(4.);
    }
    if y + height > size.y - 4. {
        y = (p.y - height - 10.).max(4.);
    }
    frame.tooltip.push(Paint::Rect {
        rect: Rect::new(x, y, x + width, y + height),
        radius: 8.,
        fill: Some(super::theme::BASE),
        stroke: Some(Stroke::new(EDGE, 1.)),
    });
    y += 6.;
    for (line, font, color, w, h) in lines {
        frame.tooltip.push(Paint::label(
            Rect::new(x + 9., y, x + 9. + w, y + h),
            line,
            font,
            color,
            false,
        ));
        y += h;
    }
}
