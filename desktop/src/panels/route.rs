//! The Route tab owns its browsing state. Picking another map here is only
//! a preview until the user explicitly opens it in the main map.
use super::draw::*;
use super::*;
use crate::layout::Color;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Segment {
    #[default]
    Quests,
    Pack,
    Steps,
}

#[derive(Default, Debug)]
pub(super) struct Plan {
    pub key: Option<String>,
    pub live: Option<String>,
    pub selected: Option<String>,
    pub segment: Segment,
}

impl Plan {
    /// Enter the live route once per raid map. Back must keep working while
    /// the first screenshot, subsequent status ticks and fixes arrive.
    pub fn sync(&mut self, route: &Value) -> bool {
        let live = route["key"]
            .as_str()
            .filter(|s| !s.is_empty() && route["live"] == true);
        if self.live.as_deref() == live {
            return false;
        }
        self.live = live.map(str::to_owned);
        if let Some(key) = &self.live {
            self.key = Some(key.clone());
            self.segment = Segment::Steps;
            self.selected = None;
            return true;
        }
        false
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn meters(d: &Value) -> String {
    quests::meters(num(d))
}

fn standing(rep: &Value) -> String {
    quests::standing(num(rep))
}

fn item<'a>(data: &'a Value, id: &str, short: bool) -> &'a str {
    let v = &data["items"][id];
    let order = if short {
        ["short", "name"]
    } else {
        ["name", "short"]
    };
    order
        .into_iter()
        .map(|field| text(&v[field]))
        .find(|s| !s.is_empty())
        .unwrap_or("Item")
}

fn item_tip(data: &Value, ids: &[Value]) -> String {
    let mut names: Vec<_> = ids
        .iter()
        .take(8)
        .map(|id| item(data, text(id), false).to_owned())
        .collect();
    if ids.len() > names.len() {
        names.push(format!("and {} more", ids.len() - names.len()));
    }
    names.join("\n")
}

fn supplies(data: &Value) -> impl Iterator<Item = &Value> {
    let bring = &data["bring"];
    array(&bring["items"]).iter().chain(array(&bring["keys"]))
}

fn price(sum: f64) -> String {
    let n = (sum / 1000.).round() as u64;
    let digits = n.saturating_mul(1000).to_string();
    let mut value = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            value.push(',');
        }
        value.push(ch);
    }
    value
}

