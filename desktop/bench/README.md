# Windows desktop comparison

This offline test compares the release Rust client with the packaged Electron 45.8.2 client from `b1d1b54`. Both run as x64 applications on the same Windows 11 ARM desktop. Use the original Parallels configuration with six virtual processors, 6,144 MiB RAM, 100% display scaling, Direct3D 11 hardware support and the Windows Process V2 and GPU Engine counters. Keep the desktop signed in and the top-right corner unobscured. The test needs neither Tarkov nor a personal profile.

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

Copy `desktop-kit.zip` and `Tarkov-Minimap-0.1.7-win-x64-b1d1b54.zip` into a transfer folder. Run PowerShell there. Verify the kit hash against the host output. The launcher requires a space-free path directly under `TEMP`. It refuses to overwrite an existing trial. Only the disposable Electron copy has its package entry changed. The driver loads the original main process after the launcher checks the main, renderer and map-view hashes.

```powershell
$ErrorActionPreference = 'Stop'
$kit = (Resolve-Path '.\desktop-kit.zip').Path
$release = (Resolve-Path '.\Tarkov-Minimap-0.1.7-win-x64-b1d1b54.zip').Path
(Get-FileHash -LiteralPath $kit).Hash
if ((Get-FileHash -LiteralPath $release).Hash -ne '48cc5cc4039710907b9a368db16ee850aacf7ae4d17fe19caf5ec94251f52acd') {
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

## Regression checks

Run `node --test desktop/bench/benchmark.test.cjs` for the local fixture and counter tests. If the original benchmark evidence is available, enable the replay check too.

```sh
BENCHMARK_REFERENCE="$archive" node --test desktop/bench/benchmark.test.cjs
```

The replay checks the original three route columns, 48 phase summaries, paired differences and exact CSV bytes. Its historical Rust renderer had different inputs, so its numbers are excluded from the new comparison.
