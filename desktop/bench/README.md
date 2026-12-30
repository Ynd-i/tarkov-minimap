# Windows desktop comparison

This offline test compares the 0.1.8 Rust client with the packaged Electron 45.8.2 client from `c93187d`. Both run as x64 applications on the same Windows 11 ARM desktop. Use the original Parallels configuration with six virtual processors, 6,144 MiB RAM, 100% display scaling, Direct3D 11 hardware support and the Windows Process V2 and GPU Engine counters. Keep the desktop signed in and the top-right corner unobscured. The test needs neither Tarkov nor a personal profile.

[Reproduce the benchmark](#prepare-a-kit-on-the-host) · [Check the overlay](#check-the-windows-overlay) · [Run the regression tests](#regression-checks)

## Version 0.1.8 with zoom controls and compact markers

The native executable from `b797f10` ran against the matching Electron
client from `c93187d`. Three pairs started with Rust, then three with
Electron. All six used identical input hashes and timings. These are medians.
RAM is the private working set of the entire application process tree.
CPU is the percentage of all six processors. GPU is the busiest engine
attributed to the application, averaged over time.

| Phase | Rust MiB | Electron MiB | Rust CPU | Electron CPU | Rust GPU | Electron GPU |
|---|---:|---:|---:|---:|---:|---:|
| Tray after movement | 19.2 | 179.2 | 0.10% | 0.66% | No context | 0.09% |
| Visible, stationary | 26.6 | 152.8 | 0.09% | 0.33% | 0.00% | 0.00% |
| Moving, fixed zoom | 27.2 | 173.3 | 0.94% | 6.81% | 2.03% | 0.79% |
| Moving, indoor zoom | 29.6 | 211.5 | 0.93% | 7.12% | 1.79% | 2.48% |

Rust used less RAM and CPU in all six pairs in every phase. With indoor
zoom it saved 182.0 MiB (86%) and 6.19 CPU percentage points (87%). The
native client had no GPU context during 90 of 90 hidden intervals.

**GPU use depended on how the map moved.** At fixed zoom, Rust used more
GPU in all six pairs. With indoor zoom it used less in four of six pairs.
In those four, Electron had individual GPU samples between 14.1% and 17.8%.
Its other two runs peaked below 2%. Both apps reported GPU compositing.
Chromium reported GPU rasterization unavailable. Shared graphics memory
with indoor zoom was 8.0 MiB for Rust and 5.1 MiB for Electron.

The independent checker reproduced all 48 phase summaries from 784
intervals. Each app received 4,800 position and heading updates. The Rust
driver started 12 updates more than 50 ms late (worst 228 ms), including
11 at fixed zoom. Electron started one late (54 ms). No trial was dropped.
These are delivery times for synthetic inputs. They cannot establish game
FPS, presentation latency or performance on a physical graphics card.

The SHA-256 of the native executable was
`b531f8c43b19c3463fa3bcd631c060dbbad711ab78dcfa997de4ce5863cbbce8`.
The controlled input manifest was
`764c0e88296adee169841028c3c3724ce0240e209cb0469a8b896844dbae86bd`.

### Normal startup and file watching

The unmodified ZIPs ran in a separate test. Rust ran as one process,
Electron as six. Both used the same public data cache, empty profile
folders, six registered shortcuts, movement and mouse listeners, log files
and screenshot filenames. The clients showed and locked the overlay at
the start of the simulated raid, returned to the tray at the end and
restored the unlocked window when launched a second time.

| Phase | Rust MiB | Electron MiB | Rust CPU | Electron CPU | Rust GPU | Electron GPU |
|---|---:|---:|---:|---:|---:|---:|
| Tray at launch | 26.6 | 173.3 | 0.09% | 1.01% | 0.00% | 0.00% |
| Visible in raid, stationary | 35.8 | 182.9 | 0.12% | 0.59% | 0.00% | 0.00% |
| Moving at two fixes per second | 36.4 | 184.2 | 0.49% | 2.95% | 0.15% | 0.18% |
| Tray after raid | 29.1 | 181.5 | 0.09% | 0.65% | 0.00% | 0.05% |
| Visible after raid, unlocked | 37.8 | 178.4 | 0.17% | 0.72% | 0.10% | 0.07% |

Each value is the median of four trials per client. The first two pairs
started with Rust and the next two with Electron. Each measured phase
lasted 20 seconds. GPU values are for the application on the display
adapter, with 0.00% including absent contexts. All 320 corrections were
observed, with 40 per trial. An independent check confirmed 40 phase
summaries from 741 intervals.

The first Electron launch used 355.7 MiB during movement. The next three
used 182.2–185.1 MiB. Rust ranged from 36.1 to 41.3 MiB. Both Windows
memory counters agreed, so these results include the first launch.
The two-per-second route exercised the watchers. The 20 Hz route above
used a controlled input driver. Neither test sends input to a game.

### CPU rendering and desktop composition

The optional **Settings > UI > Window > Render the map on the CPU** switch
uses the Windows Advanced Rasterization Platform (WARP). The switch is off
by default. The native benchmark flag `--bench-warp` selects the same
software renderer. In a separate set of measurements, hardware Direct2D,
WARP and Electron each ran six times, once in each possible order.

GPU columns in this table include only the Parallels display adapter.
Windows still uses the GPU to compose the desktop when the app renders on
the CPU. The app plus compositor column adds the app and Desktop Window
Manager (DWM) totals per engine before choosing the busiest one. Whole-VM
readings include other apps and Windows. The sampler records the software adapter separately.

| Motion | Renderer | App MiB | App CPU | App GPU | App + DWM GPU | Whole VM GPU |
|---|---|---:|---:|---:|---:|---:|
| Fixed zoom | Direct2D hardware | 27.2 | 0.94% | 2.20% | 3.46% | 3.67% |
| Fixed zoom | Direct2D on the CPU | 29.9 | 2.04% | No hardware context | 1.43% | 2.41% |
| Fixed zoom | Electron | 172.4 | 6.72% | 0.76% | 1.33% | 1.40% |
| Indoor zoom | Direct2D hardware | 29.8 | 1.06% | 1.89% | 3.23% | 3.36% |
| Indoor zoom | Direct2D on the CPU | 32.4 | 2.23% | No hardware context | 1.57% | 2.69% |
| Indoor zoom | Electron | 209.9 | 7.77% | 0.96% | 1.68% | 1.75% |

WARP reduced whole-VM GPU use relative to hardware Direct2D in all six
sets at both zoom settings. The difference between the medians was 1.26
percentage points at fixed zoom and 0.67 points with indoor zoom. During
indoor zoom WARP used 2.6 MiB more RAM and 1.17 more CPU percentage points.
Its separate software engine reading was 2.84%.

Electron used less whole-VM GPU in every moving comparison in this set.
The lower app GPU median for native indoor zoom in the first test did
not repeat here. These results support a RAM and CPU saving. They do
not establish an overall GPU saving against Electron.

The independent checker reproduced 72 phase summaries from 1,181
intervals. Windows reported a counter warning during two Electron
startups, about five seconds before the first timed phase in each case.
Both runs passed all interval checks. Neither was excluded.

<details>
<summary>Earlier test builds and the idle repaint comparison</summary>

## Version 0.1.8 before the additional zoom controls

Rust `ba98a1b` and Electron `b11eb99` completed three Rust-first and three
Electron-first pairs. Each included the overhang guidance change. The
independent check reproduced all 48 phase summaries. These are medians,
with RAM measured across the app's private resident pages and CPU measured
across the six virtual processors. GPU is the app's busiest engine.

| Phase | Rust MiB | Electron MiB | Rust CPU | Electron CPU | Rust GPU | Electron GPU |
|---|---:|---:|---:|---:|---:|---:|
| Tray after movement | 19.7 | 177.4 | 0.07% | 0.83% | No context | 0.10% |
| Visible, stationary | 26.7 | 151.3 | 0.09% | 0.26% | 0.00% | 0.00% |
| Moving, fixed zoom | 26.9 | 173.3 | 0.95% | 6.89% | 1.91% | 0.76% |
| Moving, indoor zoom | 29.7 | 212.2 | 0.98% | 7.74% | 1.77% | 1.73% |

Moving at fixed zoom cost more GPU in all six native trials. With indoor
zoom each app used less GPU in three pairs. Electron's GPU readings ranged
from 0.97% to 3.66%, so the small median difference is inconclusive.

## Version 0.1.7 results from December 30, 2026

The native executable from `2ec2ee3` ran against the packaged Electron build
from `b1d1b54`. Each client ran 12 times. One set of six pairs started with
Rust three times and Electron three times. The second set repeated that
order. Both sets used the same executable hashes, map files, sampler and
movement trace. The private working set covers the application process tree
and excludes shared pages. CPU is the share of the six virtual processors.
GPU is the busiest engine attributed to the app, averaged over time.

| Phase | Rust MiB | Electron MiB | Rust CPU | Electron CPU | Rust GPU | Electron GPU |
|---|---:|---:|---:|---:|---:|---:|
| Tray after movement | 19.3 | 177.0 | 0.06% | 0.62% | No context | 0.08% |
| Visible, stationary | 26.5 | 149.4 | 0.07% | 0.24% | 0.00% | 0.00% |
| Moving, fixed zoom | 26.8 | 173.0 | 0.69% | 6.92% | 1.65% | 0.79% |
| Moving, indoor zoom | 29.4 | 210.6 | 0.82% | 7.78% | 1.46% | 0.95% |

All values are medians. At indoor zoom the native client saved 181.3 MiB
and 6.96 CPU percentage points. It used 0.51 more GPU percentage points.
Both programs used GPU compositing. Chromium reported GPU rasterization
as unavailable in this VM. With the window hidden, Windows reported no app
GPU context in all 180 native intervals. A displayed 0.00% can include a
reading below the displayed precision.

Each client received 9,600 position and heading pairs. The Rust driver sent
one pair over 50 ms late, with a worst delay of 62 ms. Electron sent 34 late,
with a worst delay of 732 ms. These are input delivery times. The test
cannot establish frame presentation latency, game FPS or GPU use on a
physical gaming PC. The independent Python check reconciled all 96 phase
summaries. No trial was dropped.

The native executable's SHA-256 was
`ac6803d2d7f63d6d5c46bec803fdbb6b295f667894a79d8e9def801c84c1389b`.
The input manifest's SHA-256 was
`cc66a6814937d9342300cb7bf5b6f0a87933d0581a610740410f7e22fd69c188`.

### Idle with the toolbar and footer visible

Four additional pairs compared `2ec2ee3` with `f0ca1b5` in the same unlocked
340 × 372 window at full opacity. The last fix was just over three minutes
old. The timestamp stayed constant during each 25-second measurement. By
skipping identical frames the app cut median GPU time from 0.074% to 0.000%.
Whole-VM GPU use fell from 0.287% to 0.186%. The check opened and dismissed
the map menu and supplied a new fix. Both builds used 0.092% app GPU while
the timestamp changed each second. All eight runs showed the updated text.

### CPU rendering and Windows composition

An additional six sets ran each ordering of native hardware, native software
and Electron once. These trials used the same route with a separate sampler
that identifies the display and software adapters and also counts Windows
Desktop Window Manager (DWM). The native `--bench-warp` flag selects the
same Direct2D software renderer as **Settings > Overlay > Render the map on
the CPU**. The production setting is off by default.

| Moving with indoor zoom | App MiB | App CPU | App GPU | App + DWM GPU | Whole VM GPU |
|---|---:|---:|---:|---:|---:|
| Direct2D hardware | 29.6 | 1.03% | 1.89% | 3.20% | 3.31% |
| Direct2D on the CPU | 32.2 | 2.22% | No hardware context | 1.54% | 2.66% |
| Electron | 213.2 | 7.51% | 0.92% | 1.59% | 1.68% |

The CPU option reduced whole-VM GPU use in all six indoor zoom comparisons.
The difference between medians was 0.65 percentage points. It cost about
2.6 MiB and 1.19 additional CPU percentage points. Windows reported 2.89%
activity on the software adapter. The table counts only the Parallels
display adapter in its GPU columns. The combined column adds both processes'
use of each engine before selecting the busiest one. Whole-VM readings
include other applications and Windows.

</details>

## Prepare a kit on the host

Run the host commands from the repository root. The host needs Node.js, Python 3, ZIP tools and MinGW-w64. The optional native build below uses Rust 1.85.1, the installed `x86_64-pc-windows-gnu` target and an existing offline Cargo cache. The test scripts use no npm dependencies.

Use the public `mapdata` folder from the clean benchmark fixture, or extract **only** that folder from the archived test kit as shown here. Keep the original application ZIP separate.

```sh
set -e
work=$(mktemp -d)
archive=dist/benchmarks/windows-20261230-b1d1b54
old="$archive/windows-test-kit.zip"
echo "28dad448d9d08d2a48a3eb5e0e263251881caed780f2362d3dc3d42437f11b31  $old" | shasum -a 256 -c -
unzip -q "$old" 'mapdata/*' -d "$work/cache"
maps="$work/cache/mapdata"
```

For an existing clean fixture, set `maps` to its `data/mapdata` directory and skip the ZIP extraction. [prepare.cjs](prepare.cjs) accepts only the 13 public files in [fixture.sha256](fixture.sha256). Electron checks every cached SVG at startup. Keeping the full SVG set and updating the copied files’ timestamps avoids a background fetch.

Build the sampler and use the exact native release under test. To supply an already built release, set `client` to its executable and skip the Cargo command.

```sh
x86_64-w64-mingw32-g++ -O2 -Wall -Wextra -std=c++17 -static -municode \
  -o "$work/sampler.exe" desktop/bench/sampler.cpp -lpsapi -lpdh -lgdi32
MISE_RUST_VERSION=1.85.1 RUSTUP_TOOLCHAIN=1.85.1 \
CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
  cargo build --manifest-path desktop/Cargo.toml --release --locked --offline \
  --target x86_64-pc-windows-gnu --target-dir "$work/compiler"
client="$work/compiler/x86_64-pc-windows-gnu/release/tarkov-minimap.exe"
node desktop/bench/prepare.cjs "$maps" "$client" "$work/sampler.exe" "$work/kit"
(cd "$work/kit" && zip -q -X -r ../desktop-kit.zip .)
shasum -a 256 "$work/desktop-kit.zip"
```

The kit contains the client, the independent sampler, the harness, public map data, `poses.tsv` and a list of input hashes. The route contains 201 tab-separated rows of `x`, `z` and heading in radians. Row zero is the initial position. Each client handles indoor detection and SVG rendering itself. No tiles, floor images, marker lists or indoor flags are supplied.

## Run on Windows

Copy `desktop-kit.zip` and `Tarkov-Minimap-0.1.8-win-x64-c93187d.zip` into a transfer folder. Run PowerShell there. Verify the kit hash against the host output. The launcher requires a space-free path directly under `TEMP`. It refuses to overwrite an existing trial. Only the disposable Electron copy has its package entry changed. The driver loads the original main process after the launcher checks the package version and the hashes of the main process, renderer, zoom, screenshot, motion, settings and geometry sources.

The reference was built with `scripts/package.js` on Windows from the shipping
files at `c93187d` from `feat/zoom-markers-capture`. The version is still
0.1.8. Electron 45.8.2 x64 from the 0.1.7 comparison ran the
script in Node mode and supplied the runtime. The script compiled the three
C# helpers from source. For a fresh reproduction, keep a separate copy of
the ZIP, record its SHA-256 and use that value in the check below. Rebuilding
can change ZIP timestamps.

```powershell
$ErrorActionPreference = 'Stop'
$kit = (Resolve-Path '.\desktop-kit.zip').Path
$release = (Resolve-Path '.\Tarkov-Minimap-0.1.8-win-x64-c93187d.zip').Path
(Get-FileHash -LiteralPath $kit).Hash
if ((Get-FileHash -LiteralPath $release).Hash -ne '19201d7850a256bc58870bcc3b7a2383fc99657700d88383184e3186ab1dfa36') {
    throw 'Unexpected Electron ZIP'
}
$dir = Join-Path $env:TEMP ('MM-Rust-D2D-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path "$dir\runtime" | Out-Null
Expand-Archive -LiteralPath $kit -DestinationPath $dir
Expand-Archive -LiteralPath $release -DestinationPath "$dir\runtime"
Set-Location -LiteralPath $dir
& .\run.ps1 -Batch pilot -Mode pilot -Order both
& .\collect.ps1 -Batch pilot
```

The pilot runs one short pair. Inspect `pilot-output.zip` on the host using the commands below. Once both windows, routes and counters pass, run the two measured batches in the same Windows directory.

```powershell
& .\run.ps1 -Batch first -Mode measured -Order both -Rounds 3
& .\collect.ps1 -Batch first
& .\run.ps1 -Batch second -Mode measured -Order reverse -Rounds 3
& .\collect.ps1 -Batch second
```

Each invocation creates fresh profile, log and screenshots folders for every trial. The synthetic log starts a Customs raid 215 seconds earlier. The empty screenshot file encodes the starting pose in its name. Both clients use the same compact 340 × 372 window and 0.92 opacity. Networking, live input, OCR, local geometry and the game are excluded. The sampler reads the benchmark process tree and checks the expected turquoise player pixel. The saved images come from the client windows.

| Phase | Pilot | Measured |
|---|---:|---:|
| Static warm-up after capture | 2 s | 4.5 s |
| Stationary, visible | 6 s | 14 s |
| Moving at fixed zoom | 200 updates in 10 s | 400 updates in 20 s |
| Moving with indoor zoom | 200 updates in 10 s | 400 updates in 20 s |
| Settle after hiding | 2.5 s | 6 s |
| Hidden after movement | 6 s | 16 s |

Each route uses one position and heading every 50 ms, then allows 130 ms to process the final input. Between routes the driver captures a frame, waits 500 ms, resets the pose, enables indoor zoom and waits 1.2 s. Captures and the hidden settling period fall outside measured intervals.

## Analyze on the host

Copy only the output ZIPs back to the host. The collector omits profiles, logs from the synthetic raid, Chromium caches and standard output. Keep the pilot separate from the measured data. In this example the returned ZIPs are in `"$work"`.

```sh
unzip -q "$work/pilot-output.zip" -d "$work/pilot"
node desktop/bench/analyze.cjs "$work/pilot/pilot-output"/pilot-1-*
```

Use a new results directory for each comparison. The first three pairs start with Rust, the next three with Electron. The summary checks each trial's mode, order, kit identity, exit codes, process IDs, GPU status, player pixel, image dimensions, marker and exit counts, route endpoints, update counts, zoom changes and phase timing.

```sh
results="$work/results"
mkdir -p "$results/evidence"
unzip -q "$work/first-output.zip" -d "$results/evidence"
unzip -q "$work/second-output.zip" -d "$results/evidence"
node desktop/bench/summary.cjs "$results" first second
conda run -n base python desktop/bench/check_readings.py "$results"
```

`report.md`, `analysis.json` and `trials.csv` are written under `"$results"`. Run `FULL=1 node desktop/bench/analyze.cjs TRIAL-DIR` to diagnose a single measured trial. Missing phase events, incomplete input timing records, shortened phases or insufficient counter coverage invalidate a run. Keep failed runs separate and repeat the comparison in a fresh directory. Optional per-frame traces remain raw evidence. The two clients lack comparable presentation timestamps, so the report gives input lateness and makes no FPS estimate.

The sampler reads one snapshot per second. The analysis retains snapshots from 200 ms after the phase starts through 100 ms before it ends. It uses the median simultaneous private working set and the CPU-time change over the retained span divided by six processors. For GPU it sums utilization across the app's processes for each physical engine, then averages the busiest engine over time. The first retained snapshot anchors CPU and memory. Its GPU counter covers an earlier interval and is excluded. Missing GPU contexts are allowed only while Rust is hidden and counted separately. The independent Python check recalculates those metrics directly from the raw CSVs.

## Check the Windows overlay

Run this separately from performance measurements in a signed-in Windows
desktop session. Use the same 100% scaling and public map fixture as above.
The test refuses to start if a native minimap is already open. It uses a
temporary profile and a black test surface behind the app. No game is needed.

```powershell
$repo = (Resolve-Path .).Path
& "$repo\desktop\tests\Test-NativeWindow.ps1" -Client "$dir\tarkov-minimap.exe" `
    -MapData "$dir\mapdata" -Opacity 0.92 -Walkthrough
```

The test checks hidden startup, opacity, click-through, shortcut registration,
single-instance restore, keyboard handling and placement after a monitor
disappears. The walkthrough saves 33 client images and corresponding JSON
snapshots in its temporary folder. It checks both graphics adapters, canceled
drags, queued input, map and quest controls, squad markers, and the alert
border over both full-height panels. It also verifies keyboard access to all
four settings tabs, zoom while a panel is open, manual screenshot selection, whole-map fitting and the
size of the player at two zoom levels in a 240 × 240 window.

From the repository root, `cargo test --locked --manifest-path desktop/Cargo.toml`
runs the portable tests plus platform tests on Windows. The separate
`cargo test --locked --manifest-path desktop/Cargo.toml --test compatibility -- --ignored`
uses Node.js to replay the same session through the original Electron handlers.
Set `TARKOV_TEST_MAPDATA` to the clean public map cache to include map variants.
For a separate Electron revision, set `TARKOV_TEST_ELECTRON_ROOT` to a trusted
local checkout of that revision before running the compatibility test.
Run `cargo test --locked --manifest-path desktop/Cargo.toml --lib compare_overhead_with_javascript -- --ignored`
to check 864 combinations of camera height, ledge shape, edge continuity and
orientation against the 0.1.8 JavaScript tracking functions.

## Regression checks

Run `node --test desktop/bench/benchmark.test.cjs` for the local fixture and counter tests. If the original benchmark evidence is available, enable the replay check too.

```sh
BENCHMARK_REFERENCE="$archive" node --test desktop/bench/benchmark.test.cjs
```

The replay checks the original three route columns, 48 phase summaries, paired differences and exact CSV bytes. Its historical Rust renderer had different inputs, so its numbers are excluded from the new comparison.
