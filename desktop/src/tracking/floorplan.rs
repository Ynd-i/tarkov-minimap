//! Draw a floor plan of a whole map from the indexed export. It cuts the same
//! mesh at the same height as the obstacles that hold the marker, so a wall on
//! the map is where the marker stops.
//!
//! First tell by its shape what each mesh is. Find every surface one can stand
//! on and follow them from open ground to give each floor of the drawing its
//! height. Then cut the steep faces above that height, join the pieces and
//! simplify them. The outlines of rooms and buildings follow these walls.
use super::geometry::Surface;
use super::tgeo::{paths, Index};
use super::Xz;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write;
use std::io;
use std::path::Path;

mod areas;
mod colliders;
mod grid;
mod levels;
mod moved;
mod rooms;
#[cfg(test)]
mod tests;
mod walls;
mod ways;

use areas::{Edge, Tracer};
use colliders::{Colliders, Kind, Thing};
use grid::{Grid, BLOCK};
use levels::{Floors, Levels, ROOM};
use moved::Moved;
use rooms::{Reach, Rooms};
use walls::{Barriers, Owner, Piece, Walls, TALL, WAIST};
use ways::Fences;
pub use ways::{Search, Spot, Toll, Ways};

/// Change this when the output changes, so that saved plans are drawn again.
pub const VERSION: u32 = 4;

