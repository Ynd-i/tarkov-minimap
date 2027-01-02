//! Order a set of stops between the spawn and any eligible exit. For ten
//! stops or fewer, or twelve on foot, the optimum is exact. Larger routes use nearest-neighbour
//! starts followed by reversals and individual stop moves.

use super::{Course, Pick};
use crate::content::{text, Xz};
use std::collections::HashMap;

const STOP_SPAN: f64 = 75.0;
/// On foot one has to get to each place, so only a room or a yard is one stop.
const WALK_SPAN: f64 = 20.0;
const WRONG_ORDER: f64 = 1_000_000.0;

pub(super) struct Stop<'a> {
    pub at: Xz,
    pub picks: Vec<Pick<'a>>,
}

pub(super) struct Solution<'a> {
    pub stops: Vec<Stop<'a>>,
    pub cost: f64,
}

// Complete-link clustering keeps even the furthest two points within the
// stop span. The closest eligible pair of groups merges first.
fn cluster<'a>(picks: &[Pick<'a>], course: &Course<'_>) -> Vec<Stop<'a>> {
    let most = course.walk.map_or(STOP_SPAN, |_| WALK_SPAN);
    let mut groups: Vec<_> = picks.iter().map(|&p| vec![p]).collect();
    loop {
        let mut closest = None;
        let mut best = f64::INFINITY;
        for (i, a) in groups.iter().enumerate() {
            for (j, b) in groups.iter().enumerate().skip(i + 1) {
                let mut span: f64 = 0.0;
                for pa in a {
                    for pb in b {
                        span = span.max(course.far(pa.point.at, pb.point.at));
                    }
                }
                if span <= most && span < best {
                    best = span;
                    closest = Some((i, j));
                }
            }
        }
        let Some((i, j)) = closest else { break };
        let merged = groups.remove(j);
        groups[i].extend(merged);
    }
    groups
        .into_iter()
        .map(|picks| {
            let n = picks.len() as f64;
            let x = picks.iter().map(|p| p.point.at.x).sum::<f64>() / n;
            let z = picks.iter().map(|p| p.point.at.z).sum::<f64>() / n;
            let mut at = Xz { x, z };
            if course.walk.is_some() {
                // The middle can be inside a wall. Go to the place nearest to it.
                let all = picks.iter().map(|p| p.point.at);
                let near = all.min_by(|a, b| a.distance(at).total_cmp(&b.distance(at)));
                at = near.unwrap_or(at);
            }
            Stop { at, picks }
        })
        .collect()
}

