use super::*;
use crate::tracking::{
    near,
    overhead::{detect, OverheadExit},
    quat_of_yaw,
    tgeo::{
        tests::{cuboid, floor, ground, Fixture, Mesh, Tri},
        Face,
    },
    Tracker,
};
use serde_json::json;

// The lip projects five centimetres past the fix. Its underside shares an
// oppositely wound edge with the front wall (faces 2 and 3 of the cuboid).
const LEDGE: [f64; 6] = [-2.0, 2.0, 1.15, 2.4, -2.0, 0.05];

fn scene() -> Vec<Tri> {
    [cuboid(LEDGE), ground()].concat()
}

fn exit(triangles: Vec<Tri>) -> Option<OverheadExit> {
    // The first cuboid vertex is also the first vertex of its underside.
    let seed = triangles[0][0];
    detect(&mut Mesh(triangles), Vertex::default(), seed, REACH).unwrap()
}

fn forward(z: f64) -> Xz {
    Xz::new(0.0, z)
}

#[test]
fn welded_edge_requires_the_full_radius_and_precision_margin() {
    let edge = exit(scene()).unwrap();
    let origin = Xz::default();
    assert_eq!(R, 0.30);
    assert_eq!(edge.clear(origin, forward(0.35)), Some(false));
    assert_eq!(edge.clear(origin, forward(0.3509)), Some(false));
    assert_eq!(edge.clear(forward(0.30), forward(0.052)), Some(true));
    assert_eq!(edge.clear(origin, Xz::new(0.08, 0.36)), Some(true));
    assert_eq!(edge.clear(origin, Xz::new(0.09, 0.36)), Some(true));
    assert_eq!(edge.clear(origin, Xz::new(0.10, 0.36)), None);
    assert_eq!(edge.clear(forward(0.10), forward(-0.01)), None);
    assert_eq!(edge.clear(origin, Xz::new(0.01, 0.0)), None);

    let (s, c) = 1.31_f64.sin_cos();
    let mut rotated = scene();
    for v in rotated.iter_mut().flatten() {
        let Xz { x, z } = v.pos;
        v.pos = Xz::new((c * x + s * z) as f32 as f64, (c * z - s * x) as f32 as f64);
    }
    let edge = exit(rotated).unwrap();
    let out = Xz::new(s, c);
    assert_eq!(edge.clear(origin, out * 0.35), Some(false));
    assert_eq!(edge.clear(origin, out * 0.36), Some(true));
}

#[test]
fn requires_an_upward_continuous_floor_across_the_whole_exit() {
    let mut inverted = ground();
    for face in &mut inverted {
        face.swap(1, 2);
    }
    for surface in [
        vec![],
        inverted,
        floor(-0.15, -4.0, 4.0, -4.0, 4.0),
        floor(0.15, -4.0, 4.0, -4.0, 4.0),
        floor(-0.05, -4.0, 0.899, -4.0, 4.0),
    ] {
        assert!(exit([cuboid(LEDGE), surface].concat()).is_none());
    }
    for seam in [0.1, 0.1001] {
        let triangles = [
            cuboid(LEDGE),
            floor(-0.05, -4.0, 0.1, -4.0, 4.0),
            floor(-0.05, seam, 4.0, -4.0, 4.0),
        ];
        assert_eq!(exit(triangles.concat()).is_some(), seam == 0.1);
    }
}

#[test]
fn rejects_ambiguous_edges_and_low_solids() {
    let mut mesh = Mesh(scene());
    let origin = Vertex::default();
    let seed = mesh.0[0][0];
    for (vertex, reach) in [(origin, REACH), (seed, 0.0), (seed, 0.61)] {
        assert!(detect(&mut mesh, origin, vertex, reach).unwrap().is_none());
    }
    for (index, value) in [
        (2, 0.1),
        (2, 0.99),
        (2, 1.65),
        (2, -0.25),
        (5, 0.0009),
        (5, 0.30),
        (5, -0.01),
        (1, 0.18),
        (3, 1.5),
    ] {
        let mut bounds = LEDGE;
        bounds[index] = value;
        assert!(
            exit([cuboid(bounds), ground()].concat()).is_none(),
            "{bounds:?}"
        );
    }
    for face in [2, 3] {
        let mut missing = scene();
        missing.remove(face);
        assert!(exit(missing).is_none());
    }
    let mut inverted = scene();
    inverted[2].swap(1, 2);
    assert!(exit(inverted).is_none());
    let mut duplicate = scene();
    duplicate.push(duplicate[2]);
    assert!(exit(duplicate).is_none());
}

