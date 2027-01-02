# Walls from your own game files

Your marker stops at walls and slides along them, and the map shows the buildings, rooms, fences,
vehicles, rocks and forests where the game has them. The Lab, Icebreaker and The Labyrinth, which only
have satellite pictures otherwise, get a drawing too. The minimap sets this up by itself.

The shapes come from the game installed on your PC. They are made from Battlestate's files, so the
project doesn't publish them. **Keep your walls private.**

## How you get them

Play or open a map. The minimap then reads that map's files in the background, prepares the walls and
switches them on. Your marker uses them from the next screenshot. **Settings > Advanced > Local walls**
shows how far it is.

- **The game can keep running.** The minimap only reads the files on your disk, and it uses the disk and the
  processor while the game leaves them idle. It never touches the running game.
- **It takes seconds to about a minute per map.** While it works, the minimap needs up to about 250 MB of
  memory more than usual.
- **It only gets the maps you use.** Each takes 3 to 450 MB on your disk, and all of them about 2.2 GB.
- **After a game update** it gets each map again the next time you use it. Until then the old walls stay.
- **If a large update changes the format of the game's files,** the walls need a newer version of the
  minimap. Settings says so, and everything else keeps working.

It leaves out triggers, inactive and moving objects, doors and breakable panes.

## Where the files go

The walls are in `%APPDATA%\Tarkov Minimap\geometry`: the shapes in `maps`, an `index` beside them and a
list in `manifest.json`. You can delete the folder at any time. To keep it somewhere else, choose a folder
under **Settings > Advanced > Local walls**. **Auto** also looks for `geometry` beside the EXE, and in
`dist/lab/import` when you work from source.

The minimap checks the folder every few seconds, so you can also copy walls there from another PC. It uses
each map once its file is complete.

## What it does to your marker

The minimap looks for the walkable surface under your last screenshot, cuts the walls 0.9 m above
that floor and keeps outlines at least 1.5 m across, such as walls, containers and vehicles. These
stop the marker, and it slides along them. Smaller objects and doors are ignored. The floor follows
stairs and slopes. For 1.5 s after a jump only obstacles taller than 1.7 m count.

When you walk straight at an obstacle, the marker looks for the shortest way round it, through a
doorway or around a corner, and walks there at your pace. The search starts at 2 m and grows to 6 m
if you keep walking. Afterwards it catches up with your keys. If there is no way round it waits at the
wall until the next screenshot. It never passes through, however long you walk. A closed double door
or gate can count as a wall, so the marker may wait there too. Walls never change the position from a
screenshot, your sprint state or your measured speed.

