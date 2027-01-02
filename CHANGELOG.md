# Changelog

## 0.3.2

**A route you can walk**

- The route now leads from you to your quests and then to an exit on foot: around walls and buildings, through
  doorways and up stairs. Before, it was a straight line from stop to stop.
- The order of the stops and the exit at the end are the ones with the shortest way on foot, among the exits you
  have in this raid.
- It keeps out of minefields and sniper zones, and goes around locked doors unless you ticked off their key under
  **To bring**. It only enters if there is no other way to a quest or an exit.
- The line starts at you and gets shorter as you walk. If you leave it by more than about 12 m, you get a new one
  from where you are.
- The top of a locked map shows how far it is to the next stop and to the exit, and how many minutes that takes at
  your normal speed.
- This needs the walls from your game files. Each map is prepared once more after this update. Until then, and on
  maps without walls, the route has straight lines as before.

## 0.3.1

**A new look**

- The bars above and below the map are gone. The map fills the whole window, and the buttons float in its
  corners: the window at the top right, Quests and Settings below it, and centring and turning at the
  bottom right. Floor, spawn side and the age of your last screenshot are at the bottom left.
- Drag the small handle at the top to move the window.
- Buttons, lists and panels are now grey and white, so a colour always means something on the map.
- Their corners are squircles: they bend gently into the curve instead of starting a circle at once.
- In a large window, such as on a second screen, the buttons are bigger, and Quests and Settings open beside
  the map.
- The settings have more room. Long explanations wait behind a **?** next to the heading.
- While the Quests are open in a small window, choose another map at the top of **This map**.
- All tabs look and work the same, also those of a planned route. The small bar beside them moves the window.
- **This map** shows more quests at once, with the distance beside each step. **All quests** has headings for
  the active ones, the others and the completed ones.
- A planned route starts with its list. Click a quest to see on the map where it leads. Under **To bring** each
  thing has a row of its own.
- **Exits** has dots in the colours of the map, and its explanations wait behind a **?** too.
- **Settings > UI > Window > Hide bars when locked** is now called **Hide status when locked**. PvP or PvE shows
  when you point at your spawn side, or always in a large window.

**A route for one trader**

- Pick a trader at the top of **Quests > Route**. The maps are then ranked by the standing you gain with them,
  and the route takes all their quests. Quests of other traders only join if they add at most 100 m.
- Quests that are switched off in the route no longer count in the ranking of the maps either. Their map stays in
  the list, so you can switch them on again.

**A star for quests that open many others**

- A ★ marks each quest with at least five more behind it, in **This map**, **Route** and **All quests**.

**What to do at a quest place**

- When you get near a stop of your route, a card on the map says what to do, what to use, how long to stay and
  whether it is above or below you.
- Press `Ctrl+Alt+K` to tick it off without leaving the game, or click the card.

**Tick off everything, also in parts**

- Every step in **Route** has a box. Finished steps stay in the list under **Already done**, so in a later raid
  you can bring back what is still missing.
- Things you do several times have a counter, such as 1 / 3. What to bring counts only the rest.
- If a quest has several places, you can cross off one of them.
- You can tick a whole quest at once, and also its steps on other maps.

**Markers you place**

- Waiting beside a spot where you place a marker no longer ticks it off, because the game doesn't say when
  a marker is placed. Right-click the spot on the map or tick it under Quests after you place it.
- The Quests panel no longer asks how long it takes to place a marker.

**Fixes**

- Waiting where you have to stash something no longer ticks it off, because the minimap can't see whether you did
  it. Once you have stood there long enough, the arrow and the route go on to the next stop. Tick the step
  yourself when it suits you, for example with `Ctrl+Alt+K` while you are there. Steps that were ticked
  this way before stay ticked and are marked **auto**. Untick any that are wrong.
- The minimap no longer calls a step **probably** done. A step that the route has gone on from only turns
  grey on the map, for the rest of the raid.
- If the game reports an active quest as accepted once more, only this quest starts over. Before, you lost the
  progress of all your quests in that mode.
- Scav raids no longer tick off steps of your PMC quests.
- The places you crossed off yourself stay crossed off in your next raid. The ones that the minimap greyed out
  are open again.
- Exits that the game lists with `??:??:??` no longer look like open ones. They may be closed in this raid, so the
  map, the exit list and the route leave them out. To see them anyway, turn on **Settings > Map > Exits >
  Include unlisted exits on maps with EX numbers**.
