use super::super::tgeo::tests::{cuboid, floor, Fixture, Tri};
use super::super::tgeo::Vertex;
use super::*;
use crate::content::{update_plan, DataStore};
use crate::layout::MapView;
use serde_json::json;
use std::f64::consts::TAU;

/// Path data back in metres.
fn lines(paths: &[String]) -> Vec<Vec<Xz>> {
    let shapes = paths.iter().flat_map(|d| d.split('M').skip(1));
    let numbers = shapes.map(|d| {
        let d = d.trim_end_matches('z').replace('l', " ");
        let v: Vec<f64> = d.split(' ').map(|n| n.parse().unwrap()).collect();
        v
    });
    numbers
        .map(|v| {
            let mut at = Xz::default();
            let steps = v.chunks(2).map(|p| {
                at = at + Xz::new(p[0], p[1]) * 0.01;
                at
            });
            steps.collect()
        })
        .collect()
}

fn inside(paths: &[String], x: f64, z: f64) -> bool {
    let mut hit = false;
    for ring in lines(paths) {
        for (i, a) in ring.iter().enumerate() {
            let b = ring[(i + 1) % ring.len()];
            if (a.z > z) != (b.z > z) && x < a.x + (b.x - a.x) * (z - a.z) / (b.z - a.z) {
                hit = !hit;
            }
        }
    }
    hit
}

/// Whether a line passes within three centimetres.
fn drawn(paths: &[String], x: f64, z: f64) -> bool {
    let p = Xz::new(x, z);
    lines(paths).iter().any(|line| {
        line.windows(2).any(|e| {
            let d = e[1] - e[0];
            let t = ((p - e[0]).dot(d) / d.dot(d)).clamp(0.0, 1.0);
            (p - e[0] - d * t).length() < 0.03
        })
    })
}

fn def() -> Value {
    json!({"key":"factory","bounds":[[40,-40],[-40,40]],
        "layers":[{"extents":[{"height":[4,8]}]}]})
}

/// The floors of a map made of these meshes.
fn plan(meshes: &[Vec<Tri>], def: &Value) -> Vec<Floor> {
    let export = Fixture::new();
    export.export("factory", meshes);
    floorplan(&export.0, "factory", def).unwrap().floors
}

/// A house with a door in its left wall, and a roof.
fn house([left, right, bottom, top, back, front]: [f64; 6]) -> Vec<Tri> {
    let door = (back + front) / 2.0;
    [
        [left, left + 0.2, bottom, top, back, door - 0.6],
        [left, left + 0.2, bottom, top, door + 0.6, front],
        [left, left + 0.2, bottom + 2.1, top, door - 0.6, door + 0.6],
        [right - 0.2, right, bottom, top, back, front],
        [left, right, bottom, top, back, back + 0.2],
        [left, right, bottom, top, front - 0.2, front],
        [left, right, top, top + 0.2, back, front],
    ]
    .into_iter()
    .flat_map(cuboid)
    .collect()
}

/// Steps from one height on the left to another on the right.
fn steps([left, right, back, front]: [f64; 4], from: f64, to: f64) -> Vec<Tri> {
    let steps = (0..(right - left) as u32).map(f64::from).flat_map(|n| {
        let y = from + (to - from) * n / (right - left);
        let bottom = from.min(to) - 1.0;
        cuboid([left + n, left + n + 1.0, bottom, y, back, front])
    });
    steps.collect()
}

/// A slope from one height on the left to another on the right.
fn ramp([left, right, back, front]: [f64; 4], from: f64, to: f64) -> Vec<Tri> {
    let mut faces = floor(0.0, left, right, back, front);
    for p in faces.iter_mut().flatten() {
        p.y = from + (to - from) * (p.pos.x - left) / (right - left);
    }
    faces
}

/// Level ground with a hole.
fn around([left, right, back, front]: [f64; 4]) -> Vec<Tri> {
    [
        floor(0.0, -40.0, left, -40.0, 40.0),
        floor(0.0, right, 40.0, -40.0, 40.0),
        floor(0.0, left, right, -40.0, back),
        floor(0.0, left, right, front, 40.0),
    ]
    .concat()
}

/// The ground floor of a map with a house and these meshes on level ground.
fn ground(mut meshes: Vec<Vec<Tri>>) -> Floor {
    meshes.push(floor(0.0, -40.0, 40.0, -40.0, 40.0));
    meshes.push(house([30.0, 39.0, 0.0, 3.0, 30.0, 39.0]));
    let def = json!({"bounds":[[40,-40],[-40,40]]});
    plan(&meshes, &def).swap_remove(0)
}

/// The same place in a mesh that is turned around the origin.
fn turned(x: f64, z: f64) -> (f64, f64) {
    let (sin, cos) = 0.5f64.sin_cos();
    (x * cos - z * sin, x * sin + z * cos)
}

fn turn(mesh: Vec<Tri>) -> Vec<Tri> {
    let turn = |p: Vertex| {
        let (x, z) = turned(p.pos.x, p.pos.z);
        Vertex::new(x, p.y, z)
    };
    mesh.into_iter().map(|face| face.map(turn)).collect()
}

/// A body with points on rings from its bottom to its top, given by the
/// height and the distance from the middle.
fn body(x: f64, z: f64, sides: usize, rings: &[(f64, f64)], bumps: f64) -> Vec<Tri> {
    let point = |ring: usize, side: usize| {
        let (y, r) = rings[ring];
        let side = side % sides;
        let r = r * (1.0 + bumps * ((side * 7 + ring * 5) % 4) as f64);
        let (sin, cos) = (side as f64 / sides as f64 * TAU).sin_cos();
        Vertex::new(x + r * cos, y, z + r * sin)
    };
    let mut out = vec![];
    for ring in 1..rings.len() {
        for side in 0..sides {
            let [a, b] = [side, side + 1].map(|s| point(ring - 1, s));
            let [c, d] = [side, side + 1].map(|s| point(ring, s));
            out.extend([[a, c, b], [b, c, d]]);
        }
    }
    out
}

/// A house of two storeys, and other things around it.
fn yard() -> Vec<Vec<Tri>> {
    let stairs = (0..18).map(|n| {
        // Stairs up to the floor above.
        let (x, y) = (15.4 - f64::from(n) * 0.5, f64::from(n + 1) / 6.0);
        cuboid([x - 0.5, x, 0.0, y, 7.2, 9.8])
    });
    [
        // A backdrop that is larger than the map, and the ground.
        floor(-90.0, -500.0, 500.0, -500.0, 500.0),
        floor(0.0, -40.0, 40.0, -40.0, 40.0),
        house([0.0, 16.0, 0.0, 6.0, 0.0, 10.0]),
        // The floor above, with a hole for the stairs.
        [
            floor(3.0, 0.0, 16.0, 0.0, 7.0),
            floor(3.0, 0.0, 6.0, 7.0, 10.0),
        ]
        .concat(),
        // Something to climb over, and something too small to matter.
        cuboid([-12.0, -10.0, 0.0, 1.2, -12.0, -11.9]),
        cuboid([-20.0, -19.2, 0.0, 1.2, -12.0, -11.2]),
        vec![[(0.0, 0.0), (0.0, 3.0), (-0.15, 3.0)].map(|(x, y)| Vertex::new(x, y, 0.0))],
        cuboid([-20.0, -17.0, 0.0, 1.5, -30.0, -27.0]),
        // No way in.
        cuboid([-28.0, -10.0, 0.0, 4.0, 10.0, 18.0]),
        // A wardrobe on the floor above, and a terrace as high as this floor.
        cuboid([2.0, 4.0, 3.0, 4.5, 2.0, 4.0]),
        cuboid([2.0, 4.0, 4.5, 6.0, 2.0, 4.0]),
        cuboid([20.0, 30.0, 0.0, 3.0, -30.0, -20.0]),
        steps([30.0, 38.0, -30.0, -20.0], 3.0, 0.0),
    ]
    .into_iter()
    .chain(stairs)
    .collect()
}

#[test]
fn a_plan_has_the_walls_rooms_and_floors_that_hold_the_marker() {
    let plan = plan(&yard(), &def());
    let layers: Vec<_> = plan.iter().map(|f| f.layer).collect();
    assert_eq!(layers, [None, Some(0)]);
    let (ground, upper) = (&plan[0], &plan[1]);
    for z in [2.0, 7.0] {
        assert!(drawn(&ground.walls, 0.0, z));
        assert!(drawn(&ground.walls, 16.0, z));
    }
    assert!(!drawn(&ground.walls, 0.0, 5.0), "the doorway is open");
    assert!(inside(&ground.indoors, 8.0, 3.0));
    assert!(!inside(&ground.indoors, -4.0, 3.0));
    assert!(!inside(&ground.solid, 8.0, 3.0));
    assert!(inside(&ground.solid, -15.0, 14.0));
    assert!(!inside(&ground.indoors, -15.0, 14.0));
    assert!(drawn(&ground.low, -11.0, -11.9));
    assert!(!drawn(&ground.walls, -11.0, -11.9));
    assert!(!drawn(&ground.low, -19.6, -12.0));
    assert!(
        !drawn(&ground.walls, -0.04, 0.0),
        "below the line of the house"
    );
    assert!(inside(&ground.things, -18.5, -28.5));

    assert!(inside(&upper.indoors, 8.0, 3.0));
    assert!(!inside(&upper.indoors, -15.0, 14.0));
    assert!(inside(&upper.indoors, 3.0, 3.0), "the wardrobe");
    assert!(!inside(&upper.indoors, 25.0, -25.0), "the terrace");
    assert!(drawn(&upper.walls, 0.0, 5.0), "no doorway up here");
    assert!(!inside(&upper.things, -18.5, -28.5));
}

#[test]
fn a_plan_follows_the_measured_floors_of_a_building() {
    // The published range puts both storeys of the house on the ground.
    let mut def = json!({"bounds":[[40,-40],[-40,40]],"heightRange":[-10,20],"layers":[
        {"extents":[{"height":[20,30]}]},{"extents":[{"height":[30,40]}]}]});
    let layers = |def: &Value| -> Vec<_> {
        let plan = plan(&yard(), def);
        plan.iter().map(|f| f.layer).collect()
    };
    assert_eq!(layers(&def), [None, Some(0)], "the next floor");
    let house = json!([[-0.6, -0.6], [16.6, -0.6], [16.6, 10.6], [-0.6, 10.6]]);
    def["buildings"] = json!([{"area": house, "floors": [[-1, -0.5], [1, 2.9]]}]);

    let floors = Floors::read(&def);
    let (house, outside) = (Xz::new(8.0, 3.0), Xz::new(-15.0, 14.0));
    // The slab, and a camera at the height where the floor changes.
    for (feet, floor) in [(0.0, 0), (1.29, 0), (1.31, 2), (3.0, 2), (40.0, 2)] {
        assert_eq!(floors.at(house, feet), Some(floor), "{feet}");
    }
    assert_eq!(floors.at(house, -5.0), Some(0));
    assert_eq!(floors.at(house, -20.0), None, "below every range");
    assert_eq!(floors.at(outside, 4.0), Some(0));

    assert_eq!(layers(&def), [None, Some(1)]);
    let plan = plan(&yard(), &def);
    let (ground, upper) = (&plan[0], &plan[1]);
    assert!(inside(&ground.indoors, 8.0, 3.0));
    assert!(!drawn(&ground.walls, 0.0, 5.0), "the doorway is open");
    assert!(inside(&upper.indoors, 8.0, 3.0));
    assert!(!inside(&upper.indoors, -15.0, 14.0));
    assert!(drawn(&upper.walls, 0.0, 5.0), "no doorway up here");
}

