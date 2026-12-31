# Development

The app is written in Rust with Win32, Direct2D and DirectWrite. It lives in `desktop/`. A few
developer tools in `scripts/` use Node.js. The app itself doesn't.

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

Quote the entire argument if a path contains spaces.

The [Windows comparison](../desktop/bench/README.md) measures RAM, CPU and GPU use against the earlier
Electron client.

## Release

GitHub Actions builds the app. [`build.yml`](../.github/workflows/build.yml) tests and packages every
push and pull request, and keeps the ZIP on the run's page. A version tag also publishes a release.

1. Set the version in `package.json`, `desktop/Cargo.toml` and `desktop/Cargo.lock`.
2. Add a `## <version>` section to `CHANGELOG.md`. It becomes the release notes.
3. Merge to `main`, then tag that commit and push the tag.

   ```sh
   git tag -a v0.2.0 -m "Tarkov Minimap v0.2.0"
   git push origin v0.2.0
   ```

The workflow stops if the tag, the two versions or the changelog don't match.

## Replay recorded raids

This runs the app's own tracker on recorded keys, mouse movement and screenshots, and compares each
estimate with the next real position. The app doesn't record raids, so this only works with recordings
you already have. The folder needs `recordings/<session>/trace.log`, `accuracy.jsonl`, `settings.json`
and a `sessions.json` that maps each recording to its export, for example
`{"test-run":"factory-night"}`. You also need an [indexed export](local-walls.md).

```powershell
$env:MINIMAP_REPLAY = 'C:\path\to\recordings-folder'
$env:MINIMAP_GEOMETRY = 'C:\path\to\export'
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

## Watch game activity without reading game memory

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

### Check packets independently of the game logs

On the Windows gaming PC, install [Wireshark 5](https://www.wireshark.org/download.html)
in its default folder with TShark and Npcap. Start Tarkov, then run
`npm run activity -- --packets`. Press Ctrl+C to stop. You can run the log monitor in a second window.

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
