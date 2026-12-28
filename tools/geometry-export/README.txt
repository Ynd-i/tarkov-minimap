Geometry Exporter for Windows x64

1. Close the game. Extract the entire ZIP into a short, writable folder
   outside the game installation. Keep app and runtime beside the EXE.
2. Double-click Geometry Exporter.exe. It checks common installation paths.
   If necessary, paste your game folder when prompted or drag the folder
   containing EscapeFromTarkov.exe onto the exporter.
3. Leave the console open through the final ZIP verification. Large maps
   may use several GB of temporary storage and memory. Each map runs in
   its own process. You can use --map to retry individual maps.
4. Bring back only Exports\Tarkov-geometry-*.zip for the local tracking lab.
   Keep the ZIP private. It contains numerical collision data and a report.
   Even if a map fails, keep the ZIP for the report in manifest.json.

The tool reads local files. It does not launch the game, connect to its
process, change its files or upload anything. Use only a trusted local
installation you have permission to process. No admin rights, separate
Python installation or network connection are needed.

Coverage depends on your game version. The tool looks for 13 known map
presets plus additional *_preset.bundle files. It uses readable Unity scene
references and eligible static collision shapes. Some objects may be absent
or approximate, especially moving objects, doors, terrain, convex meshes
and runtime changes. A successful export still needs in-game validation.

The exporter follows the runtime preset and its child presets. It excludes
unrelated editor presets and omits panes linked to active breakable windows.
Static window frames remain eligible. The manifest counts these panes under
breakable_window and records zero-thickness examples in degenerate_windows.
For ground checks, terrain_ranges gives the first triangle and exclusive
end index of each fully exported terrain collider. Older TGEO v1 readers
can ignore these optional fields.

Optional PowerShell commands from this folder

  & ".\Geometry Exporter.exe" --self-test
  & ".\Geometry Exporter.exe" --game "D:\Games\EFT" --output "D:\Exports"
  & ".\Geometry Exporter.exe" --map factory --map customs

The self-test generates and verifies a synthetic wall without the game.
Add --output followed by a folder to keep its Synthetic-geometry ZIP.
Exit code 0 means the selected exports completed, 2 means partial results
or invalid arguments, and 1 means no usable maps or a fatal error.