#[test]
fn rejects_enclosures_separate_pieces_and_posts_in_the_swept_strip() {
    for extra in [
        floor(3.0, -4.0, 4.0, -4.0, 4.0),
        cuboid([-2.0, 2.0, -2.0, 4.0, -2.0, 3.0]),
        cuboid([0.1, 0.2, 1.1, 1.2, -0.2, -0.1]),
        cuboid([0.2, 0.3, -1.0, 2.4, 0.65, 0.66]),
    ] {
        assert!(exit([scene(), extra].concat()).is_none());
    }
    for margin in [-0.0001, 0.0001] {
        let x = 0.45 + margin;
        let z = 0.90 + margin;
        let side = [
            Vertex::new(x, -3.0, -4.0),
            Vertex::new(x, -3.0, 4.0),
            Vertex::new(x, 4.0, 0.0),
        ];
        let front = [
            Vertex::new(-5.0, 0.2, z),
            Vertex::new(5.0, 0.2, z),
            Vertex::new(0.0, 0.2, 4.0),
        ];
        for face in [side, front] {
            let mut triangles = scene();
            triangles.push(face);
            assert_eq!(exit(triangles).is_some(), margin > 0.0, "{face:?}");
        }
    }
}

#[test]
fn pending_steps_and_rewinds_need_no_queries_or_adjustments() {
    struct NoQueries;
    impl Triangles for NoQueries {
        fn query(&mut self, _: Xz, _: f64, _: impl FnMut(Face)) -> io::Result<()> {
            panic!("pending departure queried the mesh")
        }
    }
    let mut mesh = Mesh(scene());
    let mut guide = Guide::start(&mut mesh, Fix::default(), false)
        .unwrap()
        .unwrap();
    assert!(matches!(guide.departure, Some(Departure::Overhead(_))));
    let pending = |guide: &mut Guide, dz, ctx: Guidance| {
        // A later walk can have moved the window far from the rewound fix.
        guide.window.radius = 0.0;
        guide
            .step(&mut NoQueries, forward(ctx.length), forward(dz), ctx)
            .unwrap()
            .unwrap()
    };
    let start = Guidance::default();
    let first = pending(&mut guide, 0.15, start);
    assert_eq!(
        first,
        Assist {
            pending: Some(true),
            ..Assist::default()
        }
    );
    let partial = Guidance {
        previous: Some(first),
        length: 0.15,
        ..start
    };
    let released = pending(&mut guide, 0.25, partial);
    assert_eq!(
        released,
        Assist {
            pending: Some(false),
            ..Assist::default()
        }
    );
    let walk = Guidance {
        previous: Some(released),
        length: 0.4,
        ..start
    };
    let back = guide
        .step(&mut mesh, forward(0.4), forward(-0.1), walk)
        .unwrap()
        .unwrap();
    assert!(back.contact && back.blocked);
    assert_eq!(back.pending, Some(false));
    near(back.offset.z, 0.05);

    let done = Assist {
        done: true,
        ..Assist::default()
    };
    assert_eq!(pending(&mut guide, -0.01, partial), done);
    assert_eq!(pending(&mut guide, 0.61, start), done);
    for ctx in [
        Guidance {
            blind: true,
            ..start
        },
        Guidance {
            jumping: true,
            ..start
        },
        Guidance {
            doubt: 1.5,
            ..start
        },
    ] {
        assert_eq!(pending(&mut guide, 0.40, ctx), done);
    }
    assert_eq!(pending(&mut guide, 0.25, partial), released);
}

#[test]
fn camera_switches_to_lower_ground_only_for_a_proven_exit_in_range() {
    let camera = Fix {
        y: 1.55,
        ..Fix::default()
    };
    let mut mesh = Mesh(scene());
    let guide = Guide::start(&mut mesh, camera, true).unwrap().unwrap();
    near(guide.floor, -0.05);
    assert!(matches!(guide.departure, Some(Departure::Overhead(_))));
    assert_eq!(camera.y, 1.55);
    let higher = Fix { y: 2.0, ..camera };
    assert!(Guide::start(&mut mesh, higher, true).unwrap().is_none());

    let mut longer = LEDGE;
    longer[5] = 0.5;
    mesh.0.extend(cuboid(longer));
    assert!(Guide::start(&mut mesh, camera, true).unwrap().is_none());

    let mut plain = floor(1.15, -4.0, 4.0, -4.0, 4.0);
    for face in &mut plain {
        face.swap(1, 2);
    }
    let mut mesh = Mesh([ground(), plain].concat());
    let guide = Guide::start(&mut mesh, camera, true).unwrap().unwrap();
    near(guide.floor, 1.15);
    assert!(!guide.pending());
}

