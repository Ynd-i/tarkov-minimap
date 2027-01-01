//! Floor heights of single buildings, measured in the game's own geometry. The
//! published ranges are mostly one set for a whole map, so a building with other
//! storeys or on other ground gets the wrong names.
use super::{array, exits::inside, text, Xz};
use crate::layout::Rect;
use serde_json::{json, Value};
use std::sync::LazyLock;

const FILE: &str = include_str!("../../../data/floor-heights.json");

/// The measured buildings of a map, with each floor as its position in the
/// map's layers, or -1 for the base floor. A building with a name the map does
/// not have is left out: the published ranges are better than a wrong floor.
pub(super) fn measured(def: &Value) -> Value {
    static BUILDINGS: LazyLock<Value> =
        LazyLock::new(|| serde_json::from_str(FILE).expect("bundled floor heights"));
    let base = match text(&def["layerLabel"]) {
        "" => "Ground",
        name => name,
    };
    let position = |name: &Value| {
        if name == base {
            return Some(-1);
        }
        let layer = array(&def["layers"])
            .iter()
            .position(|l| l["name"] == *name);
        layer.map(|i| i as i32)
    };
    array(&BUILDINGS[text(&def["key"])])
        .iter()
        .filter_map(|b| {
            let floors: Option<Vec<_>> = array(&b["floors"])
                .iter()
                .map(|f| Some(json!([position(&f[0])?, f[1]])))
                .collect();
            Some(json!({"area": b["area"], "floors": floors?}))
        })
        .collect()
}

#[derive(Debug)]
pub(crate) struct Building {
    area: Vec<Xz>,
    corners: [Xz; 2],
    /// Position and lowest height of each floor, from the bottom up.
    floors: Vec<(i32, f64)>,
}

impl Building {
    fn read(value: &Value) -> Option<Self> {
        let area: Vec<_> = array(&value["area"]).iter().filter_map(Xz::pair).collect();
        let floors: Vec<_> = array(&value["floors"])
            .iter()
            .filter_map(|f| Some((f[0].as_i64()? as i32, f[1].as_f64()?)))
            .collect();
        let first = *area.first().filter(|_| !floors.is_empty())?;
        let corners = area.iter().fold([first; 2], |[a, b], p| {
            [
                Xz {
                    x: a.x.min(p.x),
                    z: a.z.min(p.z),
                },
                Xz {
                    x: b.x.max(p.x),
                    z: b.z.max(p.z),
                },
            ]
        });
        Some(Self {
            area,
            corners,
            floors,
        })
    }

    fn contains(&self, p: Xz) -> bool {
        let [a, b] = self.corners;
        // Drawing a floor plan asks for every building in every cell.
        p.x >= a.x && p.x <= b.x && p.z >= a.z && p.z <= b.z && inside(&self.area, p)
    }

    pub fn bounds(&self) -> Rect {
        let [a, b] = self.corners;
        Rect::new(a.x, a.z, b.x, b.z)
    }

    /// Where the first floor starts. The published ranges hold below it.
    pub fn lowest(&self) -> f64 {
        self.floors[0].1
    }

    pub fn floor(&self, y: f64) -> Option<i32> {
        Some(self.storey(y)?.0)
    }

    /// The floor at a height, and where it starts.
    pub fn storey(&self, y: f64) -> Option<(i32, f64)> {
        self.floors.iter().rev().find(|f| y >= f.1).copied()
    }

    /// Whether a height belongs to a storey above the base floor.
    pub fn upstairs(&self, y: f64) -> bool {
        let base = self.floors.iter().position(|f| f.0 < 0);
        self.floors.iter().rposition(|f| y >= f.1) > base
    }

    /// Whether something from `bottom` to `top` is at least partly on a floor.
    pub fn touches(&self, floor: i32, bottom: f64, top: f64) -> bool {
        let ends = self.floors.iter().skip(1).map(|f| f.1);
        self.floors
            .iter()
            .zip(ends.chain([f64::INFINITY]))
            .any(|(&(n, low), high)| n == floor && top >= low && bottom < high)
    }
}

/// The buildings of a map definition that have floors of their own.
#[derive(Debug)]
pub(crate) struct Buildings(Vec<Building>);

impl Buildings {
    pub fn read(list: &Value) -> Self {
        Self(array(list).iter().filter_map(Building::read).collect())
    }