/// Trees up to this far away count, less the farther they are.
const FOREST: f64 = 10.0;
/// Fewer trees do not make a forest.
const SPARSE: f32 = 2.5;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Floor {
    /// Position in the map's list of layers, or none for the ground.
    pub layer: Option<usize>,
    /// Path data in centimetres of the game's X and Z, by kind of shape.
    /// Solid areas have a roof, but no way in from open ground.
    pub solid: Vec<String>,
    pub indoors: Vec<String>,
    /// The ground and the decks, only for a map without a published drawing.
    pub land: Vec<String>,
    pub trees: Vec<String>,
    pub things: Vec<String>,
    pub rocks: Vec<String>,
    pub walls: Vec<String>,
    pub low: Vec<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Plan {
    pub floors: Vec<Floor>,
    /// Areas in the form of measured buildings, where the published ranges
    /// would show a player another storey than the one they are on.
    pub storeys: Vec<Value>,
    /// Where one can walk. It has a file of its own.
    #[serde(skip)]
    pub ways: Option<Ways>,
}

fn path(out: &mut String, line: &[Xz], close: bool) {
    let cm = |v: f64| (v * 100.0).round() as i64;
    let mut last = (0, 0);
    for (n, p) in line.iter().enumerate() {
        let at = (cm(p.x), cm(p.z));
        if n > 0 && at == last {
            continue;
        }
        let command = match n {
            0 => "M",
            1 => "l",
            _ => " ",
        };
        let (x, z) = if n == 0 {
            at
        } else {
            (at.0 - last.0, at.1 - last.1)
        };
        write!(out, "{command}{x} {z}").unwrap();
        last = at;
    }
    if close {
        out.push('z');
    }
}

fn shape(rings: &[Vec<Xz>]) -> String {
    let mut out = String::new();
    for ring in rings {
        path(&mut out, ring, true);
    }
    out
}

/// Lines that are close to each other share a path, so that drawing a small
/// part of the map can skip the rest.
fn chunks(lines: &[Vec<Xz>], close: bool) -> Vec<String> {
    let mut out: BTreeMap<(i64, i64), String> = BTreeMap::new();
    for line in lines {
        let near = |v: f64| (v / BLOCK).floor() as i64;
        let key = (near(line[0].x), near(line[0].z));
        path(out.entry(key).or_default(), line, close);
    }
    out.into_values().collect()
}

/// Read the whole map once. This can take several seconds and is meant for a
/// background thread.
pub fn floorplan(root: &Path, preset: &str, def: &Value) -> io::Result<Plan> {
    // It keeps many pages in memory. The steps between need the room.
    let open = || Index::open(root, preset).map(|index| index.keep(512));
    let mut index = open()?;
    let grid = Grid::new(def)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "Invalid map bounds"))?;
    let colliders = Colliders::read(&mut index)?;
    let levels = Levels::read(&mut index, &colliders.kinds, &grid, sea(def))?;
    drop(index);
    let floors = Floors::read(def);
    let (heights, ground) = levels.floors(&grid, &floors);
    let moved = Moved::find(&grid, &floors, &heights);
    let near: Vec<_> = heights
        .iter()
        .enumerate()
        .map(|(n, h)| levels::lower(&grid, &levels.extend(&grid, h, levels::reach(n))))
        .collect();
    let pieces = pieces(&mut open()?, &colliders, &grid, &near)?;
    // One can climb what is not tall, and a door may open.
    let stops = |p: &&Piece| p.tall && p.owner != Owner::Door;
    let ways: Vec<_> = pieces
        .iter()
        .map(|all| all.iter().filter(stops).copied().collect())
        .map(|walls| Barriers::new(&grid, &Walls::join(walls)))
        .collect();
    let sky = |i: usize| !heights[0][i].is_nan() && !levels.roofed(i, heights[0][i]);
    let sky: Vec<_> = (0..grid.len()).map(sky).collect();
    let start = Reach::new(&grid, &heights[0], |a, b| ways[0].open(a, b)).from(&sky);
    let mut entered = levels.entered(&grid, &heights, &near, &ways, &start);
    // Hardly any ground is open.
    let count = |mask: &[bool]| mask.iter().filter(|&&m| m).count();
    let known: Vec<_> = heights[0].iter().map(|h| !h.is_nan()).collect();
    let tunnels = 10 * count(&sky) < count(&known);

    let mut out = Plan::default();
    let mut stairs = HashSet::new();
    let mut fences = vec![];
    for (n, (height, pieces)) in heights.iter().zip(pieces).enumerate() {
        let tall = pieces.iter().filter(|p| p.tall).copied().collect();
        // The post in the corner of a hall is no way in, but too small to draw. A
        // small door may open.
        let posts = pieces.iter().filter(|p| p.owner != Owner::Door);
        let posts = posts.copied().collect();
        let mut walls = Walls::join(pieces);
        walls.leave_small();
        let barriers = Barriers::new(&grid, &walls);
        fences.push(Fences {
            tall: Barriers::new(&grid, &walls.part(true)),
            low: Barriers::new(&grid, &walls.part(false)),
        });
        let tracer = Tracer {
            grid: &grid,
            walls: &walls,
            barriers: &barriers,
        };
        let shapes = |mask: &[bool], least: f64, edge: Edge| -> Vec<String> {
            let areas = tracer.areas(mask, least, edge);
            areas.iter().map(|rings| shape(rings)).collect()
        };
        let reach = Reach::new(&grid, height, |a, b| barriers.open(a, b));
        let rooms = (n == 0).then(|| {
            // One can climb what is not tall, such as the side of a landing.
            let tall = Barriers::new(&grid, &Walls::join(tall));
            let posts = Barriers::new(&grid, &Walls::join(posts));
            // The halls of a bunker have gates that are shut in the export.
            let open = |a: usize, b: usize| barriers.open(a, b) && (tunnels || posts.open(a, b));
            let halls = Reach::new(&grid, height, open);
            Rooms::find(&grid, &levels, height, &barriers, &tall, [&reach, &halls])
        });
        let solid = solid_things(&colliders.things, &grid, &near[n], &reach, &mut stairs);
        let (huts, solid): (BTreeSet<_>, BTreeSet<_>) = solid.into_iter().partition(|&id| {
            let thing = &colliders.things[id as usize];
            rooms::is_hut(&grid, thing, |i| match &rooms {
                Some(rooms) => rooms.indoors[i] || rooms.closed[i],
                // A solid block has a floor below it and a roof as well.
                None => thing.hollow && levels.roofed(i, height[i]),
            })
        });
        let outline = |&id: &u32| colliders.things[id as usize].outline.clone();
        let things: Vec<_> = solid.iter().map(outline).collect();
        let filled = things.iter().flat_map(|outline| grid.inside(outline));
        let filled: Vec<_> = filled.collect();
        let wall = |a: usize, b: usize| {
            let mut all = barriers.crossings(a, b).iter();
            all.any(|wall| !walls.is_of(wall.edge as usize, &solid))
        };
        let mut floor = Floor {
            layer: n.checked_sub(1),
            things: chunks(&things, true),
            ..Floor::default()
        };
        if let Some(mut rooms) = rooms {
            let open = |i: usize| !height[i].is_nan() && !levels.roofed(i, height[i]);
            rooms::furnish(&grid, &filled, &mut rooms.indoors, wall, open);
            rooms::fill(&grid, &barriers, &mut rooms.indoors, 12.0);
            let above: Vec<_> = levels.rock.iter().map(|y| y - 0.3).collect();
            let mut rocks: Vec<_> = above.iter().map(|&y| y > 0.0).collect();
            grid.close(&mut rocks);
            filled.iter().for_each(|&i| rooms.closed[i] = false);
            // One walks over the space below a ramp or a garden. A deck of a ship
            // has no space below it.
            for i in (0..grid.len()).filter(|&i| ground[i] && !height[i].is_nan()) {
                rooms.closed[i] = false;
            }
            if !floors.published {
                // Between tunnels, what has no roof is behind a wall.
                let land = (0..grid.len()).map(|i| known[i] && !(tunnels && sky[i]));
                let mut land: Vec<_> = land.collect();
                grid.close(&mut land);
                floor.land = shapes(&land, 12.0, Edge::Inner);
            }
            let trees = forest(&grid, &colliders.trees);
            let mask: Vec<_> = trees.iter().map(|&t| t > 0.0).collect();
            floor.trees = shapes(&mask, 150.0, Edge::Zero(&trees));
            floor.rocks = shapes(&rocks, 6.0, Edge::Zero(&above));
            floor.solid = shapes(&rooms.closed, rooms::SHUT, Edge::Outer);
            floor.indoors = shapes(&rooms.indoors, 12.0, Edge::Inner);
        } else {
            let roof = (0..grid.len()).map(|i| levels.roofed(i, height[i]));
            let mut roof: Vec<_> = roof.collect();
            rooms::canopies(&grid, height, &barriers, &mut roof);
            let mut indoors = roof.clone();
            grid.close(&mut indoors);
            rooms::level(&grid, height, &mut indoors, 0.25);
            // The gate of a bunker is shut in the export.
            let huts = huts.iter().map(outline);
            let huts = huts.flat_map(|outline| grid.inside(&outline));
            huts.for_each(|i| entered[n][i] = true);
            let closed = rooms::shut(&grid, &barriers, &entered[n], &filled, &mut indoors);
            floor.solid = shapes(&closed, rooms::SHUT, Edge::Outer);
            rooms::furnish(&grid, &filled, &mut indoors, wall, |_| true);
            rooms::fill(&grid, &barriers, &mut indoors, 12.0);
            floor.indoors = shapes(&indoors, ROOM, Edge::Inner);
            let deck = |i: usize| !height[i].is_nan() && !roof[i];
            let mut decks: Vec<_> = (0..grid.len()).map(deck).collect();
            grid.close(&mut decks);
            floor.land = shapes(&decks, ROOM, Edge::Inner);
        }
        for area in moved.iter().filter(|m| m.floors[0].0 == n) {
            let cells: HashSet<_> = area.cells.iter().copied().collect();
            let rings = tracer.rings(&area.cells, |i| cells.contains(&i), 2.0, Edge::Inner);
            let outline = rings.first();
            out.storeys.extend(outline.map(|o| area.building(o)));
        }
        walls.hide(&solid);
        let [tall, low] = walls.lines();
        floor.walls = chunks(&tall, false);
        floor.low = chunks(&low, false);
        if !(floor.indoors.is_empty() && floor.walls.is_empty()) {
            out.floors.push(floor);
        }
    }
    out.ways = Some(Ways::build(
        &grid, &levels, &heights, &near, &fences, &start,
    ));
    Ok(out)
}