/// A map with these measured floors between two corners of a building.
fn measured([left, right, back, front]: [f64; 4], floors: Value) -> Value {
    let area = [[left, back], [right, back], [right, front], [left, front]];
    json!({"bounds":[[40,-40],[-40,40]],"layers":[{"extents":[{"height":[20,30]}]}],
        "buildings":[{"area":area,"floors":floors}]})
}

#[test]
fn a_measured_storey_is_on_no_floor_but_its_own() {
    // The measurement counts both storeys to the ground floor.
    let def = measured([-1.0, 17.0, -1.0, 11.0], json!([[-1, -0.5]]));
    assert_eq!(plan(&yard(), &def).len(), 1);

    // One walks from a hill into the upper storey.
    let meshes = [
        floor(3.0, -40.0, 40.0, -40.0, 40.0),
        house([-10.0, 10.0, 3.0, 6.0, -8.0, 8.0]),
    ];
    let def = measured([-11.0, 11.0, -9.0, 9.0], json!([[-1, -0.5], [0, 2.9]]));
    let plan = plan(&meshes, &def);
    assert!(!inside(&plan[0].indoors, 5.0, 0.0), "the ground floor");
    assert!(inside(&plan[1].indoors, 5.0, 0.0), "the floor above");
}

#[test]
fn a_bed_is_not_a_part_of_the_floor_above() {
    let wall = |x: f64, y: f64| cuboid([x, x + 0.25, y, y + 2.5, 1.0, 6.0]);
    let bed = |x: f64| cuboid([x, x + 2.0, 0.0, 0.6, 2.0, 4.5]);
    let meshes = [
        floor(0.0, -40.0, 40.0, -40.0, 40.0),
        house([-10.0, 10.0, 0.0, 6.0, -8.0, 8.0]),
        // A gallery and the stairs to it.
        floor(3.0, -10.0, 0.0, -8.0, 8.0),
        steps([0.0, 8.0, -7.0, -5.0], 3.0, 0.0),
        // Below the gallery, and where the hall is open to the roof.
        bed(-6.0),
        wall(-3.5, 0.0),
        wall(-5.0, 3.0),
        bed(4.0),
        wall(6.5, 0.0),
    ];
    // Someone who stands on a bed has the camera on the floor above.
    let def = measured([-11.0, 11.0, -9.0, 9.0], json!([[-1, -0.5], [0, 2.1]]));
    let plan = plan(&meshes, &def);
    let floors = |x: f64| [0, 1].map(|n| drawn(&plan[n].walls, x, 3.0));
    assert_eq!(floors(-3.25), [true, false], "below the gallery");
    assert_eq!(floors(-4.75), [false, true], "on the gallery");
    assert_eq!(floors(6.75), [true, false], "in the hall");
}

#[test]
fn a_truck_in_a_hall_is_a_part_of_the_room() {
    let garage = |z: f64| house([12.0, 18.0, 0.0, 3.0, z, z + 4.0]);
    let meshes = [
        floor(0.0, -40.0, 40.0, -40.0, 40.0),
        house([-20.0, 0.0, 0.0, 6.0, -12.0, 12.0]),
        cuboid([-12.0, -4.0, 0.0, 3.0, -2.0, 1.0]),
        // It leaves too little of a garage for a room, as one does not get
        // behind it.
        garage(-8.0),
        cuboid([14.1, 16.1, 0.0, 1.6, -7.8, -4.2]),
        // One outside is not in a room, even if it leans on a wall.
        cuboid([20.0, 28.0, 0.0, 3.0, 4.0, 7.0]),
        cuboid([0.0, 2.4, 0.0, 3.0, 4.0, 10.0]),
    ];
    let plan = &plan(&meshes, &def())[0];
    let places = [
        (-8.0, -0.5, true),
        (15.0, -6.5, true),
        (24.0, 5.5, false),
        (1.2, 7.0, false),
    ];
    for (x, z, room) in places {
        assert_eq!(inside(&plan.indoors, x, z), room, "{x}");
        assert!(inside(&plan.things, x, z), "{x}");
    }
}

#[test]
fn a_shut_hut_is_a_building_and_a_container_is_a_thing() {
    let shut = |x: f64, right: f64| {
        let door = cuboid([x, x + 0.2, 0.0, 2.1, -0.6, 0.6]);
        [house([x, right, 0.0, 3.0, -3.0, 3.0]), door].concat()
    };
    let podium = cuboid([14.0, 20.0, 0.0, 1.2, -3.0, 3.0]);
    let floor = ground(vec![shut(-20.0, -14.0), shut(5.0, 8.0), podium]);
    for (x, hut) in [(-17.0, true), (6.5, false), (17.0, false)] {
        assert_eq!(inside(&floor.solid, x, 0.0), hut, "{x}");
        assert_eq!(inside(&floor.things, x, 0.0), !hut, "{x}");
        assert!(!inside(&floor.indoors, x, 0.0), "{x}");
    }
}

#[test]
fn a_shut_room_in_a_cellar_is_no_thing() {
    let shut = |x: f64| {
        let door = cuboid([x, x + 0.2, -4.0, -1.9, -0.6, 0.6]);
        [house([x, x + 6.0, -4.0, -1.0, -3.0, 3.0]), door].concat()
    };
    // A vat is as hollow, but has no ceiling.
    let mut vat = shut(20.0);
    vat.drain(6 * 12..7 * 12);
    vat.extend(floor(-3.9, 20.0, 26.0, -3.0, 3.0));
    let cellar = plan(
        &[
            around([-10.0, 0.0, -2.0, 2.0]),
            ramp([-10.0, 0.0, -2.0, 2.0], 0.0, -4.0),
            floor(-4.0, 0.0, 30.0, -10.0, 10.0),
            shut(4.0),
            cuboid([12.0, 18.0, -4.0, -1.0, -3.0, 3.0]),
            vat,
        ],
        &json!({"bounds":[[40,-40],[-40,40]],"layers":[{"extents":[{"height":[-9,-1]}]}]}),
    )
    .remove(0);
    for (x, room) in [(7.0, true), (15.0, false), (23.0, false)] {
        assert_eq!(inside(&cellar.things, x, 0.0), !room, "{x}");
        assert!(!inside(&cellar.solid, x, 0.0), "{x}");
    }
    assert!(inside(&cellar.indoors, 7.0, 0.0) && drawn(&cellar.walls, 10.0, 0.0));
}

#[test]
fn one_gets_through_a_low_door_but_does_not_crawl() {
    // The floor is higher than the ground, so that the door is low.
    let raised = |x: f64, floor: f64| {
        let slab = cuboid([x, x + 8.0, -1.0, floor, -4.0, 4.0]);
        [house([x, x + 8.0, 0.0, 4.0, -4.0, 4.0]), slab].concat()
    };
    let floor = ground(vec![raised(5.2, 0.4), raised(-14.8, 0.8)]);
    for (x, room) in [(9.0, true), (-11.0, false)] {
        assert_eq!(inside(&floor.indoors, x, 0.0), room, "{x}");
        assert_eq!(inside(&floor.solid, x, 0.0), !room, "{x}");
    }
}

#[test]
fn a_room_goes_on_below_the_roof_in_front_of_it() {
    // A shed without a front wall.
    let shed = [
        [0.0, 0.2, 0.0, 3.0, -3.0, 3.0],
        [0.0, 6.0, 0.0, 3.0, -3.0, -2.8],
        [0.0, 6.0, 0.0, 3.0, 2.8, 3.0],
        [0.0, 8.2, 3.0, 3.2, -3.0, 3.0],
    ];
    let floor = ground(vec![shed.into_iter().flat_map(cuboid).collect()]);
    for (x, room) in [(3.0, true), (6.8, true), (7.7, false)] {
        assert_eq!(inside(&floor.indoors, x, 0.0), room, "{x}");
    }
}

#[test]
fn a_hall_upstairs_can_slope_but_is_no_ramp() {
    let hall = [
        house([-10.0, 0.0, 4.0, 9.0, -5.0, 5.0]),
        floor(4.0, -10.0, -7.0, -5.0, 5.0),
        ramp([-7.0, 0.0, -5.0, 5.0], 4.0, 5.4),
    ];
    let meshes = [
        floor(0.0, -40.0, 40.0, -40.0, 40.0),
        hall.concat(),
        steps([-18.0, -10.0, -1.0, 1.0], 0.0, 4.0),
        house([10.0, 20.0, 0.0, 9.0, -5.0, 5.0]),
        ramp([10.0, 20.0, -5.0, 5.0], 0.0, 7.0),
    ];
    let floors = plan(&meshes, &def());
    for (x, room) in [(-8.5, true), (-3.0, true), (17.0, false)] {
        assert_eq!(inside(&floors[1].indoors, x, 0.0), room, "{x}");
    }
}

#[test]
fn a_hall_upstairs_is_dark_without_a_way_in() {
    let upstairs =
        |x0: f64, x1: f64, z0: f64, z1: f64, high: f64| cuboid([x0, x1, 3.0, 3.0 + high, z0, z1]);
    let mut meshes = vec![
        floor(0.0, -40.0, 40.0, -40.0, 40.0),
        house([-20.0, 20.0, 0.0, 6.0, -10.0, 10.0]),
        steps([-18.0, -9.0, -9.0, -6.0], 0.0, 3.0),
        [
            floor(3.0, -9.0, 20.0, -10.0, -5.8),
            floor(3.0, -20.0, 20.0, -5.8, 10.0),
        ]
        .concat(),
        // Two walls that do not quite meet.
        upstairs(0.0, 0.2, -10.0, 3.9, 3.0),
        upstairs(0.0, 0.2, 4.1, 6.15, 3.0),
        upstairs(0.0, 0.2, 6.35, 10.0, 3.0),
        // A room with a low doorway and a shut door, one behind a railing and a
        // small one.
        [
            upstairs(-20.0, -14.0, 2.0, 2.4, 3.0),
            upstairs(-13.0, -6.0, 2.0, 2.4, 3.0),
            upstairs(-6.0, -5.8, 2.0, 10.0, 3.0),
            cuboid([-14.0, -13.0, 4.7, 6.0, 2.0, 2.4]),
        ]
        .concat(),
        upstairs(-14.0, -13.0, 2.05, 2.1, 2.0),
        upstairs(-5.8, 0.0, 2.0, 2.1, 1.2),
        [
            upstairs(-3.0, 0.0, 6.6, 6.8, 3.0),
            upstairs(-3.0, -2.8, 6.6, 10.0, 3.0),
        ]
        .concat(),
        // One could stand in this cabinet.
        upstairs(-19.0, -14.0, 5.0, 8.0, 2.0),
    ];
    let check = |meshes: &[Vec<Tri>]| {
        let upper = plan(meshes, &def()).swap_remove(1);
        for (x, z, room) in [
            (10.0, 0.0, false),
            (-10.0, 0.0, true),
            (-8.0, 6.0, true),
            (-4.0, 4.0, true),
            (-1.5, 8.5, true),
        ] {
            assert_eq!(inside(&upper.indoors, x, z), room, "{x} {z}");
            assert_eq!(inside(&upper.solid, x, z), !room, "{x} {z}");
        }
        assert!(inside(&upper.things, -16.5, 6.5) && !inside(&upper.solid, -16.5, 6.5));
    };
    check(&meshes);
    // The same below one roof, where no ground is open.
    meshes.push(cuboid([-40.0, 40.0, 9.0, 9.2, -40.0, 40.0]));
    check(&meshes);
}