// The quest item must be collected before it can be placed.
fn constraints(stops: &[Stop<'_>]) -> Vec<(usize, usize)> {
    let mut finds = HashMap::new();
    for (i, stop) in stops.iter().enumerate() {
        for p in &stop.picks {
            if p.obj["type"] == "findQuestItem" && !text(&p.obj["qid"]).is_empty() {
                finds.insert(text(&p.obj["qid"]), i);
            }
        }
    }
    let mut pairs = vec![];
    for (j, stop) in stops.iter().enumerate() {
        for p in &stop.picks {
            if p.obj["type"] == "plantQuestItem" {
                if let Some(&i) = finds.get(text(&p.obj["qid"])).filter(|&&i| i != j) {
                    pairs.push((i, j));
                }
            }
        }
    }
    pairs
}

struct Costs {
    start: Vec<f64>,
    between: Vec<Vec<f64>>,
    end: Vec<f64>,
    before: Vec<(usize, usize)>,
}

impl Costs {
    fn new(stops: &[Stop<'_>], course: &Course<'_>) -> Self {
        Self {
            start: stops
                .iter()
                .map(|s| course.start.map_or(0.0, |p| course.far(p, s.at)))
                .collect(),
            between: stops
                .iter()
                .map(|a| stops.iter().map(|b| course.far(a.at, b.at)).collect())
                .collect(),
            end: stops.iter().map(|s| course.exit_cost(s.at)).collect(),
            before: constraints(stops),
        }
    }

    fn cost(&self, order: &[usize]) -> f64 {
        let mut cost = self.start[order[0]];
        for ab in order.windows(2) {
            cost += self.between[ab[0]][ab[1]];
        }
        cost += self.end[order[order.len() - 1]];
        for &(a, b) in &self.before {
            if order.iter().find(|&&i| i == a || i == b) == Some(&b) {
                cost += WRONG_ORDER;
            }
        }
        cost
    }

    // Held–Karp with a bit mask of prerequisite stops for each destination.
    fn exact(&self) -> Option<Vec<usize>> {
        let n = self.start.len();
        let full = (1usize << n) - 1;
        let mut need = vec![0; n];
        for &(a, b) in &self.before {
            need[b] |= 1 << a;
        }
        let mut cost = vec![f64::INFINITY; (full + 1) * n];
        let mut from = vec![usize::MAX; cost.len()];
        for (i, &mask) in need.iter().enumerate() {
            if mask == 0 {
                cost[(1 << i) * n + i] = self.start[i];
            }
        }
        for set in 1..=full {
            for last in 0..n {
                let c = cost[set * n + last];
                if !c.is_finite() {
                    continue;
                }
                for (i, &mask) in need.iter().enumerate() {
                    if set & (1 << i) != 0 || mask & set != mask {
                        continue;
                    }
                    let to = (set | (1 << i)) * n + i;
                    let d = c + self.between[last][i];
                    if d < cost[to] {
                        cost[to] = d;
                        from[to] = last;
                    }
                }
            }
        }
        let mut best = f64::INFINITY;
        let mut last = None;
        for i in 0..n {
            let d = cost[full * n + i] + self.end[i];
            if d < best {
                best = d;
                last = Some(i);
            }
        }
        let mut last = last?; // Contradictory prerequisites have no exact order.
        let mut order = Vec::with_capacity(n);
        let mut set = full;
        while last != usize::MAX {
            order.push(last);
            let previous = from[set * n + last];
            set &= !(1 << last);
            last = previous;
        }
        order.reverse();
        Some(order)
    }

    fn near(&self, has_start: bool) -> Vec<usize> {
        let n = self.start.len();
        let mut tries: Vec<_> = (0..n).collect();
        if has_start {
            tries.sort_by(|&a, &b| self.start[a].total_cmp(&self.start[b]));
        }
        if n > 14 {
            if has_start {
                tries.truncate(4);
            } else {
                tries = tries.into_iter().step_by(n.div_ceil(4)).collect();
            }
        }
        let mut best = Vec::new();
        let mut best_cost = f64::INFINITY;
        for first in tries {
            let mut order = vec![first];
            let mut left: Vec<_> = (0..n).filter(|&i| i != first).collect();
            while !left.is_empty() {
                let row = &self.between[*order.last().unwrap()];
                let nearest = (0..left.len())
                    .min_by(|&i, &j| row[left[i]].total_cmp(&row[left[j]]))
                    .unwrap();
                order.push(left.remove(nearest));
            }
            let mut cost = self.cost(&order);
            loop {
                let before = cost;
                for i in 0..n {
                    for j in i + 1..n {
                        order[i..=j].reverse();
                        let c = self.cost(&order);
                        if c < cost - 1e-6 {
                            cost = c;
                        } else {
                            order[i..=j].reverse();
                        }
                    }
                }
                for i in 0..n {
                    for j in 0..n {
                        if i == j {
                            continue;
                        }
                        let item = order.remove(i);
                        order.insert(j, item);
                        let c = self.cost(&order);
                        if c < cost - 1e-6 {
                            cost = c;
                        } else {
                            order.remove(j);
                            order.insert(i, item);
                        }
                    }
                }
                if cost == before {
                    break;
                }
            }
            if cost < best_cost {
                best_cost = cost;
                best = order;
            }
        }
        best
    }
}

pub(super) fn solve<'a>(course: &Course<'_>, picks: &[Pick<'a>]) -> Solution<'a> {
    let stops = cluster(picks, course);
    if stops.is_empty() {
        return Solution { stops, cost: 0.0 };
    }
    let costs = Costs::new(&stops, course);
    let exact = if stops.len() <= course.exact_max() {
        costs.exact()
    } else {
        None
    };
    let order = exact.unwrap_or_else(|| costs.near(course.start.is_some()));
    let cost = costs.cost(&order);
    let mut by_index: Vec<_> = stops.into_iter().map(Some).collect();
    let stops = order
        .into_iter()
        .map(|i| by_index[i].take().unwrap())
        .collect();
    Solution { stops, cost }
}
