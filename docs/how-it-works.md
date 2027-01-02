# How it works

The details behind the [README](../README.md): where each piece of information comes from, how
your position is estimated between screenshots and where that goes wrong.

[Sources](#where-the-information-comes-from) · [Tracking](#tracking-and-calibration) · [Automatic screenshots](#automatic-screenshots) · [Friends](#friends) · [Zoom](#raid-zoom) · [Map and controls](#map-and-controls) · [Limits](#limits) · [Files](#files)

## Where the information comes from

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
- **Aiming.** If the game's **Aim** setting is Continuous, the button itself shows when you aim. With
  Press or Release each click switches it, and the minimap can only count along. One click the game
  ignores would leave it the wrong way round, so three things put it right:
  - Reloading, changing weapons, grenades and quick slots end the aim, as do sprinting, the inventory
    and leaving the game's window. A click in the 3 seconds after such a key counts as wanting to aim,
    because the game may have ignored the ones before.
  - Each screenshot shows how far you really turned, and aiming turns you about half as far. If the
    turns only fit the other way round, the minimap switches the aim and corrects the arrow. It needs
    enough turning to be sure, sometimes over several screenshots.
  - Your marker has a narrow beam while the minimap takes you to be aiming. `Ctrl+Alt+A` switches the aim
    by hand.
- **Changed controls.** The minimap checks the game's `Control.ini` every five seconds. When you save new
  keys or press types in the game, it takes them over and says so. You don't have to restart it.
- **When and why it was wrong**: whenever a screenshot shows the arrow was far off (facing by more
  than 25 degrees, or the position outside the ring), the minimap works out which other reading of
  the same mouse and key activity would have been right (not sprinting after all, turning at half
  speed, aiming, turning fast while the picture was taken, a long gap) and notes it.
  **Settings > Advanced > Facing & movement** shows the latest correction and the total.
  All of them are in `accuracy.jsonl`.
- **Current map, PvP / PvE / season, PMC or Scav raid, raid start and end, your quests**: read from the
  game's own text logs (`<game folder>\Logs`). Quests you accept or finish in game appear and
  disappear by themselves; no account or tracker website is needed. The log doesn't mention a wipe. The minimap
  assumes one when you accept a quest again that you had finished. It then clears your quest progress in that
  mode (PvP, PvE or season). Until then, switch off quests you no longer have under **Quests**.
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
  Exits that the game lists with `??:??:??` may be closed in this raid. The minimap leaves them off the map, the
  exit list and the route, so an EX number can be missing. Read the list again once you have opened one, for
  example with a switch. Windows can't read these marks, so the minimap looks for their shape in the picture.
  By default, only numbered exits appear once a list is available. You can include unlisted
  exits such as co-op and secret exits or turn off reading the list in **Settings > Map > Exits**.
- **Quest requirements done during the raid**: the game logs when a whole quest is finished, not
  when one requirement is. The minimap ticks a requirement itself when a screenshot shows you
  inside a "go there" zone, or when the corrected path between two screenshots clearly crossed it.
  It can't see whether you picked up or stashed anything, so it doesn't tick those. It only greys out the
  place where you stopped at a quest item, where you stood still inside a "plant / stash" zone for as long as
  the planting takes (`data\plant-times.json`), or where you may have been inside a "go there" zone. The
  arrow and the route then go on to the next stop, unless a quest item can still be in another place. If one of
  several places is enough, they all turn grey. The requirement stays open until you tick it, and in your next
  raid it is a normal stop again. Waiting beside a spot that needs an MS2000 marker or a signal jammer does
  nothing. After you place the marker, right-click its place on the map or tick the requirement under Quests.
  Kills, hand-overs and found-in-raid items are never ticked, and nothing is ticked or greyed out while you play
  as a Scav.
  A wrong tick is undone by clicking it under Quests. You can count these yourself:
  `Ctrl+Alt+K` adds one to the objective you are at, and the lists have − and +.
- **The quest route** (`desktop/src/content/route`): every open requirement with a place becomes a stop. The order is
  the shortest way from the first position of the raid (take a screenshot right after you spawn) through all stops
  to one of your exits. The way is measured [on foot](#the-way-on-foot) where the walls of the map are known:
  places within a 20 m walk share a stop, and the order is exact up to twelve stops. A quest can then need a longer
  detour than it seems, and be left out. Otherwise it is measured in straight lines: places within 75 m share a stop, and the order is exact up to ten. Beyond that it is a close
  approximation. Quests of tier S
  (0.75 standing or more) and A (0.25, or 65 000 experience) always make the route; B joins when it adds at
  most 200 m, C at most 100 m. With a trader chosen, all quests that belong to them or raise their standing
  make the route, and any other joins when it adds at most 100 m. Your own choice in the list overrides that. Before a raid the order is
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
  A quest that tarkov.dev lists only for the season also shows up in PvE and PvP.
- **Walls**: read from the map files of the game on this PC, for the map you play or open. The result
  stays on this PC. See [Walls from your own game files](local-walls.md).
- **New versions**: from the project's [GitHub releases](https://github.com/Ynd-i/tarkov-minimap/releases),
  at the start and every six hours, but not during a raid. GitHub sees your internet address and nothing
  about you or the game. **Settings > Preferences > Updates** turns this off.

It only reads those files and listens: to sideways mouse movement, to whether those nine movement
keys and the aim button are held, and to presses of the "drop backpack" key and the key for the
game's exit list, all only while the game is the window in front. If aiming is switched by each click
instead of held, it also listens to the keys for reloading, weapons, grenades and quick slots, because
these end the aim. It sees no other keys. It does not read the game's memory, inject anything or capture the
screen, and it sends no input unless automatic screenshots are switched on. Each kind of listening
can be switched off under Settings.

## Tracking and calibration

For a quick check, stand still, take a screenshot, turn about 90 degrees without aiming,
pause briefly and take another. **Settings > Advanced > Facing & movement** shows the last heading error.
Three closely matching ordinary turns can refine a saved calibration. Use **Measure again**
after a large sensitivity change. Sprinting and aiming need movement tracking enabled.

If the arrow still turns too far or not far enough, set the speed yourself in
**Settings > Advanced > Turn speed**, separately for normal and prone. Both are percentages of the
measured speed. Prone follows normal until you set it. Aiming multiplies the speed of the stance you
are in: with prone at 50% and aiming at 40%, aiming while prone turns at 20%. Its automatic value
comes from the two sensitivities in the game's settings. Prone and aiming need movement tracking.

To tune one, take a screenshot, turn that way without taking another, and change the percentage
until the arrow points where you look. Set the stance first and then the aiming. While normal is set
by you, the minimap keeps the last measurement. **Measure again** returns normal to automatic.

The tracker uses dead reckoning between fixes. It timestamps input on a dedicated thread, closes
each movement interval before a turn, and applies the screenshot at capture time. It then
replays the remaining movement with the corrected heading. A sprint has a 150 ms start
transition. Sprint diagonals use 40% sideways input before normalization (about 22 degrees).
Those values are estimates from recordings.

How well the minimap can tell walking from sprinting depends on **Sprint** in the game's
control settings, which it reads for you.

- **Continuous** (hold) is exact. Without the key you walk.
- **Press** or **Release** switches sprint with each tap. Every time you press forward you
  start out walking, so only the taps after that can be misread. The game ignores a tap or
  ends a sprint when you are out of breath, and from then on the taps mean the opposite.
  At each screenshot the minimap checks whether the other pace, from some moment since
  the first tap, explains your position much better. If so it swaps the two and replays the
  movement since the picture. A tap that seems to end a sprint also asks for an early
  automatic screenshot, if you use them.

For closer tracking, aim for a fix about every 10 seconds during movement, especially after
fast turns. A manual screenshot works at any time. Automatic capture stays optional and
respects the selected minimum interval. See the warning under Automatic screenshots.

### The way on foot

When the minimap draws a map from your [local walls](local-walls.md), it also notes every place one can walk to
from open ground, on all floors, in cells of 0.5 to 0.9 m. The route is a shortest way through these cells
(`desktop/src/tracking/floorplan/ways.rs`), planned in the background. Until it is found, usually a few seconds
after your first screenshot, you see straight lines.

- **Walls** are everything in the game's files that is in the way 1.7 m above the place where you stand, also on a
  bridge or a landing. Gaps narrower than 0.5 m are closed. What is only in the way 0.9 m above it can be climbed,
  and so can steps of up to 1 m, but each counts as 10 m. So the way only goes over them if that saves more.
- **Minefields, sniper zones and other dangers** come from tarkov.dev. Each cell in them counts as 60 m more, so the
  way only enters to reach a quest or an exit that lies inside.
- **Locked doors** also come from tarkov.dev. They count as several hundred metres, unless you ticked off the key
  under **Quests > Route > To bring**. All other doors count as open, as the game's files don't tell which are not.
  Large gates that are shut in these files count as walls.
- **If you leave the way** by more than 12 m, plus how uncertain your position is, the minimap looks for a new one
  from where you are. The order of the stops stays. **Plan again from here** also chooses a new order.
- **Another choice of exits,** for example after the game's list was read, plans the route again.
- **If nobody gets to a place,** such as the middle of an exit beyond the border or the top of a truck, the way ends
  at the nearest place up to 40 m away, and a straight line leads on. Only without one is all of it a straight line.

On the 14 maps of game 1.4.0.1.49629, all PMC starts, all 772 quest places and all but one of 150 exits have a way. The
exception is Pinewood Basement on Ground Zero. 360 km of these ways were compared with the walls that hold your
marker. They cross 30 tall ones that are no doors, by 0.8 m at most.

The minutes at the top of a locked map assume your measured normal speed without a break.

### Set the movement speed yourself

If your marker runs ahead of you or falls behind, change **Normal speed** or
**Sprint speed** under **Settings > Preferences > Movement speed**. Each step is
0.1 m/s and applies at once. **Measure automatically** goes back to the speeds
measured from your screenshots.

## Automatic screenshots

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

"Take an extra one when my marker may be far off" adds pictures that don't wait for the chosen
interval. This is off unless you switch it on. The true error is only known once a picture arrives,
so these signs stand in for it:

| Sign | Indoors | Outdoors |
|---|---|---|
| The ring around your position | from 5 m (you can choose 3 to 8 m) | from 12 m (8 to 20 m, or never) |
| You keep walking, but the marker is held at a wall | 2 m | 4 m |
| Your facing is in doubt while you move | 25° | 35° |
| The floor under you went up or down | 2 m | no |
| A jump, a climb or an unclear sprint | 1.5 s later | waits for the interval |

They come at most every 4 seconds and 8 times a minute, and not while you aim, hold the fire button or
for a second after. For this the minimap also checks whether the fire button is down, during a raid
and with the game in front. If the picture shows that you really stand at that wall, the wall counts again
once you have walked away from it. Whether you are indoors comes from the map drawing, as for
[Raid zoom](#raid-zoom), also with that off. Factory, The Lab and The Labyrinth always count as
indoors. In 135 recorded stretches, a marker held at a wall for 2 m was more than 4 m off three times
out of four, and 21 of 23 changes of floor were noticed. Nearly all of these were outdoors, so the
limits for indoors are a first guess. `accuracy.jsonl` notes for each picture whether it was indoors
and why it was forced. "Outdoors: never" switches all of these signs off there. Moving your marker
with the movement keys has to be on.

**Automatic screenshots simulate a key press.** This may trigger anti-cheat or
violate game rules. Leave the feature off and use manual screenshots if unsure.
Extra pictures mean more of these key presses. This is the only feature that sends input. It requires an active raid in the
game log, the game in front, a hidden pointer and the fire button up. By default,
the minimap moves the screenshots it requested to the Recycle Bin after reading
them. You can change that behavior in Settings.

## Friends

Under **Settings > Preferences > Friends**, one person presses "Create invitation" and gives the 12-character code to the
others, who enter it under "Join". From then on every minimap in the group sends its own position
(as it works it out from its own screenshots and keys), map, facing, speed and direction of movement and
how uncertain it is, only while in a raid, plus the name you typed. A stop, a turn, a change of pace or a
corrected position goes out within a tenth of a second (ten messages a second at most, two while
walking straight on). Between messages the marker moves at the last reported
speed. An earlier replay of two raids placed it typically 0.1 m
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

## Raid zoom

Open **Settings > Preferences > Raid zoom**. Turn **Auto zoom** off to fit the whole map
to the window, including when you resize or lock it. Your marker still moves and turns.
The map pauses centring and rotation so its corners stay visible. You can still pan or zoom
by hand, then choose **Fit map now** to restore the overview.

With **Auto zoom** on, choose when the view changes. Each switch works independently.

- **Raid start** is off by default, so you see the whole map outside. Turn it on to follow your
  position up close instead.
- **Entering a building** fits that building to the window after about 1.5 seconds inside, with 4 m
  around it and never less than 30 m across. The map stays still while you walk through it, also in
  rooms that are shut off from the rest. On another floor or in the next building it fits again. If
  you zoom in by hand, the map follows you and stops at the edge of the building. With **Raid
  start** on, a building never shows more than the view outside, and maps with a view of 120 m or
  less keep their width.
- **Leaving a building** goes back to the view you had outside. Turn this off to keep the closer view.
- **Fit the whole map at raid end** returns to the overview after the raid. This is off by default.

**Raid view** sets how many metres fit across the window's shorter side. **Auto by map**
ranges from 80 m on small maps to 295 m on Woods. You can also pick a fixed width or
**Saved zoom** to reuse your last manual zoom for each map without building adjustments.
While following your marker, dragging the map lets you look away
for 8 seconds before it centres on you again.

The key for the next quest place (`Alt+J`) also works while the map is locked. If the place is out
of view, for example while the map is zoomed in on a building, the map zooms out to show you and the
place for 8 seconds, then goes back. Walking 3 m ends this sooner, and your own zoom stays as it was.
Another press during that time shows the place after: first the stops of your route in order, then
the other places, nearest first.

## Map and controls

You are the cyan dot with the view cone. Choose an arrow under **Settings > UI > Appearance**.
When a raid starts the window opens and locks itself, so that your clicks go to the game. It unlocks
after the raid, even if the minimap was closed before the end. A lock you set outside a raid stays. You
can turn the automatic lock off under **Settings > Preferences > Startup**.
While locked in a raid the window shows only the map and, below it, a line with the most useful keys.
It shows as many as fit and only those that work. Turn it off with **Settings > UI > Hotkeys > Show keys
while locked**. For exits near the edge or out of view, green arrows show the game's exit number and distance in metres ("EX2 242"). Farther inside the
window, "EX2" appears beside the dot. To see the exit's name in both places instead, choose it under
**Settings > UI > Labels > Show exits by**. Arrows shorten long names, and an exit whose name finds no
room shows its number. A hollow arrow means you need something, such as money
or a flare. Without exit numbers, a thin strip at the bottom shows each exit's arrow, short
name and distance, with usable exits first. A dashed line points to your current destination.
Open Quests to read the objective details. Place names appear one zoom step closer
than the raid view. The clock shows the time left in the raid. It stands in the top right corner while the
map is locked and beside its name otherwise. It turns yellow below ten minutes and red below five.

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
The bottom left corner shows the floor, your character and spawn side, "Scav · Possible exits" for an unconfirmed
Scav list, or "Exits read from game" once the list has been read this raid.

Open **Settings** with the gear icon. Expand a heading to change its options. A **?** beside it explains them.
In a large window, Settings and Quests open beside the map.

| Tab | Options |
| --- | --- |
| Preferences | Raid zoom, map controls, startup, character, language and friends |
| Map | Markers, exit filters, quests, routes and alerts |
| UI | Opacity, locking, map style, player marker, clock, labels and hotkeys |
| Advanced | Game logs, screenshot folders and cleanup, tracking, local walls, automatic screenshots and data updates |

If another program uses a default hotkey, **UI > Hotkeys** shows the next available
combination. You can also tick off quests by hand under **Quests > All quests**.

## Limits

- The way on foot is the shortest one, not the safest. It knows nothing about other players, bosses or cover, and
  not about one-way drops, ladders, mines that a player placed or doors that only open with power.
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
  few metres off near a wall can zoom in or out a moment early or late. Buildings that are joined
  indoors count as one. A room behind a wall belongs to the building if the view of the building
  shows all of it. A closed room that sticks out further still gets its own view. The satellite
  style has no building shapes, so only upper floors and basements count there.
- The downloaded map data sometimes lists an exit under the wrong map; anything far outside the
  map's own area is left out.
- When you die or extract, the server's "match over" notice in the game's backend log ends the raid
  for the minimap, although the game keeps it open while you watch your group. No pictures are
  taken after that.
- If the game crashes or is closed during a raid, its logs never say that the raid is over. The
  minimap then ends it when you start the game again, or five minutes after the raid clock has run out.
  If the logs had no clock, it ends two hours after the raid started. If you come back into the same raid,
  the minimap treats it as a new one, so take a screenshot and repeat any correction you made.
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
  turning fast while prone is overestimated. A lower prone speed under **Settings > Advanced > Turn
  speed** makes up for that, but no single percentage fits both slow and fast turns. Magnifying
  scopes were not measured.
- A bush, an unmapped wall or running out of breath ends a sprint without any key being pressed. The minimap
  then still counts you as sprinting (turning you half as far as you really turn) until you let go
  of forward, tap sprint again or the next picture comes. A jump sometimes ends a sprint too. The
  minimap counts you as sprinting on, and takes a tap of sprint after a jump as running on rather
  than stopping. Mounted guns turn differently too, and
  climbing over things probably does.
- Some exits are not open in every raid (their tooltip says so); the files cannot tell which raid.
- Live facing ignores mouse movement while the pointer is visible (inventory, menus, map) and while
  the middle mouse button is held (free look). To check the listener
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

Settings and saved data live in `%APPDATA%\Tarkov Minimap`.

| File | What it holds |
| --- | --- |
| `settings.json` | Your settings and measured speeds. It includes your invitation code, so don't share it. |
| `quests.json` | Quest progress and corrections, per game mode |
| `settings.backup.json`, `quests.backup.json` | Copies of these two files from the last start |
| `settings.damaged.json`, `quests.damaged.json` | The last damaged file that the minimap replaced |
| `raids.jsonl`, `raid-now.json` | Past raid decisions and the current raid |
| `accuracy.jsonl` | Each estimate compared with the next real position |
| `last-start.json` | Detected paths, map, raid start and quest counts for troubleshooting. It omits invitation codes and player names. Check the paths for personal information before you share it. |
| `timings.json` | How long the minimap's work takes on your PC. Only the start option `--timings` writes it. |
| `crash.log` | The last 50 errors that stopped the app or a part of it: time, version, place in the program and message. It omits your Windows user name, account ids and invitation codes. It is missing if nothing went wrong. |
| `mapdata` | Downloaded maps, quests and drawings |

A crash or a power cut can damage `settings.json` or `quests.json`. At the next start the minimap moves the
damaged file aside, loads the copy from its last start and tells you so. Without a good copy it starts with
the defaults. The copy and the damaged file of your settings can hold your invitation code too. If another
program keeps `settings.json` or `quests.json` locked, the minimap shows an error instead of starting.
