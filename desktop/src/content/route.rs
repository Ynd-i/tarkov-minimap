//! Optimize stops and alternate locations. Distances are straight lines between
//! world coordinates, or the way on foot where the walls of the map are known.

mod order;
mod supplies;
#[cfg(test)]
mod tests;
pub(super) use supplies::bring_list;

use super::{array, fields, guide::Table, num, number, plan::standing, round, tenth, text, Xz};
use indexmap::IndexSet;
use order::{solve, Solution};
use serde_json::{json, Value};

const EXACT_MAX: usize = 10;
/// The way on foot has more stops, and is planned in the background.
const EXACT_WALK: usize = 12;
/// A place without a known way is this much farther than it looks.
const UNKNOWN_WAY: f64 = 1.5;
const NAME_REACH: f64 = 90.0;

#[derive(Clone, Copy)]
struct Point<'a> {
    at: Xz,
    src: &'a Value,
}

fn points(list: &[Value]) -> Vec<Point<'_>> {
    list.iter()
        .filter_map(|src| {
            Some(Point {
                at: Xz::point(src)?,
                src,
            })
        })
        .collect()
}

#[derive(Clone, Copy)]
struct Pick<'a> {
    task: &'a Value,
    obj: &'a Value,
    point: Point<'a>,
}

struct Choice<'a> {
    task: &'a Value,
    obj: &'a Value,
    options: Vec<Point<'a>>,
}

impl<'a> Choice<'a> {
    fn pick(&self, point: Point<'a>) -> Pick<'a> {
        Pick {
            task: self.task,
            obj: self.obj,
            point,
        }
    }

    fn rest(&self, start: Option<Xz>, solution: &Solution<'_>) -> Vec<Xz> {
        start
            .into_iter()
            .chain(
                solution
                    .stops
                    .iter()
                    .filter(|s| s.picks.iter().any(|k| !std::ptr::eq(k.obj, self.obj)))
                    .map(|s| s.at),
            )
            .collect()
    }
}

struct Course<'a> {
    start: Option<Xz>,
    exits: Vec<Point<'a>>,
    labels: Vec<Point<'a>>,
    walk: Option<&'a Table>,
}

pub(super) fn open(obj: &Value, done: &IndexSet<String>) -> bool {
    obj["optional"] != true && !done.contains(text(&obj["id"]))
}

impl<'a> Course<'a> {
    fn new(start: &Value, exits: &'a Value, labels: &'a [Value]) -> Self {
        Self {
            start: Xz::point(start),
            exits: points(array(exits)),
            labels: points(labels),
            walk: None,
        }
    }

    fn far(&self, a: Xz, b: Xz) -> f64 {
        let straight = a.distance(b);
        self.walk.map_or(straight, |table| {
            table.metres(a, b).unwrap_or(UNKNOWN_WAY * straight)
        })
    }

    fn exact_max(&self) -> usize {
        self.walk.map_or(EXACT_MAX, |_| EXACT_WALK)
    }

    fn exit_cost(&self, p: Xz) -> f64 {
        if self.exits.is_empty() {
            return 0.0;
        }
        self.exits
            .iter()
            .map(|e| self.far(p, e.at))
            .fold(f64::INFINITY, f64::min)
    }

    fn detour(&self, line: &[Xz], p: Xz) -> f64 {
        let Some(&end) = line.last() else { return 0.0 };
        let mut d = self.far(end, p) + self.exit_cost(p) - self.exit_cost(end);
        if self.start.is_none() {
            d = d.min(self.far(p, line[0]));
        }
        for ab in line.windows(2) {
            d = d.min(self.far(ab[0], p) + self.far(p, ab[1]) - self.far(ab[0], ab[1]));
        }
        d.max(0.0)
    }

    fn insert(&self, line: &mut Vec<Xz>, p: Xz) {
        let mut at = line.len();
        let mut least = f64::INFINITY;
        for i in usize::from(self.start.is_some())..=line.len() {
            let prev = i.checked_sub(1).map(|j| line[j]);
            let next = line.get(i);
            let onward = |q: Xz| next.map_or_else(|| self.exit_cost(q), |b| self.far(q, *b));
            let d = prev.map_or(0.0, |a| self.far(a, p)) + onward(p) - prev.map_or(0.0, onward);
            if d < least {
                least = d;
                at = i;
            }
        }
        line.insert(at, p);
    }

