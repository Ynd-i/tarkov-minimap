# Development

The app is written in Rust with Win32, Direct2D, DirectWrite and Direct3D 11. It lives in `desktop/`. A
few developer tools in `scripts/` use Node.js. The app itself doesn't.

## Build and test

You need Windows, a current stable [Rust](https://rustup.rs) with the MSVC C++ build tools and Windows
SDK, and [Node.js](https://nodejs.org) 20 or newer for the scripts. There are no npm packages to install.
Run everything from the repository root, because `.cargo/config.toml` there links the C runtime into
the EXE.

```powershell
npm start                                                  # build and run
npm run package                                            # portable folder and ZIP in dist\
npm test                                                   # the scripts
cargo test --locked --manifest-path desktop/Cargo.toml     # the app
```

Some tests need a graphics card, so GitHub skips them. After a change to `platform/graphics`, and before a
release, run them on a Windows desktop:

```powershell
cargo test --locked --manifest-path desktop/Cargo.toml -- --ignored graphics
```

To try a build without touching your own settings and progress, give it a separate profile. The app
shares the profile with any other version you run, so close one before you open the other.

```powershell
npm start -- "--user-data=$env:LOCALAPPDATA\Tarkov Minimap Trial"
```

| Option | Effect |
| --- | --- |
| `--user-data=PATH` | Use another profile folder |
| `--hidden` | Start in the tray |
| `--no-focus` | Don't take the focus |
| `--no-refresh` | Skip automatic catalogue updates while usable data is cached |
| `--offline` | No downloads and no friends |
| `--logs-dir=PATH`, `--screens-dir=PATH`, `--controls-dir=PATH` | Override the game folders |
| `--marker-trace` | Record the marker zones you enter in a raid, for the [marker test](marker-test.md) |
| `--timings` | [Measure the app](#measure-a-raid) and write `timings.json` into the profile folder |

Quote the entire argument if a path contains spaces.

The [Windows comparison](../desktop/bench/README.md) measures RAM, CPU and GPU use against the earlier
Electron client.

## Measure a raid

`--timings` shows what the minimap costs on a PC that runs the game. Quit a running minimap from its tray
icon first, because a second start only shows that one. Then open PowerShell in the minimap's folder, start
it like this, play, and quit it from the tray icon.

```powershell
& '.\Tarkov Minimap.exe' --timings
```

The result is `%APPDATA%\Tarkov Minimap\timings.json`, or `timings.json` in the `--user-data` folder. The app
writes it once a minute and when it quits. Every start with `--timings` replaces it, also the restart after
an automatic update. Turn off **Settings > Preferences > Updates** while you measure, and copy the file
before you start again.

The file holds the app's version, how many minutes it ran, the name of the graphics card and whether the
processor draws instead (`software`). It holds no paths, player names or positions. The times are in
milliseconds, for raids under `inRaid` and for everything else, loading screens included, under
`outsideRaid`. The maximum is exact and the percentiles are at most 3% off. A `pass` that waited for you in
the tray menu or in a folder dialog is left out.

| Name | What it times |
| --- | --- |
| `pass` | One round of input, files and timers, with the `sync` and `save` in it |
| `sync` | A full refresh of the quests, exits, route and map |
| `save` | Writing the settings or the quests |
| `frame` | Working out what the map shows |
| `draw` | The rest of a picture that changed, up to `present` |
| `present` | Handing the picture to Windows, which can include waiting for the screen |

## Release

GitHub Actions builds the app. [`build.yml`](../.github/workflows/build.yml) tests and packages every
push and pull request, and keeps the ZIP on the run's page. A version tag also publishes a release.
A newer push stops the older run of its branch or pull request. A commit is built once: a release tag stops the
run of the same commit on `main`, and a pull request from this repository relies on the run of its branch.

1. Set the version in `package.json`, `desktop/Cargo.toml` and `desktop/Cargo.lock`.
2. Add a `## <version>` section to `CHANGELOG.md`. It becomes the release notes.
3. Merge to `main`, then tag that commit and push the tag.

   ```sh
   git tag -a v0.2.0 -m "Tarkov Minimap v0.2.0"
   git push origin v0.2.0
   ```

The workflow stops if the tag, the two versions or the changelog don't match.

**A release reaches players by itself.** From 0.2.1 on, every running minimap installs the latest release
within about six hours, so try the ZIP before you push the tag. Drafts and pre-releases are ignored. To
withdraw a bad release, mark it as a pre-release. That stops new installs, but players who already have it
need a higher version.

**If a release doesn't start,** the previous version comes back. It stays beside the EXE as
`Tarkov Minimap.exe.old` until the new one has run for a minute or the player has closed it.

- If the new version ends with an error within 3 seconds, the previous one is still watching and comes back
  by itself.
- If it ends later in that minute, the next start swaps the two and opens the previous version. The new
  version does this itself before it opens anything else. It can't if Windows stops it with an error box
  before its own code runs, for example because a DLL is missing.
- `Tarkov Minimap.exe.tried` names the version on trial. If that is the running version and the previous one
  is still there, the last run ended badly. If it is a newer version, that one failed on this PC and only
  installs when the player asks for it. A later release installs as usual.
- Switching off the PC or ending the process in that minute counts as a failure too.

**CI starts the packaged EXE once** before it keeps the ZIP. With `--test-shot`, the app draws one picture in
an empty temporary profile. It has to end without an error within a minute, or there is no release. This
leaves out the graphics card, the game, the tray icon, the hotkeys and all downloads, so still try the ZIP
yourself.

[`update.rs`](../desktop/src/platform/update.rs) looks for `Tarkov-Minimap-<version>.zip` in the release and
`Tarkov Minimap.exe` in the ZIP, so keep those names. It only accepts a download that matches the SHA-256
GitHub lists for it. That protects against a damaged download, not against someone who can publish releases
in this repository. Builds that Cargo names `tarkov-minimap.exe`, such as `npm start`, never update
themselves.

## How the map is drawn

The app turns each map into triangles once and keeps them on the graphics card. Every frame draws them from the
camera, so turning, zooming, moving and changing floor load nothing.

1. [`tracking/floorplan`](../desktop/src/tracking/floorplan) cuts the map out of the game's shapes, and
   [`content/floorplan.rs`](../desktop/src/content/floorplan.rs) puts it into the published SVG.
2. [`imagery/mesh`](../desktop/src/imagery/mesh) cuts the SVG into triangles. Each part knows its floor and its
   place, so the app can hide floors and skip what is out of view.
3. [`platform/graphics/map.rs`](../desktop/src/platform/graphics/map.rs) and `map.hlsl` draw the parts with
   Direct3D. Direct2D puts the markers on top.

Only the satellite style still loads pictures for each view.

## Replay recorded raids

This runs the app's own tracker on recorded keys, mouse movement and screenshots, and compares each
estimate with the next real position. The app doesn't record raids, so this only works with recordings
you already have. The folder needs `recordings/<session>/trace.log`, `accuracy.jsonl`, `settings.json`
and a `sessions.json` that names the map of each recording, for example
`{"test-run":"factory-night"}`. You also need the [walls](local-walls.md) of those
maps, after the minimap has prepared them.

```powershell
$env:MINIMAP_REPLAY = 'C:\path\to\recordings-folder'
$env:MINIMAP_GEOMETRY = "$env:APPDATA\Tarkov Minimap\geometry"
cargo test --release --lib --manifest-path desktop/Cargo.toml -- --ignored --nocapture recorded_raids
```

Recordings are private. Don't commit them.

## Bundled data

The files in `data/` come from public sources. Rebuild them with these scripts.

- `node scripts/build-exit-rules.js` uses SPT location data and matches PMC starts from
  [tarkov.dev](https://json.tarkov.dev/regular/maps) by ID within each map. You can pass a folder with
  the location files and an optional `maps.json`.
- `node scripts/build-boss-spawns.js` reads the three mode feeds or a folder with `regular-maps.json`,
  `pve-maps.json` and `pvp-season-maps.json`.
- `node scripts/build-plant-times.js` combines
  [SPT quest conditions](https://github.com/sp-tarkov/server-csharp) and
  [Ref PvP quests](https://github.com/the-hideout/tarkov-data-manager/blob/main/src/tarkov-data-manager/data/pvp_ref_quests.json).
  For an offline build, pass `quests.json` and `pvp_ref_quests.json` in that order.
- `node scripts/make-icon.js` draws the icon in `assets/`.
