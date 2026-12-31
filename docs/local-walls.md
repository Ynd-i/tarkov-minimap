# Walls from your own game files

The minimap works without this. With it, your marker stops at walls and slides along them, and the
map shows the buildings, rooms, fences and vehicles where the game has them.

The shapes come from the game installed on your PC. They are made from Battlestate's files, so the
project doesn't publish them. **Keep your export and everything built from it private.**

You currently need the source code, [Node.js](https://nodejs.org) 20 or newer and the exporter,
which you build yourself.

1. [Build the exporter](#build-the-exporter), close the game and [export the maps](#export-the-maps).
2. [Build the index and load it](#build-the-index-and-load-it).

## Export the maps

Extract **all** of `Geometry-Exporter-win-x64.zip` outside the game folder and double-click
**Geometry Exporter.exe**. If it can't find the installation, drag the game folder onto the EXE. Allow
space for the archive and one uncompressed map. The result is `Exports/Tarkov-geometry-*.zip`.
The [exporter's guide](../tools/geometry-export/README.txt) has more detail.

`manifest.json` in the result lists each map's status, scene issues and collider counts. Partial maps
work. Missing and failed maps are skipped, and the minimap then behaves as it does without an export.

The exporter reads Unity scene files and never starts or attaches to the game. It writes world-space
triangles for boxes, spheres, capsules, meshes and terrain. It leaves out triggers, inactive and known
dynamic objects, and breakable panes. It can't reproduce runtime changes or all door states.

## Build the index and load it

1. Unpack the export into `%APPDATA%\Tarkov Minimap\geometry`, so that `manifest.json` and `maps` are
   directly inside it.
2. In the source folder, run the following in PowerShell. It writes an `index` folder beside `maps`.

   ```powershell
   npm run geometry:index -- "$env:APPDATA\Tarkov Minimap\geometry" --jobs 2
   ```

3. Restart the minimap. **Settings > Advanced > Local walls** shows whether it found the export.
   To keep it somewhere else, choose the folder there.

Run the index again after you replace, re-export or otherwise touch the `maps/*.bin` files.
**Auto** also looks for `geometry` beside the EXE, and in `dist/lab/import` when you work from source.

## What it does to your marker

The minimap looks for the walkable surface under your last screenshot, cuts the export 0.9 m above
that floor and keeps outlines at least 1.5 m across, such as walls, containers and vehicles. These
stop the marker, and it slides along them. Smaller objects and doors are ignored. The floor follows
stairs and slopes. For 1.5 s after a jump only obstacles taller than 1.7 m count.

When you walk straight at an obstacle, the marker looks for the shortest way round it, through a
doorway or around a corner, and walks there at your pace. The search starts at 2 m and grows to 6 m
if you keep walking. Afterwards it catches up with your keys. If there is no way round it waits at the
wall until the next screenshot. It never passes through, however long you walk. A closed double door
or gate is a wall in the export, so the marker waits there too. Walls never change the position from a
screenshot, your sprint state or your measured speed.

In four recorded raids with 192 stretches between screenshots, the keys alone passed through walls 385
times and the marker never did, leaving out the 1.5 s after a jump. The typical position error fell
from 3.0 to 2.7 m and the mean from 5.9 to 5.5 m. You can [repeat this](development.md#replay-recorded-raids)
with your own recordings.

If data is missing, stale or damaged, the ordinary estimate carries on.

## What it does to the map

Light areas can be entered. Dark ones have a roof but no way in from the ground. Thin lines are
obstacles below 1.7 m. Roads, land, water, danger zones and stairs come from the published drawing.
Exits, spawns, labels and your marker keep their positions.

The app draws a map the first time you open it. A background thread reads the whole map once, which
takes 1–14 s and up to 250 MB. Until then you see the published drawing. To turn this off, use
**Settings > Advanced > Local walls > Draw buildings and walls from the local files**.

The result is saved in `%APPDATA%\Tarkov Minimap\mapdata\plans`, one file per map and up to 1 MB each.
The app draws a map again when its `maps/*.bin`, its floors in the map definitions or the generator
changes. To force this, delete the map's file and restart the app.

`data/drawing-fit.json` moves and scales the ten published drawings to fit the game's walls. This works
without an export too. Each entry applies only while the drawing's `viewBox` and published bounds are
the ones it was measured with.

`data/floor-heights.json` has the floors of buildings that the published heights name wrongly, also
measured in the game's walls and used without them too. `area` is the outline in game X and Z. Each
floor holds from its height up to the next one, and the last has no top. Heights are 0.1 m below the
slab, so the height of your feet and of your camera give the same floor. Below the first floor, the
published heights apply. A building is left out when the map has no floor with one of its names.

## Draw your own walls

Boxes in `%APPDATA%\Tarkov Minimap\collisions.json` take priority over an export for their map and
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

## Build the exporter

Use Python 3.13 with pip and `x86_64-w64-mingw32-gcc`, then run `python tools/geometry-export/build.py`.
It writes `dist/Geometry-Exporter-win-x64.zip`. The build downloads the
[embeddable Python runtime](https://www.python.org/downloads/release/python-31317/) and pinned wheels
including [UnityPy](https://pypi.org/project/UnityPy/).

To check it without game files, run `& ".\Geometry Exporter.exe" --self-test --output .\Exports` in
the exporter folder. For the source tests, install `tools/geometry-export/requirements.txt` into an
isolated Python environment, then run `python -B -m unittest discover -s tools/geometry-export`.

The preset names and the TGEO v1 layout follow the
[community geometry format](https://github.com/k-kujda/tarkov-pve-prestige-tracker/blob/9587ead7f797db3d96e558d7dfdf1a56f9a54b88/tools/extract_geometry.py).
Each file begins with ASCII `TGEO` and three little-endian uint32 values for version, vertex count and
triangle count. Float32 XYZ triples precede zero-based uint32 triangle index triples. Optional
`terrain_ranges` in each map's manifest entry identify complete terrain colliders by first triangle and
exclusive end index.