    fn solve_choices<'b>(
        &self,
        fixed: Vec<Pick<'b>>,
        mut choices: Vec<Choice<'b>>,
    ) -> Solution<'b> {
        choices.sort_by_key(|c| c.options.len());
        // Start near a place we already intend to visit.
        let mut current = fixed.clone();
        for c in &choices {
            let near = |p: Xz| {
                current
                    .iter()
                    .map(|k| k.point.at)
                    .chain(self.start)
                    .map(|at| self.far(p, at))
                    .fold(f64::INFINITY, f64::min)
            };
            let best = c
                .options
                .iter()
                .min_by(|a, b| near(a.at).total_cmp(&near(b.at)))
                .unwrap();
            current.push(c.pick(*best));
        }
        let mut best = solve(self, &current);
        if choices.is_empty() {
            return best;
        }
        // Re-select all alternatives against the route without the particular
        // objective being considered. Keep only a strict improvement.
        for _ in 0..3 {
            let mut next = fixed.clone();
            for c in &choices {
                let line = c.rest(self.start, &best);
                let pick = c
                    .options
                    .iter()
                    .min_by(|a, b| {
                        self.detour(&line, a.at)
                            .total_cmp(&self.detour(&line, b.at))
                    })
                    .unwrap();
                next.push(c.pick(*pick));
            }
            let tried = solve(self, &next);
            if tried.cost >= best.cost - 1e-6 {
                break;
            }
            best = tried;
            current = next;
        }
        // On small routes test the four cheapest alternatives one at a time,
        // reordering all stops after each proposed change.
        for _ in 0..3 {
            if best.stops.len() > self.exact_max() {
                break;
            }
            let mut better = false;
            for c in &choices {
                let mut rest = current.clone();
                let i = rest
                    .iter()
                    .position(|k| std::ptr::eq(k.obj, c.obj))
                    .unwrap();
                let cur = rest.remove(i);
                let line = c.rest(self.start, &best);
                let mut few: Vec<_> = c
                    .options
                    .iter()
                    .filter(|p| !std::ptr::eq(p.src, cur.point.src))
                    .map(|&p| (p, self.detour(&line, p.at)))
                    .collect();
                few.sort_by(|a, b| a.1.total_cmp(&b.1));
                for (p, _) in few.into_iter().take(4) {
                    rest.push(c.pick(p));
                    let tried = solve(self, &rest);
                    if tried.cost < best.cost - 1e-6 {
                        best = tried;
                        current.clone_from(&rest);
                        better = true;
                    }
                    rest.pop();
                }
            }
            if !better {
                break;
            }
        }
        best
    }

    fn build(&self, tasks: &[&Value], done: &IndexSet<String>) -> Value {
        let mut fixed = vec![];
        let mut choices = vec![];
        for &task in tasks {
            for obj in array(&task["objectives"]).iter().filter(|o| open(o, done)) {
                let options = points(array(&obj["points"]));
                match options.as_slice() {
                    [] => {}
                    [point] => fixed.push(Pick {
                        task,
                        obj,
                        point: *point,
                    }),
                    _ => choices.push(Choice { task, obj, options }),
                }
            }
        }
        let best = self.solve_choices(fixed, choices);
        let mut prev = self.start;
        let stops = best
            .stops
            .iter()
            .enumerate()
            .map(|(i, stop)| {
                let leg = prev.map(|p| number(round(self.far(p, stop.at))));
                prev = Some(stop.at);
                let name = self
                    .labels
                    .iter()
                    .map(|p| (p, stop.at.distance(p.at)))
                    .filter(|(_, d)| *d <= NAME_REACH)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(p, _)| &p.src["text"])
                    .unwrap_or(&stop.picks[0].task["name"]);
                let objs: Vec<_> = stop
                    .picks
                    .iter()
                    .map(|pick| {
                        let mut obj = fields(pick.point.src, &["x", "y", "z"]);
                        obj["id"] = pick.obj["id"].clone();
                        obj["task"] = pick.task["id"].clone();
                        obj
                    })
                    .collect();
                let mut row = json!({
                    "n": i + 1, "name": name, "x": tenth(stop.at.x), "z": tenth(stop.at.z),
                    "leg": leg, "objs": objs
                });
                if self.walk.is_some() {
                    let here = |k: &&Pick<'_>| k.point.at.distance(stop.at) == 0.0;
                    let pick = stop.picks.iter().find(here);
                    row["y"] = pick.map(|k| k.point.src["y"].clone()).unwrap_or_default();
                }
                row
            })
            .collect();
        let mut route = json!({"exit": null, "total": 0, "cost": number(best.cost)});
        route["stops"] = Value::Array(stops);
        update_exit(&mut route, &self.exits, |a, b| self.far(a, b));
        route
    }
}

