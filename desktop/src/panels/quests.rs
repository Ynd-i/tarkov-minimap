//! Quest lists and per-raid exit assignments use the same progress and
//! availability evidence as the map. A filter never hides the other tabs.
use super::draw::*;
use super::*;
use crate::content::{compare_name, exits::candidate, place_key};
use crate::layout::{exit_label, needs_short};
use std::collections::HashSet;

fn ids(values: &Value) -> HashSet<&str> {
    array(values).iter().filter_map(Value::as_str).collect()
}

pub(super) fn active_count(state: &Value) -> usize {
    let q = &state["quests"];
    let active = ids(&q["active"]);
    array(&q["mapTasks"])
        .iter()
        .filter(|t| active.contains(text(&t["id"])))
        .count()
}

fn distance(points: &[Value], player: Option<Point>) -> f64 {
    points
        .iter()
        .map(|p| {
            player.map_or(0., |here| {
                here.distance(Point::new(num(&p["x"]), num(&p["z"])))
            })
        })
        .fold(f64::INFINITY, f64::min)
}

pub(super) fn meters(d: f64) -> String {
    if d < 1000. {
        format!("{} m", d.round() as i64)
    } else {
        // Match toFixed(1), including exact half-tenths.
        let km = d / 1000.;
        let whole = (km * 10.).floor();
        let n = whole as i64 + i64::from(km.mul_add(10., -whole) >= 0.5);
        format!("{}.{} km", n / 10, n % 10)
    }
}

pub(super) fn standing(rep: f64) -> String {
    format!("+{:.2}", (rep * 100.).round() / 100.)
}

/// The name with a star if many other quests wait behind this one.
pub(super) fn starred(quest: &Value) -> String {
    let star = if num(&quest["unlocks"]) > 0. {
        "★ "
    } else {
        ""
    };
    format!("{star}{}", text(&quest["name"]))
}

impl Panels {
    /// Ordering a full, localized quest catalog is more expensive than
    /// drawing the visible rows. Reorder only when its labels change.
    pub(super) fn order_quests(&mut self, index: &[Value]) {
        if self.alphabetic.len() == index.len()
            && self
                .alphabetic
                .iter()
                .all(|(i, name)| text(&index[*i]["name"]) == name)
        {
            return;
        }
        self.alphabetic = index
            .iter()
            .enumerate()
            .map(|(i, q)| (i, text(&q["name"]).to_owned()))
            .collect();
        self.alphabetic.sort_by(|a, b| compare_name(&a.1, &b.1));
    }
}