#[test]
fn a_closed_hall_stays_dark_with_a_post_or_a_gap() {
    let walls = |[left, right]: [f64; 2], back: f64, front: f64| {
        [
            cuboid([left, left + 0.2, 0.0, 3.0, back, front]),
            cuboid([right - 0.2, right, 0.0, 3.0, back, front]),
            cuboid([left, right, 0.0, 3.0, back, back + 0.2]),
        ]
        .concat()
    };
    let front = |left: f64, right: f64, z: f64| cuboid([left, right, 0.0, 3.0, z - 0.2, z]);
    // The roof leaves a corner open.
    let roof = |[left, right]: [f64; 2], back: f64, front: f64| {
        [
            floor(3.0, left, right - 1.0, back, front),
            floor(3.0, right - 1.0, right, back + 1.0, front),
        ]
        .concat()
    };
    let map = ground(vec![
        // A post stands in the corner of this hall.
        walls([-30.0, -10.0], -10.0, 10.0),
        front(-30.0, -10.9, 10.0),
        cuboid([-11.0, -10.2, 0.0, 3.0, 9.4, 10.1]),
        floor(3.0, -30.0, -10.0, -10.0, 10.0),
        walls([0.0, 20.0], -10.0, 10.0),
        front(0.0, 20.0, 10.0),
        roof([0.0, 20.0], -10.0, 10.0),
        // A large part of this tank is open.
        walls([0.0, 4.0], 20.0, 25.0),
        front(0.0, 4.0, 25.0),
        roof([0.0, 4.0], 20.0, 25.0),
        // The door of this house is shut.
        house([-20.0, -10.0, 0.0, 3.0, 20.05, 30.05]),
        cuboid([-19.92, -19.88, 0.05, 2.05, 24.55, 25.6]),
    ]);
    for (x, z, room) in [
        (-20.0, 0.0, false),
        (10.0, 0.0, false),
        (2.0, 23.0, true),
        (-15.0, 25.0, true),
    ] {
        assert_eq!(inside(&map.indoors, x, z), room, "{x} {z}");
        assert_eq!(inside(&map.solid, x, z), !room, "{x} {z}");
    }
}

#[test]
fn nooks_behind_panels_are_a_part_of_the_room() {
    let mut meshes = vec![house([-9.0, 9.0, 0.0, 3.0, -5.0, 5.0])];
    for x in (-6..6).map(|n| f64::from(n) * 1.5) {
        meshes.push(cuboid([x + 0.05, x + 1.45, 0.0, 2.6, 3.48, 3.52]));
    }
    for x in [-6.0, -3.0, 0.0, 3.0, 6.0] {
        meshes.push(cuboid([x - 0.02, x + 0.02, 0.0, 2.6, 3.56, 4.76]));
    }
    let map = ground(meshes);
    for x in [-1.5, 1.5] {
        assert!(inside(&map.indoors, x, 4.25) && !inside(&map.solid, x, 4.25));
    }
}

#[test]
fn a_ship_has_open_decks_on_every_floor() {
    // The terrace of the yard, with a mast far above it.
    let mut def = measured([19.0, 31.0, -31.0, -19.0], json!([[-1, -0.5], [0, 2.9]]));
    let mut meshes = yard();
    meshes.push(cuboid([22.0, 28.0, 12.0, 13.0, -28.0, -22.0]));
    let upper = |def: &Value| plan(&meshes, def).swap_remove(1);
    let ship = upper(&def);
    assert!(inside(&ship.land, 25.0, -25.0) && !inside(&ship.indoors, 25.0, -25.0));
    assert!(!inside(&ship.land, 8.0, 3.0) && inside(&ship.indoors, 8.0, 3.0));
    // In a town this is the roof beside a storey.
    def["svgPath"] = "https://example.com/town.svg".into();
    assert!(!inside(&upper(&def).land, 25.0, -25.0));
}

#[test]
fn the_map_shows_the_floor_someone_stands_on() {
    // The catwalks of this map begin at -15, which is above all of these storeys.
    let meshes = [
        around([-38.0, -14.0, -38.0, -28.0]),
        floor(5.0, -38.0, -28.0, -38.0, -28.0),
        ramp([-28.0, -14.0, -38.0, -28.0], 5.0, 0.0),
        house([0.0, 16.0, 0.0, 6.0, 0.0, 10.0]),
        floor(3.4, 0.0, 4.0, 0.0, 10.0),
        floor(3.0, 4.0, 8.0, 0.0, 10.0),
        steps([8.0, 15.0, 1.0, 4.0], 3.0, 0.0),
        house([-36.0, -20.0, 0.0, 12.0, 20.0, 36.0]),
        floor(5.0, -36.0, -28.0, 20.0, 36.0),
        steps([-28.0, -21.0, 21.0, 24.0], 5.0, 0.0),
        floor(8.5, -36.0, -28.0, 30.0, 36.0),
        steps([-36.0, -30.0, 26.0, 28.0], 5.0, 8.5),
        floor(8.5, -30.0, -28.0, 26.0, 30.0),
    ];
    let lower = |p: Vertex| Vertex::new(p.pos.x, p.y - 21.0, p.pos.z);
    let meshes = meshes.map(|m| m.into_iter().map(|face| face.map(lower)).collect());
    let export = Fixture::new();
    export.export("end-of-line", &meshes);
    let (key, cache) = ("end-of-the-line", export.0.join("cache"));
    let store = DataStore::load(&cache, "en");
    assert!(update_plan(&export.0, &cache, store.def(key).unwrap()).unwrap());
    let bundle = store.map_bundle(key, "regular", "");
    let floor = |x: f64, y: f64, z: f64| {
        let mut view = MapView::default();
        view.resize(400.0, 400.0);
        let map = json!({"key":key,"detectedKey":key,"auto":true});
        let player = json!({"x":x,"y":y - 21.0,"z":z,"t":1});
        view.sync(&json!({"map":map,"bundle":bundle,"player":player}), 1);
        view.floor_name(view.camera().unwrap().floor).to_owned()
    };
    // The log has the height of the feet, give or take some centimetres, and a
    // screenshot that of the camera.
    for height in [-0.05, 1.6] {
        for (x, y, z, name) in [
            (6.0, 0.0, 5.0, "Ground"),
            (6.0, 3.0, 5.0, "Catwalks"),
            (2.0, 3.4, 5.0, "Catwalks"),
            (-32.0, 0.0, 33.0, "Ground"),
            (-32.0, 5.0, 33.0, "Catwalks"),
            (-32.0, 8.5, 33.0, "2nd Floor"),
            (-32.0, 5.0, 24.0, "Catwalks"),
            (-33.0, 5.0, -33.0, "Ground"),
        ] {
            assert_eq!(floor(x, y + height, z), name, "{y} {height}");
        }
    }
}