impl Ui<'_> {
    pub fn plan(&mut self) {
        let plan = &self.model.plan;
        let Some(key) = plan.key.as_deref() else {
            self.start_body();
            self.plan_maps();
            return;
        };
        let route = if self.state["route"]["key"] == key {
            &self.state["route"]
        } else {
            &self.state["planRoute"]
        };
        if route["key"] != key {
            self.start_body();
            self.single_button("Back to maps", Op::PlanBack);
            self.note("Planning the route…", MUTED);
            return;
        }
        let list = array(&route["quests"]);
        let chosen = list.iter().filter(|q| q["in"] == true).count();
        let todo = list
            .iter()
            .filter(|q| q["in"] == true && q["done"] != true)
            .count();
        let stops = array(&route["stops"]);
        let summary = format!(
            "{}, {}",
            plural(todo, "quest", "quests"),
            plural(stops.len(), "stop", "stops")
        );
        let packed = array(&route["packed"]);
        let n = supplies(route).count();
        let count = supplies(route)
            .filter(|v| packed.contains(&v["key"]))
            .count();
        let name = text(&route["name"]);
        let compact = self.stage.height() < 225.;
        let full = self.width() >= 330.;
        if !compact {
            let r = self.row(if full { 30. } else { 42. });
            self.back_button(box_at(r.x0, r.y0 + 2., 25., 25.));
            if full {
                let w = self.measure(&summary, SMALL).min(r.width() * 0.6);
                self.left(
                    box_at(r.x0 + 30., r.y0, r.width() - 38. - w, r.height()),
                    name,
                    TITLE,
                    TEXT,
                );
                self.left(
                    box_at(r.x1 - w, r.y0, w, r.height()),
                    &summary,
                    SMALL,
                    MUTED,
                );
            } else {
                self.left(
                    box_at(r.x0 + 30., r.y0 + 3., r.width() - 30., 19.),
                    name,
                    TITLE,
                    TEXT,
                );
                self.left(
                    box_at(r.x0 + 30., r.y0 + 23., r.width() - 30., 17.),
                    &summary,
                    SMALL,
                    MUTED,
                );
            }
        }
        let tabs = self.row(30.);
        if compact {
            self.back_button(box_at(tabs.x0, tabs.y0 + 2., 21., 25.));
        }
        let left = tabs.x0 + if compact { 22. } else { 0. };
        let w = (tabs.x1 - left) / 3.;
        let segments = [
            (
                Segment::Quests,
                "Quests",
                format!("{chosen} of {}", list.len()),
            ),
            (
                Segment::Pack,
                "To bring",
                if n == 0 {
                    String::new()
                } else {
                    format!("{count} of {n}")
                },
            ),
            (
                Segment::Steps,
                "Stops",
                if num(&route["total"]) == 0. {
                    String::new()
                } else {
                    meters(&route["total"])
                },
            ),
        ];
        for (i, (segment, label, info)) in segments.into_iter().enumerate() {
            let r = box_at(left + w * i as f64, tabs.y0, w, tabs.height());
            let full_label = format!("{label} {info}");
            let short = if w < 56. {
                ["Quests", "Bring", "Stops"][i]
            } else {
                label
            };
            let shown = if self.measure(&full_label, META) + 5. <= w {
                &full_label
            } else {
                short
            };
            let active = plan.segment == segment;
            self.center(
                r.expand(-1.),
                shown,
                META,
                if active || self.hovered(r) {
                    TEXT
                } else {
                    MUTED
                },
            );
            if active {
                self.block(box_at(r.x0 + 1., r.y1 - 2., w - 2., 2.), 1., QUEST);
            }
            self.hit(r, label, Op::Segment(segment));
            self.tip(r, full_label);
        }
        self.rule();
        let preview = plan.segment != Segment::Pack;
        if preview && !compact {
            let h = (self.stage.height() * 0.34)
                .clamp(72., 260.)
                .min(self.stage.height() - self.y - 63.);
            self.route_preview(route, h);
        }
        self.start_body();
        if compact {
            self.paragraph(name, TITLE, TEXT);
            self.note(&summary, MUTED);
            if preview {
                self.route_preview(route, (self.stage.height() * 0.47).max(64.));
            }
        }
        match plan.segment {
            Segment::Quests => self.route_choices(route),
            Segment::Pack => self.pack(route),
            Segment::Steps => self.steps(route),
        }
    }

    fn back_button(&mut self, r: Rect) {
        if self.hovered(r) {
            self.block(r, CORNER, RAISE);
        }
        let p = r.center();
        self.path(
            vec![p.offset(2., -5.), p.offset(-3., 0.), p.offset(2., 5.)],
            TEXT,
            1.6,
        );
        self.hit(r, "Back to maps", Op::PlanBack);
        self.tip(r, "Back to maps");
    }

    fn route_preview(&mut self, route: &Value, h: f64) {
        let r = self.row(h);
        if let Some(clip) = intersect(r, self.clip) {
            self.block(r, 0., 0xff0a1113);
            self.page.frame.mini = Some(Mini {
                rect: r,
                clip,
                key: text(&route["key"]).into(),
                selected: self.model.plan.selected.clone(),
            });
        }
        self.y += 3.;
    }

    fn tier(&mut self, r: Rect, tier: &str) {
        let color = match tier {
            "S" => 0xffff7f7f,
            "A" => 0xffffbf7f,
            "B" => 0xffffdf7f,
            _ => 0xffbfe07f,
        };
        self.block(r, 6., color);
        self.center(r, tier, TITLE, INK);
    }

    fn item_icon(&mut self, r: Rect, data: &Value, ids: &[Value]) {
        let Some(id) = ids
            .first()
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            return;
        };
        let Some(clip) = intersect(r, self.clip) else {
            return;
        };
        self.panel(r, 6., 0xff0e0f10, LINE);
        self.page.frame.icons.push(Icon {
            rect: r,
            clip,
            id: id.into(),
        });
        if self.hovered(r) {
            self.tip(r, item_tip(data, ids));
        }
    }

    fn route_card(&mut self, start: usize, rect: Rect, fill: Color, edge: Color) {
        // Variable-height cards can only know the enclosing box after
        // measuring their text and child controls.
        self.panel(rect, 9., fill, edge);
        let paint = &mut self.page.frame.paint;
        if paint.len() > start
            && intersect(rect, self.clip).is_some_and(|r| r.height() > 1. && r.width() > 1.)
        {
            paint[start..].rotate_right(1);
        }
    }

    /// Work for one trader: their quests lead the ranking and the route.
    fn trader_choice(&mut self) {
        let current = text(&self.state["route"]["trader"]);
        let traders = array(&self.state["traders"]);
        if traders.is_empty() && current.is_empty() {
            return;
        }
        let choice = |label: String, name: &str| {
            let action = Action::Command("routeTrader", json!([name]));
            Choice::new(label, name == current, action)
        };
        let mut choices = vec![choice("All traders".into(), "")];
        for t in traders {
            let name = text(&t["trader"]);
            let tasks = num(&t["tasks"]) as usize;
            let mut label = name.to_owned();
            if tasks > 0 {
                label.push_str(&format!(" · {}", plural(tasks, "quest", "quests")));
            }
            if num(&t["rep"]) > 0. {
                label.push_str(&format!(" · {}", standing(&t["rep"])));
            }
            choices.push(choice(label, name));
        }
        if choices.iter().all(|c| !c.on) {
            choices.push(choice(current.into(), current));
        }
        self.left(
            box_at(self.x, self.y, self.width(), LINE_H),
            "Best route for",
            SMALL,
            MUTED,
        );
        self.y += LINE_H + 2.;
        let r = self.row(26.);
        self.select(r, "Trader for the route", choices);
        self.tip(
            r,
            "Choose a trader to raise their loyalty as soon as possible. Quests of other traders are only added when they are on the way.",
        );
        self.y += 7.;
    }

    fn plan_maps(&mut self) {
        let maps = array(&self.state["plan"]);
        self.trader_choice();
        let trader = text(&self.state["route"]["trader"]);
        if maps.is_empty() && !trader.is_empty() {
            self.note(&format!("No active quests from {trader} with something to do on a map. Choose another trader or accept more of their quests."), MUTED);
            return;
        }
        if maps.is_empty() {
            self.note("No active quests with something to do on a map. Quests you accept in game appear here on their own.", MUTED);
            return;
        }
        for (i, m) in maps.iter().enumerate() {
            let start = self.page.frame.paint.len();
            let top = self.y;
            self.y += 7.;
            self.x += 8.;
            self.right -= 8.;
            let head = self.row(24.);
            let name = text(&m["name"]);
            self.tier(box_at(head.x0, head.y0 + 1., 22., 22.), text(&m["tier"]));
            let rep = if num(&m["rep"]) > 0. {
                standing(&m["rep"])
            } else {
                String::new()
            };
            let w = self.measure(&rep, META) + 4.;
            self.left(
                box_at(head.x0 + 29., head.y0, head.width() - w - 33., 24.),
                name,
                if i == 0 { Font::new(15., 700) } else { TITLE },
                TEXT,
            );
            self.center(box_at(head.x1 - w, head.y0, w, 24.), &rep, META, QUEST);
            let mut line = plural(array(&m["tasks"]).len(), "quest", "quests");
            let stops = num(&m["stops"]) as usize;
            if stops > 0 {
                line.push_str(&format!(", {}", plural(stops, "stop", "stops")));
            }
            let off = num(&m["off"]) as usize;
            if off > 0 {
                line.push_str(&format!(", {off} not on the route"));
            }
            self.note(&line, MUTED);
            let mut list: Vec<_> = supplies(m)
                .map(|b| (array(&b["ids"]), num(&b["n"])))
                .collect();
            let mut seen = HashSet::new();
            for gear in array(&m["bring"]["gear"]) {
                let ids = array(&gear["ids"]);
                if let Some(id) = ids.first().and_then(Value::as_str) {
                    if seen.insert(id) {
                        list.push((&ids[..1], 1.));
                    }
                }
            }
            if list.is_empty() {
                self.note("Nothing to bring", MUTED);
            } else {
                let label_w = self.measure("Bring", SMALL) + 6.;
                self.left(box_at(self.x, self.y, label_w, 26.), "Bring", SMALL, MUTED);
                let mut x = self.x + label_w;
                for (j, (ids, count)) in list.iter().take(10).enumerate() {
                    let qty = if *count > 1. {
                        format!("×{count}")
                    } else {
                        String::new()
                    };
                    let w = 32. + self.measure(&qty, META);
                    if x + w > self.right {
                        self.y += 31.;
                        x = self.x;
                    }
                    self.item_icon(box_at(x, self.y, 26., 26.), m, ids);
                    self.left(box_at(x + 28., self.y, w - 28., 26.), &qty, META, QUEST);
                    x += w;
                    if j == 9 && list.len() > 10 {
                        if x + 36. > self.right {
                            self.y += 31.;
                            x = self.x;
                        }
                        self.left(
                            box_at(x, self.y, self.right - x, 26.),
                            &format!("+{}", list.len() - 10),
                            META,
                            MUTED,
                        );
                    }
                }
                self.y += 31.;
            }
            if i == 0 {
                if trader.is_empty() {
                    self.note("This map gives you the most right now", MUTED);
                } else {
                    self.note(&format!("This map gives you the most with {trader}"), MUTED);
                }
                let r = self.row(25.);
                self.block(r, CORNER, QUEST);
                self.center(r, "Plan route", BOLD, INK);
            }
            self.x -= 8.;
            self.right += 8.;
            self.y += 7.;
            let r = Rect::new(self.x, top, self.right, self.y);
            let fill = if self.hovered(r) {
                RAISE
            } else if i == 0 {
                0xff25231b
            } else {
                CARD
            };
            self.route_card(start, r, fill, if i == 0 { 0xff796d36 } else { LINE });
            self.hit(r, name, Op::PlanMap(text(&m["key"]).into()));
            self.y += 7.;
        }
    }

    fn route_choices(&mut self, d: &Value) {
        let list = array(&d["quests"]);
        self.trader_choice();
        if list.is_empty() {
            self.note("Everything on this map is done.", MUTED);
            self.finished(d);
            return;
        }
        let trader = text(&d["trader"]);
        if trader.is_empty() {
            self.note("Quests that give the most loyalty and experience come first. Low-tier quests are added when they are on the way. Click a quest to see what it needs.", MUTED);
        } else {
            self.note(&format!("All quests that raise your standing with {trader} are on the route. Others are only added when they are on the way. Click a quest to see what it needs."), MUTED);
        }
        let mut others = false;
        for q in list {
            if !trader.is_empty() && q["mine"] == false && !others {
                others = true;
                self.section("From other traders");
            }
            let id = text(&q["id"]);
            let name = text(&q["name"]);
            let selected = self.model.plan.selected.as_deref() == Some(id);
            let inside = q["in"] == true;
            let start = self.page.frame.paint.len();
            let top = self.y;
            self.y += 5.;
            self.x += 7.;
            self.right -= 7.;
            let mut info = Vec::new();
            if !text(&q["trader"]).is_empty() {
                info.push(text(&q["trader"]).to_owned());
            }
            if num(&q["rep"]) > 0. {
                info.push(standing(&q["rep"]));
            }
            if num(&q["xp"]) > 0. {
                info.push(format!("{}k experience", (num(&q["xp"]) / 1000.).round()));
            }
            if num(&q["unlocks"]) > 0. {
                info.push(format!("leads to {} more quests", num(&q["unlocks"])));
            }
            let w = self.width() - 70.;
            let lines = self.wrap(&quests::starred(q), w, BOLD);
            let meta = self.wrap(&info.join(", "), w, SMALL);
            let r = self.row(((lines.len() + meta.len()) as f64 * LINE_H).max(34.));
            let label = Rect::new(r.x0, r.y0, r.x1 - 39., r.y1);
            let toggle = box_at(r.x1 - 36., r.y0, 36., 30.);
            self.tier(box_at(r.x0, r.y0 + 3., 22., 22.), text(&q["tier"]));
            let color = if selected || self.hovered(label) {
                QUEST
            } else if inside {
                TEXT
            } else {
                MUTED
            };
            self.lines(r.x0 + 28., r.y0, w, &lines, BOLD, color);
            self.lines(
                r.x0 + 28.,
                r.y0 + lines.len() as f64 * LINE_H,
                w,
                &meta,
                SMALL,
                MUTED,
            );
            self.hit(label, name, Op::Preview(id.into()));
            self.switch(toggle.center(), inside, true);
            let prompt = if inside {
                "Remove from route"
            } else {
                "Add to route"
            };
            self.hit(
                toggle,
                &format!("{prompt} · {name}"),
                Op::command("routePick", json!([id, if inside { "out" } else { "in" }])),
            );
            self.tip(toggle, prompt);
            if !inside {
                let mut why = if q["pick"] == "out" {
                    "Removed by you"
                } else {
                    "Left out for now"
                }
                .to_owned();
                if !q["detour"].is_null() {
                    why.push_str(&format!(
                        ", would add {} to the route",
                        meters(&q["detour"])
                    ));
                }
                self.note(&why, AMBER);
            }
            if selected {
                for o in array(&q["objs"]) {
                    self.route_action(d, o, true, o["done"] == true, text(&o["id"]));
                }
                self.single_button(
                    "Mark the whole quest done",
                    Op::command("questDone", json!([id, true])),
                );
                if q["placed"] != true {
                    self.note("No fixed place on the map", AMBER);
                }
                if !text(&q["pick"]).is_empty() {
                    self.single_button(
                        "Let the minimap decide",
                        Op::command("routePick", json!([id, null])),
                    );
                }
            }
            self.x -= 7.;
            self.right += 7.;
            self.y += 5.;
            let rect = Rect::new(self.x, top, self.right, self.y);
            self.route_card(start, rect, CARD, if selected { 0xff958038 } else { LINE });
            self.y += 6.;
        }
        self.finished(d);
    }

    /// Everything ticked on this map that the route no longer visits. Unticking
    /// a step puts it back.
    fn finished(&mut self, d: &Value) {
        let list = array(&d["finished"]);
        if list.is_empty() {
            return;
        }
        self.section("Already done");
        self.note(
            "Untick what you still need to do, and it goes back on the route.",
            MUTED,
        );
        for o in list {
            self.route_action(d, o, false, true, text(&o["id"]));
        }
    }

    /// One step with what it needs. With an id it can be ticked off here.
    fn route_action(&mut self, data: &Value, o: &Value, detail: bool, done: bool, id: &str) {
        let outer = self.x;
        let tick = !id.is_empty();
        if tick {
            let check = box_at(self.x, self.y + 2., 24., 24.);
            self.checkbox(check.center(), done, QUEST);
            self.hit(
                check,
                &format!("Done · {}", text(&o["text"])),
                Op::command("objectiveDone", json!([id, !done])),
            );
            self.tip(
                check,
                if done {
                    "Untick, still to do"
                } else {
                    "Mark as done"
                },
            );
            self.x += 28.;
        }
        // What a finished step needed is only in the way.
        let b = if done { &Value::Null } else { &o["bring"] };
        let mut pics: Vec<_> = array(&b["keys"]).iter().map(array).collect();
        let items = array(&b["items"]);
        if !items.is_empty() {
            pics.push(items);
        }
        for item in array(&b["gear"]).iter().take(3) {
            pics.push(std::slice::from_ref(item));
        }
        let cols = pics.len().min(if self.width() > 270. { 3 } else { 1 });
        let start = self.x;
        self.y += 6.;
        let top = self.y;
        for (i, ids) in pics.iter().enumerate() {
            let r = box_at(
                start + (i % cols) as f64 * 29.,
                top + (i / cols) as f64 * 29.,
                26.,
                26.,
            );
            self.item_icon(r, data, ids);
        }
        let pic_height = if pics.is_empty() {
            0.
        } else {
            pics.len().div_ceil(cols) as f64 * 29.
        };
        self.x += cols as f64 * 29. + 4.;
        let label = format!(
            "{}{}",
            if detail && o["optional"] == true {
                "Optional · "
            } else {
                ""
            },
            text(&o["text"])
        );
        let lines = self.wrap(&label, self.width(), NORMAL);
        let r = self.row(lines.len() as f64 * LINE_H);
        self.lines(
            r.x0,
            r.y0,
            r.width(),
            &lines,
            NORMAL,
            if done { MUTED } else { TEXT },
        );
        if done {
            self.strike(r, &lines, NORMAL);
        }
        if detail {
            let mut needs: Vec<_> = array(&b["keys"])
                .iter()
                .map(|g| item(data, text(&g[0]), false))
                .filter(|s| *s != "Item")
                .map(str::to_owned)
                .collect();
            if let Some(first) = items.first() {
                let mut name = item(data, text(first), false).to_owned();
                if items.len() > 1 {
                    name.push_str(" or similar");
                }
                if num(&b["n"]) > 1. {
                    name.push_str(&format!(" ×{}", num(&b["n"])));
                }
                needs.push(name);
            }
            if !needs.is_empty() {
                self.paragraph(&format!("Needs {}", needs.join(", ")), SMALL, QUEST);
            }
        }
        if !b["from"].is_null() {
            self.paragraph(
                &format!("Between {}:00 and {}:00", num(&b["from"]), num(&b["to"])),
                SMALL,
                QUEST,
            );
        }
        if tick {
            let label = text(&o["text"]);
            self.counter(id, label, num(&o["count"]), num(&o["got"]), done);
        }
        if num(&o["many"]) > 0. && !done {
            self.paragraph(
                &format!("In one of {} places", num(&o["many"])),
                SMALL,
                MUTED,
            );
        }
        if !detail && !text(&o["task"]).is_empty() {
            self.paragraph(text(&o["task"]), SMALL, MUTED);
        }
        self.x = outer;
        let least = if tick { 21. } else { 0. };
        self.y = self.y.max(top + pic_height).max(top + least) + 2.;
    }

    fn pack(&mut self, d: &Value) {
        let bring = &d["bring"];
        let packed = array(&d["packed"]);
        let gear = array(&bring["gear"]);
        let count = supplies(d).count();
        if count == 0 && gear.is_empty() {
            self.note("Nothing special to bring for this route.", MUTED);
            return;
        }
        let mut missing = 0;
        let mut unpriced = 0;
        let mut sum = 0.;
        for b in supplies(d).filter(|b| !packed.contains(&b["key"])) {
            missing += 1;
            let cost = num(&d["items"][text(&b["ids"][0])]["price"]);
            if cost > 0. {
                sum += cost * num(&b["n"]);
            } else {
                unpriced += 1;
            }
        }
        let headline = match missing {
            0 => "You have everything".into(),
            1 => "You still need 1 thing".into(),
            n => format!("You still need {n} things"),
        };
        let cost = if d["prices"] == true && sum > 0. {
            let extra = if unpriced > 0 {
                format!(", plus {unpriced} without a price")
            } else {
                String::new()
            };
            format!("About {} ₽ on the flea market{extra}", price(sum))
        } else {
            String::new()
        };
        let stacked = self.width() < 280.;
        let text_width = self.width() - if stacked { 0. } else { 118. };
        let lines = self.wrap(&cost, text_width, SMALL);
        let text_h = (lines.len() + 1) as f64 * LINE_H;
        let footer_h = 14.
            + if stacked {
                text_h + 31.
            } else {
                text_h.max(26.)
            };
        // Keep the summary visible while packing. A compact stage can
        // scroll it into view instead of squeezing out the item grid.
        let fixed = count > 0 && self.clip.height() > footer_h + 128.;
        if fixed {
            self.clip.y1 -= footer_h;
        }
        for (group, title) in [("items", "Items"), ("keys", "Keys")] {
            let list = array(&bring[group]);
            if list.is_empty() {
                continue;
            }
            self.section(title);
            let columns = ((self.width() + 6.) / 90.).floor().max(1.) as usize;
            let w = (self.width() + 6.) / columns as f64 - 6.;
            for row in list.chunks(columns) {
                let mut height: f64 = 0.;
                for (i, b) in row.iter().enumerate() {
                    let x = self.x + i as f64 * (w + 6.);
                    let key = text(&b["key"]);
                    let on = packed.contains(&b["key"]);
                    let ids = array(&b["ids"]);
                    let first = text(&b["ids"][0]);
                    let mut name = item(d, first, key.starts_with("k:")).to_owned();
                    if name == "Item" && key.starts_with("k:") {
                        name = "Key".into();
                    }
                    if ids.len() > 1 {
                        name.push_str(" or similar");
                    }
                    let mut lines = self.wrap(&name, w - 6., SMALL);
                    if lines.len() > 2 {
                        lines.truncate(2);
                        lines[1].push('…');
                    }
                    let tile = box_at(x, self.y, w, 67. + lines.len() as f64 * LINE_H);
                    let edge = if on {
                        GOOD
                    } else if self.hovered(tile) {
                        QUEST
                    } else {
                        LINE
                    };
                    self.panel(tile, 9., if on { 0xff1c2b22 } else { CARD }, edge);
                    self.checkbox(Point::new(x + w - 12., self.y + 13.), on, GOOD);
                    self.item_icon(box_at(x + 5., self.y + 4., 39., 39.), d, ids);
                    if num(&b["n"]) > 1. {
                        self.left(
                            box_at(x + 46., self.y + 23., w - 49., 20.),
                            &format!("×{}", num(&b["n"])),
                            BOLD,
                            QUEST,
                        );
                    }
                    for (n, stop) in array(&b["stops"]).iter().take(3).enumerate() {
                        self.number_badge(
                            Point::new(x + 14. + n as f64 * 20., self.y + 54.),
                            num(stop) as usize,
                            false,
                        );
                    }
                    self.lines(
                        x + 3.,
                        self.y + 64.,
                        w - 6.,
                        &lines,
                        SMALL,
                        if on { MUTED } else { TEXT },
                    );
                    self.hit(tile, &name, Op::command("packed", json!([key, !on])));
                    if self.hovered(tile) {
                        self.tip(tile, item_tip(d, ids));
                    }
                    height = height.max(tile.height());
                }
                self.y += height + 6.;
            }
        }
        if !gear.is_empty() {
            self.section("Required gear");
            for g in gear {
                let obj = array(&d["loose"])
                    .iter()
                    .find(|o| o["id"] == g["obj"])
                    .unwrap_or(&d["objs"][text(&g["obj"])]);
                if obj.is_object() {
                    self.route_action(d, obj, false, false, "");
                }
            }
        }
        if count == 0 {
            return;
        }
        let body = self.clip;
        let body_y = self.y;
        if fixed {
            self.body = false;
            self.clip = self.stage;
            self.y = body.y1;
        }
        let footer = self.row(footer_h);
        self.block(footer, 0., BASE);
        self.block(box_at(footer.x0, footer.y0, footer.width(), 1.), 0., LINE);
        let y = if stacked {
            footer.y0 + 7.
        } else {
            footer.center().y - text_h / 2.
        };
        self.left(
            box_at(self.x, y, text_width, LINE_H),
            &headline,
            BOLD,
            if missing == 0 { GOOD } else { TEXT },
        );
        self.lines(self.x, y + LINE_H, text_width, &lines, SMALL, MUTED);
        let go = if stacked {
            box_at(self.x, footer.y1 - 33., self.width(), 26.)
        } else {
            box_at(self.right - 110., footer.center().y - 13., 110., 26.)
        };
        self.block(go, CORNER, QUEST);
        self.center(go, "Show stops", BOLD, INK);
        self.hit(go, "Show stops", Op::Segment(Segment::Steps));
        if fixed {
            self.body = true;
            self.clip = body;
            self.y = body_y;
        }
    }

    fn number_badge(&mut self, p: Point, n: usize, done: bool) {
        let label = if done { "✓".into() } else { n.to_string() };
        self.marker(p, 8.5, if done { GOOD } else { QUEST });
        self.center(Rect::at(p, 16., 17.), &label, META, INK);
    }

    fn steps(&mut self, d: &Value) {
        if d["live"] == true {
            let from = &d["from"];
            let source = if from["here"] == true {
                "Planned from where you were"
            } else if num(&from["secs"]) > 60. {
                "Planned from your first screenshot"
            } else {
                "Planned from your spawn"
            };
            self.note(source, MUTED);
            self.single_button("Plan again from here", Op::command("routeHere", json!([])));
        } else {
            self.note("This order may change. In the raid, your first screenshot marks your spawn, and the route and the exit are planned from there.", MUTED);
        }
        if self.state["map"]["key"] != d["key"] {
            self.single_button(
                &format!("Open {} map", text(&d["name"])),
                Op::command("selectMap", json!([d["key"]])),
            );
        }
        let stops = array(&d["stops"]);
        for stop in stops {
            self.y += 6.;
            let current = d["live"] == true && stop["n"] == d["next"];
            let done = stop["done"] == true;
            let color = if current {
                QUEST
            } else if done {
                MUTED
            } else {
                TEXT
            };
            self.stop_name(
                text(&stop["name"]),
                &stop["leg"],
                Some((num(&stop["n"]) as usize, done)),
                color,
            );
            for o in array(&stop["objs"]) {
                let obj = &d["objs"][text(&o["id"])];
                let complete = o["done"] == true;
                if obj.is_object() {
                    self.route_action(d, obj, false, complete, text(&o["id"]));
                }
            }
            self.y += 6.;
            self.rule();
        }
        if !stops.is_empty() && d["exit"].is_object() {
            self.y += 6.;
            self.stop_name(
                &format!("Exit · {}", text(&d["exit"]["name"])),
                &d["exit"]["leg"],
                None,
                GOOD,
            );
        }
        let loose = array(&d["loose"]);
        if !loose.is_empty() {
            self.section("No fixed place");
            for o in loose {
                self.route_action(d, o, false, false, text(&o["id"]));
            }
        } else if stops.is_empty() {
            self.note("No quests on the route.", MUTED);
        }
        self.finished(d);
    }

    fn stop_name(&mut self, name: &str, leg: &Value, stop: Option<(usize, bool)>, color: Color) {
        let leg = if leg.is_null() {
            String::new()
        } else {
            meters(leg)
        };
        let width = self.measure(&leg, SMALL) + 4.;
        let w = self.width() - 30. - width;
        let lines = self.wrap(name, w, BOLD);
        let r = self.row((lines.len() as f64 * LINE_H).max(20.));
        let p = Point::new(r.x0 + 10., r.y0 + 10.);
        if let Some((number, done)) = stop {
            self.number_badge(p, number, done);
        } else {
            self.marker(p, 6., GOOD);
        }
        self.lines(r.x0 + 25., r.y0, w, &lines, BOLD, color);
        self.center(box_at(r.x1 - width, r.y0, width, 18.), &leg, SMALL, MUTED);
    }
}