#[test]
fn backing_out_then_returning_contacts_the_same_edge_even_after_a_late_fix() {
    let f = Fixture::new();
    f.write_factory(&scene());
    let settings = json!({"geometryDir":f.0, "facing":{"k":0.1}, "motion":{"walk":3.0}});
    let mut tracker = Tracker::new(&settings, &f.0, &f.0.join("test.exe"));
    tracker.set_map("factory", Some("factory"));
    let camera = Fix {
        y: 1.55,
        z: 2.0,
        ..Fix::default()
    };
    tracker.screenshot(camera, quat_of_yaw(180.0), 0, false, true, 0);
    let start = Fix {
        t: 1000,
        ..Fix::default()
    };
    tracker
        .game_position(start, "Run", None, true, 1000)
        .unwrap();
    tracker.keys(2, 1000, false);
    for (t, z, state) in [
        (1050, 0.15, "uncertain"),
        (1100, 0.30, "uncertain"),
        (1150, 0.45, "active"),
    ] {
        let estimate = tracker.tick(t).unwrap();
        near(estimate.z, z);
        assert!(!estimate.blocked);
        assert_eq!(tracker.status()["geometry"]["state"], state);
    }
    let outside = Fix {
        z: tracker.estimate().unwrap().z,
        ..start
    };
    let guide = Guide::start(&mut Mesh(scene()), outside, false)
        .unwrap()
        .unwrap();
    assert!(!guide.pending());
    tracker.keys(1, 1150, false);
    let contact = tracker.tick(1200).unwrap();
    assert!(contact.blocked);
    near(contact.z, 0.35);

    let late = Fix {
        t: 1010,
        z: 0.03,
        ..start
    };
    let replay = tracker
        .game_position(late, "Run", None, true, 1200)
        .unwrap();
    let check = replay.check.unwrap();
    near(check.err.unwrap(), 0.0);
    assert_eq!(check.departed, Some(false));
    assert!(!check.assisted);
    let replayed = replay.estimate.unwrap();
    assert!(replayed.blocked);
    near(replayed.z, 0.35);
    assert_eq!(tracker.status()["geometry"]["state"], "active");

    let end = Fix {
        t: 1200,
        z: 0.35,
        ..start
    };
    let check = tracker
        .game_position(end, "Run", None, true, 1200)
        .unwrap()
        .check
        .unwrap();
    assert!(check.assisted && !check.collided);
    assert_eq!(check.departed, Some(true));
    near(check.err.unwrap(), 0.0);
    near(late.z + check.said, 0.30);
}

type Decision = Option<(f64, bool, [(bool, Option<bool>, bool); 5])>;

fn decision(mesh: &mut Mesh, steps: [[f64; 2]; 5], photo: bool, y: f64) -> Decision {
    let mut guide = Guide::start(
        mesh,
        Fix {
            y,
            ..Fix::default()
        },
        photo,
    )
    .unwrap()?;
    let choices = steps.map(|[x, z]| {
        let result = guide
            .step(mesh, Xz::default(), Xz::new(x, z), Guidance::default())
            .unwrap()
            .unwrap_or_default();
        (result.done, result.pending, result.contact)
    });
    Some((
        guide.floor,
        matches!(guide.departure, Some(Departure::Overhead(_))),
        choices,
    ))
}

fn reference_decisions(cases: &[serde_json::Value]) -> Vec<Decision> {
    use std::process::{Command, Stdio};

    let mut node = Command::new("node")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/overhead-reference.cjs"
        ))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    serde_json::to_writer(node.stdin.take().unwrap(), cases).unwrap();
    let output = node.wait_with_output().unwrap();
    assert!(output.status.success());
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
#[ignore = "requires Node.js and the Electron reference sources"]
fn compare_overhead_with_javascript() {
    // Compare each first step independently, including ambiguous starts,
    // wrong-facing steps and float32 rounding on a rotated lip.
    let mut cases = Vec::new();
    let mut actual = Vec::new();
    for angle in [0.0_f64, 0.27, 1.31, 2.77] {
        let (s, c) = angle.sin_cos();
        let rotate = |x, z| [c * x + s * z, c * z - s * x];
        let steps = [
            [0.0, 0.15],
            [0.0, 0.36],
            [0.0, 0.56],
            [0.12, 0.36],
            [0.0, -0.1],
        ]
        .map(|[x, z]| rotate(x, z));
        for front in [0.0005, 0.05, 0.18, 0.298, 0.30, 0.54] {
            for bottom in [0.5, 0.98, 1.01, 1.15, 1.4, 1.65] {
                let mut bounds = LEDGE;
                bounds[5] = front;
                bounds[2] = bottom;
                let mut mesh = Mesh([cuboid(bounds), ground()].concat());
                for v in mesh.0.iter_mut().flatten() {
                    let [x, z] = rotate(v.pos.x, v.pos.z);
                    v.pos = Xz::new(x as f32 as f64, z as f32 as f64);
                }
                for missing in [false, true] {
                    if missing {
                        mesh.0.remove(2);
                    }
                    let faces = mesh
                        .0
                        .iter()
                        .map(|t| t.map(|v| [v.pos.x, v.y, v.pos.z]))
                        .collect::<Vec<_>>();
                    for (photo, y) in [(false, 0.0), (true, 1.55), (true, 2.0)] {
                        cases.push(json!({"faces": faces, "steps": steps, "photo": photo, "y": y}));
                        actual.push(decision(&mut mesh, steps, photo, y));
                    }
                }
            }
        }
    }
    let expected = reference_decisions(&cases);
    assert_eq!(expected.len(), cases.len());
    assert!(expected.iter().flatten().any(|d| d.1));
    for (i, (rust, js)) in actual.iter().zip(&expected).enumerate() {
        assert_eq!(rust, js, "case {i}: {}", cases[i]);
    }
}