/// Rocks below this height are under water. The published drawing of Lighthouse
/// has its sea below the land, so it would not hide them. On other maps it does.
fn sea(def: &Value) -> f32 {
    if def["key"] == "lighthouse" {
        0.0
    } else {
        f32::NEG_INFINITY
    }
}

/// How many trees are around each cell, above zero in a forest.
fn forest(grid: &Grid, trees: &[Xz]) -> Vec<f32> {
    let mut out = vec![-SPARSE; grid.len()];
    let reach = grid.cells(FOREST) as isize;
    for &tree in trees {
        let Some(at) = grid.find(tree) else { continue };
        for (dx, dz) in (-reach..=reach).flat_map(|x| (-reach..=reach).map(move |z| (x, z))) {
            if let Some(i) = grid.step(at, dx, dz) {
                let far = (grid.center(i) - tree).length() / FOREST;
                out[i] += (1.0 - far * far).max(0.0) as f32;
            }
        }
    }
    out
}

/// The things that are in the way of a player on a floor. Those that one can
/// walk on are stairs. They lead to another floor and are not solid on the
/// floors drawn after it.
fn solid_things(
    things: &[Thing],
    grid: &Grid,
    height: &[f32],
    reach: &Reach,
    stairs: &mut HashSet<u32>,
) -> BTreeSet<u32> {
    let mut out = BTreeSet::new();
    for (thing, id) in things.iter().zip(0..) {
        let inside = grid.inside(&thing.outline);
        let stands = |y: f64| thing.low < y + TALL && thing.high > y + WAIST;
        if !reach.closed(&inside) {
            if inside.iter().any(|&i| stands(height[i].into())) {
                stairs.insert(id);
            }
        } else if !stairs.contains(&id) {
            let mut corners = thing.outline.iter();
            if corners.any(|&p| grid.height(height, p).is_some_and(stands)) {
                out.insert(id);
            }
        }
    }
    out
}