    pub fn at(&self, x: f64, z: f64) -> Option<&Building> {
        self.0.iter().find(|b| b.contains(Xz { x, z }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::{entries, maps};

    fn published() -> Value {
        serde_json::from_str(include_str!("../../../data/maps.fallback.json")).unwrap()
    }

    /// The Streets definition after a change to what tarkov.dev publishes.
    fn streets(change: impl Fn(&mut Value)) -> Value {
        let mut groups = published();
        for group in groups.as_array_mut().unwrap() {
            for def in group["maps"].as_array_mut().unwrap() {
                if def["key"] == "streets-of-tarkov" && def["projection"] == "interactive" {
                    change(def);
                }
            }
        }
        let mut defs = maps::definitions(&groups).unwrap();
        let i = defs.iter().position(|d| d["group"] == "streets-of-tarkov");
        defs.swap_remove(i.unwrap())
    }

    fn house() -> Building {
        let house = json!({"area":[[0,0],[10,0],[10,20],[4,20],[4,8],[0,8]],
            "floors":[[2,-3],[-1,0.7],[0,3.9]]});
        Building::read(&house).unwrap()
    }

    #[test]
    fn a_floor_starts_just_below_its_slab_and_has_no_top_at_the_roof() {
        let b = house();
        assert_eq!(b.lowest(), -3.0);
        for (y, floor) in [
            (-3.01, None),
            (-3.0, Some(2)),
            (0.69, Some(2)),
            (0.7, Some(-1)),
            (3.89, Some(-1)),
            (3.9, Some(0)),
            (500.0, Some(0)),
        ] {
            assert_eq!(b.floor(y), floor, "{y}");
            for n in -1..4 {
                assert_eq!(b.touches(n, y, y), floor == Some(n), "{y} on {n}");
            }
        }
        let floors = |low, high| {
            let all = [2, -1, 0].into_iter();
            all.filter(|&n| b.touches(n, low, high)).collect::<Vec<_>>()
        };
        assert_eq!(floors(1.0, 3.5), [-1]);
        assert_eq!(floors(1.0, 4.0), [-1, 0]);
        assert_eq!(floors(-9.0, 9.0), [2, -1, 0]);
        assert!(floors(-9.0, -4.0).is_empty());
    }

    #[test]
    fn only_places_within_the_footprint_belong_to_a_building() {
        let buildings = Buildings(vec![house()]);
        for (x, z, hit) in [
            (2.0, 4.0, true),
            (7.0, 19.0, true),
            (2.0, 12.0, false), // The corner that is cut out.
            (-0.1, 4.0, false),
            (10.1, 4.0, false),
            (7.0, 20.1, false),
        ] {
            assert_eq!(buildings.at(x, z).is_some(), hit, "{x} {z}");
        }
        for broken in [
            json!({"area":[[0,0],[1,0],[1,1]],"floors":[]}),
            json!({"area":[],"floors":[[-1,0]]}),
            json!(null),
        ] {
            assert!(Building::read(&broken).is_none());
        }
    }

    #[test]
    fn floors_are_found_by_name_and_a_missing_one_drops_the_building() {
        let bundled: Value = serde_json::from_str(FILE).unwrap();
        let all = array(&bundled["streets-of-tarkov"]);
        let without = |name: &str| {
            let named = |b: &&Value| array(&b["floors"]).iter().all(|f| f[0] != name);
            all.iter().filter(named).count()
        };
        let here = |def: &Value| {
            let buildings = Buildings::read(&def["buildings"]);
            buildings.at(44.36, 107.29).and_then(|b| b.floor(8.61))
        };
        assert_eq!(here(&streets(|_| ())), Some(1));
        let shifted = streets(|def| {
            let layers = def["layers"].as_array_mut().unwrap();
            layers.insert(0, json!({"name":"Mezzanine"}));
        });
        assert_eq!(here(&shifted), Some(2));
        assert_eq!(array(&shifted["buildings"]).len(), all.len());

        let renamed = streets(|def| def["layers"][1]["name"] = "Third".into());
        assert_eq!(here(&renamed), None);
        assert_eq!(array(&renamed["buildings"]).len(), without("3rd Floor"));
        let removed = streets(|def| def["layers"] = json!([]));
        assert_eq!(here(&removed), None);
        let base = streets(|def| def["layerLabel"] = "Street".into());
        assert_eq!(here(&base), None);
        assert_eq!(array(&base["buildings"]).len(), without("Ground"));
        // Nothing published can put a building in.
        let own = streets(|def| {
            def["key"] = "somewhere-else".into();
            def["buildings"] = json!([{"area":[[0,0],[9,0],[9,9]],"floors":[[99,0]]}]);
        });
        assert_eq!(own["buildings"], json!([]));
    }

    fn corners(building: &Value) -> Vec<Xz> {
        let corners = array(&building["area"]).iter();
        corners.map(|p| Xz::pair(p).expect("a corner")).collect()
    }

    /// Whether two edges of the outline cross.
    fn tangled(area: &[Xz]) -> bool {
        let side = |a: Xz, b: Xz, p: Xz| (b.x - a.x) * (p.z - a.z) - (b.z - a.z) * (p.x - a.x);
        let n = area.len();
        let edge = |i: usize| (area[i], area[(i + 1) % n]);
        (0..n).any(|i| {
            (0..i).any(|j| {
                let ((a, b), (c, d)) = (edge(i), edge(j));
                side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0
            })
        })
    }

    fn surface(area: &[Xz]) -> f64 {
        let next = area.iter().cycle().skip(1);
        let twice: f64 = area
            .iter()
            .zip(next)
            .map(|(a, b)| a.x * b.z - b.x * a.z)
            .sum();
        twice.abs() / 2.0
    }

    /// Shared area in square metres, from a point every 25 cm.
    fn overlap(a: &Building, b: &Building) -> f64 {
        const STEP: f64 = 0.25;
        let low = |f: fn(Xz) -> f64| f(a.corners[0]).max(f(b.corners[0]));
        let count = |f: fn(Xz) -> f64| {
            let high = f(a.corners[1]).min(f(b.corners[1]));
            ((high - low(f)) / STEP).ceil().max(0.0) as usize
        };
        let (x, z) = (low(|p| p.x), low(|p| p.z));
        let mut shared = 0;
        for i in 0..count(|p| p.x) {
            for j in 0..count(|p| p.z) {
                let p = Xz {
                    x: x + (i as f64 + 0.5) * STEP,
                    z: z + (j as f64 + 0.5) * STEP,
                };
                shared += usize::from(a.contains(p) && b.contains(p));
            }
        }
        shared as f64 * STEP * STEP
    }

    #[test]
    fn every_bundled_building_fits_its_map() {
        let bundled: Value = serde_json::from_str(FILE).unwrap();
        let defs = maps::bundled_definitions();
        let mut count = 0;
        for (key, buildings) in entries(&bundled) {
            let def = defs.iter().find(|d| d["key"] == *key);
            let def = def.unwrap_or_else(|| panic!("no map {key}"));
            let mut names = vec![match text(&def["layerLabel"]) {
                "" => "Ground",
                name => name,
            }];
            names.extend(array(&def["layers"]).iter().map(|l| text(&l["name"])));
            let mut seen: Vec<(&str, Building)> = vec![];
            for building in array(buildings) {
                let name = text(&building["name"]);
                let at = format!("{key}, {name:?}");
                assert!(!name.is_empty(), "{at}: no name");
                let floors: Vec<_> = array(&building["floors"])
                    .iter()
                    .map(|f| (text(&f[0]), f[1].as_f64().expect("a height")))
                    .collect();
                assert!(!floors.is_empty(), "{at}: no floors");
                for (i, (floor, _)) in floors.iter().enumerate() {
                    assert!(names.contains(floor), "{at}: {floor:?} is not in {names:?}");
                    let again = floors[..i].iter().any(|f| f.0 == *floor);
                    assert!(!again, "{at}: {floor:?} is there twice");
                }
                let ascending = floors.windows(2).all(|f| f[0].1 < f[1].1);
                assert!(ascending, "{at}: heights do not ascend");

                let area = corners(building);
                assert!(area.len() >= 3, "{at}: no area");
                let next = area.iter().cycle().skip(1);
                let repeated = area.iter().zip(next).any(|(a, b)| a.distance(*b) == 0.0);
                assert!(!repeated, "{at}: a corner is there twice");
                assert!(!tangled(&area), "{at}: edges cross");
                assert!(surface(&area) >= 10.0, "{at}: too small");
                let floors = json!([[-1, 0]]);
                let read = Building::read(&json!({"area":building["area"],"floors":floors}));
                let read = read.unwrap();
                for (other, b) in &seen {
                    let shared = overlap(b, &read);
                    assert!(shared <= 0.5, "{at}: {shared} m2 on {other:?}");
                }
                seen.push((name, read));
            }
            assert_eq!(array(&def["buildings"]).len(), seen.len(), "{key}");
            count += seen.len();
        }
        // A map that is in the file twice would lose its first list.
        assert_eq!(count, FILE.matches("\"area\"").count());
    }

    #[test]
    fn the_check_of_the_bundled_file_finds_bad_areas() {
        let read = |area: Value| {
            let b = json!({"area":area,"floors":[[-1,0]]});
            (corners(&b), Building::read(&b).unwrap())
        };
        let (square, a) = read(json!([[0, 0], [10, 0], [10, 10], [0, 10]]));
        assert!(!tangled(&square));
        assert_eq!(surface(&square), 100.0);
        assert!(tangled(
            &read(json!([[0, 0], [10, 10], [10, 0], [0, 10]])).0
        ));
        // The ends of both wings are on one line.
        let wings = json!([
            [0, 0],
            [9, 0],
            [9, 9],
            [6, 9],
            [6, 3],
            [3, 3],
            [3, 9],
            [0, 9]
        ]);
        assert!(!tangled(&read(wings).0));
        let (_, next) = read(json!([[10, 0], [20, 0], [20, 10], [10, 10]]));
        assert_eq!(overlap(&a, &next), 0.0);
        let (_, on) = read(json!([[8, 8], [20, 8], [20, 20], [8, 20]]));
        assert_eq!(overlap(&a, &on), 4.0);
    }
}