In four recorded raids with 192 stretches between screenshots, the keys alone passed through walls 385
times and the marker never did, leaving out the 1.5 s after a jump. The typical position error fell
from 3.0 to 2.7 m and the mean from 5.9 to 5.5 m. You can [repeat this](development.md#replay-recorded-raids)
with your own recordings.

If data is missing, stale or damaged, the ordinary estimate carries on.

## What it does to the map

Light areas are rooms, which one can enter from the ground or by stairs from another floor. Dark ones
have a roof but no way in, for example behind a door that never opens. Yards and places below a canopy
are open ground. Vehicles, containers and other solid things are filled in blue grey. Rocks are
sand-coloured and forests dark green. Thin lines are obstacles below 1.7 m.

Your marker stops at the lines. A filled thing is drawn as it looks from above, but the marker only stops at
parts higher than 0.9 m, so it can cross the bonnet of a car. It also stops at walls that nobody sees in the
game, such as those along the water. The map leaves these out.

Roads, land, water, danger zones, stairs and the black line around the playable area come from the published
drawing. Roads and water cover the rocks and forests of the export. On Lighthouse the sea lies below the land, so
the app leaves out the rocks under water itself. Streets of Tarkov and Ground Zero show no forests, as these would
hide the paths in the parks. Exits, spawns, labels and your marker keep their positions.

The Lab, Icebreaker and The Labyrinth have no published drawing. End of the Line has a grid, and only
gets its floors from the export. On these maps the ground comes from the export as well, and stairs are
not marked.

The app tells what is what by shape alone, as the export has no names. A small hut without a roof or a
boulder with flat sides can be taken for something else.

The app draws a map the first time you open it. A background thread reads the whole map once, which
takes up to 15 s and 400 MB. Until then you see the published drawing. To turn this off, use
**Settings > Advanced > Local walls > Draw buildings and walls from the local files**.

The result is saved in `%APPDATA%\Tarkov Minimap\mapdata\plans`, one `.json` file per map and up to 1 MB each. A
`.ways` file beside it holds where one can walk, for the [route on foot](how-it-works.md#the-way-on-foot). During a
raid with a route the minimap keeps it in memory, which takes about 30 MB.
The app draws a map again when its `maps/*.bin`, its floors in the map definitions or the generator
changes. To force this, delete one of the map's files and restart the app.

`data/drawing-fit.json` moves and scales the ten published drawings to fit the game's walls. This works
without walls too. Each entry applies only while the drawing's `viewBox` and published bounds are
the ones it was measured with.

`data/floor-heights.json` has the floors of buildings that the published heights name wrongly, also
measured in the game's walls and used without them too. `area` is the outline in game X and Z. Each
floor holds from its height up to the next one, and the last has no top. Heights are 0.1 m below the
slab, so the height of your feet and of your camera give the same floor. Below the first floor, the
published heights apply. A building is left out when the map has no floor with one of its names.

## Draw your own walls

Boxes in `%APPDATA%\Tarkov Minimap\collisions.json` take priority over the game's walls for their map and
height, whether or not local walls are switched on. Restart the app after you edit the file. A missing or invalid
file is ignored. This example uses a **fictional** map.

```json
{
  "maps": {
    "test-yard": [
      { "x1": -3, "x2": 2.5, "z1": 6, "z2": 7, "y1": 0, "y2": 3 }
    ]
  }
}
```

Use the detected map's key and game coordinates in metres. Each rectangle covers a solid section of
wall, so leave gaps for openings. The height of the last screenshot or log position selects walls with
`y1 ≤ y < y2`. The marker keeps 0.30 m away and slides along the surface.

## For developers

[`desktop/src/extract`](../desktop/src/extract) reads the game's files, and
[`library.rs`](../desktop/src/tracking/library.rs) prepares them. The reader knows the file format of one
Unity version. When the game moves to a new one, update `ENGINE`, `FORMAT` and the layouts.

`tools/geometry-export` is an older, separate exporter that uses [UnityPy](https://pypi.org/project/UnityPy/).
The app doesn't need it, but it is a good check, because both should produce the same walls. Export some
maps with it, unpack the result and compare:

```powershell
$env:MINIMAP_GAME = 'C:\path\to\EscapeFromTarkov_Data'
$env:MINIMAP_GEOMETRY = 'C:\path\to\export'
$env:MINIMAP_MAPS = 'factory,customs'
cargo test --release --lib --manifest-path desktop/Cargo.toml -- --ignored --nocapture matches_the_separate_exporter
```

To build the exporter, use Python 3.13 with pip and `x86_64-w64-mingw32-gcc`, then run
`python tools/geometry-export/build.py`. For its tests, install `tools/geometry-export/requirements.txt`
into an isolated Python environment, then run `python -B -m unittest discover -s tools/geometry-export`.

The preset names and the TGEO v1 layout follow the
[community geometry format](https://github.com/k-kujda/tarkov-pve-prestige-tracker/blob/9587ead7f797db3d96e558d7dfdf1a56f9a54b88/tools/extract_geometry.py).
Each file begins with ASCII `TGEO` and three little-endian uint32 values for version, vertex count and
triangle count. Float32 XYZ triples precede zero-based uint32 triangle index triples.