- The map no longer zooms in and out when you walk through small rooms of a large building, such as the mall on
  Interchange. A room behind a wall now keeps the view of its building, and a zoom you set by hand stays too.
  A floor that is smaller than the building still gets its own view.
- New quests no longer stay hidden in PvE and PvP while tarkov.dev lists them only for the season, such as
  No One Walks Away from This Business.
- The route planner under Quests is now in English, like the rest of the app. The tab is called **Route**, and
  distances and prices are written the English way, such as 1.2 km and 41,000 ₽.
- If Tarkov crashes or you close it during a raid, the minimap no longer believes that the raid goes on for
  ever. The raid ends when you start the game again, or a few minutes after the raid clock has run out.
  Before, the minimap could open over your desktop days later, hold back updates and show you to your friends
  as still in a raid.
- The window no longer stays locked if the minimap closes during a raid. Only a lock you set yourself outside
  a raid is kept. If your window is still locked from an older version, unlock it once with Ctrl+Alt+L or
  from the tray icon.
- A raid played in the hour when the clocks go back now starts and ends at the right time.
- A crash or a power cut no longer keeps the minimap from starting. If your settings or quest progress are
  damaged, it brings them back from its last start and tells you so. The damaged file stays next to them. Both
  files are now also saved in a way that survives a power cut.
- If a new version crashes within its first minute, open the minimap again. It goes back to the version you
  had and tells you so. Before, only a crash in the first three seconds was noticed.
- A new version that failed on your PC is not installed again by itself. **Settings > Preferences > Updates**
  says so and still lets you install it. The next version installs as usual.
- If the minimap has to close because of an error, it now tells you, instead of just disappearing. What went
  wrong is in `crash.log` in `%APPDATA%\Tarkov Minimap`. Attach that file if you open an issue. Your Windows
  user name, account ids and invitation code are left out of it.
- An error in the background no longer leaves a part of the minimap stuck until you restart it. You can update
  the map data, read the exit list or check for updates again, and other maps are still drawn.
- If the minimap stops reading the game's logs, your screenshots, the walls, or your mouse and keys, it says
  so and starts again by itself.
- The minimap does less work beside the game while it reads the walls of a map. It used to refresh everything
  for each part of the map, up to 246 times on Streets.
- The new start option `--timings` measures how long the minimap's work takes on your PC. It writes
  `timings.json` into `%APPDATA%\Tarkov Minimap`.

**A look at the next stop**

- Press `Alt+J` to see you and the next quest place for 8 seconds, also while the map is locked and zoomed in on a
  building. Press again during that time for the one after. Route stops come first, in order.
- The key was `Ctrl+Alt+N` before. A key you chose yourself stays.

**The keys at the bottom of the locked map**

- A small line below the locked map shows the most useful keys: next stop, zoom and unlock. A wider window also
  shows the ones to tick off a step and to hide the map. If you change a key, the line changes too.
- Turn it off with **Settings > UI > Hotkeys > Show keys while locked**.

## 0.3.0

**A map that stays sharp**

- The map no longer turns blurry and sharp again while you turn, zoom, move, enter a building or change
  floor. The minimap used to load pictures of the map for each view. Now it draws the map itself, in every
  frame.
- The map also appears sooner when you open the minimap, and needs less memory. Only the satellite style
  still loads pictures.
- The floor you choose now lies on top of the dimmed ones, even when it is underground.
- The switch to draw the map on the CPU is gone. Tarkov needs the processor most, and the new map is little
  work for a graphics card. Without a suitable one, or when it fails, the minimap uses the processor by
  itself.

**A new map from your own game files**

- All 14 maps now show the buildings, the rooms on each floor you can choose, fences, vehicles, rocks and
  forests where your game has them. Streets of Tarkov and Ground Zero show no forests, because these would
  hide the paths in the parks.
- Your marker stops at the lines you see. It also stops at walls that are invisible in the game, such as
  those along the water. The map leaves these out.
- The Lab, Icebreaker and The Labyrinth have a drawn map for the first time. Before, they only had
  satellite pictures.
- The minimap draws each map by itself when you first open it, usually within 15 seconds. Until then you see
  the old map.
- Known fault: most garages of Storage on Customs look open, although most of them are shut.