#[test]
fn a_map_is_drawn_again_only_after_a_new_export() {
    let f = Fixture::new();
    f.factory();
    let cache = f.0.join("cache");
    let file = cache.join("plans/factory.json");
    assert!(update_plan(&f.0, &cache, &def()).unwrap());
    let first = std::fs::read(&file).unwrap();
    assert!(!update_plan(&f.0, &cache, &def()).unwrap());
    let mut other = def();
    other["layers"][0]["extents"][0]["height"][0] = json!(5);
    assert!(update_plan(&f.0, &cache, &other).unwrap());
    assert!(update_plan(&f.0, &cache, &def()).unwrap());
    let mut other = def();
    other["buildings"] =
        json!([{"area": [[0, 0], [16, 0], [16, 10]], "floors": [[-1, 0], [0, 3]]}]);
    assert!(update_plan(&f.0, &cache, &other).unwrap());
    assert!(!update_plan(&f.0, &cache, &other).unwrap());
    assert!(update_plan(&f.0, &cache, &def()).unwrap());
    assert_eq!(std::fs::read(&file).unwrap(), first);
    std::thread::sleep(std::time::Duration::from_millis(20));
    f.factory();
    assert!(update_plan(&f.0, &cache, &def()).unwrap());
    let plan = std::fs::read_to_string(&file).unwrap();
    let version = |n: u32| format!(r#"{{"version":{n},"#);
    let old = plan.replace(&version(VERSION), &version(1));
    assert_ne!(old, plan);
    for broken in [&old, "{"] {
        std::fs::write(&file, broken).unwrap();
        assert!(update_plan(&f.0, &cache, &def()).unwrap());
    }
    let missing = json!({"key":"woods","bounds":[[40,-40],[-40,40]]});
    let error = update_plan(&f.0, &cache, &missing).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}

#[test]
fn the_export_has_its_own_name_for_end_of_the_line() {
    let export = Fixture::new();
    export.export("end-of-line", &[floor(0.0, -40.0, 40.0, -40.0, 40.0)]);
    let mut def = def();
    def["key"] = "end-of-the-line".into();
    assert!(update_plan(&export.0, &export.0.join("cache"), &def).unwrap());
}

#[test]
fn the_outline_of_a_turned_house_follows_its_walls() {
    let ground = ground(vec![turn(house([-8.0, 8.0, 0.0, 3.0, -5.0, 5.0]))]);
    let at = |x: f64, z: f64| {
        let (x, z) = turned(x, z);
        inside(&ground.indoors, x, z)
    };
    for n in 0..60 {
        let (x, z) = (-7.5 + f64::from(n) * 0.25, -4.5 + f64::from(n) * 0.15);
        for side in [-1.0, 1.0] {
            assert!(at(x, side * 4.7) && !at(x, side * 5.1), "{x} {side}");
            assert!(at(side * 7.7, z) && !at(side * 8.1, z), "{z} {side}");
        }
    }
}

#[test]
fn solid_things_are_filled() {
    let corner = |x: f64, z: f64| {
        let back = cuboid([10.0, 19.0, 0.0, 4.0, z, z + 0.4]);
        let side = cuboid([x, x + 0.4, 0.0, 4.0, -30.0, -21.0]);
        [back, side].concat()
    };
    let ground = ground(vec![
        turn(cuboid([10.0, 15.0, 0.0, 1.0, 10.0, 13.0])),
        // A thin fence, and sandbags with an open side.
        cuboid([-20.0, -14.0, 0.0, 2.0, 10.0, 10.1]),
        [
            [-20.0, -18.8, 0.0, 1.5, -10.0, -4.0],
            [-15.2, -14.0, 0.0, 1.5, -10.0, -4.0],
            [-18.8, -15.2, 0.0, 1.5, -5.2, -4.0],
        ]
        .into_iter()
        .flat_map(cuboid)
        .collect(),
        // A railway car, and a building with no room to stand in it.
        cuboid([22.0, 25.0, 1.2, 4.5, -30.0, -13.0]),
        corner(10.0, -30.0),
        corner(18.6, -21.4),
        [1.4, 2.7, 4.0]
            .into_iter()
            .flat_map(|y| floor(y, 10.0, 19.0, -30.0, -21.0))
            .collect(),
        // A screen on a table. Nobody stands on the table.
        cuboid([0.0, 6.0, 0.0, 0.8, -30.0, -26.0]),
        cuboid([0.0, 6.0, 0.0, 1.3, -28.0, -27.9]),
    ]);
    let (x, z) = turned(12.5, 11.5);
    assert!(inside(&ground.things, x, z));
    assert!(!inside(&ground.indoors, x, z) && !inside(&ground.solid, x, z));
    let (x, z) = turned(10.0, 11.5);
    assert!(drawn(&ground.things, x, z));
    assert!(!drawn(&ground.low, x, z), "its own lines are not needed");

    assert!(inside(&ground.things, 23.5, -21.0) && !inside(&ground.solid, 23.5, -21.0));
    assert!(inside(&ground.solid, 13.0, -27.0) && !inside(&ground.things, 13.0, -27.0));

    assert!(drawn(&ground.walls, -17.0, 10.05));
    for (x, z) in [(-17.0, 10.05), (-17.0, -8.0), (-19.4, -8.0)] {
        assert!(!inside(&ground.things, x, z), "{x} {z}");
    }
    assert!(drawn(&ground.low, -18.8, -8.0));
    assert!(drawn(&ground.low, 3.0, -27.95));
}

#[test]
fn a_wall_nobody_sees_shuts_a_house_but_is_not_drawn() {
    let disc = |n| {
        (
            f64::from(n) * 12.0 - 20.0,
            if n % 8 == 0 { 0.05 } else { 7.0 },
        )
    };
    let ground = ground(vec![
        // One is in front of a door and one is in a lake.
        house([-20.0, -10.0, 0.0, 3.0, -5.0, 5.0]),
        cuboid([-21.2, -19.9, -20.0, 30.0, -4.0, 4.0]),
        body(10.0, -20.0, 16, &(0..9).map(disc).collect::<Vec<_>>(), 0.0),
        // A spire is as tall.
        body(-10.0, 25.0, 8, &[(0.0, 2.0), (50.0, 0.1)], 0.0),
    ]);
    assert!(inside(&ground.solid, -15.0, 0.0) && !inside(&ground.indoors, -15.0, 0.0));
    for (x, z) in [(-20.6, 2.0), (10.0, -20.0)] {
        assert!(
            !inside(&ground.things, x, z) && !inside(&ground.solid, x, z),
            "{x}"
        );
    }
    for (x, z) in [(-21.2, 2.0), (17.0, -20.0)] {
        assert!(!drawn(&ground.walls, x, z), "{x}");
    }
    assert!(inside(&ground.things, -10.0, 25.0), "the spire");
}

#[test]
fn a_bus_with_an_open_door_is_a_room() {
    let ground = ground(vec![[
        house([-20.0, -8.0, 0.0, 3.2, -10.0, -7.0]),
        cuboid([-20.0, -19.0, 0.1, 0.3, -10.0, -7.0]),
        cuboid([-19.0, -18.0, 0.4, 0.6, -10.0, -7.0]),
        cuboid([-18.0, -8.0, 0.7, 0.9, -10.0, -7.0]),
    ]
    .concat()]);
    assert!(inside(&ground.indoors, -13.0, -8.5));
    assert!(!inside(&ground.things, -13.0, -8.5) && !inside(&ground.solid, -13.0, -8.5));
    assert!(drawn(&ground.walls, -13.0, -10.0));
}

#[test]
fn rooms_end_at_the_eaves_and_go_on_below_holes_and_around_furniture() {
    let hall = [-15.0, 15.0, 0.0, 4.0, -12.0, 12.0];
    let mut walls = house(hall);
    walls.truncate(6 * 12);
    let ground = ground(vec![
        walls,
        // A roof that is wider than the walls and has a hole.
        [
            floor(4.0, -15.8, -2.0, -12.8, 12.8),
            floor(4.0, 2.0, 15.8, -12.8, 12.8),
            floor(4.0, -2.0, 2.0, -12.8, -2.0),
            floor(4.0, -2.0, 2.0, 2.0, 12.8),
        ]
        .concat(),
        // A wardrobe up to the roof.
        cuboid([8.0, 10.0, 0.0, 4.0, 5.0, 8.0]),
    ]);
    assert!(inside(&ground.indoors, -10.0, 0.0));
    assert!(inside(&ground.indoors, 0.0, 0.0), "the hole");
    assert!(inside(&ground.indoors, 9.0, 6.5), "the wardrobe");
    for (x, z) in [(-15.5, 5.0), (15.5, 0.0), (0.0, -12.5), (0.0, 12.5)] {
        assert!(!inside(&ground.indoors, x, z), "below the eaves at {x} {z}");
    }
}

#[test]
fn a_wall_can_go_on_far_beyond_the_map() {
    // At its ends, half of two metres is less than a number can tell apart.
    let wall = [(-1e17, 0.0), (1e17, 0.0), (0.0, 3.0)];
    let ground = ground(vec![vec![wall.map(|(x, y)| Vertex::new(x, y, 0.0))]]);
    for x in [-39.0, 0.0, 39.0] {
        assert!(drawn(&ground.walls, x, 0.0), "{x}");
    }
}

#[test]
fn a_courtyard_is_no_room() {
    // Three wings around it and a gateway.
    let ground = ground(vec![
        house([-20.0, 20.0, 0.0, 4.0, -20.0, -8.0]),
        house([-20.0, 20.0, 0.0, 4.0, 8.0, 20.0]),
        house([8.0, 20.0, 0.0, 4.0, -7.8, 7.8]),
        floor(4.0, -20.0, -8.0, -8.0, 8.0),
        // The roofs reach over their walls.
        floor(4.0, -8.0, 8.0, -8.0, -6.5),
        floor(4.0, -8.0, 8.0, 6.5, 8.0),
        floor(4.0, 6.5, 8.0, -6.5, 6.5),
    ]);
    assert!(inside(&ground.indoors, -14.0, 0.0) && inside(&ground.indoors, 0.0, 14.0));
    assert!(!inside(&ground.indoors, 0.0, 0.0));
}

#[test]
fn a_large_hole_in_a_roof_is_open_ground() {
    let mut walls = house([-15.0, 15.0, 0.0, 4.0, -12.0, 12.0]);
    walls.truncate(6 * 12);
    // One hole has 38 square metres and the other 49.
    let roof = [
        floor(4.0, -15.0, 15.0, -12.0, -3.5),
        floor(4.0, -15.0, 15.0, 3.5, 12.0),
        floor(4.0, -15.0, -11.0, -3.5, 3.5),
        floor(4.0, -5.5, 4.0, -3.5, 3.5),
        floor(4.0, 11.0, 15.0, -3.5, 3.5),
    ];
    let ground = ground(vec![walls, roof.concat()]);
    assert!(inside(&ground.indoors, -8.0, 0.0));
    assert!(inside(&ground.indoors, 0.0, 0.0));
    assert!(!inside(&ground.indoors, 7.5, 0.0));
}

#[test]
fn not_everything_over_open_ground_makes_a_room() {
    let rubble = (0..400).flat_map(|n| {
        let (x, z) = (
            f64::from(n % 20) * 0.5 - 30.0,
            f64::from(n / 20) * 0.5 - 30.0,
        );
        cuboid([
            x,
            x + 0.5,
            0.0,
            0.1 + f64::from(n * 7 % 4) * 0.2,
            z,
            z + 0.5,
        ])
    });
    let ground = ground(vec![
        // A large box that can not be seen, and the same one over a house.
        cuboid([15.0, 35.0, 5.0, 15.0, -35.0, -15.0]),
        cuboid([15.0, 15.2, 0.0, 3.0, -35.0, -15.0]),
        cuboid([15.0, 35.0, 0.0, 3.0, -35.2, -35.0]),
        house([-30.0, -10.0, 0.0, 4.0, 10.0, 25.0]),
        cuboid([-30.0, -10.0, 4.2, 20.0, 10.0, 25.0]),
        // Cranes are far up. A narrow canopy is no room.
        floor(25.0, 0.0, 20.0, 5.0, 25.0),
        floor(3.0, -5.0, 15.0, -10.0, -6.9),
        // Neither is a wide one on posts, but a shed has a wall.
        floor(4.3, -14.0, 4.0, -36.0, -20.0),
        cuboid([-12.0, -11.5, 0.0, 4.3, -28.2, -27.8]),
        cuboid([1.5, 2.0, 0.0, 4.3, -28.2, -27.8]),
        floor(3.0, 0.0, 20.0, 28.0, 38.0),
        cuboid([0.0, 20.0, 0.0, 3.0, 37.8, 38.0]),
        // Rooms are level.
        rubble.collect(),
        floor(3.5, -30.0, -20.0, -30.0, -20.0),
        cuboid([-30.2, -30.0, 0.0, 3.5, -30.0, -20.0]),
        cuboid([-30.0, -20.0, 0.0, 3.5, -30.2, -30.0]),
    ]);
    let open = [
        (25.0, -25.0),
        (10.0, 15.0),
        (6.0, -8.4),
        (-5.0, -28.0),
        (-25.0, -25.0),
    ];
    for (x, z) in open {
        assert!(!inside(&ground.indoors, x, z), "{x} {z}");
        assert!(!inside(&ground.solid, x, z), "{x} {z}");
    }
    assert!(inside(&ground.indoors, -20.0, 18.0));
    assert!(inside(&ground.indoors, 10.0, 34.0), "the shed");
}

#[test]
fn what_is_not_level_is_a_house_only_with_walls_around_it() {
    let round = |x: f64, rings: &[(f64, f64)]| body(x, 22.0, 16, rings, 0.0);
    let slanted = |x: f64| round(x, &[(0.0, 6.0), (0.5, 0.1)]);
    let ground = ground(vec![
        // A tank, and a shelter with a wall that one can climb over.
        slanted(0.0),
        round(0.0, &[(0.0, 6.0), (4.0, 6.0), (4.2, 0.1)]),
        slanted(-20.0),
        round(-20.0, &[(0.0, 6.0), (1.2, 6.0)]),
        round(-20.0, &[(4.0, 6.0), (4.2, 0.1)]),
        // A house on a slope, with a door and low walls below its windows.
        ramp([0.0, 17.0, -32.0, -8.0], 0.0, 1.7),
        cuboid([4.0, 4.2, 0.0, 1.6, -28.0, -20.6]),
        cuboid([4.0, 4.2, 0.0, 1.6, -19.4, -12.0]),
        cuboid([7.8, 8.0, 0.0, 2.0, -28.0, -12.0]),
        cuboid([4.0, 8.0, 0.0, 4.0, -28.0, -27.8]),
        cuboid([4.0, 8.0, 0.0, 4.0, -12.2, -12.0]),
        cuboid([4.0, 8.0, 4.0, 4.2, -28.0, -12.0]),
    ]);
    assert!(inside(&ground.solid, 0.0, 22.0), "the tank");
    assert!(!inside(&ground.solid, -20.0, 22.0), "the shelter");
    assert!(inside(&ground.indoors, 6.0, -20.0), "the house");
}

#[test]
fn stairs_lead_down_to_a_room_without_a_door() {
    let plan = plan(
        &[
            floor(0.0, -40.0, 40.0, -40.0, 40.0),
            // The only door of this house is on the floor above.
            cuboid([0.0, 0.2, 0.0, 3.0, -20.0, -8.0]),
            cuboid([0.0, 0.2, 3.0, 6.0, -16.5, -8.0]),
            cuboid([15.8, 16.0, 0.0, 6.0, -20.0, -8.0]),
            cuboid([0.0, 16.0, 0.0, 6.0, -20.0, -19.8]),
            cuboid([0.0, 16.0, 0.0, 6.0, -8.2, -8.0]),
            cuboid([0.0, 16.0, 6.0, 6.2, -20.0, -8.0]),
            steps([-10.0, 0.0, -20.0, -16.5], 0.0, 3.0),
            floor(3.0, 0.0, 16.0, -20.0, -11.0),
            floor(3.0, 0.0, 6.0, -11.0, -8.0),
            // Two rooms below it, one of them with stairs.
            cuboid([5.0, 5.2, 0.0, 3.0, -20.0, -8.0]),
            ramp([6.0, 10.0, -9.2, -8.2], 3.0, 1.5),
            steps([10.0, 13.0, -9.2, -8.2], 1.5, 0.0),
        ],
        &def(),
    );
    assert!(inside(&plan[0].indoors, 10.0, -15.0) && !inside(&plan[0].solid, 10.0, -15.0));
    assert!(!inside(&plan[0].indoors, 2.5, -14.0) && inside(&plan[0].solid, 2.5, -14.0));
}

#[test]
fn a_shut_house_stays_closed_with_a_ramp_or_a_scaffold_in_it() {
    let mut walls = house([0.0, 16.0, 0.0, 6.0, -10.0, 10.0]);
    walls.truncate(6 * 12);
    let roof = [
        floor(6.0, 0.0, 16.0, -10.0, -8.0),
        floor(6.0, 0.0, 5.0, -8.0, -3.0),
        floor(6.0, 10.0, 16.0, -8.0, -3.0),
        floor(6.0, 0.0, 16.0, -3.0, 10.0),
    ];
    let ground = ground(vec![
        walls,
        cuboid([0.0, 0.2, 0.0, 2.1, -0.6, 0.6]),
        cuboid([0.0, 16.0, 0.0, 6.0, 2.0, 2.2]),
        ramp([0.2, 12.0, 2.2, 9.8], 0.0, 3.0),
        floor(3.0, 12.0, 16.0, 2.0, 10.0),
        // The scaffold is below a hole in the roof.
        roof.concat(),
        steps([6.0, 9.0, -8.0, -3.0], 1.5, 0.0),
        cuboid([5.0, 6.0, 1.9, 2.0, -8.0, -3.0]),
    ]);
    for z in [-5.0, 6.0] {
        assert!(inside(&ground.solid, 4.0, z) && !inside(&ground.indoors, 4.0, z));
    }
}

#[test]
fn the_space_below_a_ramp_is_no_closed_house() {
    let plan = plan(
        &[
            around([20.0, 30.0, -30.0, -20.0]),
            cuboid([0.0, 16.0, 0.0, 6.0, -8.0, 8.0]),
            // It leads to the roof of the house.
            ramp([-28.0, 0.0, -5.0, 5.0], 0.0, 6.0),
            cuboid([-20.0, 0.0, 0.0, 3.0, -5.2, -5.0]),
            cuboid([-20.0, 0.0, 0.0, 3.0, 5.0, 5.2]),
            // Nobody can stand on the steep roof of this hut.
            cuboid([20.0, 20.2, 0.0, 3.0, 20.0, 30.0]),
            cuboid([29.8, 30.0, 0.0, 3.0, 20.0, 30.0]),
            cuboid([20.0, 30.0, 0.0, 3.0, 20.0, 20.2]),
            cuboid([20.0, 30.0, 0.0, 3.0, 29.8, 30.0]),
            ramp([20.0, 25.0, 20.0, 30.0], 3.0, 11.0),
            ramp([25.0, 30.0, 20.0, 30.0], 11.0, 3.0),
            // This block has no floor.
            cuboid([20.0, 30.0, -1.0, 3.0, -30.0, -20.0]),
            ramp([10.0, 20.0, -30.0, -20.0], 0.0, 3.0),
        ],
        // By its height, most of the ramp belongs to the floor above.
        &json!({"bounds":[[40,-40],[-40,40]],"layers":[{"extents":[{"height":[4,20]}]}]}),
    );
    assert!(!inside(&plan[0].solid, -10.0, 0.0));
    assert!(inside(&plan[0].solid, 8.0, 0.0));
    assert!(inside(&plan[0].solid, 25.0, 25.0), "the hut");
    assert!(inside(&plan[0].solid, 25.0, -25.0), "the block");
}

#[test]
fn the_space_below_a_bridge_is_no_closed_house() {
    let meshes = [
        // A canal with a way down on the left.
        floor(0.0, -40.0, 40.0, -40.0, -3.0),
        floor(0.0, -40.0, 40.0, 3.0, 40.0),
        ramp([-40.0, -20.0, -3.0, 3.0], 0.0, -4.0),
        floor(-4.0, -20.0, 40.0, -3.0, 3.0),
        cuboid([-40.0, 40.0, -4.0, 0.0, -3.2, -3.0]),
        cuboid([-40.0, 40.0, -4.0, 0.0, 3.0, 3.2]),
        // A bridge, with a wall below each of its sides.
        cuboid([5.0, 9.0, 0.3, 1.0, -5.0, 5.0]),
        cuboid([5.0, 5.2, -4.0, 0.3, -3.0, 3.0]),
        cuboid([8.8, 9.0, -4.0, 0.3, -3.0, 3.0]),
        // One can also climb on this shut hut.
        house([10.0, 16.0, 0.0, 2.3, 20.0, 26.0]),
        cuboid([10.0, 10.2, 0.0, 2.1, 22.4, 23.6]),
        steps([16.0, 20.0, 21.0, 25.0], 2.5, 0.0),
    ];
    let def = json!({"bounds":[[40,-40],[-40,40]]});
    let ground = &plan(&meshes, &def)[0];
    assert!(!inside(&ground.solid, 7.0, 0.0), "the bridge");
    assert!(inside(&ground.solid, 13.0, 23.0), "the hut");
}

#[test]
fn the_ground_floor_is_below_roofs_one_can_climb_on_and_above_crawl_spaces() {
    let ground = ground(vec![
        // A bank beside a house, 0.8 m lower than its roof.
        house([-20.0, 0.0, 0.0, 3.0, -10.0, 4.0]),
        cuboid([-20.0, 0.0, 0.0, 2.4, 4.0, 30.0]),
        steps([0.0, 8.0, 4.0, 30.0], 2.4, 0.0),
        // A house on posts, with a ramp and a crate.
        house([12.0, 24.0, 1.7, 5.0, 4.0, 30.0]),
        cuboid([12.0, 24.0, 1.5, 1.7, 4.0, 30.0]),
        steps([24.0, 32.0, 4.0, 30.0], 1.7, 0.0),
        cuboid([16.0, 19.0, 1.7, 3.1, 10.0, 13.0]),
        // A hut with a ramp to its roof.
        house([-20.0, -14.0, 0.0, 2.2, -30.0, -24.0]),
        floor(2.5, -20.0, -14.0, -30.0, -24.0),
        steps([-14.0, -6.0, -28.0, -25.0], 2.5, 0.0),
    ]);
    assert!(inside(&ground.indoors, -10.0, -3.0));
    assert!(inside(&ground.indoors, -17.0, -27.0), "the hut");
    assert!(drawn(&ground.walls, 0.0, -3.0));
    assert!(inside(&ground.things, 17.5, 11.5), "the crate");
}

#[test]
fn the_ground_floor_goes_on_where_it_rises_into_the_next() {
    // Two terraces with a step between them. The higher one has the height of
    // the floor above.
    let meshes = [
        floor(0.0, -40.0, 40.0, -40.0, 40.0),
        house([30.0, 39.0, 0.0, 3.0, 30.0, 39.0]),
        (1..7)
            .flat_map(|n| {
                let n = f64::from(n);
                cuboid([-20.0 + n, 20.0, 0.0, n * 0.4, -20.0, 20.0])
            })
            .collect(),
        cuboid([-5.0, 5.0, 2.4, 5.0, 0.0, 0.1]),
    ];
    let def = json!({"bounds":[[40,-40],[-40,40]],"layers":[{"extents":[{"height":[3.5,8]}]}]});
    let plan = plan(&meshes, &def);
    assert!(drawn(&plan[0].walls, 0.0, 0.05));
}

#[test]
fn without_a_drawing_the_ground_goes_on_where_no_layer_fits() {
    // A tunnel that rises out of the range of the ground, far from the floor
    // above.
    let meshes = [
        floor(0.0, -40.0, 10.0, -40.0, 40.0),
        ramp([10.0, 40.0, -5.0, 5.0], 0.0, 4.5),
        house([-20.0, -10.0, 0.0, 3.0, -5.0, 5.0]),
    ];
    let def = json!({"bounds":[[40,-40],[-40,40]],"heightRange":[-1,3],"layers":[
        {"extents":[{"height":[3,100],"bounds":[[[-40,-40],[0,40]]]}]}]});
    assert!(inside(&plan(&meshes, &def)[0].land, 37.0, 0.0));
}

#[test]
fn one_jumps_into_a_pool_but_not_into_a_pit() {
    for (deep, way) in [(1.36, true), (2.0, false)] {
        let meshes = [
            around([-10.0, 10.0, -5.0, 5.0]),
            floor(-deep, -10.0, 10.0, -5.0, 5.0),
            house([20.0, 30.0, 0.0, 3.0, 20.0, 30.0]),
        ];
        let def = json!({"bounds":[[40,-40],[-40,40]]});
        let land = &plan(&meshes, &def)[0].land;
        assert_eq!(inside(land, 0.0, 0.0), way, "{deep}");
    }
}

#[test]
fn a_house_on_a_slope_shows_one_of_its_floors() {
    // A house with a way in on the left of its lower and on the right of its
    // upper floor, and one wall on each of them.
    let house = |left: f64, back: f64| -> Vec<Tri> {
        let mut house = house([left, 10.0, 0.0, 6.2, back, back + 10.0]);
        house.drain(3 * 12..4 * 12);
        house.extend(floor(3.0, left, 10.0, back, back + 10.0));
        house.extend(cuboid([
            left + 3.0,
            left + 3.25,
            0.0,
            2.9,
            back,
            back + 8.0,
        ]));
        house.extend(cuboid([
            left + 5.0,
            left + 5.25,
            3.0,
            6.0,
            back,
            back + 8.0,
        ]));
        house
    };
    let plan = plan(
        &[
            floor(0.0, -40.0, 40.0, -40.0, 40.0),
            cuboid([10.0, 40.0, -1.0, 3.0, -40.0, 25.0]),
            steps([-2.0, 10.0, -40.0, -30.0], 0.0, 3.0),
            house(-10.0, -10.0),
            // The way to the upper floor is long from here.
            house(-38.0, 5.0),
            house(-10.0, -25.0),
        ],
        // The drawing of the last one has a floor above.
        &json!({"bounds":[[40,-40],[-40,40]],"layers":[
            {"extents":[{"height":[4,8],"bounds":[[[-10,-25],[10,-15]]]}]}]}),
    );
    let shown = |left: f64, back: f64| {
        let [lower, upper] = [3.25, 5.25].map(|x| drawn(&plan[0].walls, left + x, back + 3.0));
        [lower, upper]
    };
    assert_eq!(shown(-10.0, -10.0), [false, true]);
    assert_eq!(shown(-38.0, 5.0), [true, false]);
    assert_eq!(shown(-10.0, -25.0), [true, false]);
}

#[test]
fn the_underside_of_a_box_is_no_floor() {
    let plan = plan(
        &[
            floor(0.0, -40.0, 40.0, -40.0, 40.0),
            house([-20.0, 20.0, 0.0, 12.0, -20.0, 20.0]),
            // A walkway, with stairs that are as steep as they get.
            cuboid([-19.0, -4.5, 4.8, 5.0, -18.0, 18.0]),
            ramp([-4.5, 0.0, -18.0, -15.0], 5.0, 0.0),
            // A box that can not be seen, over the rest of the hall.
            cuboid([-4.5, 19.0, 5.6, 11.0, -14.0, 18.0]),
            // Nobody climbs this slope.
            cuboid([12.0, 19.0, 4.8, 5.0, -18.0, -14.0]),
            ramp([8.5, 12.0, -18.0, -14.0], 0.0, 5.0),
        ],
        &json!({"bounds":[[40,-40],[-40,40]],"layers":[{"extents":[{"height":[6,20]}]}]}),
    );
    assert!(inside(&plan[1].indoors, -12.0, 0.0), "the walkway");
    assert!(!inside(&plan[1].indoors, 8.0, 0.0));
    assert!(!inside(&plan[1].indoors, 15.0, -16.0));
    assert!(inside(&plan[0].indoors, 8.0, 0.0), "the hall");
}

#[test]
fn a_storey_without_a_floor_of_its_own_is_shown_on_the_next() {
    let wall = |x: f64, y: f64| cuboid([x, x + 0.25, y, y + 2.5, 1.0, 6.0]);
    let plan = plan(
        &[
            floor(0.0, -40.0, 40.0, -40.0, 40.0),
            house([-10.0, 10.0, 0.0, 6.0, -8.0, 8.0]),
            // The stairs are behind the door.
            steps([-9.0, -1.0, -1.5, 1.5], 0.0, 3.0),
            [
                floor(3.0, -1.0, 10.0, -8.0, 8.0),
                floor(3.0, -10.0, -1.0, -8.0, -1.5),
                floor(3.0, -10.0, -1.0, 1.5, 8.0),
            ]
            .concat(),
            wall(4.0, 0.0),
            wall(7.0, 3.0),
            // One can jump from a bank on the roof of this hut.
            house([20.0, 30.0, 0.0, 2.5, -30.0, -20.0]),
            steps([30.0, 38.0, -30.0, -20.0], 1.9, 0.0),
        ],
        // By their height, both storeys belong to the ground.
        &json!({"bounds":[[40,-40],[-40,40]],"layers":[{"extents":[{"height":[6,20]}]}]}),
    );
    for (floor, x) in [(&plan[0], 4.25), (&plan[1], 7.25)] {
        assert!(drawn(&floor.walls, x, 3.0));
        assert!(!drawn(&floor.walls, 11.5 - x, 3.0));
        assert!(inside(&floor.indoors, 2.0, 3.0));
    }
    assert!(!inside(&plan[1].indoors, 25.0, -25.0), "the roof");
}

#[test]
fn an_atrium_is_not_filled_with_the_storey_below() {
    let railing = |x: f64| cuboid([x, x + 0.25, 6.0, 7.0, -5.0, 1.0]);
    let plan = plan(
        &[
            floor(0.0, -40.0, 40.0, -40.0, 40.0),
            house([-10.0, 10.0, 0.0, 9.0, -8.0, 8.0]),
            steps([-9.0, -1.0, -1.5, 1.5], 0.0, 3.0),
            [
                floor(3.0, -1.0, 10.0, -8.0, 8.0),
                floor(3.0, -10.0, -1.0, -8.0, -1.5),
                floor(3.0, -10.0, -1.0, 1.5, 8.0),
            ]
            .concat(),
            steps([-9.0, -1.0, 5.5, 7.5], 3.0, 6.0),
            [
                floor(6.0, -10.0, 10.0, -8.0, -5.0),
                floor(6.0, -10.0, 2.0, -5.0, 1.0),
                floor(6.0, 8.0, 10.0, -5.0, 1.0),
                floor(6.0, -10.0, 10.0, 1.0, 5.5),
                floor(6.0, -1.0, 10.0, 5.5, 8.0),
            ]
            .concat(),
            railing(1.75),
            railing(8.0),
        ],
        // By its height, the storey at 3 m belongs to the ground.
        &json!({"bounds":[[40,-40],[-40,40]],"layers":[{"extents":[{"height":[6,20]}]}]}),
    );
    assert!(inside(&plan[1].indoors, 0.0, 3.0) && !inside(&plan[1].indoors, 5.0, -2.0));
    for x in [2.0, 8.0] {
        assert!(drawn(&plan[1].low, x, -2.0), "{x}");
    }
}

#[test]
fn the_ground_floor_goes_on_below_a_gallery() {
    let wall = |x: f64, y: f64| cuboid([x, x + 0.25, y, y + 2.5, 1.0, 6.0]);
    let plan = plan(
        &[
            floor(0.0, -40.0, 40.0, -40.0, 40.0),
            house([-10.0, 10.0, 0.0, 8.0, -8.0, 8.0]),
            floor(3.5, 2.0, 10.0, -8.0, 8.0),
            steps([-7.0, 2.0, -7.0, -4.0], 0.0, 3.5),
            wall(4.0, 0.0),
            wall(7.0, 3.5),
        ],
        // By their height, the hall belongs to the floor above and the gallery
        // to the ground.
        &json!({"bounds":[[40,-40],[-40,40]],"layers":[
            {"extents":[{"height":[1,4],"bounds":[[[-10,-8],[10,8]]]}]}]}),
    );
    assert!(drawn(&plan[0].walls, 4.25, 3.0));
    assert!(!drawn(&plan[0].walls, 7.25, 3.0));
    assert!(inside(&plan[0].indoors, 8.5, 3.0));
}

#[test]
fn a_storey_over_a_garage_is_not_the_ground_floor() {
    let meshes = [
        around([-10.0, 22.0, -8.0, 8.0]),
        // The garage is not below all of the house.
        ramp([10.0, 22.0, -4.0, 4.0], -4.0, 0.0),
        floor(-4.0, -8.0, 10.0, -8.0, 8.0),
        house([-10.0, 10.0, 5.0, 9.0, -8.0, 8.0]),
        floor(5.0, -10.0, 10.0, -8.0, 8.0),
        cuboid([4.0, 4.25, 5.0, 7.5, -2.0, 2.0]),
        // The first step needs a jump.
        steps([-26.0, -10.0, -3.0, 3.0], 0.8, 5.0),
    ];
    let wall = |buildings: Value| {
        let garage = json!({"height":[-9,0],"bounds":[[[-10,-8],[22,8]]]});
        let def = json!({"bounds":[[40,-40],[-40,40]],"layers":[{"extents":[garage]}],
            "buildings":buildings});
        drawn(&plan(&meshes, &def)[0].walls, 4.25, 0.0)
    };
    assert!(!wall(Value::Null));
    let house = json!([[-10, -8], [10, -8], [10, 8], [-10, 8]]);
    assert!(
        wall(json!([{"area": house, "floors": [[0, -4.1], [-1, 4.9]]}])),
        "unless it is measured"
    );
}

#[test]
fn the_ground_floor_goes_on_by_the_easiest_way() {
    // By their height, the hall and the cellar below it belong to other floors.
    // There are steps to both, but those to the cellar are indoors.
    let plan = plan(
        &[
            around([-9.0, 8.0, -5.0, 5.0]),
            ramp([-9.0, -5.0, -5.0, 5.0], 0.0, 1.3),
            floor(1.3, -5.0, 5.0, -5.0, 5.0),
            ramp([5.0, 8.0, -5.0, 5.0], -0.55, 0.0),
            floor(-0.55, -5.0, 5.0, -5.0, 5.0),
            floor(4.5, -5.0, 8.0, -5.0, 5.0),
            cuboid([1.0, 1.25, 1.3, 3.8, -3.0, 4.0]),
        ],
        &json!({"bounds":[[40,-40],[-40,40]],"layers":[
            {"extents":[{"height":[2,5],"bounds":[[[-5,-5],[5,5]]]}]},
            {"extents":[{"height":[-5,1.2],"bounds":[[[-5,-5],[5,5]]]}]}]}),
    );
    assert_eq!(plan[0].layer, None);
    for z in [-2.0, -1.0, 0.0, 1.0, 2.0, 3.0] {
        assert!(drawn(&plan[0].walls, 1.25, z), "{z}");
    }
}

#[test]
fn a_bridge_goes_on_below_walls_and_vehicles() {
    let slab = |x0: f64, x1: f64, z0: f64, z1: f64| cuboid([x0, x1, 2.7, 3.0, z0, z1]);
    let ground = ground(vec![
        slab(-15.0, 15.0, -10.0, 10.0),
        steps([15.0, 27.0, -10.0, 10.0], 3.0, 0.0),
        // There is no room to stand on the bridge inside a wall or a bus.
        cuboid([9.2, 9.45, 3.0, 4.5, -10.0, 6.0]),
        cuboid([9.2, 9.45, 3.0, 6.0, -10.0, 6.0]),
        cuboid([-8.0, 2.0, 3.4, 3.8, -5.0, -2.0]),
        cuboid([-8.0, 2.0, 3.8, 6.2, -5.0, -2.0]),
        // Walls on the ground in a large hole, and on a low stage beside it.
        slab(-15.0, -12.0, 10.0, 22.0),
        slab(-2.0, 1.0, 10.0, 22.0),
        slab(-15.0, 1.0, 22.0, 25.0),
        cuboid([-8.0, -7.75, 0.0, 2.5, 13.0, 19.0]),
        cuboid([2.0, 7.0, 0.0, 0.58, 10.0, 15.0]),
        cuboid([4.0, 4.25, 1.0, 2.9, 11.0, 14.0]),
    ]);
    assert!(drawn(&ground.walls, 9.45, 0.0));
    assert!(inside(&ground.things, -3.0, -3.5));
    assert!(drawn(&ground.walls, -7.75, 16.0), "in the hole");
    assert!(drawn(&ground.walls, 4.25, 12.0), "on the stage");
}

#[test]
fn the_floor_above_does_not_show_through_crates() {
    // Small ones beside a large one.
    let crates = (0..16).flat_map(|n| {
        let (x, z) = (f64::from(n % 4) - 8.0, f64::from(n / 4) - 4.0);
        cuboid([x, x + 0.5, 0.0, 1.5, z, z + 0.5])
    });
    let ground = ground(vec![
        house([-10.0, 10.0, 0.0, 6.0, -10.0, 10.0]),
        steps([-2.0, 9.0, -9.0, -6.0], 0.0, 3.0),
        floor(3.0, -10.0, 10.0, -6.0, 10.0),
        crates.collect(),
        cuboid([-9.0, -1.0, 0.0, 1.5, 0.0, 7.0]),
        cuboid([-6.4, -6.2, 0.0, 2.9, -5.0, -0.1]),
        // One can jump over the crate in the door to this room.
        cuboid([2.0, 2.2, 0.0, 2.9, -6.0, 5.0]),
        cuboid([2.0, 2.2, 0.0, 2.9, 6.0, 10.0]),
        cuboid([2.0, 10.0, 0.0, 2.9, -6.0, -5.8]),
        cuboid([1.4, 2.8, 0.0, 0.85, 5.0, 6.0]),
    ]);
    assert!(drawn(&ground.walls, -6.2, -2.3));
    assert!(inside(&ground.indoors, -6.3, -2.3));
    assert!(inside(&ground.indoors, 6.0, 2.0));
    assert!(!inside(&ground.solid, 6.0, 2.0));
}

#[test]
fn a_way_through_a_rock_is_shown() {
    let rings = [(2.5, 8.0), (4.0, 7.0), (6.5, 0.1)];
    let ground = ground(vec![
        body(0.0, 0.0, 9, &rings, 0.12),
        // One can also walk on the rock from a bank.
        cuboid([7.0, 40.0, -1.0, 4.0, -40.0, 10.0]),
        steps([-13.0, 7.0, -40.0, -30.0], 0.0, 4.0),
        cuboid([0.0, 0.25, 0.0, 2.4, -4.0, 4.0]),
    ]);
    assert!(inside(&ground.rocks, -3.0, 0.0));
    assert!(drawn(&ground.walls, 0.25, 0.0));
}

#[test]
fn a_catwalk_with_beams_is_part_of_its_floor() {
    let stairs = (0..30).flat_map(|n| {
        let n = f64::from(n);
        cuboid([n * 0.5, n * 0.5 + 0.5, 0.0, 5.0 - n / 6.0, -20.0, -16.0])
    });
    let mut machine = cuboid([-18.0, -15.0, 2.0, 5.95, -8.0, -5.0]);
    // It has no bottom.
    machine.drain(8..10);
    let plan = plan(
        &[
            floor(0.0, -40.0, 40.0, -40.0, 40.0),
            house([-20.0, 20.0, 0.0, 9.0, -20.0, 20.0]),
            floor(5.0, -20.0, 0.0, -20.0, -8.0),
            stairs.collect(),
            // The step to it needs a jump.
            [
                cuboid([-10.0, -9.4, 5.7, 5.9, -8.0, 10.0]),
                cuboid([-8.6, -8.0, 5.7, 5.9, -8.0, 10.0]),
            ]
            .concat(),
            cuboid([-9.4, -8.6, 5.0, 5.9, -8.0, 0.0]),
            cuboid([-9.4, -8.6, 5.0, 5.9, 0.0, 10.0]),
            machine,
            // A screen on a table. Nobody stands on the table.
            floor(5.9, -14.0, -6.0, -15.0, -12.5),
            cuboid([-13.0, -7.0, 5.0, 6.3, -13.8, -13.7]),
        ],
        &json!({"bounds":[[40,-40],[-40,40]],"layers":[{"extents":[{"height":[6,20]}]}]}),
    );
    let upper = &plan[1];
    assert!(inside(&upper.indoors, -18.0, -12.0));
    assert!(inside(&upper.indoors, -9.0, 4.0));
    assert!(!inside(&upper.indoors, -4.0, 4.0));
    assert!(inside(&upper.things, -16.5, -6.5), "the machine");
    assert!(!inside(&upper.indoors, -16.5, -6.5));
    assert!(drawn(&upper.low, -10.0, -13.75), "the screen");
}

#[test]
fn stairs_are_solid_on_no_floor() {
    // One mesh from a floor to the next, with thick walls around it.
    let stairs = |x: f64, bottom: f64, top: f64| -> Vec<Tri> {
        let steps = (0..18).map(f64::from).flat_map(|n| {
            let (x, y) = (x + n * 0.5, bottom + 3.0 - n / 6.0);
            cuboid([x, x + 0.5, bottom, y, 7.0, 9.6])
        });
        let walls = [
            [x, x + 10.0, bottom, top, 6.0, 7.0],
            [x, x + 10.0, bottom, top, 9.6, 10.6],
            [x + 9.0, x + 10.0, bottom + 2.1, top, 7.0, 9.6],
        ];
        steps.chain(walls.into_iter().flat_map(cuboid)).collect()
    };
    // A floor with a hole for the stairs.
    let around = |x: f64, y: f64, [left, right, back, front]: [f64; 4]| -> Vec<Tri> {
        let parts = [
            floor(y, left, right, back, 6.0),
            floor(y, left, right, 10.6, front),
            floor(y, left, x, 6.0, 10.6),
            floor(y, x + 10.0, right, 6.0, 10.6),
        ];
        parts.concat()
    };
    let plan = plan(
        &[
            around(-20.0, 0.0, [-40.0, 40.0, -40.0, 40.0]),
            // To the cellar, and to the floor above.
            floor(-3.0, -30.0, -5.0, 0.0, 14.0),
            stairs(-20.0, -3.0, 0.0),
            house([0.0, 20.0, 0.0, 6.0, 0.0, 14.0]),
            around(6.0, 3.0, [0.0, 20.0, 0.0, 14.0]),
            stairs(6.0, 0.0, 4.5),
        ],
        &json!({"bounds":[[40,-40],[-40,40]],"layers":[
            {"extents":[{"height":[4.5,8]}]},{"extents":[{"height":[-9,-1]}]}]}),
    );
    let layers: Vec<_> = plan.iter().map(|f| f.layer).collect();
    assert_eq!(layers, [None, Some(0), Some(1)]);
    for floor in &plan {
        assert!(!inside(&floor.things, 11.0, 8.0), "{:?}", floor.layer);
        assert!(!inside(&floor.things, -15.0, 8.0), "{:?}", floor.layer);
    }
}

#[test]
fn rocks_are_told_from_domes_and_tunnels_by_their_shape() {
    let rings = [(-1.0, 3.0), (0.5, 3.0), (1.5, 2.4), (2.4, 1.2), (2.8, 0.1)];
    let low = [(-1.0, 3.0), (1.2, 3.0), (1.4, 2.4), (1.6, 0.1)];
    let mut tunnel = body(0.0, 20.0, 9, &rings, 0.12);
    tunnel.iter_mut().for_each(|face| face.swap(0, 1));
    let ground = ground(vec![
        body(-15.0, 0.0, 9, &rings, 0.12),
        body(-15.0, 20.0, 9, &low, 0.12),
        body(15.0, 0.0, 16, &rings, 0.0),
        tunnel,
    ]);
    for z in [0.0, 20.0] {
        assert!(inside(&ground.rocks, -15.0, z));
        assert!(!inside(&ground.things, -15.0, z) && !inside(&ground.solid, -15.0, z));
    }
    let near = |p: &Xz| (*p - Xz::new(-15.0, 20.0)).length() < 5.0;
    assert!(
        !lines(&ground.low).iter().flatten().any(near),
        "one can climb it"
    );
    assert!(!inside(&ground.rocks, 15.0, 0.0) && !inside(&ground.rocks, 0.0, 20.0));
}

#[test]
fn a_closed_space_below_a_rock_is_part_of_the_rock() {
    let rings = [(-1.0, 9.0), (3.0, 9.0), (5.0, 7.0), (7.0, 4.0), (7.5, 0.1)];
    let ground = ground(vec![
        body(0.0, 0.0, 9, &rings, 0.12),
        cuboid([-7.2, 7.2, 0.0, 2.4, -2.5, 2.5]),
    ]);
    assert!(inside(&ground.rocks, 0.0, 0.0));
    assert!(!inside(&ground.solid, 0.0, 0.0));
}

#[test]
fn the_sea_of_lighthouse_hides_the_foot_of_a_rock() {
    let rings = [(-6.0, 9.0), (-2.0, 9.0), (0.0, 7.0), (2.0, 4.0), (2.5, 0.1)];
    let meshes = [
        floor(-5.0, -40.0, 40.0, -40.0, 40.0),
        body(0.0, 0.0, 9, &rings, 0.12),
        house([30.0, 39.0, -5.0, -2.0, 30.0, 39.0]),
    ];
    for (key, hidden) in [("lighthouse", true), ("factory", false)] {
        let def = json!({"key":key,"bounds":[[40,-40],[-40,40]]});
        let rocks = &plan(&meshes, &def)[0].rocks;
        assert!(inside(rocks, 5.0, 0.0), "{key}");
        assert_eq!(!inside(rocks, 9.5, 0.0), hidden, "{key}");
    }
}

#[test]
fn hills_with_many_triangles_are_the_ground() {
    let hills = |side: u32| -> Vec<Tri> {
        let at = |i: u32, j: u32| {
            let [x, z] = [i, j].map(|n| f64::from(n) / f64::from(side) * 60.0 - 40.0);
            Vertex::new(x, 2.5 + 2.4 * (x * 0.55).sin() * (z * 0.5).cos(), z)
        };
        let squares = (0..side).flat_map(|i| (0..side).map(move |j| (i, j)));
        let faces = squares.flat_map(|(i, j)| {
            let [a, b, c, d] = [at(i, j), at(i + 1, j), at(i, j + 1), at(i + 1, j + 1)];
            [[a, c, b], [b, c, d]]
        });
        faces.collect()
    };
    for (side, rock) in [(90, true), (110, false)] {
        let ground = ground(vec![hills(side)]);
        assert_eq!(inside(&ground.rocks, -10.0, -10.0), rock, "{side}");
    }
}

#[test]
fn many_trees_are_a_forest() {
    // The exporter writes a capsule as 256 triangles. Trunks are up to 34 m tall.
    let tree = |x: f64, z: f64| {
        let rings: Vec<_> = (0..9)
            .map(|n| {
                (
                    f64::from(n) * 4.2 - 0.5,
                    if n % 8 == 0 { 0.05 } else { 0.4 },
                )
            })
            .collect();
        body(x, z, 16, &rings, 0.0)
    };
    let mut trees: Vec<_> = (0..36)
        .map(|n| {
            tree(
                -25.0 + f64::from(n % 6) * 4.0,
                -25.0 + f64::from(n / 6) * 4.0,
            )
        })
        .collect();
    trees.push(tree(25.0, 25.0));
    let ground = ground(trees);
    assert!(inside(&ground.trees, -15.0, -15.0));
    assert!(!inside(&ground.trees, 25.0, 25.0), "a single tree");
    assert!(!inside(&ground.trees, 0.0, 20.0));
}

#[test]
fn a_map_can_be_all_tunnels() {
    let def = json!({"key":"factory","bounds":[[40,-40],[-40,40]]});
    let mut meshes = vec![floor(0.0, -40.0, 40.0, -40.0, 40.0)];
    // Two halls below one roof, with a passage between them.
    meshes.push(house([-30.0, 0.0, 0.0, 5.0, -15.0, 15.0]));
    meshes.push(house([0.0, 30.0, 0.0, 5.0, -15.0, 15.0]));
    for edge in [
        [-30.4, -30.2, 0.0, 5.0, -15.0, 15.0],
        [-31.0, 31.0, 5.2, 6.0, -16.0, 16.0],
    ] {
        meshes.push(cuboid(edge));
    }
    meshes[0] = floor(0.0, -30.4, 30.0, -15.0, 15.0);
    // Ground behind a wall.
    meshes.push(floor(0.0, 30.0, 36.0, -15.0, 15.0));
    let plan = plan(&meshes, &def);
    assert_eq!(plan.len(), 1);
    assert!(inside(&plan[0].land, 15.0, 0.0) && !inside(&plan[0].land, 34.0, 0.0));
    assert!(inside(&plan[0].indoors, -15.0, 0.0) && inside(&plan[0].indoors, 15.0, 0.0));
    assert!(drawn(&plan[0].walls, 0.0, 8.0), "the wall between them");
}

#[test]
fn a_hall_behind_the_gate_of_a_bunker_is_a_room() {
    let def = json!({"key":"factory","bounds":[[40,-40],[-40,40]]});
    let meshes = [
        floor(0.0, -30.0, 30.0, -15.0, 15.0),
        house([-30.0, 30.0, 0.0, 5.0, -15.0, 15.0]),
        cuboid([10.0, 10.2, 0.0, 5.0, -15.0, -0.5]),
        cuboid([10.0, 10.2, 0.0, 5.0, 0.5, 15.0]),
        cuboid([9.9, 10.3, 0.0, 5.0, -0.6, 0.6]),
    ];
    let rooms = &plan(&meshes, &def)[0].indoors;
    assert!(inside(rooms, -10.0, 0.0) && inside(rooms, 20.0, 0.0));
}

#[test]
fn the_ground_floor_of_a_station_is_its_largest() {
    let def = json!({"key":"factory","bounds":[[40,-40],[-40,40]]});
    let wall = |x: f64, y: f64, z: f64| cuboid([x, x + 0.25, y, y + 2.5, z - 1.5, z + 1.5]);
    let meshes = [
        floor(0.0, -30.0, 30.0, -15.0, 15.0),
        house([-30.0, 30.0, 0.0, 9.0, -15.0, 15.0]),
        // A floor above, over a part of the hall and beside it.
        cuboid([-38.0, -10.0, 4.7, 5.0, -15.0, 15.0]),
        floor(9.0, -38.0, -30.0, -15.0, 15.0),
        steps([-10.0, 5.0, -3.0, 3.0], 5.0, 0.0),
        wall(-20.0, 0.0, 0.0),
        wall(-15.0, 5.0, 0.0),
        // A lower passage beside it. Its roof is not much higher than the hall.
        steps([10.0, 20.0, 15.0, 19.0], 0.0, -3.0),
        floor(4.0, 10.0, 20.0, 15.0, 19.0),
        floor(-3.0, 20.0, 40.0, 15.0, 19.0),
        floor(0.4, 20.0, 40.0, 15.0, 19.0),
        wall(30.0, -3.0, 17.0),
    ];
    let walls = &plan(&meshes, &def)[0].walls;
    assert!(drawn(walls, -19.75, 0.0) && !drawn(walls, -14.75, 0.0));
    assert!(drawn(walls, 30.25, 17.0), "the passage");
}

#[test]
fn only_a_map_without_a_published_drawing_needs_land() {
    let yard = [
        floor(0.0, -40.0, 40.0, -40.0, 40.0),
        house([0.0, 16.0, 0.0, 3.0, 0.0, 10.0]),
    ];
    let own = plan(&yard, &def());
    assert!(inside(&own[0].land, -20.0, -20.0));
    let mut published = def();
    published["svgPath"] = "https://example.com/yard.svg".into();
    let mut plan = plan(&yard, &published);
    assert!(plan[0].land.is_empty());
    plan[0].land = own[0].land.clone();
    assert_eq!(plan, own);
}

/// The ways of a map made of these meshes.
fn ways(meshes: &[Vec<Tri>], def: &Value) -> Ways {
    let export = Fixture::new();
    export.export("factory", meshes);
    let plan = floorplan(&export.0, "factory", def).unwrap();
    plan.ways.unwrap()
}

fn spot(x: f64, y: f64, z: f64) -> Spot {
    Spot { x, y: Some(y), z }
}

/// The length with its tolls, and the line between two places.
fn walk(ways: &Ways, from: Spot, to: Spot) -> Option<(f64, Vec<[f64; 2]>)> {
    let (a, b) = (ways.near(from)?, ways.near(to)?);
    let search = ways.search(a, &[b]);
    Some((ways.metres(&search, b)?, ways.line(&search, b)?))
}

/// Where a line crosses this X.
fn crosses(line: &[[f64; 2]], x: f64) -> Vec<f64> {
    let parts = line.windows(2);
    let parts = parts.filter(|p| (p[0][0] < x) != (p[1][0] < x));
    parts
        .map(|p| p[0][1] + (p[1][1] - p[0][1]) * (x - p[0][0]) / (p[1][0] - p[0][0]))
        .collect()
}

#[test]
fn a_way_leads_through_the_door_and_up_the_stairs() {
    let ways = ways(&yard(), &def());
    let room = spot(8.0, 1.0, 3.0);
    // The door of the house is at Z 4.4 to 5.6.
    for from in [
        spot(-8.0, 1.0, -3.0),
        spot(22.0, 1.0, 3.0),
        spot(8.0, 1.0, 14.0),
    ] {
        let (_, line) = walk(&ways, from, room).unwrap();
        let door = crosses(&line, 0.1);
        let inside = door.iter().filter(|z| (0.0..=10.0).contains(*z));
        assert!(inside.clone().count() == 1, "{line:?}");
        assert!(inside.clone().all(|z| (4.3..=5.7).contains(z)), "{line:?}");
    }
    let (direct, line) = walk(&ways, spot(-8.0, 1.0, -20.0), spot(-4.0, 1.0, -20.0)).unwrap();
    assert!((3.5..5.5).contains(&direct) && line.len() == 2, "{line:?}");

    let (ground, _) = walk(&ways, spot(-8.0, 1.0, 5.0), room).unwrap();
    let (upstairs, line) = walk(&ways, spot(-8.0, 1.0, 5.0), spot(8.0, 4.0, 3.0)).unwrap();
    assert!(upstairs > ground + 10.0, "{ground} {upstairs}");
    let stairs = |p: &[f64; 2]| (6.0..16.0).contains(&p[0]) && p[1] > 6.9;
    assert!(line.iter().any(stairs), "{line:?}");
    // One can not stand in a closed block. The way ends beside it.
    let (_, line) = walk(&ways, spot(0.0, 1.0, 20.0), spot(-19.0, 1.0, 16.0)).unwrap();
    assert!(line.last().unwrap()[1] > 18.0, "{line:?}");
    let nowhere = ways.near(spot(300.0, 1.0, 0.0));
    assert!(nowhere.is_none());
}

#[test]
fn a_way_leads_over_a_low_wall_only_if_that_is_shorter() {
    // A long wall with a low part, and two blocks with a slit between them.
    let barrier = |low: f64| {
        vec![
            floor(0.0, -40.0, 40.0, -40.0, 40.0),
            cuboid([0.0, 0.3, 0.0, 3.0, -40.0, -2.0]),
            cuboid([0.0, 0.3, 0.0, 3.0, 2.0, 20.0]),
            cuboid([0.0, 0.3, 0.0, 3.0, 20.3, 30.0]),
            cuboid([0.05, 0.2, 0.0, low, -1.9, 1.9]),
            house([30.0, 39.0, 0.0, 3.0, 30.0, 39.0]),
        ]
    };
    let places = [spot(-5.0, 1.0, 0.0), spot(5.0, 1.0, 0.0)];
    for (low, over) in [(1.2, true), (3.0, false)] {
        let ways = ways(&barrier(low), &def());
        let [from, to] = places;
        let (metres, line) = walk(&ways, from, to).unwrap();
        let z = crosses(&line, 0.15)[0];
        assert_eq!(z.abs() < 2.0, over, "{low} {line:?}");
        assert!(over || z > 30.0, "not through the slit: {line:?}");
        assert!(metres > if over { 15.0 } else { 55.0 }, "{metres}");
        // From here it is closer to the end of the wall.
        let (_, line) = walk(&ways, spot(-3.0, 1.0, 29.0), spot(3.0, 1.0, 29.0)).unwrap();
        assert!(crosses(&line, 0.15)[0] > 30.0, "{line:?}");
    }
}

#[test]
fn a_way_goes_around_a_wall_on_a_deck_between_two_floors() {
    // The deck is too low for the floor above and too high for the walls that are
    // drawn for the ground.
    let meshes = [
        floor(0.0, -40.0, 40.0, -40.0, 40.0),
        house([30.0, 39.0, 0.0, 3.0, 30.0, 39.0]),
        steps([-18.0, -10.0, -4.0, 4.0], 0.0, 2.2),
        cuboid([-10.0, 10.0, 2.0, 2.2, -4.0, 4.0]),
        cuboid([0.0, 0.3, 2.2, 5.0, -4.0, 2.0]),
    ];
    let ways = ways(&meshes, &def());
    let (from, to) = (spot(-8.0, 3.8, -3.0), spot(8.0, 3.8, -3.0));
    let (_, line) = walk(&ways, from, to).unwrap();
    assert!(crosses(&line, 0.15)[0] > 2.0, "{line:?}");
}

#[test]
fn a_way_ends_as_near_as_the_players_get() {
    // More land lies beyond the border than inside, and a truck is in the yard.
    let rows = [
        "..........#.....................",
        "..........#.....................",
        "....###...#.....................",
        "....#.#...#.....................",
        "....###...#.....................",
        "..........#.....................",
    ];
    let mut ways = Ways::drawn(&rows, 1.0);
    let (truck, border) = (spot(5.5, 1.0, 3.5), spot(13.5, 1.0, 1.5));
    let at = |ways: &Ways, goal: Spot| {
        let way = walk(ways, spot(1.5, 1.0, 1.5), goal);
        way.map(|(_, line)| line.last().unwrap().to_owned())
    };
    assert_eq!(at(&ways, truck), None);
    ways.settle(&[
        spot(0.5, 1.0, 0.5),
        spot(8.5, 1.0, 4.5),
        spot(20.5, 1.0, 2.5),
    ]);
    assert!(at(&ways, truck).is_some_and(|[x, z]| (x - 5.5).hypot(z - 3.5) <= 2.0));
    assert_eq!(at(&ways, border), Some([9.5, 1.5]));

    let mut ways = Ways::drawn(&rows, 1.0);
    ways.settle(&[]);
    assert_eq!(at(&ways, border), Some([13.5, 1.5]), "the larger part");
}

#[test]
fn a_way_keeps_out_of_danger_unless_it_ends_there() {
    let mut ways = Ways::drawn(&["........................................"; 40], 0.5);
    let [from, to] = [[1.0, 10.0], [19.0, 10.0]].map(|[x, z]| spot(x, 1.0, z));
    let (straight, _) = walk(&ways, from, to).unwrap();
    assert!((17.5..19.5).contains(&straight), "{straight}");
    let mined = |x: f64, _: f64, z: f64| (8.0..12.0).contains(&x) && z < 15.0;
    ways.avoid([8.0, 12.0, 0.0, 15.0], mined);
    let (around, line) = walk(&ways, from, to).unwrap();
    assert!(around > straight + 2.0);
    let fine = |p: &[[f64; 2]]| {
        (0..=20).all(|n| {
            let at = |k: usize| p[0][k] + (p[1][k] - p[0][k]) * f64::from(n) / 20.0;
            !mined(at(0), 0.0, at(1)) || at(1) > 14.4
        })
    };
    assert!(line.windows(2).all(fine), "{line:?}");
    assert!(walk(&ways, from, spot(10.0, 1.0, 5.0)).is_some());
}

#[test]
fn a_locked_door_is_shut_from_its_hinge_to_the_other_side() {
    // Two corridors with a door between them, and a longer way around.
    let open = "........................";
    let wall = "##########..########....";
    let end = "####################....";
    let rows = [
        end, open, open, open, open, wall, open, open, open, open, end,
    ];
    let (from, to) = (spot(1.0, 1.0, 1.5), spot(1.0, 1.0, 4.0));
    let hinges = [None, Some(5.0), Some(6.0), Some(5.5)];
    for hinge in hinges {
        let mut ways = Ways::drawn(&rows, 0.5);
        if let Some(x) = hinge {
            ways.lock(spot(x, 1.0, 2.75));
            // Nobody has to turn back in front of a locked door.
            let (past, _) = walk(&ways, from, spot(9.0, 1.0, 1.5)).unwrap();
            assert!(past < 11.0, "{past}");
        }
        let (_, line) = walk(&ways, from, to).unwrap();
        let right = line.iter().map(|p| p[0]).fold(0.0, f64::max);
        assert_eq!(right < 7.0, hinge.is_none(), "{hinge:?} {line:?}");
    }
    // It is the only way, or on another storey.
    let shut = [
        end,
        open,
        open,
        open,
        open,
        "##########..############",
        open,
        open,
    ];
    let mut ways = Ways::drawn(&shut, 0.5);
    ways.lock(spot(5.0, 1.0, 2.75));
    assert!(walk(&ways, from, to).is_some_and(|(metres, _)| metres > 150.0));
    let mut ways = Ways::drawn(&rows, 0.5);
    ways.lock(spot(5.0, 4.0, 2.75));
    assert!(walk(&ways, from, to).is_some_and(|(metres, _)| metres < 20.0));
}

#[test]
fn saved_ways_are_the_same_and_damaged_ones_are_refused() {
    let ways = ways(&yard(), &def());
    let mut bytes = vec![];
    ways.write(&mut bytes).unwrap();
    let back = Ways::read(&bytes[..]).unwrap();
    let ends = [spot(-8.0, 1.0, -3.0), spot(8.0, 4.0, 3.0)];
    assert_eq!(walk(&back, ends[0], ends[1]), walk(&ways, ends[0], ends[1]));
    assert!(Ways::read(&bytes[..bytes.len() / 2]).is_err());
    assert!(Ways::read(&b"no ways"[..]).is_err());
}
