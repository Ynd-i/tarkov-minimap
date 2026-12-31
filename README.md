# Tarkov Minimap

A small always-on-top map for Escape from Tarkov. It shows where you are, which way you face,
which exits you can use this raid, where your active quests want you to go, where bosses and other
PMCs can spawn, where you dropped your backpack, and (if you share an invitation code) where your
friends are.

**Windows x64** · [Latest published release](https://github.com/Ynd-i/tarkov-minimap/releases/latest)

This branch builds a Windows client in Rust with Win32, Direct2D and DirectWrite.
The portable ZIP contains the executable and this guide. The native version
is available from this branch. See [Start](#start) for build instructions.

Both versions use the same local profile. Close one before opening the other.
To try the native version without changing saved settings or progress, extract
the ZIP and run this in PowerShell from the extracted folder.

```powershell
& '.\Tarkov Minimap.exe' "--user-data=$env:LOCALAPPDATA\Tarkov Minimap Trial"
```

The first launch needs internet access for public maps and quests. Once the
cache has filled, `--offline` disables downloads and squad sharing. The
[Windows comparison](desktop/bench/README.md) explains how to replay the same
Customs route in both versions and measure RAM, CPU and GPU usage.

The default renderer uses the GPU. If your game needs more GPU time, try
**Settings > UI > Window > Render the map on the CPU**. Windows then uses its
software renderer (WARP) for Direct2D. This uses more CPU while the map moves.
Windows still uses the GPU to compose the desktop. Turn the option off to
prefer hardware rendering again. The change takes effect immediately.

## What's new in v0.1.8

- Wall guidance can resume after you walk out from under a projecting edge.
  The minimap waits until your full width clears the edge and keeps your
  original position and movement unchanged.
- The [spawn check](#check-player-starts-against-the-export) tests whether
  a rounded foot could rest on a raised surface. It also shows when a
  co-op formation works on another layout, or a whole Scav group checks
  out but individual IDs cannot be matched.

## Changes in v0.1.7

- Wall guidance can resume when your movement takes you clear of a low
  crate or similar prop. The minimap checks the ground, the nearest side
  and the space around the player before turning guidance back on.
- The [spawn check](#check-player-starts-against-the-export) can compare
  archived Scav positions with an entire named zone in the current game.
  It lists unresolved record indices by layout and source.

## Changes in v0.1.6

- Wall guidance can resume when your own movement takes you clear of an
  initial overlap. The minimap leaves the position fix and first clear step
  unchanged. It waits for the next fix if the direction or floor is uncertain.
- The [exporter](#build-the-exporter) follows the runtime scenes for Customs
  and recognizes breakable window panes on Reserve and other layouts.
  Re-export and rebuild the indexes to pick up those collision changes.
- The [spawn check](#check-player-starts-against-the-export) reports moved
  markers, floor retries and clear movement directions alongside the original
  flags. The game files and source coordinates stay unchanged.

## Changes in v0.1.5

- **Settings > Advanced > Local walls > Use local walls to guide my marker** uses an indexed
  export from your PC. It lets the marker slide along obstacles and limits
  changes to 1.5 m. Turn on **Draw wall outlines** to see a 16 m area around
  the last fix. Both features require movement tracking and a matching floor.
- The [spawn check](#check-player-starts-against-the-export) tests published
  player starts and optional local scene markers against every available layout.
  The portable app includes the reader. Geometry and recordings stay private.

## Changes in v0.1.4

- The exit list for the current raid takes priority over saved numbers and spawn estimates.
  The minimap separates PMC and Scav exits and keeps ambiguous spawn sides visible.
- PvP, PvE and seasonal profiles use their own maps, quests, player starts and boss rolls.
  Hover over a boss marker for its map-wide chance. Several bosses at one location have
  separate percentages. Markers show possible locations, never live enemy positions.
- End of the Line uses a 25 m grid with 5 m subdivisions, exits, the Woods transit and
  spawn markers until tarkov.dev publishes an interactive drawing. All heights share
  the grid. Triangles indicate destinations above or below you. No walls are shown.
- Under **Quests > This map**, timed placements show seconds. Where the source has
  coordinates but no time, enter the in-game duration in the **sec** field (1–600)
  or tick the objective yourself. Clear the field to remove your override. The value
  is saved per mode. A published time takes precedence. Without a time, standing
  still for 30 seconds only flags a possible placement. Unmapped objectives need a
  manual tick.
- **Settings > Advanced > Data** shows the app version and last refresh. The app checks for
  data older than six hours on startup and every ten minutes between raids. Use
  **Update now** for a manual refresh. If a season is unavailable, the minimap
  keeps cached seasonal data or uses regular PvP and shows a notice in Settings.

## Tracking and calibration

For a quick check, stand still, take a screenshot, turn about 90 degrees without aiming,
pause briefly and take another. **Settings > Advanced > Facing & movement** shows the last heading error.
Three closely matching ordinary turns can refine a saved calibration. Use **Measure again**
after a large sensitivity change. Sprinting and aiming need movement tracking enabled.

The tracker uses dead reckoning between fixes. It timestamps input on a dedicated thread, closes
each movement interval before a turn, and applies the screenshot at capture time. It then
replays the remaining movement with the corrected heading. A sprint has a 150 ms start
transition. Sprint diagonals use 40% sideways input before normalization (about 22 degrees).
Those values are estimates from recordings. A straight run that clearly fits walking speed
can also clear a stuck sprint toggle. Holding sprint in game gives a less ambiguous signal.

For closer tracking, aim for a fix about every 10 seconds during movement, especially after
fast turns. A manual screenshot works at any time. Automatic capture stays optional and
respects the selected minimum interval. See the warning under Automatic screenshots.

### Watch game activity without reading game memory

Start Tarkov, then run `npm run activity` in the source folder with Node 20 or
newer. The monitor runs separately from the minimap. It follows new log lines
in the latest session. Try a menu action or finish a raid and check the times
in the console. Press Ctrl+C to stop.

On Windows the monitor checks the minimap's saved log folder, Unity's player
logs and common install paths. To choose the folder yourself, pass the **Logs**
folder containing the `log_...` sessions. Steam installs usually put it under
`build`. To review the newest session from the beginning and exit, use
`--once`. Add `--logs-only` to skip the Windows socket check.

```sh
npm run activity -- "D:\Games\EFT\Logs"
npm run activity -- "D:\Games\EFT\Logs" --once --logs-only
```

- **LOG IN** and **LOG OUT** show recognized WebSocket messages, push
  notifications and explicit HTTP request methods or response codes when
  logged. For example, `userMatchOver` is an incoming notice that your match
  ended. Totals count log entries. Two entries can describe one event.
  The monitor counts other backend entries as unclassified.
- **LOG RAID** marks network game creation, raid start, movement corrections
  and raid closure. It omits positions and player IDs.
- **WINDOWS** shows changes in established TCP connection counts, remote TCP
  ports and the number of local UDP endpoints for `EscapeFromTarkov.exe`.
  The monitor waits five seconds between checks. Short connections can be
  missed. An open socket does not prove a request or a reply occurred.

The default monitor reads local files and Windows socket information. It leaves
packet capture off. A quiet log does not mean the game is offline.

#### Check packets independently of the game logs

On the Windows gaming PC, install [Wireshark 5](https://www.wireshark.org/download.html)
in its default folder with TShark and Npcap. Start Tarkov, then double-click
`Packets.cmd` in the portable activity tool or run `npm run activity -- --packets`
from source. Press Ctrl+C to stop. You can run the log monitor in a second window.

The monitor looks up sockets owned by `EscapeFromTarkov.exe`. It filters TCP
by both endpoints and UDP by local address and port, skipping shared UDP ports.
It streams packets from Dumpcap into TShark and requires a matching process ID
before showing a summary. It saves no packet files and uses no game memory,
proxy or decryption keys.

| Label | What you can tell |
|---|---|
| `PLAINTEXT` | HTTP methods, filtered paths and response codes. A response can name the request frame. Small JSON objects in HTTP, WebSocket and UDP messages can show selected fields such as `ok`, `status`, `action` and `count`. |
| `ENCRYPTED` | TShark recognized TLS or DTLS application records or selected protected QUIC v1 packets. The method, URL, body and individual request boundaries remain hidden. |
| `HANDSHAKE` | A TLS or DTLS handshake record. |
| `UNKNOWN` | The monitor cannot classify the data. Binary, fragmented, compressed or combined messages can appear here. |

For example, these **synthetic** lines show a matched request and response.

```text
14:05:10 #1 TCP 0 OUT PLAINTEXT HTTP POST /api/status {"action":"ping"}
14:05:10 #2 TCP 0 IN PLAINTEXT HTTP 200 reply to #1 {"ok":true,"status":"ready"}
```

The monitor hides query strings, replaces unfamiliar path segments with `*`
and omits arbitrary text and headers. It groups other packets by stream and
direction every two seconds. Counts refer to frames, not requests. A `?`
means the direction is ambiguous.

Capture restarts when the socket filter changes or after two minutes. Frame
and stream numbers restart too. Short connections, traffic before the first
socket check and packets without process attribution can be missed.

### Test tracking without the game

From the source folder, run `npm run lab` with Node 20 or newer. Open the local URL it
prints. Press Ctrl+C in the terminal to stop it. The lab runs without Electron, raid data,
game input helpers, or a party connection. It keeps calibration changes in memory.

1. Start with **Blocked sprint**. The teal player and the amber tracker stop at the wall.
   The grey baseline keeps moving. Switch between **Hard stops** and **Baseline**
   to inspect each prediction. Scrub past 4.30 s to see the delayed fix take effect.
   Set **Tracker wall offset Z** to 0.5 to test an inaccurate map. Set **Fix period ms**
   to 0 to run without another fix.
2. Select **Turn comparison** and press **Play**. At the defaults, 900 mouse counts turn
   the player 90° standing, 90° walking, and 45° at sprint pace. Change **World °/count**
   to 0.11 and leave **Tracker °/count** at 0.10. The first turn now misses by 9°.
   These values are degrees per mouse count, separate from the game's sensitivity slider.
3. Use **Manual** and **Record** to try your own route for up to 30 seconds. Move with
   WASD. Hold Shift to sprint, C to crouch, or E to aim. Drag horizontally on the map or
   use the left and right arrow keys to turn. Each pixel of drag supplies one synthetic
   mouse count. Press **Stop** and change a parameter to rerun the same inputs.
4. Choose **Save run** to download the settings and, for manual runs, the inputs.
   Use **Open run** or `npm run simulate -- path/to/manual.json` to repeat the test
   after a code change. Restart the lab to pick up changes to the tracker.

Select **Open door** to see a map mistake at 1.20 s. The player walks through
a 2 m gap. The dashed amber wall across it exists only on the tracker's map.
Press **Play** to watch the **Bounded guide** release the marker. Change
**Wall response** to **Hard stops** and replay the walk to see the marker stay
at the wall.

**Open door** starts in **Close-up**. Turn it off to see the full route if a
distant friend or impact leaves the view.

You can change **Wall response** on manual recordings and map candidates too.
Saved runs use `options.guidance` set to `1` for the bounded guide or `0` for
hard stops. Older runs keep hard stops. The guide uses the same correction as
indexed replay for both you and your friend. The lab builds synthetic wall
faces on a flat floor and assumes a camera height of 1.5 m. The guide can
shift the marker by up to 1.5 m. Total position error can be larger.

`npm run simulate` compares the baseline and mapped trackers.
Use `wall`, `door`, `turns`, `flick`, `stamina`, `friend`, or `throw` after `--` to run a single case.
For a frame-by-frame comparison, use `npm run --silent simulate -- wall --json`.
Add scripted inputs in [simulate.js](scripts/lab/simulate.js) as a sequence of
`[duration in ms, held key mask, mouse counts per 50 ms]` entries.

The [synthetic world](scripts/lab/world.js) moves independently. Each tracker gets an
initial position, then key changes, mouse counts, and delayed fixes through the same
functions used in a raid. World settings change the simulation. **Tracker °/count** sets
the tracker's initial calibration. The world applies the sprint cap every 50 ms, while
the tracker allows a short burst for batched mouse reports. Both trackers receive the
same inputs and fixes. Only the mapped tracker receives wall geometry.
Neither receives the world's collision decisions.

**Friend signal gap** drops two seconds of updates. A second tracker sends its estimate
and velocity every 500 ms through a simulated delay to the minimap's marker smoothing
code. **Throw range** uses the same illustrative curve and world obstacles for both throws,
even with a wall offset. Impact error isolates the effect of position and heading drift
on first contact. The skill scale, trajectory, and test obstacles are synthetic. Throws have no
bounce. Use recordings to check game accuracy before changing live tracking defaults.

### Test sprint fatigue and SPT spawn points

Open **SPT · Endurance** in the lab or run `npm run simulate -- stamina`.
The 28-second route has no walls or follow-up fixes. Use **Baseline** to see
the fixed sprint turns. Switch to **SPT + hard stops** for predicted stamina.
Change **World start %** to 80 while leaving **Tracker start %** at 100 to
see how an incorrect initial estimate affects the path. Set **Sprint response**
to **SPT** to use the same model on a manual route or community map.
Existing scenarios and the live tracker keep their fixed turning defaults.

The [archived SPT settings](https://github.com/sp-tarkov/server-csharp/blob/fe74b07c6361e2c6d1532dc21ba1c3b981d88d93/Libraries/SPTarkov.Server.Assets/SPT_Data/database/globals.json#L36595-L36650)
give a capacity of 115, sprint drain of 4, base recovery of 4.5 and a sprint
sensitivity lower limit of 0.5. We interpret the rates as units per second,
recover when walking or resting and require a Shift release after exhaustion.
The lab multiplies sprint sensitivity and the turn cap by
`lower + (1 - lower) × (remaining / capacity) ^ exponent`.
At half stamina the default factor is 0.75. This curve, its effect on the cap
and the recovery rules are assumptions. The tracker estimates its own stamina
from its movement, using the original rates and an exponent of 1.

To run the paired checks without recordings, first build the community geometry
as described below. Then run these commands from the source folder.

1. Run `npm run spt:data -- --fetch` once to cache player spawn coordinates,
   headings and stamina settings from a pinned [SPT database](https://github.com/sp-tarkov/server-csharp/tree/fe74b07c6361e2c6d1532dc21ba1c3b981d88d93/Libraries/SPTarkov.Server.Assets/SPT_Data/database/locations).
   Or use `npm run spt:data -- "path/to/database"` with the same 14 location
   folders and `globals.json`. The cache stays under `dist/lab`.
2. Run `npm run test:spt` offline. For individual measurements use
   `npm run --silent test:spt -- --json`.

The turn check pairs 15-second sweeps, flicks and recovery runs at 60%, 80%
and 100% initial world stamina with exponents 0.5, 1 and 2. Each runs both
without fixes and with a fix every 4 s arriving 300 ms late. The tracker starts
full. The report averages absolute heading error and horizontal distance error
across 50 ms samples. The nonlinear and fix rows are subsets of the 54 trials.
Six extra controls disable drain to measure the cost of predicting fatigue
when the world has none.

The collision check walks forward for 2 s from each eligible spawn, with no
turns or fixes. It counts duplicate records and disabled variants separately.
It skips missing floors, empty 32 m windows and starts inside padded obstacles.
Both the world and mapped tracker use the same drawing. Agreement checks the
movement code. Only independent observations can establish raid accuracy.

### Test geometry from community map drawings

The lab can build candidate obstacles without game files or recorded raids. It reads
straight paths tagged `wall` or `fence` on known floors of the
[community SVG maps by Shebuka](https://github.com/the-hideout/tarkov-dev-svg-maps).
See the project's [license](https://github.com/the-hideout/tarkov-dev-svg-maps/blob/main/LICENSE.md)
and [use restrictions](https://github.com/the-hideout/tarkov-dev-svg-maps#%EF%B8%8F-license--use-restrictions).
The lab keeps the drawings and extracted lines locally under `dist/lab`. The live
minimap never loads these candidates.

1. Run `npm install` in the source checkout to install the development dependencies.
2. Run `npm run geometry` to use the Windows app's cached `mapdata` folder or the
   lab's local cache. To select a cache, run `npm run geometry -- "path/to/mapdata"`.
   It should contain `svg/` and optionally `mapdefs.json`. With no cache, use
   `npm run geometry -- --fetch` to populate the lab cache from the bundled map URLs.
3. Run `npm run test:geometry` to check every clear approach against the source lines.
   The Factory ground-floor check also crosses a gap and tests the walls on both sides.
   Use `npm run simulate -- maps` for one baseline comparison per extracted layer.
4. Restart `npm run lab`. Choose a floor under **Map candidates** and select an
   **Approach**. The light lines mark estimated obstacles. Toggle **Source drawing**
   to check their alignment. Use **Record** to explore the area or **Use preset**
   to repeat the scripted approach. The dashed square bounds the 32 m test area.
   Saved map runs check the geometry revision before replay.

`dist/lab/geometry.json` stores each line as `[x1, z1, x2, z2]` in game metres,
grouped by map and SVG floor. The extractor preserves breaks and skips curves,
duplicates and off-drawing segments. It ignores building fills, stairs and floor
outlines. The bundled definitions provide wall paths on three Factory floors and
ground-level fence paths on nine other maps. Icebreaker, The Lab and The Labyrinth
use tiles. The generated grid for End of the Line has no wall or fence data.

The lab assumes a 0.20 m obstacle width and 2 m height. Short boxes approximate
diagonals. Both simulations use the same candidate geometry by default. Their
agreement checks the movement code. The separate line check measures how far
the approximation moves first contact. Neither check establishes whether a
fence can be crossed in a raid. Try a wall offset to see how alignment affects drift.

### Bring collision data from a Windows installation into the lab

The [portable exporter](tools/geometry-export/README.txt) runs separately from the
minimap. Close the game, extract **all** of `Geometry-Exporter-win-x64.zip` outside
the game folder, and double-click **Geometry Exporter.exe**. If it cannot find the
installation, drag the game folder onto the EXE. Allow space for the archive and
one uncompressed map. Keep the resulting `Exports/Tarkov-geometry-*.zip` private.

Unpack the result under `dist/lab/import` here. Check `manifest.json` for each map's
status, scene issues and collider counts. Missing maps have no matching preset.
Failed maps have no usable surfaces. Partial maps can still be tested. The exporter
checks 13 known presets and any additional `*_preset.bundle` files it finds.
It reads local Unity scene data and never starts or attaches to the game.

Run `npm run simulate:export -- dist/lab/import/maps/factory.bin X FLOOR_Y Z HEADING`
with a clear starting position in game metres, the height of the **floor** and a
heading in degrees (0 faces +Z, 90 faces +X). The command scans one map and runs a
two-second walk without position fixes. Add `--json` for both predictions and the
simulated position. A flat spot near a wall or a doorway works best.

To check the whole transfer without game files, use PowerShell in the exporter folder.
Run `& ".\Geometry Exporter.exe" --self-test --output .\Exports` and unpack the
synthetic ZIP under `dist/lab/import`. Then run
`npm run simulate:export -- dist/lab/import/maps/synthetic-wall.bin 0 0 0 0`.
The 0.30 m player radius and 0.10 m wall padding stop the player at 2.40 m.
The baseline reaches 6.00 m.

The exporter writes world-space triangles for boxes, spheres, capsules, meshes
and terrain. It filters triggers, inactive objects and known dynamic objects.
It follows the runtime preset and its children, excluding disconnected editor
data for other maps. It omits breakable panes linked to active window scripts
and keeps the frame and unrelated colliders. The manifest reports the omitted
pane count and lists any zero-thickness panes under `degenerate_windows`.
It cannot reproduce runtime changes, all door states or exact cooked physics
shapes. The lab samples 17 horizontal slices from 0.10 to 1.70 m above the
floor in a 32 m window and uses the same box approximation as the drawing
tests. Slopes can look like walls and small objects can fall between slices.
The simulated player and tracker in this single-map check share these obstacles.
The live minimap uses a separate triangle index, described below.

#### Build the exporter

Use Python 3.13 with pip and `x86_64-w64-mingw32-gcc`. Run
`python tools/geometry-export/build.py` to create the ZIP under `dist`.
The build downloads the [embeddable Python runtime](https://www.python.org/downloads/release/python-31317/)
and pinned wheels including [UnityPy](https://pypi.org/project/UnityPy/).
For source tests, install `tools/geometry-export/requirements.txt` into an
isolated Python environment, then run `python -B -m unittest discover -s tools/geometry-export`.

The map preset names and TGEO v1 layout follow the
[community geometry format](https://github.com/k-kujda/tarkov-pve-prestige-tracker/blob/9587ead7f797db3d96e558d7dfdf1a56f9a54b88/tools/extract_geometry.py).
Each file begins with ASCII `TGEO` and three little-endian uint32 values for version,
vertex count and triangle count. Float32 XYZ triples precede zero-based uint32
triangle index triples. Optional `terrain_ranges` in each map's manifest entry
identify complete terrain colliders by first triangle and exclusive end index.
Older exports still work. Only the terrain retry needs those ranges.

### Use an indexed export in the minimap

1. Unpack your private TGEO v1 export under `dist/lab/import` in the source
   checkout. Run `npm run geometry:index -- --jobs 2` to build a local
   `index/*.tidx` beside `maps/*.bin`. For another folder, pass it before
   `--jobs`. Rebuild after replacing, re-extracting or touching the binaries.
2. Restart the minimap or choose the folder containing `manifest.json`,
   `maps` and `index` under **Settings > Advanced > Local walls**. **Auto** looks in
   `%APPDATA%\Tarkov Minimap\geometry`, then `dist/lab/import` when running
   from source. A portable copy also looks for `geometry` beside its EXE
   and `lab/import` in the parent of the EXE's folder.
3. Keep movement tracking and **Use local walls to guide my marker** on.
   At the next fresh fix the settings panel shows the loaded scene, partial
   coverage or why guidance is unavailable. The optional teal outlines show
   nearby surfaces at that fix. They disappear on a different floor or when
   you move outside the 16 m circle. The app ships with outlines off.

The loaded scene selects the index, even when two variants use the same
artwork. Factory Event and Laboratory Event use their own geometry over
the base map. Browsing another map leaves tracking on the detected scene.
Only one map is open at once. The reader checks index metadata and validates
pages as it loads them. Missing or stale data, an unknown layout, an unsafe
starting position or an unreadable page leaves the ordinary estimate available.

Log corrections report a position near the feet. Screenshot coordinates
describe the camera. For a screenshot the app looks for the nearest walkable
surface 0.15–1.95 m below the camera. This only sets the height for wall tests.
The native app cuts the export 0.9 m above the floor and keeps outlines at least
1.5 m across, such as walls, containers and vehicles. These stop the marker
until the next fix, and it slides along them. Smaller objects and doors are
ignored. The floor follows stairs and slopes. For 1.5 s after a jump only
obstacles taller than 1.7 m count.

When you walk straight at a wall, the marker looks for an opening up to 2 m to
either side and moves to it. If you keep walking for 6 m without one, you are
probably not where the marker is, so it follows you to the other side.
Collision never changes the reported fix, sprint state or measured speed.
In four recorded raids it cut passes through walls from 394 to 32 over 192
stretches between screenshots. The typical position error stayed about the
same (3.0 to 2.9 m). To repeat this, set `MINIMAP_REPLAY` to a copy of the data
folder with a `sessions.json`, set `MINIMAP_GEOMETRY` to the export and run
`cargo test --release --lib -- --ignored --nocapture recorded_raids`.

The Electron version keeps the earlier guide. It adjusts by up to 1.5 m and
stops after a jump or once the position is uncertain.

### Draw the map from the export

The native app also uses the indexed export to draw buildings, rooms, walls,
fences and vehicles where the game has them. Light areas can be entered. Dark
ones have a roof but no way in from the ground. Thin lines are obstacles below
1.7 m. Roads, land, water, danger zones and stairs come from the published
drawing. Exits, spawns, labels and your marker keep their positions.

The app does this on its own the first time you open a map. A background thread
reads the whole map once, which takes 1–14 s and up to 250 MB. Until then you
see the published drawing, and also if there is no export or the map only has
tiles. To turn it off, use **Settings > Advanced > Local walls > Draw buildings
and walls from the local files**.

The result is saved in `%APPDATA%\Tarkov Minimap\mapdata\plans`, one file per map
and up to 1 MB each. It is made from game files, so keep it private like the
export. The app draws a map again when its `maps/*.bin`, its floors in the map
definitions or the generator changes. To force this, delete the map's file and
restart the app. After a new export, build the index first as described above.

`data/drawing-fit.json` moves and scales the ten published drawings to fit the
game's walls, with or without an export. Each entry applies only while the
drawing's `viewBox` and published bounds are the ones it was measured with.

### Set the movement speed yourself

If your marker runs ahead of you or falls behind, change **Normal speed** or
**Sprint speed** under **Settings > Preferences > Movement speed**. Each step is
0.1 m/s and applies at once. **Measure automatically** goes back to the speeds
measured from your screenshots.

### Test the wall guide without an export

Run `npm run test:guidance` for all synthetic cases. Use
`npm run test:guidance -- --case door-blocked` to walk through an open door
that the map shows as closed. Compare it with `--case door-clear` on the same
path. For the full results, run `npm run --silent test:guidance -- --json`.

The [experiment](scripts/lab/guidance-check.js) drives two trackers with
identical inputs. The [world](scripts/lab/world.js) moves the player against
its own obstacles. Only the guided tracker gets the proposed wall triangles.
It uses TGEO vertex precision, the camera height check and the same bounded
correction as indexed replay.
Each ten-second route starts with a known position. Later screenshots arrive
300 ms after capture, at intervals of either one or ten seconds.

- **Mean** compares horizontal error in metres with keys alone and with
  guidance. Positive **saved** values mean the guide reduced the error.
  Each frame represents 50 ms of the same walk. The counts measure time
  spent better, within 1 cm of a tie, or worse.
- **Worst** shows the largest guided error and its time. **Max shift** shows
  how far the guide moved the marker relative to the ordinary estimate.
  The 1.5 m limit applies only to that shift.
- **Hit/map/fix** counts intervals with a predicted contact, intervals with
  usable guidance, and all intervals between fixes. A clear floor counts
  as usable even when the map omits a wall. The JSON reports errors just
  before each correction as separate means.

With ten seconds between fixes, the false door can shift the marker by
1.5 m and release it before the next screenshot. A check at that screenshot
alone misses the error. These trials test the guide on synthetic surfaces.
Use independent raid recordings to assess a real map.

### Check player starts against the export

With the indexes built, run the following in the source checkout.

```sh
npm run spt:data -- --fetch
npm run geometry:spawns -- --fetch --manifest dist/lab/import/manifest.json
npm run test:export -- --jobs 4
```

The first two commands cache the pinned SPT data and current regular, PvE
and seasonal feeds. The collector keeps player-tagged starts, including
duplicates across sources. Use `--build` in place of `--fetch` for an
offline rebuild of the combined file.

For layout-specific checks, including event variants without published
starts, use the exporter's Python environment and the same game build.

```sh
python -B tools/geometry-export/spawn_markers.py
npm run geometry:spawns -- --build --markers dist/lab/scene-markers.json --manifest dist/lab/import/manifest.json
npm run test:export -- --jobs 4
```

The optional scan reports active standard and co-op scene markers separately.
These diagnostic groups cannot establish which starts the server selects.
If event data is absent, borrowed base-map probes appear in their own group.
Rebuild the SPT cache, scene scan and combined file for the new comparisons.
Older caches still work. Existing geometry and indexes from 0.1.6 can be reused.
For group comparisons, rebuild the SPT cache with 0.1.8 to retain the size
of each group before filtering player records. The 0.1.7 scene scan still works.
Each walk lasts two seconds at 3 m/s with 50 ms steps. A missing heading
gets four cardinal directions. The scorer excludes overlapping and unsupported
starts and records them for diagnosis. Floor support allows a walkable surface
up to 1 m below or 0.25 m above a reported start.

`dist/lab/real-spawn-check.json` contains per-source, per-layout and individual
results. It compares unobstructed motion, a full collision stop and the bounded
live marker with a separate solver on the same static triangles. Agreement
checks the algorithm. Raid accuracy requires real positions.

The original records and scores stay intact. The report keeps three extra
checks separate from them.

- **Retries** use a unique spawn ID in the same scene and all three current
  feeds, an agreed height at the exact same X/Z, or a vertical drop of up to
  4 m onto a continuous, open terrain footprint. Each candidate records its
  basis and source index. A simulated drop is a hypothesis about the floor.
  For archived Scav overlaps, a separate `zonePose` retry can test a
  corroborated position when IDs differ. Its limits are described below.
  For an embedded scene marker, `capsuleSupport` tests a rounded foot on a
  closed surface above terrain at the original X/Z and yaw. It requires
  one walkable contact with the full 0.30 m radius, no interference and
  open sky. The alternative height is a static hypothesis. The 2D walk
  uses that fixed height and cannot prove that the entire route is walkable
  in 3D. The minimap never applies this height to a live fix.
- **Departures** compare the rest of an original walk only after both solvers
  agree on a clear, supported position. Movement before that step follows
  unadjusted input.
- **Directions** try headings at 5° intervals for overlaps. The successful
  headings are in `clearDirections`. A possible way out does not establish
  which way the player actually moved. These records can also have retries,
  so adding the three counts can double count a source row.

Use the report's `review` totals for a count without overlap. Each flagged
row is assigned its first applicable result in order of a successful retry,
departure on an original walk, departure on an alternate heading, or unresolved.

The optional `zoneMarkers` list comes from linked, active Scav triggers in
the layout's AI scenes. These markers supply evidence only. They add no
player records or collision surfaces. A retry requires at least three
members of the same named zone and a unique pairing in both directions
within 1 m for every member. Heading, trigger radius, spawn delay and
roles must agree. All three feeds must also agree on a clear position for
every member. The local trigger radius is unrelated to the 0.30 m player
radius. A `zonePose` result shows that the current pose works. It does
not prove continuity of a changed ID or replace a live fix.

Two comparisons help explain records that remain unresolved.

- `archiveClusters` checks a complete group of older unnamed Scav starts
  against a named zone. A majority of the old positions must pair uniquely,
  and the ambiguous remainder must be closer to each other than to any
  outsider. Every current member must pass both start checks and match all
  three feeds. The report keeps both sets of indices without choosing an alias.
- `layoutComparisons` looks for other complete layouts with a one-to-one
  match of every co-op position and heading. It lists which flagged points
  pass in those layouts. Each layout keeps its own walls, floors and score.

To compare recorded fixes, create a local JSON file mapping recording folder
names to exact export names, for example `{"test-run":"factory-night"}`.
Run `npm run replay -- "C:\path\to\Tarkov Minimap" --geometry dist/lab/import --sessions sessions.json`.
Add a minimum interval in seconds after the data folder to test less frequent
fixes. Add `--json` for aggregate metrics. No recordings or settings are changed.

### Use hand-authored walls in a raid or replay

Matching boxes in `collisions.json` next to `settings.json` take priority over
indexed geometry for their map and height. These explicit obstacles retain the
original hard stops and operate independently of the local geometry switch.
Restart the app after editing the file. A missing or invalid file is ignored.

This example uses a **fictional** map and session. Replace them with the detected map
key, verified obstacle bounds and recording folder names.

```json
{
  "maps": {
    "test-yard": [
      { "x1": -3, "x2": 2.5, "z1": 6, "z2": 7, "y1": 0, "y2": 3 }
    ]
  },
  "sessions": { "test-run": "test-yard" }
}
```

Use game coordinates in metres. Each rectangle covers a solid section of wall. Leave
gaps for openings. The last screenshot or log position selects walls with `y1 ≤ y < y2`.
Between fixes, the tracker allows 0.30 m clearance, stops motion into a surface and
preserves motion along it. Contact ends sprint until the next tap or release of Shift.
Blocked intervals do not train walking or sprint speed. A wrong map can increase error.
Stairs, doors that change state and vaulting still need fresh fixes.

`sessions` is optional for live use. For replay, map each `recordings/<session>/trace.log`
folder to its map key. Each trace should cover one map. Run the following in the source
checkout with the data folder described below.

```sh
npm run replay -- "C:\path\to\Tarkov Minimap" --compare
```

The comparison uses identical controls, initial calibration and screenshot timing.
It scores paired position estimates immediately before each fix, including stationary
pairs. **Mapped** counts pairs starting on a covered floor. **Contacts** counts pairs
where the tracker predicted contact. Positive mean metres saved indicate less error.
Improved and worse counts ignore changes of 1 cm or less. The command reports skipped
sessions and fails if no mapped pairs are available. Keep wall measurements independent
of the recordings used for evaluation.

### Measuring changes offline

Run `npm run replay` from the source folder to compare predictions immediately before each
recorded screenshot with its filename. To test longer gaps, use
`npm run replay -- "C:\path\to\Tarkov Minimap" 60`. The folder must contain `settings.json`
and `recordings/<session>/trace.log`. Recorded lags from `accuracy.jsonl` are used when
available. The fallback is 300 ms. The replay simulates the original toggle controls,
0.7/0.5 sensitivities and a 50 ms movement timer. It skips log corrections, and one older
recording lacks the aim button. The script reads local data only and sends no input.

On four local recordings with usable screenshots, using the same starting settings for each
version and all available screenshot pairs, the results were as follows.

| Metric | 0.1.1 | 0.1.2 |
|---|---:|---:|
| Median position error, 97 pairs with at least 5 m actual displacement | 7.76 m | 2.86 m |
| 90th percentile position error | 19.77 m | 16.13 m |
| Position misses over 10 m | 32 | 17 |
| Median absolute heading error, 192 pairs | 5.42° | 4.23° |
| Heading misses over 25° | 46 | 37 |

These recordings include practice turns and were also used to tune the model. New raids can
differ. Keeping only screenshots at least 60 seconds apart left 35 heading checks and a
median miss of 38.76°. Inputs alone cannot show exactly how a collision, stamina or a scope
changed the view. A fresh screenshot anchors both position and heading.

## How it knows things

- **Your position**: the game puts your coordinates and facing into the *file name* of every
  screenshot it saves. The minimap watches the Screenshots folder for new file names. Press your
  in-game screenshot key (PrtScn by default) whenever you want the true position. Now and then the
  game also writes your position into its own log (when the server corrects your movement); those
  lines are picked up too. Optionally the minimap presses the screenshot key for you while a raid
  runs. This is off unless you switch it on. See [Automatic screenshots](#automatic-screenshots) for the risks.
- **Facing between screenshots** uses Windows Raw Input to count sideways mouse
  movement while you look around. To calibrate, take two screenshots a few
  seconds apart with a quarter turn in between. The minimap refines the
  calibration as more consistent pairs arrive. Its estimate accounts for
  sprinting at half sensitivity, a turn limit of about 420 degrees per second
  and aim sensitivity scaled by 0.67. Each new screenshot corrects the arrow.
- **Position between screenshots** uses the configured movement keys (forward,
  back, left, right, sprint, crouch, prone, slow walk and jump) and the aim
  button, including tap or hold behavior. The marker moves along your heading
  at running or sprinting speed. The minimap learns these speeds from a pair of
  screenshots with a fairly straight run in between, or, once fifteen stretches between screenshots
  have been seen, from all of them together (only if that clearly beats the speeds in use). The
  dashed ring around the arrow is how far off the estimate is likely to be by now; it grows as you
  move and closes at the next screenshot. Its size is not fixed: it is scaled so that the real
  position fell inside it in about three of the last four checks.
- **When and why it was wrong**: whenever a screenshot shows the arrow was far off (facing by more
  than 25 degrees, or the position outside the ring), the minimap works out which other reading of
  the same mouse and key activity would have been right (not sprinting after all, turning at half
  speed, aiming, turning fast while the picture was taken, a long gap) and notes it.
  **Settings > Advanced > Facing & movement** shows the latest correction and the total.
  All of them are in `accuracy.jsonl`.
- **Current map, PvP / PvE / season, PMC or Scav raid, raid start and end, your quests**: read from the
  game's own text logs (`<game folder>\Logs`). Quests you accept or finish in game appear and
  disappear by themselves; no account or tracker website is needed.
- **Exits for your character and spawn.** The minimap uses game logs to identify your PMC or
  Scav. If it cannot tell, both sets stay visible. You can correct the character for this raid
  under **Quests > Exits > Character this raid**. The next raid starts on Auto.
  - **PMC** — Your first position from a screenshot filename or game log in the opening 20
    seconds is compared with known spawn points (`data\exit-rules.json`). A clear match filters
    out exits for other spawns. A nearby estimate is marked "likely". A late or ambiguous
    position, a transit arrival or a map like Ground Zero keeps all spawn sides in view.
    Moving across the map does not change your spawn. Corrections for a spawn place are saved
    in `quests.json`.
  - **Scav** — You see possible Scav and shared exits until the minimap reads your assigned
    exits from the game's list. Scav assignments apply to one raid only.
  - Hollow markers indicate extra requirements or uncertain availability. The tooltip explains
    what you need. Each raid's decision is recorded in `raids.jsonl`.
- **The game's numbers for your exits (EX1, EX2, ...)**: in a raid the game lists your exits as
  EXFIL01, EXFIL02, ... (press O twice). The minimap shows the same numbers, so "EX3" on the
  minimap is EXFIL03 in the game. The game writes that list to no log and no public data holds
  its order, so the minimap reads it from the game's own picture. The game shows the list by
  itself for a few seconds when a raid starts. If the minimap takes the screenshots for you, it
  asks for one about 3 seconds into the raid, and for another at 5.5 seconds if the complete list
  was not read yet. Otherwise press your screenshot key while the list is up. To update it later,
  press the game's "time and exits" key: the minimap waits 2 seconds for the list to come up,
  then asks for up to three pictures and stops once it has read the complete list. O twice is only the default: the minimap follows the key
  or mouse button and the press type set in the game, but not a combination of two keys. The picture
  **file** the game saved is read locally using Windows text recognition.
  A complete read takes precedence over spawn estimates and saved numbers.
  A partial or conflicting read leaves the current selection alone. PMC numbers can be saved
  for the same map and spawn side when the side is known. Ground Zero includes a default order
  (`data\exit-order.json`). You can also set PMC numbers by hand under Quests > Exits.
  By default, only numbered exits appear once a list is available. You can include unlisted
  exits such as co-op and secret exits or turn off reading the list in **Settings > Map > Exits**.
- **Quest requirements done during the raid**: the game logs when a whole quest is finished, not
  when one requirement is. The minimap ticks a requirement itself when a screenshot shows you
  inside a "go there" zone, when the corrected path between two screenshots clearly crossed it, or
  when you stood still inside a "plant / mark / stash" zone for as long as the planting takes
  (`data\plant-times.json`). Stopping at the place of a quest item only fades the marker
  ("probably"), because picking it up cannot be seen. Kills, hand-overs and found-in-raid items
  are never guessed. A wrong tick is undone by clicking it under Quests.
- **The quest route** (`src/route.js`): every open requirement with a place becomes a stop; places within
  75 m of each other share one. The order is the shortest way from the first position of the raid (take a
  screenshot right after you spawn) through all stops to one of your exits: exact up to ten stops, a close
  approximation beyond. It is measured in straight lines, without walls or locked doors. Quests of tier S
  (0.75 standing or more) and A (0.25, or 65 000 experience) always make the route; B joins when it adds at
  most 200 m, C at most 100 m. Your own choice in the list overrides that. Before a raid the order is
  provisional. What to bring (markers, items, keys, weapons, hours) comes from tarkov.dev; the minimap
  cannot see your inventory, so you tick off what you have. PMC raids only.
- **Backpack**: a double press of the game's "drop backpack" key (read from the game's control
  settings) while in a raid marks the place; the ring around the mark is how uncertain the place
  was and closes at the next screenshot. The key is seen, not the backpack: right-click the mark to
  remove it after picking the pack up again. It is cleared when the raid ends.
- **Boss and PMC spawn points** come from the selected tarkov.dev mode. The packaged
  data provides an offline fallback for older caches. Spawn-side filtering uses
  the bundled exit rules. Unmatched new markers have no inferred side.
  PMC spawn points disappear a chosen time
  after the raid starts (3 minutes by default).
- **Maps, exits and quest locations**: downloaded from [tarkov.dev](https://tarkov.dev) and saved
  on this PC (`%APPDATA%\Tarkov Minimap\mapdata`), including the map pictures. After the first
  start the minimap works without a connection; the data is refreshed in the background.

It only reads those files and listens: to sideways mouse movement, to whether those nine movement
keys and the aim button are held, and to presses of the "drop backpack" key and the key for the
game's exit list, all only while the game is the window in front. It sees no other keys. It does not read the game's memory, inject anything or capture the
screen, and it sends no input unless automatic screenshots are switched on. Each kind of listening
can be switched off under Settings.

### Automatic screenshots

**Settings > Advanced > Automatic screenshots** lets the minimap press the
game's screenshot key, at most every 5 seconds to 2 minutes (your choice, a minute by default).
This is off unless you switch it on. Pictures stay local. Friends receive coordinates.

**Settings > Advanced > Screenshots** shows your **Screenshot key** even with automatic screenshots
off. If two single keys are bound, the first is used by default. Select the other one here to
use it instead. This leaves Tarkov's controls unchanged. The app checks Control.ini every five
seconds and before each press, and only uses keys currently bound to Screenshot in Tarkov. Under
**Advanced > Facing & movement**, hover over Control.ini to check its path or choose the folder
containing it. If no position arrives within five seconds, check the Screenshots folder and take
a manual screenshot during the raid to resume.
For closer tracking with friends, try a 10-second interval. With a friend active on this map,
smart capture also triggers after 5 m of travel, 4 m of uncertainty or 8 degrees of facing doubt,
always respecting the selected interval for periodic shots.

With "Only when my position or facing has become uncertain" on (the default), it presses only once
the ring around your position has grown to 8 m or the doubt about your facing to 12 degrees; while
the estimate still looks good it waits up to twice the chosen interval, and it does not press at
all while you stand still. A jump or climb, or a second tap of sprint, also counts as uncertain: a
picture follows 1.5 s later, if the chosen interval has passed. Fewer pictures cost accuracy: in the two recorded raids a picture every
10 s left the position typically 6 m off, one every 30 s about 10 m, one every minute about 20 m
(and the facing wrong by more than 25 degrees in about half the checks).

**Automatic screenshots simulate a key press.** This may trigger anti-cheat or
violate game rules. Leave the feature off and use manual screenshots if unsure.
This is the only feature that sends input. It requires an active raid in the
game log, the game in front, a hidden pointer and the fire button up. By default,
the minimap moves the screenshots it requested to the Recycle Bin after reading
them. You can change that behavior in Settings.

## Start

Extract `Tarkov-Minimap-Native-<version>.zip` and open `Tarkov Minimap.exe`.
The app runs without a browser runtime or separately installed helpers.

To build on Windows, use Rust 1.85.1 or later with the MSVC C++ build tools
and Windows SDK. Run the following from the repository root.

```powershell
cargo test --locked --manifest-path desktop/Cargo.toml
cargo run --release --locked --manifest-path desktop/Cargo.toml
```

With Node.js 20 or later, `npm start` also launches the native app on Windows.
`npm run package:native` writes the portable folder and ZIP to `dist\`.
`npm run package` selects that same build on Windows. The separate lab and
activity monitor still use Node.js. Install their dependencies with `npm ci`.
For comparison, `npm run start:electron` and `npm run package:electron` use the
previous implementation. On other operating systems `npm start` keeps using
Electron. For a Windows cross-build see the [benchmark instructions](desktop/bench/README.md).

Use `--hidden` to start in the tray, `--no-focus` to preserve focus or
`--no-refresh` to skip automatic catalog updates when usable data is cached.
You can override game folders with `--logs-dir=PATH`, `--screens-dir=PATH` and
`--controls-dir=PATH`. Quote the entire argument when a path contains spaces.

The game must run in **Borderless** mode for a window to sit on top of it.

### First start on a new PC

1. Connect to the internet for the first start. The app downloads map and
   quest data first and fills the map cache in the background. By default
   it saves everything under `%APPDATA%\Tarkov Minimap`.
2. The game folder is found by itself (from the game's own Unity log and from Windows' list of
   installed programs). If the window says "Game folder not found", open
   **Settings > Advanced > Game logs > Change folder** and pick `<game folder>\Logs` (Steam:
   `...\Escape from Tarkov\build\Logs`).
3. The game creates its Screenshots folder with the first screenshot. Until then the window says
   so; take one screenshot in the game and the minimap picks the folder up within a few seconds.
4. Take a screenshot (PrtScn by default) as soon as you spawn to place your marker and identify
   your PMC spawn. The game also lists your exits for a few seconds then, and again when you press
   O twice: take a screenshot while the list is visible to read them. A second screenshot after a quarter turn also lets the marker follow your
   mouse between screenshots.
5. Automatic screenshots are **off** unless you switch them on (see above for what that means).

### Friends

**If a friend is missing**, open **Settings > Preferences > Friends** on both PCs. If a friend is
online and waiting for a position, have them check their key under **Settings > Advanced >
Screenshots**. For example, if it shows F12, they press F12 once in Tarkov after spawning. The game
must save a PNG with coordinates in its filename in the folder shown there. A screenshot saved by
another app won't work. If the minimap shows no raid during play, check **Settings > Advanced >
Game logs**. If both players see their own markers, check the invitation code, connection and
displayed map on both PCs.

Under **Settings > Preferences > Friends**, one person presses "Create invitation" and gives the 12-character code to the
others, who enter it under "Join". From then on every minimap in the group sends its own position
(as it works it out from its own screenshots and keys), map, facing, speed and direction of movement and
how uncertain it is, only while in a raid, plus the name you typed. A stop, a turn, a change of pace or a
corrected position goes out within a tenth of a second (ten messages a second at most, two while
walking straight on). Between messages the marker moves at the last reported
speed. The earlier Electron replay of two raids placed it typically 0.1 m
from the friend's own estimate. The roughly 30 ms relay delay measured on
one PC can differ between homes. **Settings > Preferences > Friends** shows your connection.
Any position error on a friend's own minimap carries over to yours.

Each friend has a local tag such as **M1** beside their name. When the map follows you,
friends near the edge or out of view have the same tag on an arrow in their colour.
These numbers stay with connected friends as others join or leave. Other PCs can assign
different numbers. A solid name tag means the friend is within 40 m horizontally. ▲ and ▼
mean their reported height is more than 3 m above or below yours. Slopes and old height
readings can make this misleading.

If the last update showed movement, the marker becomes hollow after two seconds without
a current report. The limit is 12 seconds for stationary friends and older versions that
send no velocity. A hollow marker shows the last reported position and its age. If a
friend starts moving during a signal gap, the map cannot tell until the next report.
After a minute of silence the friend disappears. Even a fresh marker can be several
metres off. Confirm who you see in the game.

The messages go through three public relay servers (`broker.emqx.io`, `broker.hivemq.com`,
`test.mosquitto.org`) and are encrypted with a key made from the code, so the relays and anyone
without the code see only that this PC is connected (its internet address), not names or
positions. Nothing is sent before you create or join an invitation; "Leave" stops it.

## Use

| Action | How |
| --- | --- |
| Update my position | take a screenshot in raid |
| Correct the character | Quests > Exits > Character this raid (Auto, PMC or Scav) |
| Correct your PMC exits | Right-click an exit to hide it. Before the list is read, click the spawn side in the bottom line or press `Ctrl+Alt+E` to change it. |
| See where other PMCs can have started | Adjust how long the red diamonds appear under Settings > Map > Markers. |
| See where bosses can be | the light-violet markers with the boss's name; the tooltip says in about how many raids of 100 |
| Find my backpack again | double-press the drop key as usual; the orange mark and an edge arrow lead back; right-click it to remove |
| Decide which map to play | Quests > Ruta: maps ranked S to C by the trader standing (then experience) your open quests on them pay, each with what to bring |
| Prepare for a raid | Quests > Ruta > a map > Qué llevar. Tick off the items and keys you have packed and check the required gear. |
| Follow a quest route | Quests > Ruta > a map. Choose quests under Misiones and review the stops under Recorrido. The in-raid map shows a route line and numbered stops. |
| Be told when a quest is near | Set the flashing border and alert distance under Settings > Map > Quests & route. |
| Show only one trader's quests, or only those that pay standing | Quests > This map: the trader list and "Pays loyalty" |
| See my friends | Create or join an invitation under Settings > Preferences > Friends. |
| Have it there when a raid starts | Settings > Preferences > Startup controls automatic locking and the optional Windows sign-in entry. |
| Make the arrow follow the mouse | once: two screenshots a few seconds apart with a quarter turn in between |
| Make the arrow move with me | a screenshot before and after a straight run of 3 seconds or more (once sprinting, once running) |
| Have the screenshots taken for me | Read the warning under Settings > Advanced > Automatic screenshots. |
| Show / hide the minimap | `Ctrl+Alt+M` or the tray icon (`Ctrl+Alt+H` if another program already owns `Ctrl+Alt+M`) |
| Lock (clicks pass through to the game) / unlock | `Ctrl+Alt+L` or the tray icon |
| Zoom | mouse wheel, or `Ctrl+Alt+Up` / `Ctrl+Alt+Down` |
| Fit the whole map to the window | Turn off Auto zoom under Settings > Preferences > Raid zoom. |
| Next quest place as destination | `Ctrl+Alt+N`, or click a yellow marker |
| Mark a quest place as done | right-click its marker, or tick it under Quests |
| Move / resize | drag the top bar or the bottom line / drag the window edges |

### Raid zoom

Open **Settings > Preferences > Raid zoom**. Turn **Auto zoom** off to fit the whole map
to the window, including when you resize or lock it. Your marker still moves and turns.
The map pauses centring and rotation so its corners stay visible. You can still pan or zoom
by hand, then choose **Fit map now** to restore the overview.

With **Auto zoom** on, choose when the view changes. Each switch works independently.

- **Raid start** zooms to your first position by default. Turn it off to start with the whole map.
- **Entering a building** zooms in after about 1.5 seconds inside. For views wider than
  120 m, the indoor view shows 60% of the usual width, up to 110 m. Shorter views
  keep their width and can serve as the indoor view if you start with the whole map.
- **Leaving a building** zooms back out. If you started fitted, this restores the whole map.
  Turn this off to keep the closer view outside.
- **Fit the whole map at raid end** returns to the overview after the raid. This is off by default.

**Raid view** sets how many metres fit across the window's shorter side. **Auto by map**
ranges from 80 m on small maps to 295 m on Woods. You can also pick a fixed width or
**Saved zoom** to reuse your last manual zoom for each map without building adjustments.
While following your marker, dragging the map lets you look away
for 8 seconds before it centres on you again.

### Map and controls

You are the cyan dot with the view cone. Choose an arrow under **Settings > UI > Appearance**.
While locked in a raid the window shows only the map. For exits near the edge or out of view,
green arrows show the game's exit number and distance in metres ("EX2 242"). Farther inside the
window, "EX2" appears beside the dot. A hollow arrow means you need something, such as money
or a flare. Without exit numbers, a thin strip at the bottom shows each exit's arrow, short
name and distance, with usable exits first. A dashed line points to your current destination.
Open Quests to read the objective details. Place names appear one zoom step closer
than the raid view. The clock in the top right corner shows the time left in the raid.
It turns yellow below ten minutes and red below five.

On the locked compact map, **Fix** shows how long ago the minimap last received your
position. It appears after 45 seconds or when the dashed ring reaches a radius of 10 m.
The ring size estimates how far your marker may have drifted. Take an in-game screenshot
to update your position. The reminder works even if you hide the raid clock.

The mouse wheel zooms only when the pointer was really moved over the window, never while the game
has the mouse (otherwise wheel turns meant for the game zoom the map out).
In a small window, markers and edge arrows shrink automatically so you can see more of the map.
Zooming in restores their usual size. Names and route numbers shrink less to stay readable.
Yellow diamonds are quest places, green dots your exits as a PMC, orange Scav exits, blue co-op
exits, violet squares transits; a hollow dot is an exit that needs something. Arrows on the window edge point to quest places outside the view, with the
distance in metres. A small triangle next to a marker means it is on a floor above or below you.
The bottom line shows your character and spawn side, "Scav · Possible exits" for an unconfirmed
Scav list, or "Exits read from game" once the list has been read this raid.

Open **Settings** with the sliders icon. Expand a heading to change its options.

| Tab | Options |
| --- | --- |
| Preferences | Raid zoom, map controls, startup, character, language and friends |
| Map | Markers, exit filters, quests, routes and alerts |
| UI | Opacity, locking, CPU rendering, map style, player marker, clock, labels and hotkeys |
| Advanced | Game logs, screenshot folders and cleanup, tracking, local walls, automatic screenshots and data updates |

If another program uses a default hotkey, **UI > Hotkeys** shows the next available
combination. You can also tick off quests by hand under **Quests > All quests**.

## Limits worth knowing

- The spawn filter keeps new or renamed exits it does not recognise. The exit list and display
  settings can still hide them.
- While you pan the map, visible friends and numbered exits keep their labels near the edge.
  Arrows for hidden markers point from your position and move aside to keep your dot clear.
- Arrows move along the edge to avoid each other. When the edge fills up, a numbered exit
  arrow can move inside the map with its number and distance. It still points from your
  position toward the exit. The minimap drops optional quest arrows first. If no space
  remains, even a numbered exit arrow can disappear.
- The EX numbers are certain only in a raid where the game's list was read (Quests > Exits says
  so). Before that they come from the last raid on that map and spawn side, or, for Ground Zero,
  from one PMC raid on game 1.4.0.0.49581; whether the game keeps the same order every raid is not
  known. All other maps start without numbers.
- Text recognition needs a Windows language pack with OCR (English Windows has one) and was tuned
  on the English game. It was tested on made-up pictures of the list, not yet on a real one.
- "Inside a building" comes from the map drawing, not from the game: a position estimate that is a
  few metres off near a wall can zoom in or out a moment early or late. The satellite style has no
  building shapes, so only upper floors and basements count there.
- The downloaded map data sometimes lists an exit under the wrong map; anything far outside the
  map's own area is left out.
- When you die or extract, the server's "match over" notice in the game's backend log ends the raid
  for the minimap, although the game keeps it open while you watch your group. No pictures are
  taken after that.
- `raid-now.json` keeps the current raid's character correction, spawn, exit list, hidden exits
  and backpack mark across a restart. Only the matching raid start time can restore them.
- Pictures cannot be dropped altogether: a minute without one typically leaves the position 20 m
  off (and 40 to 70 m in one case of five). What the keys cannot show is listed below.
- With sprint set to "press" (toggle) in the game, two quick taps can be read the wrong way round;
  that caused the largest miss in each recorded raid (39 m and 55 m). With sprint on "hold" the key
  itself shows whether you sprint.
- Turning was measured on 27 December 2026 in a practice raid, with a picture at both ends of every
  turn: the same standing, crouched and walking; 0.478 of that while aiming (sensitivities 0.7 and
  0.5, field of view 75, a sight that does not magnify); half while sprinting, with a limit of
  roughly 420 degrees per second. Lying down has a limit as well, but none that was tried fitted, so
  turning fast while prone is overestimated. Magnifying scopes were not measured.
- A bush, an unmapped wall or running out of breath ends a sprint without any key being pressed. The minimap
  then still counts you as sprinting (turning you half as far as you really turn) until you let go
  of forward, tap sprint again or the next picture comes. A jump sometimes ends a sprint too. The
  minimap counts you as sprinting on, and takes a tap of sprint after a jump as running on rather
  than stopping. Mounted guns turn differently too, and
  climbing over things probably does.
- Some exits are not open in every raid (their tooltip says so); the files cannot tell which raid.
- Live facing ignores mouse movement while the pointer is visible (inventory, menus, map) and while
  the middle mouse button is held (free look). To check the native listener
  for ten seconds, run `& '.\Tarkov Minimap.exe' --probe=10 | Out-Host` in
  PowerShell. It prints focus, pointer and motion diagnostics without opening
  the minimap or writing to the profile.
- The position between screenshots is an estimate. The keys do not show stamina running out,
  carried weight, a stance set with the mouse wheel, slopes, or an unmapped wall in the way; the speeds for
  crouching, slow walk and aiming come from one measured line each, the one for prone is a guess.
  In the two raids recorded so far (Ground Zero and Woods, a screenshot every 11 s, 76 checks)
  the estimate was typically 6 m off when the next screenshot came (30 to 50 m further on) and 12 m
  or less four times out of five; the ring, typically 10 m by then, held the real position three
  times out of four. The heading was typically 13 degrees off, and off by more than 25 degrees in
  about three checks out of ten, mostly while fighting. Following the aim button (added on
  27 December) brought that down from 26 to 19 of 85 checks when the two recordings that include the
  button were replayed (Woods, and a practice raid in Streets); letting a sprint end the slow walk
  brought the typical position miss over all three from 6.6 m to 5.4 m.
  A shorter interval between screenshots is what reduces both.
  Settings shows how the last estimate compared with the next true position, and every such
  comparison is appended to `%APPDATA%\Tarkov Minimap\accuracy.jsonl`.
- The trail follows the estimated movement. Each new screenshot corrects the stretch before it: the
  facing error is taken back out along the turning you did, then the rest of the miss is spread over
  the distance covered. With a screenshot every 55 s, tested on the same two raids against the true
  positions in between, the trail typically passes 2 m from where you really were (6.8 m with the
  straight lines used before), but one point in five is still more than 6.6 m off and the worst was
  23.5 m, so it can cut through a wall. The stretch since the last screenshot is not corrected yet.
- Until the turning speed is measured, the arrow only moves while you have not turned since the
  last screenshot; after that the ring grows without the arrow moving.
- When a raid ends the arrow stops following mouse and keys until the next raid's first screenshot.

## Files

Settings and saved data live in `%APPDATA%\Tarkov Minimap` (`settings.json`, `quests.json`,
`accuracy.jsonl`, `raids.jsonl`, `raid-now.json`, `mapdata`). The ZIP excludes this folder.
`last-start.json` records the detected paths, map, raid start and quest counts for
troubleshooting. It omits squad invitation codes and player names. Check paths
for personal information before sharing diagnostics.

Native code and tests live under `desktop/`. The Rust client handles Raw Input,
the optional screenshot key and Windows OCR in process. `npm test` runs the
JavaScript checks in `test/`. The C# sources in `native/` serve the Electron
comparison build.

The exit rules builder uses SPT location data and matches PMC starts from
[tarkov.dev](https://json.tarkov.dev/regular/maps) by ID within each map.
Run `node scripts/build-exit-rules.js` or pass a folder with the location files
and an optional maps.json. The offline boss builder `node scripts/build-boss-spawns.js`
reads the three mode feeds or a folder with regular-maps.json, pve-maps.json and
pvp-season-maps.json. The timer builder `node scripts/build-plant-times.js` combines
[SPT quest conditions](https://github.com/sp-tarkov/server-csharp) and
[Ref PvP quests](https://github.com/the-hideout/tarkov-data-manager/blob/main/src/tarkov-data-manager/data/pvp_ref_quests.json).
For an offline build, pass quests.json and pvp_ref_quests.json in that order.
