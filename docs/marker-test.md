# Test a beacon marker in Customs

Tarkov logged `BPLACER. Entered add: place_peacemaker_002_N3` before the marker was placed in a
training raid. A later on-screen message said Tigr Safari was ready to turn in. The logs we
checked contained no matching success event. The current public catalog groups N1, N2 and N3
under one objective, so the trace keeps the trigger ID as well as the catalog matches.

## Run the test

Close any running minimap. In PowerShell, from the extracted Windows build, run
`& '.\Tarkov Minimap.exe' --marker-trace`. Let the catalog refresh once so it has zone IDs.
Start a new raid. The trace only records new entries while a raid is active.

1. Approach the vehicle until the placement prompt appears. Wait without using a marker,
   then walk away. Check that the objective and route remain open.
2. Return and place the marker. Record the raid time at placement and at any completion
   message separately. Note whether the game reported an individual step or the whole task.
3. Check `%APPDATA%\Tarkov Minimap\marker-zones.jsonl` under the default profile.
   Compare the two approaches. Each row gives the log time in Unix milliseconds, event kind,
   map ID, trigger ID and matching catalog quest and objective IDs. An empty matches list
   can mean the catalog is old or the zone is unknown. A row never proves placement.
4. Repeat in an online raid if possible. Check the original output, application and
   push-notification logs locally around both times for a distinct success signal.
   Share only sanitized event names and times. Keep account and session data private.

Confirm the objective manually once the game shows success. The trace leaves quest state
unchanged. Launch normally to stop tracing. Existing diagnostic rows stay on disk.