impl Ui<'_> {
    pub fn quests(&mut self) {
        match self.model.tab {
            Tab::Map => {
                self.start_body();
                self.map_quests();
            }
            Tab::All => self.all_quests(),
            Tab::Plan => self.plan(),
            Tab::Exits => {
                self.start_body();
                self.exits();
            }
        }
    }

    fn map_quests(&mut self) {
        let q = &self.state["quests"];
        let active = ids(&q["active"]);
        let done = ids(&q["done"]);
        let completed = ids(&q["completed"]);
        let tasks = array(&q["mapTasks"]);
        let player = &self.state["player"];
        let here = !text(&self.state["map"]["key"]).is_empty()
            && self.state["map"]["key"] == self.state["map"]["detectedKey"];
        let player =
            (here && !player.is_null()).then(|| Point::new(num(&player["x"]), num(&player["z"])));
        let filter = &self.state["settings"]["questFilter"];
        let trader = text(&filter["trader"]);
        let loyalty = filter["loyalty"] == true;
        let mut traders = vec![];
        let mut mine = vec![];
        let mut others = vec![];
        for task in tasks {
            let id = text(&task["id"]);
            if !active.contains(id) {
                if !completed.contains(id) {
                    others.push(task);
                }
                continue;
            }
            let name = text(&task["trader"]);
            if !name.is_empty() {
                traders.push(name);
            }
            if (!trader.is_empty() && trader != name) || (loyalty && num(&task["repOwn"]) <= 0.) {
                continue;
            }
            let nearest = array(&task["objectives"])
                .iter()
                .filter(|o| !done.contains(text(&o["id"])))
                .map(|o| distance(array(&o["points"]), player))
                .fold(f64::INFINITY, f64::min);
            mine.push((task, nearest));
        }
        traders.sort_by(|a, b| compare_name(a, b));
        traders.dedup();
        if traders.len() > 1 || !trader.is_empty() || loyalty {
            if !trader.is_empty() && !traders.contains(&trader) {
                traders.push(trader);
            }
            let choices = std::iter::once("")
                .chain(traders)
                .map(|name| {
                    Choice::new(
                        if name.is_empty() { "All traders" } else { name },
                        trader == name,
                        Action::Set("questFilter.trader".into(), json!(name)),
                    )
                })
                .collect();
            let r = self.row(25.);
            let chip = box_at(r.x1 - 84., r.y0, 84., 25.);
            self.select(Rect::new(r.x0, r.y0, chip.x0 - 6., r.y1), "Trader", choices);
            self.chip(
                chip,
                "Pays loyalty",
                loyalty,
                Op::set("questFilter.loyalty", !loyalty),
            );
            self.tip(
                chip,
                "Only quests that raise your standing with their trader",
            );
            self.y += 7.;
        }
        mine.sort_by(|(a, da), (b, db)| {
            da.total_cmp(db)
                .then_with(|| compare_name(text(&a["name"]), text(&b["name"])))
        });
        let map_name = self.state["bundle"]["name"].as_str().unwrap_or("this map");
        if mine.is_empty() {
            self.note(&format!("No active quests with something to do on {map_name}. Quests you accept in game appear here on their own. You can also tick them below or under All quests."), MUTED);
        }
        for (task, _) in mine {
            let away = array(&q["elsewhere"][text(&task["id"])]);
            let whole = array(&task["objectives"])
                .iter()
                .chain(away)
                .all(|o| o["optional"] == true || done.contains(text(&o["id"])));
            self.quest_head(task, whole);
            for obj in array(&task["objectives"]).iter().chain(away) {
                self.rule();
                self.objective(obj, done.contains(text(&obj["id"])), player);
            }
            self.y += 7.;
        }
        if !others.is_empty() {
            let title = format!("Other quests on {map_name} ({})", others.len());
            let lines = self.wrap(&title, self.width() - 57., META);
            let r = self.row((lines.len() as f64 * LINE_H).max(25.));
            self.lines(
                r.x0,
                r.y0 + (r.height() - lines.len() as f64 * LINE_H) / 2.,
                r.width() - 57.,
                &lines,
                META,
                MUTED,
            );
            self.button(
                box_at(r.x1 - 51., r.center().y - 12., 51., 24.),
                if self.model.show_others {
                    "Hide"
                } else {
                    "Show"
                },
                Op::Others,
            );
            self.y += 5.;
            if self.model.show_others {
                others.sort_by(|a, b| compare_name(text(&a["name"]), text(&b["name"])));
                for t in others {
                    self.quest_row(t, false, false);
                }
            }
        }
    }

    fn quest_head(&mut self, task: &Value, whole: bool) {
        let name = text(&task["name"]);
        let trader = text(&task["trader"]);
        let rep = num(&task["repOwn"]);
        let wiki = text(&task["wiki"]);
        let w = self.width() - if wiki.is_empty() { 61. } else { 98. };
        let lines = self.wrap(&starred(task), w, BOLD);
        let r = self.row(25. + (lines.len() as f64 * LINE_H).max(17.));
        self.block(r, 5., RAISE);
        let all = box_at(r.x0 + 1., r.y0 + 2., 24., 24.);
        self.checkbox(all.center(), whole, QUEST);
        self.hit(
            all,
            &format!("Whole quest done · {name}"),
            Op::command("questDone", json!([task["id"], !whole])),
        );
        self.tip(
            all,
            if whole {
                "Untick the whole quest"
            } else {
                "Tick the whole quest"
            },
        );
        self.lines(r.x0 + 28., r.y0 + 4., w, &lines, BOLD, QUEST);
        let unlocks = num(&task["unlocks"]);
        if unlocks > 0. {
            let title = box_at(r.x0 + 28., r.y0 + 4., w, lines.len() as f64 * LINE_H);
            self.tip(title, format!("Leads to {unlocks} more quests"));
        }
        let meta = box_at(r.x0 + 28., r.y1 - 20., w, LINE_H);
        if rep > 0. {
            let tag = standing(rep);
            let tag_w = self.measure(&tag, META) + 10.;
            let x = meta.x0 + self.measure(trader, SMALL).min((w - tag_w - 6.).max(0.)) + 6.;
            self.left(
                Rect::new(meta.x0, meta.y0, x - 6., meta.y1),
                trader,
                SMALL,
                MUTED,
            );
            let badge = box_at(x, meta.y0, tag_w, LINE_H);
            self.block(badge, 8., 0xff3d351d);
            self.center(badge, &tag, META, QUEST);
            self.tip(
                badge,
                format!("Standing with {trader} for finishing this quest"),
            );
        } else {
            self.left(meta, trader, SMALL, MUTED);
        }
        if !wiki.is_empty() {
            let link = box_at(r.x1 - 65., r.y0 + 4., 35., 24.);
            self.center(
                link,
                "wiki",
                META,
                if self.hovered(link) { ACCENT } else { MUTED },
            );
            self.hit(link, "Open wiki", Op::command("open", json!([wiki])));
            self.tip(link, "Open the wiki page in your browser");
        }
        let close = box_at(r.x1 - 27., r.y0 + 4., 24., 24.);
        self.center(
            close,
            "×",
            Font::new(16., 500),
            if self.hovered(close) { TEXT } else { MUTED },
        );
        self.hit(
            close,
            "Stop showing this quest",
            Op::command("questActive", json!([task["id"], false])),
        );
        self.tip(close, "Stop showing this quest");
    }

    fn objective(&mut self, obj: &Value, done: bool, player: Option<Point>) {
        let id = text(&obj["id"]);
        let how = text(&self.state["quests"]["auto"][id]);
        let [checked, own] = ["checked", "own"].map(|k| array(&self.state["quests"][k][id]));
        let maybe = !done && checked.iter().any(|place| !own.contains(place));
        let points = array(&obj["points"]);
        let maps = array(&obj["maps"]);
        let mut meta = if !maps.is_empty() {
            maps.iter().map(text).collect::<Vec<_>>().join(", ")
        } else if points.is_empty() {
            if matches!(text(&obj["type"]), "plantItem" | "plantQuestItem" | "mark") {
                "unmapped".into()
            } else {
                "anywhere".into()
            }
        } else if player.is_some() {
            meters(distance(points, player))
        } else {
            format!(
                "{} {}",
                points.len(),
                if obj["anyOf"] == true {
                    "possible"
                } else if points.len() == 1 {
                    "place"
                } else {
                    "places"
                }
            )
        };
        let seconds = num(&obj["plantTime"]);
        let edit = obj["editableTime"] == true && !done;
        if !edit && seconds > 0. {
            meta = format!("{seconds} s · {meta}");
        }
        let pinned = self.view.pin() == Some(id);
        let title = format!(
            "{}{}",
            if obj["optional"] == true {
                "Optional · "
            } else {
                ""
            },
            text(&obj["text"])
        );
        let w = self.width() - 36.;
        let font = if pinned { BOLD } else { NORMAL };
        let lines = self.wrap(&title, w, font);
        let tag = if !how.is_empty() {
            "auto"
        } else if maybe {
            "probably"
        } else {
            ""
        };
        let tag_w = if tag.is_empty() {
            0.
        } else {
            self.measure(tag, META) + 14.
        };
        let extra = tag_w + if edit { 53. } else { 0. };
        let wrap_meta = extra + self.measure(&meta, SMALL) > w;
        let height = lines.len().max(1) as f64 * LINE_H;
        let r =
            self.row(height + if edit { 34. } else { 27. } + if wrap_meta { LINE_H } else { 0. });
        self.block(r, 2., CARD);
        let check = box_at(r.x0 + 1., r.y0 + 2., 24., 24.);
        self.checkbox(check.center(), done, QUEST);
        self.hit(
            check,
            &format!("Done · {title}"),
            Op::command("objectiveDone", json!([id, !done])),
        );
        let label = box_at(r.x0 + 28., r.y0 + 5., w, height);
        let color = if done || points.is_empty() {
            MUTED
        } else if pinned || self.hovered(label) {
            QUEST
        } else if maybe {
            0xffb9c2be
        } else {
            TEXT
        };
        self.lines(label.x0, label.y0, w, &lines, font, color);
        if done {
            self.strike(label, &lines, font);
        }
        if !points.is_empty() {
            self.hit(label, &title, Op::command("navigate", json!([id])));
            self.tip(label, "Set as destination");
        }
        let y = label.y1 + 2.;
        if !tag.is_empty() {
            let badge = box_at(label.x0, y + if edit { 3. } else { 0. }, tag_w - 4., LINE_H);
            self.block(badge, 8., 0xff1a3636);
            self.center(badge, tag, META, ACCENT);
            let reason = match how {
                "" => format!(
                    "You were at {}, but that does not prove it. Tick it if it is done.",
                    if points.len() > 1 {
                        "one of its places"
                    } else {
                        "its place"
                    }
                ),
                why => format!(
                    "Ticked by the minimap because {}. Untick to bring it back.",
                    match why {
                        "visited" => "you were there",
                        "planted" => "you stood there for the whole time it takes",
                        other => other,
                    }
                ),
            };
            self.tip(badge, reason);
        }
        if edit {
            let field = box_at(label.x0 + tag_w, y, 48., 23.);
            let value = if seconds > 0. {
                seconds.to_string()
            } else {
                String::new()
            };
            self.input(
                field,
                &format!("Placement time in seconds for {title}"),
                Field::Seconds {
                    mode: text(&self.state["status"]["mode"]).into(),
                    id: id.into(),
                },
                &value,
                "sec",
            );
            self.tip(
                field,
                "How many seconds it takes to stash this item (1–600). Then it says probably, and you tick it.",
            );
        }
        let m = if wrap_meta {
            box_at(label.x0, y + if edit { 23. } else { LINE_H }, w, LINE_H)
        } else {
            box_at(
                label.x0 + extra,
                y + if edit { 3. } else { 0. },
                w - extra,
                LINE_H,
            )
        };
        self.left(m, &meta, SMALL, MUTED);
        let indent = label.x0 - self.x;
        self.x += indent;
        let got = &self.state["quests"]["tally"][id];
        self.counter(id, &title, num(&obj["count"]), num(got), done);
        if points.len() > 1 && !done {
            self.places(id, &title, points, player);
        }
        self.x -= indent;
    }

    /// Steps for an objective that is done in parts, such as three markers.
    pub fn counter(&mut self, id: &str, title: &str, count: f64, got: f64, done: bool) {
        if count < 2. {
            return;
        }
        let got = if done { count } else { got.min(count) };
        let r = self.row(27.);
        let value = format!("{got} / {count}");
        let w = self.measure(&value, BOLD) + 14.;
        for (x, sign, n, on) in [
            (r.x0, "−", got - 1., got > 0.),
            (r.x0 + 26. + w, "+", got + 1., got < count),
        ] {
            let b = box_at(x, r.y0 + 1., 26., 23.);
            if on {
                let op = Op::command("objectiveCount", json!([id, n as i64]));
                let fill = if self.hovered(b) { 0xff21373a } else { RAISE };
                self.panel(b, 5., fill, LINE);
                self.center(b, sign, BOLD, TEXT);
                self.hit(b, &format!("{sign}1 · {title}"), op);
            } else {
                self.panel(b, 5., CARD, LINE);
                self.center(b, sign, BOLD, LINE);
            }
        }
        self.center(
            box_at(r.x0 + 26., r.y0 + 1., w, 23.),
            &value,
            BOLD,
            if got > 0. { QUEST } else { MUTED },
        );
    }

    /// One chip for each place, to cross off those already searched.
    fn places(&mut self, id: &str, title: &str, points: &[Value], player: Option<Point>) {
        const SHOWN: usize = 12;
        let [checked, own] = ["checked", "own"].map(|k| ids(&self.state["quests"][k][id]));
        let mut x = self.x;
        let mut line = self.row(24.);
        for (i, point) in points.iter().take(SHOWN).enumerate() {
            let Some(key) = place_key(point) else {
                continue;
            };
            let on = own.contains(key.as_str());
            let maybe = !on && checked.contains(key.as_str());
            let mut name = if player.is_some() {
                meters(distance(std::slice::from_ref(point), player))
            } else {
                format!("#{}", i + 1)
            };
            if on || maybe {
                name.insert_str(0, if on { "✓ " } else { "? " });
            }
            let w = (self.measure(&name, META) + 16.).min(self.width());
            if x + w > self.right && x > self.x {
                line = self.row(24.);
                x = self.x;
            }
            let r = box_at(x, line.y0 + 1., w, 20.);
            let op = Op::command("placeChecked", json!([id, {"place": key, "on": !on}]));
            self.chip(r, &name, on, op);
            if let Some(hit) = self.page.frame.hits.last_mut().filter(|h| h.title == name) {
                hit.title = format!("Place {} · {title}", i + 1);
            }
            self.tip(
                r,
                if on {
                    "Already checked. Click to bring this place back."
                } else if maybe {
                    "You were here, but that does not prove it. Click to cross off this place."
                } else {
                    "Nothing here or already done? Click to cross off this place only."
                },
            );
            x += w + 5.;
        }
    }

    pub fn strike(&mut self, r: Rect, lines: &[String], font: Font) {
        for (i, line) in lines.iter().enumerate() {
            let p = Point::new(r.x0, r.y0 + (i as f64 + 0.55) * LINE_H);
            let width = self.measure(line, font).min(r.width());
            self.path(vec![p, p.offset(width, 0.)], MUTED, 1.);
        }
    }

    fn quest_row(&mut self, q: &Value, active: bool, completed: bool) {
        let name = text(&q["name"]);
        let r = self.row(if self.width() < 310. { 39. } else { 26. });
        if r.overlaps(self.clip) {
            if self.hovered(r) {
                self.block(r, 4., RAISE);
            }
            self.checkbox(Point::new(r.x0 + 11., r.center().y), active, QUEST);
            let maps = array(&q["maps"]);
            let meta = match maps {
                _ if self.model.tab == Tab::Map => &format!("Lv {}", num(&q["level"]).max(1.)),
                _ if completed => "completed",
                [] => "",
                [key] => map_name(self.state, text(key)),
                _ => &format!("{} maps", maps.len()),
            };
            let meta = [text(&q["trader"]), meta]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            let (left, right) = if r.height() > 26. {
                (
                    box_at(r.x0 + 25., r.y0 + 2., r.width() - 28., LINE_H),
                    box_at(r.x0 + 25., r.y0 + 19., r.width() - 28., LINE_H),
                )
            } else {
                let w = (self.measure(&meta, SMALL) + 2.).min(r.width() * 0.46);
                (
                    box_at(r.x0 + 25., r.y0, r.width() - 34. - w, r.height()),
                    box_at(r.x1 - w - 3., r.y0, w, r.height()),
                )
            };
            self.left(
                left,
                &starred(q),
                if active { BOLD } else { NORMAL },
                if active {
                    QUEST
                } else if completed {
                    MUTED
                } else {
                    TEXT
                },
            );
            self.left(right, &meta, SMALL, MUTED);
        }
        self.hit(r, name, Op::QuestActive(text(&q["id"]).into(), !active));
        let unlocks = num(&q["unlocks"]);
        if unlocks > 0. {
            self.tip(r, format!("{name}\nLeads to {unlocks} more quests"));
        }
    }

    fn all_quests(&mut self) {
        self.y += 5.;
        let tight = self.width() < 235.;
        let r = self.row(25.);
        let search = if tight {
            r
        } else {
            Rect::new(r.x0, r.y0, r.x1 - 133., r.y1)
        };
        self.input(
            search,
            "Search quests or traders",
            Field::Search,
            &self.model.search,
            "Search quests or traders",
        );
        let chips = if tight {
            self.y += 4.;
            self.row(23.)
        } else {
            box_at(r.x1 - 128., r.y0, 128., r.height())
        };
        self.chip(
            box_at(chips.x0, chips.y0, 55., chips.height()),
            "Active",
            self.model.only_active,
            Op::ActiveOnly,
        );
        self.chip(
            box_at(chips.x0 + 60., chips.y0, 68., chips.height()),
            "This map",
            self.model.only_map,
            Op::MapOnly,
        );
        self.y += 5.;
        self.rule();
        self.start_body();
        if !self.state["index"].is_array() {
            self.note("Loading quests…", MUTED);
            return;
        }
        let active = ids(&self.state["quests"]["active"]);
        let completed = ids(&self.state["quests"]["completed"]);
        let search = self
            .model
            .editor
            .as_ref()
            .filter(|e| e.field == Field::Search)
            .map_or(&self.model.search, |e| &e.value)
            .trim()
            .to_lowercase();
        let index = array(&self.state["index"]);
        let mut rows = [vec![], vec![], vec![]];
        for (i, name) in &self.model.alphabetic {
            let q = &index[*i];
            let id = text(&q["id"]);
            let rank = if active.contains(id) {
                0
            } else if completed.contains(id) {
                2
            } else {
                1
            };
            if self.model.only_active && rank != 0 {
                continue;
            }
            if self.model.only_map && !array(&q["maps"]).contains(&self.state["map"]["key"]) {
                continue;
            }
            if !search.is_empty()
                && !name.to_lowercase().contains(&search)
                && !text(&q["trader"]).to_lowercase().contains(&search)
            {
                continue;
            }
            rows[rank].push((rank, q));
        }
        if rows.iter().all(Vec::is_empty) {
            self.note("No quests match.", MUTED);
        }
        for (rank, q) in rows.into_iter().flatten() {
            self.quest_row(q, rank == 0, rank == 2);
        }
    }

    fn exits(&mut self) {
        let map = &self.state["map"];
        let raid = &self.state["raid"];
        let bundle = &self.state["bundle"];
        let started = num(&raid["startT"]) > 0.;
        let ended = num(&raid["endT"]) > 0.;
        if map["auto"] == true && text(&map["detectedKey"]).is_empty() && started && !ended {
            self.note("Waiting for the game to identify the map. You can choose a map to browse its exits.", MUTED);
            return;
        }
        if bundle.is_null()
            || text(&map["key"]).is_empty()
            || map["key"] != map["detectedKey"]
            || raid["key"] != map["key"]
            || ended
        {
            self.note(
                "Start a raid to see the exits for your character and spawn.",
                MUTED,
            );
            return;
        }
        let side = text(&raid["side"]);
        if started {
            let detected = match text(&raid["autoSide"]) {
                "pmc" => "PMC",
                "scav" => "Scav",
                _ => "Unknown",
            };
            let current = text(&raid["sideOverride"]);
            let choices = [
                ("auto", format!("Auto ({detected})")),
                ("pmc", "PMC".into()),
                ("scav", "Scav".into()),
            ]
            .into_iter()
            .map(|(key, name)| {
                Choice::new(
                    name,
                    key == current || (key == "auto" && current.is_empty()),
                    Action::Command("exitCharacter", json!([key])),
                )
            })
            .collect();
            self.select_row("Character this raid", choices);
        }
        let listed = raid["listed"] == true;
        let transit = raid["transit"] == true;
        let zone = text(&raid["zone"]);
        let numbers = &raid["numbers"];
        if listed {
            self.note("Read from the game this raid. EX1 means EXFIL01.", GOOD);
        } else {
            let mut status = if side.is_empty() {
                "Waiting for the game to identify your character.".into()
            } else if side == "scav" {
                "Possible Scav exits. The game assigns a different set each raid.".into()
            } else if transit {
                "Transit arrival. All spawn sides are shown.".into()
            } else if num(&raid["zones"]) <= 1. {
                "PMC exits for this map.".into()
            } else if zone.is_empty() {
                "Showing all spawn sides.".into()
            } else {
                format!(
                    "{zone} spawn{}.",
                    if raid["by"] == "near" {
                        " (likely)"
                    } else {
                        ""
                    }
                )
            };
            if numbers.as_object().is_some_and(|m| !m.is_empty()) {
                status.push_str(" EX numbers use the saved order.");
            }
            self.note(&status, MUTED);
            let er = &self.state["status"]["exitRead"];
            if er["on"] != true {
                self.note(
                    "Reading screenshots is off under Settings › Map › Exits.",
                    MUTED,
                );
            } else {
                let key = text(&er["key"]);
                let key_name = if key.is_empty() {
                    "the exit key (O twice by default)".into()
                } else {
                    format!("{key}{}", if er["double"] == true { " twice" } else { "" })
                };
                let how = if er["shots"] == true && !key.is_empty() {
                    ". The minimap will request a screenshot."
                } else {
                    " and take a screenshot while the list is visible."
                };
                self.note(
                    &format!("To check this raid’s list, press {key_name}{how}"),
                    MUTED,
                );
            }
            let last = &er["last"];
            if started
                && last["state"] != "read"
                && !text(&last["text"]).is_empty()
                && num(&last["t"]) >= num(&raid["startT"])
            {
                self.note(text(&last["text"]), MUTED);
            }
            if side.is_empty() {
                return;
            }
        }
        let number = |exit: &Value| num(&numbers[text(&exit["id"])]) as usize;
        let mut exits = array(&bundle["extracts"])
            .iter()
            .filter(|e| candidate(e, raid) && (!listed || number(e) > 0))
            .collect::<Vec<_>>();
        let rank = |e: &Value| match number(e) {
            0 => 99,
            n => n,
        };
        exits.sort_by(|a, b| {
            rank(a)
                .cmp(&rank(b))
                .then_with(|| compare_name(text(&a["name"]), text(&b["name"])))
        });
        let editable = side == "pmc" && !listed && !transit;
        if editable {
            let scope = if zone.is_empty() {
                "all sides"
            } else {
                "this spawn side"
            };
            self.note(&format!("Match the EXFIL numbers by hand for {scope}. Once numbered, only those exits appear by default."), MUTED);
        }
        let max = numbers
            .as_object()
            .into_iter()
            .flat_map(|m| m.values())
            .map(|n| num(n) as usize)
            .fold(exits.len(), usize::max)
            .clamp(8, 20);
        for e in exits {
            let id = text(&e["id"]);
            let needs = if e["faction"] == "scav" {
                ""
            } else {
                needs_short(text(&raid["needs"][id]))
            };
            let name = exit_label(text(&e["name"]), needs);
            let n = number(e);
            if editable {
                let options = (0..=max)
                    .map(|i| {
                        Choice::new(
                            if i == 0 {
                                "–".to_owned()
                            } else {
                                format!("EXFIL{i:02}")
                            },
                            i == n,
                            Action::Command("exitNumber", json!([id, i])),
                        )
                    })
                    .collect();
                self.select_row(&name, options);
            } else {
                self.rule();
                self.y += 4.;
                let lines = self.wrap(&name, self.width() - 42., NORMAL);
                let r = self.row(lines.len() as f64 * LINE_H);
                self.lines(r.x0, r.y0, r.width() - 42., &lines, NORMAL, TEXT);
                if n != 0 {
                    self.center(
                        box_at(r.x1 - 39., r.y0, 39., r.height()),
                        &format!("EX{n}"),
                        BOLD,
                        GOOD,
                    );
                }
                self.y += 4.;
            }
        }
    }
}