/// Cut the walls of every floor.
fn pieces(
    index: &mut Index,
    colliders: &Colliders,
    grid: &Grid,
    floors: &[Vec<f32>],
) -> io::Result<Vec<Vec<Piece>>> {
    let mut out: Vec<Vec<Piece>> = vec![vec![]; floors.len()];
    for block in grid.blocks() {
        let [x0, x1, z0, z1] = block;
        grid.query(index, block, |face| {
            let points = face.points;
            let surface = Surface::new(points);
            let area = surface.area_squared();
            let flat = surface.normal.y * surface.normal.y > 0.25 * area;
            let kind = colliders.kinds.get(face.id as usize);
            if area == 0.0 || flat || kind == Some(&Kind::Backdrop) {
                return;
            }
            // A face can reach into other blocks. It belongs to the first.
            let [a, b, c] = points.map(|p| p.pos);
            let first = Xz::new(
                a.x.min(b.x).min(c.x).max(grid.x),
                a.z.min(b.z).min(c.z).max(grid.z),
            );
            let mine = grid.find(first).is_some_and(|i| {
                (x0..x1).contains(&(i % grid.w)) && (z0..z1).contains(&(i / grid.w))
            });
            if !mine {
                return;
            }
            let high = points[0].y.max(points[1].y).max(points[2].y);
            let owner = colliders.owner(face.id);
            for (floor, out) in floors.iter().zip(&mut out) {
                walls::cut(points, high, owner, grid, floor, out);
            }
        })?;
    }
    Ok(out)
}

/// Tells whether a map has been exported again.
pub fn source(root: &Path, preset: &str) -> io::Result<String> {
    let file = std::fs::metadata(paths(root, preset)?.0)?;
    let time = file.modified()?.duration_since(std::time::UNIX_EPOCH);
    Ok(format!(
        "{} {}",
        file.len(),
        time.unwrap_or_default().as_millis()
    ))
}