## 0.2.2

Version 0.2.1 was never published, so this is everything new since 0.2.0. It is also the first version that
updates itself.

**Walls by themselves**

- Your marker now stops at walls without any setup. The minimap gets the walls of the map you play or
  open from your own game files, in the background and while the game is running. The buildings and rooms
  on the map come with them.
- After a game update it gets them again.
- **Settings > Advanced > Local walls** shows how far it is and where the files go.

**Turn speed**

- You can set how fast your arrow turns yourself, separately for normal and prone, under
  **Settings > Advanced > Turn speed**. A multiplier for aiming applies to both. The arrow moves as
  you change them.

**Aiming**

- If your game switches aiming with each click, the minimap could take aiming for not aiming and the
  other way round. Reloading, changing weapons, grenades and quick slots now end the aim on the minimap
  too, and your screenshots reveal when it is still the wrong way round.
- When you change your controls in the game, the minimap follows within a few seconds. Before, it
  needed a restart.
- Your marker has a narrow beam while the minimap takes you to be aiming. If that is wrong, press
  `Ctrl+Alt+A`.

**Floor names**

- Fixed the floor name in many buildings. For example, the third storey of a Streets block was called
  Ground.

**Zoom that fits the building**

- When you enter a building, the map zooms to the size of that building or floor and stays still while you
  walk through it. Before, every building got the same width.
- Outside you see the whole map by default. If you already used the minimap, you keep your setting. Turn off
  **Settings > Preferences > Raid zoom > Zoom in at raid start** to get this.
- The map glides between the two instead of jumping.

**Raid clock**

- The raid clock changes exactly on the second. Before, it could be up to a second late.

**Exit names or numbers**

- Choose whether exits show the game's number, such as EX2, or their name, under
  **Settings > UI > Labels > Show exits by**. It applies to the map and to the arrows at its edge.

**Extra pictures when you need them**

- If the minimap takes the screenshots for you, it can now take an extra one as soon as your marker may be
  far off, without waiting for the time you chose. Indoors it does so much earlier, and also on stairs
  or when the marker is stuck at a wall.
- This is off at first. Turn it on under **Settings > Advanced > Automatic screenshots**. It simulates more
  key presses, so the same warning applies.

**Updates by itself**

- The minimap installs new versions from GitHub between raids and opens again where it was. If a new
  version can't start, it goes back to the one you had.
- You can turn this off or check yourself under **Settings > Preferences > Updates**.

## 0.2.0

The app is rewritten in Rust and no longer contains a browser. It keeps your settings and quest
progress. This is the first published version since 0.1.3, so it includes everything from 0.1.4 to 0.1.8.

**Lighter**

- The download is about 6 MB instead of 159 MB, and there is one program to run.
- In a benchmark that moved the marker through a building it used 86% less memory and 87% less processor time than
  the previous app. Graphics use went up in some cases, so you can also draw the map on the CPU.

**Your marker**

- It no longer passes through walls if you load the walls from your own game files. It slides along
  them and finds the way round through doors and corners. This is optional and takes some setup.
- You can set your normal and sprint speed yourself.
- If you tap to sprint, a screenshot now corrects a tap that was read the wrong way round.
- The Continuous, Press and Release settings of the game's movement keys are followed.

**The map**

- The published drawings are moved and scaled to fit the game. They were off by 1 to 5 m in places.
- With your own game files loaded, buildings, rooms, walls and fences are drawn where the game has them.
- You choose when the map zooms: at the start and end of a raid, and when you enter or leave a building.
- Markers and labels shrink in small windows and make room for each other.
- End of the Line has a grid with exits and spawns until a drawing is published.

**Exits, quests and friends**

- The game's exit list is read when the raid starts. It takes priority over saved numbers and estimates.
- PvP, PvE and seasonal modes have their own maps, quests, starts and boss chances.
- Timed quest placements show how long they take.
- Friends have a short tag on their marker and on the arrow at the edge. A marker without a current
  report turns hollow and shows its age.
- If your screenshot action has two keys, you can choose which one the minimap uses.

**Removed**

- The Electron app, and the developer tools that tested its tracker.

## 0.1.3

- Removed the top-left destination card. The map keeps its route line and numbered stops.
- Improved movement and heading estimates during turns and sprinting, and corrected the trail when a
  screenshot arrives.