fn update_exit(route: &mut Value, exits: &[Point<'_>], far: impl Fn(Xz, Xz) -> f64) {
    let last = array(&route["stops"]).last().and_then(Xz::point);
    let known = &route["exit"];
    let next = match last {
        None => Value::Null,
        Some(_) if !known.is_null() && exits.iter().any(|e| e.src["id"] == known["id"]) => {
            known.clone()
        }
        Some(at) => exits
            .iter()
            .map(|e| (e, far(at, e.at)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(e, leg)| {
                let mut exit = fields(e.src, &["id", "name", "x", "y", "z"]);
                exit["leg"] = number(round(leg));
                exit
            })
            .unwrap_or_default(),
    };
    let legs = array(&route["stops"])
        .iter()
        .map(|s| num(&s["leg"]))
        .sum::<f64>();
    route["total"] = number(legs + num(&next["leg"]));
    route["exit"] = next;
}

pub(super) fn set_exit(route: &mut Value, exits: &Value) {
    update_exit(route, &points(array(exits)), Xz::distance);
}

struct Ranked<'a> {
    task: &'a Value,
    tier: &'static str,
    value: f64,
    rep: f64,
    mine: bool,
    pick: Option<&'a str>,
    placed: bool,
    taken: bool,
    detour: Option<f64>,
}

/// With a trader, every quest that helps them comes first and is taken. The
/// others only join when they are practically on the way.
fn rank<'a>(
    tasks: &'a [Value],
    done: &IndexSet<String>,
    picks: &'a Value,
    trader: &str,
) -> Vec<Ranked<'a>> {
    let mut list = vec![];
    for task in tasks {
        let objectives = array(&task["objectives"]);
        if !objectives.iter().any(|o| open(o, done)) {
            continue;
        }
        let placed = objectives
            .iter()
            .any(|o| open(o, done) && !array(&o["points"]).is_empty());
        let rewards = array(&task["rep"]);
        let own = standing(rewards.iter().filter(|r| r["trader"] == trader));
        let mine = trader.is_empty() || task["trader"] == trader || own > 0.0;
        let rep = if mine && !trader.is_empty() {
            own
        } else {
            standing(rewards.iter())
        };
        let value = round(1000.0 * rep + num(&task["xp"]) / 200.0) / 10.0;
        let tier = if value >= 60.0 {
            "S"
        } else if value >= 25.0 {
            "A"
        } else if value >= 10.0 {
            "B"
        } else {
            "C"
        };
        let pick = picks[text(&task["id"])].as_str().filter(|s| !s.is_empty());
        let first = if trader.is_empty() {
            matches!(tier, "S" | "A")
        } else {
            mine
        };
        let taken = pick != Some("out") && (!placed || pick == Some("in") || first);
        list.push(Ranked {
            task,
            tier,
            value,
            rep,
            mine,
            pick,
            placed,
            taken,
            detour: None,
        });
    }
    list.sort_by(|a, b| {
        b.mine
            .cmp(&a.mine)
            .then_with(|| b.value.total_cmp(&a.value))
            .then_with(|| text(&a.task["id"]).cmp(text(&b.task["id"])))
    });
    list
}

/// What a route is planned for.
#[derive(Clone, Copy)]
pub(super) struct Wish<'a> {
    pub tasks: &'a [Value],
    pub done: &'a IndexSet<String>,
    pub start: &'a Value,
    pub exits: &'a Value,
    pub labels: &'a [Value],
    pub picks: &'a Value,
    pub trader: &'a str,
}

/// Plan with straight lines, or with the ways on foot in a table.
pub(super) fn plan_route(wish: Wish<'_>, walk: Option<&Table>) -> Value {
    let Wish {
        tasks,
        done,
        picks,
        trader,
        ..
    } = wish;
    let mut course = Course::new(wish.start, wish.exits, wish.labels);
    course.walk = walk;
    let mut quests = rank(tasks, done, picks, trader);
    let mut taken: Vec<_> = quests.iter().filter(|q| q.taken).map(|q| q.task).collect();
    if !quests.iter().any(|q| q.taken && q.placed) {
        let first = quests
            .iter()
            .find(|q| q.placed && q.pick != Some("out"))
            .map(|q| q.tier);
        for q in &mut quests {
            if q.placed && q.pick != Some("out") && first == Some(q.tier) {
                q.taken = true;
                taken.push(q.task);
            }
        }
    }
    let mut route = course.build(&taken, done);
    let mut line: Vec<_> = course
        .start
        .into_iter()
        .chain(array(&route["stops"]).iter().filter_map(Xz::point))
        .collect();
    let original = line.len();
    for q in quests.iter_mut().filter(|q| !q.taken && q.placed) {
        let mut longer = line.clone();
        let mut detour = 0.0;
        for obj in array(&q.task["objectives"])
            .iter()
            .filter(|o| open(o, done))
        {
            let pick = array(&obj["points"])
                .iter()
                .filter_map(Xz::point)
                .map(|p| (p, course.detour(&longer, p)))
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((point, d)) = pick {
                detour += d;
                course.insert(&mut longer, point);
            }
        }
        let extra = round(detour);
        q.detour = Some(extra);
        let budget = match q.tier {
            _ if !trader.is_empty() => 100.0,
            "B" => 200.0,
            "C" => 100.0,
            _ => 0.0,
        };
        if q.pick != Some("out") && extra <= budget {
            q.taken = true;
            taken.push(q.task);
            line = longer;
        }
    }
    if line.len() > original {
        route = course.build(&taken, done);
    }
    route["quests"] = Value::Array(
        quests
            .into_iter()
            .map(|q| {
                let mut quest = json!({
                    "id": q.task["id"], "value": number(q.value), "rep": number(q.rep),
                    "xp": number(num(&q.task["xp"])), "tier": q.tier, "pick": q.pick,
                    "detour": q.detour.map(number), "in": q.taken, "placed": q.placed
                });
                if !q.mine {
                    quest["mine"] = false.into();
                }
                quest
            })
            .collect(),
    );
    route
}
