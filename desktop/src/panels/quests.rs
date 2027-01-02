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
        if !trader.is_empty() && !traders.contains(&trader) {
            traders.push(trader);
        }
        self.map_filters(&traders, trader, loyalty);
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
            let start = self.page.frame.paint.len();
            let top = self.y;
            self.y += 3.;
            self.x += 3.;
            self.right -= 3.;
            self.quest_head(task, whole);
            for obj in array(&task["objectives"]).iter().chain(away) {
                self.objective(obj, done.contains(text(&obj["id"])), player);
            }
            self.x -= 3.;
            self.right += 3.;
            self.y += 5.;
            self.card(
                start,
                Rect::new(self.x, top, self.right, self.y),
                CARD,
                false,
            );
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

    /// Which map and which of its quests, in one row if there is room.
    fn map_filters(&mut self, traders: &[&str], trader: &str, loyalty: bool) {
        const H: f64 = 26.;
        let follow = format!("Follow the game ({})", self.detected_map());
        let maps = self.map_choices(follow);
        let state = self.state;
        let name = state["bundle"]["name"].as_str().unwrap_or("Choose map");
        let filters = traders.len() > 1 || !trader.is_empty() || loyalty;
        let wide = self.width() >= 290.;
        let r = self.row(H);
        let map = if filters && wide {
            Rect::new(r.x0, r.y0, r.x0 + (r.width() - 76.) / 2., r.y1)
        } else {
            r
        };
        self.select_as(map, "Map", name, maps);
        if !filters {
            self.y += 8.;
            return;
        }
        let r = if wide {
            Rect::new(map.x1 + 6., r.y0, r.x1, r.y1)
        } else {
            self.y += 6.;
            self.row(H)
        };
        let choices = std::iter::once("")
            .chain(traders.iter().copied())
            .map(|name| {
                Choice::new(
                    if name.is_empty() { "All traders" } else { name },
                    trader == name,
                    Action::Set("questFilter.trader".into(), json!(name)),
                )
            })
            .collect();
        let chip = box_at(r.x1 - 64., r.y0, 64., H);
        self.select(Rect::new(r.x0, r.y0, chip.x0 - 6., r.y1), "Trader", choices);
        self.chip(
            chip,
            "Loyalty",
            loyalty,
            Op::set("questFilter.loyalty", !loyalty),
        );
        self.tip(
            chip,
            "Only quests that raise your standing with their trader",
        );
        self.y += 8.;
    }

    fn quest_head(&mut self, task: &Value, whole: bool) {
        let name = text(&task["name"]);
        let trader = text(&task["trader"]);
        let rep = num(&task["repOwn"]);
        let wiki = text(&task["wiki"]);
        let w = self.width() - if wiki.is_empty() { 53. } else { 77. };
        let lines = self.wrap(&starred(task), w, BOLD);
        let r = self.row(25. + (lines.len() as f64 * LINE_H).max(17.));
        let all = box_at(r.x0, r.y0 + 2., 24., 24.);
        self.checkbox(all.center(), whole, ON);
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
        self.lines(r.x0 + 27., r.y0 + 5., w, &lines, BOLD, TEXT);
        let unlocks = num(&task["unlocks"]);
        if unlocks > 0. {
            let title = box_at(r.x0 + 27., r.y0 + 5., w, lines.len() as f64 * LINE_H);
            self.tip(title, format!("Leads to {unlocks} more quests"));
        }
        let meta = box_at(r.x0 + 27., r.y1 - 20., w, LINE_H);
        if rep > 0. {
            self.left(meta, &format!("{trader} · {}", standing(rep)), SMALL, MUTED);
            self.tip(
                meta,
                format!("Standing with {trader} for finishing this quest"),
            );
        } else {
            self.left(meta, trader, SMALL, MUTED);
        }
        let close = box_at(r.x1 - 25., r.y0 + 2., 24., 24.);
        if !wiki.is_empty() {
            let link = box_at(close.x0 - 24., r.y0 + 2., 24., 24.);
            let color = if self.hovered(link) { TEXT } else { MUTED };
            let p = link.center();
            let shape = |points: &[(f64, f64)]| {
                points
                    .iter()
                    .map(|(x, y)| p.offset(*x, *y))
                    .collect::<Vec<_>>()
            };
            self.path(shape(&[(1., -5.), (5., -5.), (5., -1.)]), color, 1.4);
            self.path(shape(&[(5., -5.), (-0.5, 0.5)]), color, 1.4);
            self.path(
                shape(&[(-1.5, -4.), (-5., -4.), (-5., 5.), (4., 5.), (4., 1.5)]),
                color,
                1.4,
            );
            self.hit(link, "Open wiki", Op::command("open", json!([wiki])));
            self.tip(link, "Open the wiki page in your browser");
        }
        let color = if self.hovered(close) { TEXT } else { MUTED };
        self.cross(close.center(), 3.6, color);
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
        let tag = if how.is_empty() { "" } else { "auto" };
        let tag_w = if tag.is_empty() {
            0.
        } else {
            self.measure(tag, META) + 14.
        };
        let extra = tag_w + if edit { 53. } else { 0. };
        // A short distance stands beside the step, anything longer below it.
        let meta_w = self.measure(&meta, SMALL);
        let beside = extra == 0. && meta_w <= (self.width() * 0.3).min(90.);
        let w = self.width() - 32. - if beside { meta_w + 10. } else { 0. };
        let font = if pinned { BOLD } else { NORMAL };
        let lines = self.wrap(&title, w, font);
        let wrap_meta = extra + meta_w > w;
        let height = lines.len().max(1) as f64 * LINE_H;
        let below = if beside {
            9.
        } else if edit {
            34.
        } else {
            27.
        };
        let r = self.row(height + below + if wrap_meta && !beside { LINE_H } else { 0. });
        let check = box_at(r.x0, r.y0 + 1., 24., 24.);
        self.checkbox(check.center(), done, ON);
        self.hit(
            check,
            &format!("Done · {title}"),
            Op::command("objectiveDone", json!([id, !done])),
        );
        let label = box_at(r.x0 + 27., r.y0 + 4., w, height);
        // The destination is yellow here as it is on the map.
        let color = if done || points.is_empty() {
            MUTED
        } else if pinned {
            QUEST
        } else {
            TEXT
        };
        if !points.is_empty() && self.hovered(label) {
            self.block(
                Rect::new(label.x0 - 3., label.y0 - 3., label.x1 + 1., label.y1 + 3.),
                CORNER,
                HOVER,
            );
        }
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
            self.block(badge, 8., HOVER);
            self.center(badge, tag, META, TEXT);
            let reason = match how {
                "visited" => "you were there",
                "planted" => "you stood there for the whole time it takes",
                other => other,
            };
            self.tip(
                badge,
                format!("Ticked by the minimap because {reason}. Untick to bring it back."),
            );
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
                "How many seconds it takes to stash this item (1–600). Then the route goes on to the next stop.",
            );
        }
        let m = if beside {
            box_at(r.x1 - meta_w - 5., label.y0, meta_w, LINE_H)
        } else if wrap_meta {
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
                let fill = if self.hovered(b) { HOVER } else { RAISE };
                self.panel(b, CORNER, fill, LINE);
                self.center(b, sign, BOLD, TEXT);
                self.hit(b, &format!("{sign}1 · {title}"), op);
            } else {
                self.panel(b, CORNER, CARD, LINE);
                self.center(b, sign, BOLD, LINE);
            }
        }
        self.center(
            box_at(r.x0 + 26., r.y0 + 1., w, 23.),
            &value,
            BOLD,
            if got > 0. { TEXT } else { MUTED },
        );
    }

    /// One chip for each place, to cross off those already searched.
    fn places(&mut self, id: &str, title: &str, points: &[Value], player: Option<Point>) {
        const SHOWN: usize = 12;
        let own = ids(&self.state["quests"]["own"][id]);
        let mut x = self.x;
        let mut line = self.row(24.);
        for (i, point) in points.iter().take(SHOWN).enumerate() {
            let Some(key) = place_key(point) else {
                continue;
            };
            let on = own.contains(key.as_str());
            let mut name = if player.is_some() {
                meters(distance(std::slice::from_ref(point), player))
            } else {
                format!("#{}", i + 1)
            };
            if on {
                name.insert_str(0, "✓ ");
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
                self.block(r, CORNER, RAISE);
            }
            self.checkbox(Point::new(r.x0 + 11., r.center().y), active, ON);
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
                if completed { MUTED } else { TEXT },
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
        self.y += 4.;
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
        self.y += 2.;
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
        for (title, list) in ["Active", "Others", "Completed"].into_iter().zip(rows) {
            if list.is_empty() {
                continue;
            }
            self.section_of(title, &list.len().to_string());
            for (rank, q) in list {
                self.quest_row(q, rank == 0, rank == 2);
            }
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
        let editable = side == "pmc" && !listed && !transit;
        let mut help: Vec<String> = Vec::new();
        let heading = if listed {
            help.push("EX1 means EXFIL01.".into());
            "Read from the game this raid".to_owned()
        } else if side.is_empty() {
            "Exits".to_owned()
        } else if side == "scav" {
            help.push("The game assigns a different set each raid.".into());
            "Possible Scav exits".to_owned()
        } else if transit {
            help.push("You came from another map, so all spawn sides are shown.".into());
            "Transit arrival".to_owned()
        } else if num(&raid["zones"]) <= 1. {
            "PMC exits".to_owned()
        } else if zone.is_empty() {
            "All spawn sides".to_owned()
        } else if raid["by"] == "near" {
            format!("{zone} spawn (likely)")
        } else {
            format!("{zone} spawn")
        };
        let er = &self.state["status"]["exitRead"];
        if !listed {
            if numbers.as_object().is_some_and(|m| !m.is_empty()) {
                help.push("EX numbers use the saved order.".into());
            }
            if er["on"] != true {
                help.push("Reading screenshots is off under Settings › Map › Exits.".into());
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
                help.push(format!("To check this raid’s list, press {key_name}{how}"));
            }
        }
        if editable {
            let scope = if zone.is_empty() {
                "all sides"
            } else {
                "this spawn side"
            };
            help.push(format!("Match the EXFIL numbers by hand for {scope}. Once numbered, only those exits appear by default."));
        }
        self.y += 2.;
        let r = self.row(30.);
        let head = Rect::new(r.x0 + 2., r.y0, r.x1 - 32., r.y1);
        self.left(head, &heading, TITLE, TEXT);
        if self.question(box_at(r.x1 - 28., r.y0 + 2., 26., 26.), "exits") {
            for paragraph in &help {
                self.note(paragraph, MUTED);
            }
        }
        if !listed {
            let last = &er["last"];
            if started
                && last["state"] != "read"
                && !text(&last["text"]).is_empty()
                && num(&last["t"]) >= num(&raid["startT"])
            {
                self.note(text(&last["text"]), MUTED);
            }
            if side.is_empty() {
                self.note("Waiting for the game to identify your character.", MUTED);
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
            // The same colours as on the map.
            let color = match text(&e["faction"]) {
                "scav" => AMBER,
                "shared" => 0xff6fbcff,
                _ => GOOD,
            };
            let field = if editable { 92. } else { 44. };
            let w = self.width() - field - 26.;
            let lines = self.wrap(&name, w, NORMAL);
            let h = lines.len() as f64 * LINE_H;
            let r = self.row((h + 8.).max(31.));
            self.marker(Point::new(r.x0 + 7., r.center().y), 4., color);
            self.lines(r.x0 + 19., r.center().y - h / 2., w, &lines, NORMAL, TEXT);
            let field = box_at(r.x1 - field, r.center().y - 13., field, 26.);
            if editable {
                let options = (0..=max)
                    .map(|i| {
                        Choice::new(
                            if i == 0 {
                                "No number".to_owned()
                            } else {
                                format!("EXFIL{i:02}")
                            },
                            i == n,
                            Action::Command("exitNumber", json!([id, i])),
                        )
                    })
                    .collect();
                let shown = if n == 0 {
                    "Number".to_owned()
                } else {
                    format!("EXFIL{n:02}")
                };
                self.select_as(field, &name, &shown, options);
            } else if n != 0 {
                self.center(field, &format!("EX{n}"), BOLD, color);
            }
        }
    }
}
