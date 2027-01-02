# Tarkov Minimap

A small always-on-top map for Escape from Tarkov on Windows. It shows where you are and which way
you face, the exits you can use this raid, the way to your quests, and your friends.

**[Download the latest version](https://github.com/Ynd-i/tarkov-minimap/releases/latest)** · 64-bit Windows 10 or 11 (tested on 11) · free

![The minimap on Customs, with your position, a quest route, exits and possible spawns](https://raw.githubusercontent.com/Ynd-i/tarkov-minimap/main/docs/minimap.png)

Your map shows more than this picture. The minimap adds rooms, fences, vehicles and rocks from your own
game files.

## What it shows

- **You.** Each in-game screenshot gives your exact position and direction. In between, the marker
  follows your mouse and movement keys.
- **Your exits.** Only the ones for your character and spawn, with the game's own EXFIL numbers.
- **Your quests.** Places for your active quests, and the shortest way on foot through them to an exit. It
  goes around walls, minefields and locked doors, and starts anew where you leave it. Quests you accept or
  finish in the game update by themselves.
- **Your friends.** Share a 12-character code to see each other on the map.
- **Also** possible boss and PMC spawns, the raid clock, your trail and where you dropped your
  backpack.

It follows the map, the raid and PvP, PvE or seasonal mode by itself. You need no account.

## Is it safe to use?

The minimap reads three things on your disk: the **file names of screenshots**, which contain your
coordinates, the game's **text logs**, and the game's **map files**, for the walls. You can switch the walls
off under **Settings > Advanced > Local walls**. While Tarkov is in front it also listens to
sideways mouse movement and to a few game keys, such as movement, aim and "drop backpack". It doesn't
read the game's memory, inject anything or change game files, and it never shows enemies.

**Automatic screenshots are off by default. Leave them off if you are unsure.** They press the
screenshot key for you. Anti-cheat can detect simulated key presses, and the game's rules forbid
macros. This is the only feature that sends input to the game.

This is an unofficial fan project, not affiliated with Battlestate Games. Nobody can promise how the
game or its anti-cheat will treat a third-party tool, so you use it at your own risk.

## Install

1. Download `Tarkov-Minimap-<version>.zip` from the
   [latest release](https://github.com/Ynd-i/tarkov-minimap/releases/latest).
2. Extract the whole ZIP into a folder.
3. Open **Tarkov Minimap.exe**. The first start needs the internet to download maps and quests.
4. Set Tarkov to **Borderless** mode. Otherwise nothing can sit on top of it.

The EXE isn't signed, so Windows may show "Windows protected your PC". Every release is
[built on GitHub](https://github.com/Ynd-i/tarkov-minimap/actions) from the source you see here, and
its page lists the ZIP's SHA-256.

**Updates install by themselves.** The minimap asks GitHub for a new version when it starts and every six
hours. It checks the download against the SHA-256 on GitHub, then replaces its own EXE and opens again. It
never does this during a raid. You can turn it off or check yourself under
**Settings > Preferences > Updates**. Your settings and quest progress stay in `%APPDATA%\Tarkov Minimap`.

If a new version crashes within its first minute, open the minimap again. It goes back to the version you
had and skips that update, unless you choose **Update now** yourself.

Version 0.2.0 and older can't update themselves. Quit them from the tray icon and open the new version once.

**To uninstall,** turn off **Settings > Preferences > Startup > Start with Windows** if you use it. Then
delete the app's folder and `%APPDATA%\Tarkov Minimap`.

## Your first raid

1. **Take a screenshot as soon as you spawn** with the game's own key (PrtScn by default). This places
   you on the map. In the first 20 seconds it also tells the minimap which side you spawned on.
2. **Take another while the exit list is on screen.** The game shows the list when the raid starts and
   when you press O twice. The minimap reads it and shows the same numbers.
3. **Turn about 90 degrees and take a third.** From then on the arrow follows your mouse.
4. **Take one whenever you want your exact position.** The dashed ring shows how far off the marker may
   be by now. It closes at the next screenshot.

Between screenshots your position is an estimate. In recorded raids it was typically 6 m off after
10 seconds and 20 m after a minute.

For the best results, set **Sprint** to **Continuous** (hold) in the game's control settings. If you
tap to sprint, the minimap can mistake walking for sprinting until the next screenshot. The same goes
for **Aim**: with Continuous the minimap always knows when you are aiming. It notices the change by
itself after a few seconds.

Your marker stops at walls. The minimap gets them from your own game files the first time you play or open
a map, which usually takes less than a minute. You don't have to do anything, and the game can keep
running. [More about walls](https://github.com/Ynd-i/tarkov-minimap/blob/main/docs/local-walls.md)

## Everyday use

| To | Do this |
| --- | --- |
| Show or hide the minimap | `Ctrl+Alt+M`, or the tray icon |
| Lock it so clicks go to the game | `Ctrl+Alt+L` |
| Move or resize it | Unlock it, then drag the handle at the top or the edges |
| Zoom | Mouse wheel, or `Ctrl+Alt+Up` and `Ctrl+Alt+Down` |
| See exit names instead of EX numbers | Set **Settings > UI > Labels > Show exits by** to **Name** |
| Follow yourself up close outside | Turn on **Settings > Preferences > Raid zoom > Zoom in at raid start** |
| Always see the whole map | Turn off **Settings > Preferences > Raid zoom > Auto zoom** |
| Tick off what you just did at a quest place | `Ctrl+Alt+K`, also while the map is locked. Or right-click its marker. |
| Correct a part you ticked or missed | **Quests > This map** or **Quests > Route > Stops**. Use the boxes, or − and + for things you do several times. |
| Show the next quest place | `Alt+J`, also inside a building and while the map is locked. A place out of view appears with you for 8 seconds. Press again during that time for the one after. |
| Plan a raid | **Quests > Route** ranks the maps by what your quests pay and lists what to bring |
| Level one trader first | Pick them at the top of **Quests > Route** |
| Correct your character | **Quests > Exits > Character this raid** |
| Change your spawn side | `Ctrl+Alt+E`, or click it at the bottom left |
| Find your backpack | Drop it as usual and follow the orange mark. Right-click the mark to remove it. |
| Correct the narrow beam of your marker if it shows without aiming, or is missing while you aim | `Ctrl+Alt+A` |
| Fix a marker that runs ahead or falls behind | **Settings > Preferences > Movement speed** |

While the map is locked, a line at the bottom shows the most useful keys, as many as fit. You can change the
hotkeys, or switch the line off, under **Settings > UI > Hotkeys**.

### Reading the map

- **Cyan dot:** you, with your view cone
- **Green, orange and blue dots:** PMC, Scav and co-op exits. A hollow one needs something, such as
  money or a flare. Hover over it to see what.
- **Violet squares:** transits to other maps
- **Yellow diamonds:** quest places. Numbered circles are the stops on your route, and the yellow line is the
  way there.
- **Red diamonds:** where other PMCs may have spawned. They disappear after 3 minutes.
- **Light-violet stars:** where bosses can spawn, never where they are

Arrows on the edge point to things outside the view. A small triangle means a floor above or below you.

### Friends

Under **Settings > Preferences > Friends**, one person presses **Create invitation** and sends the code
to the others, who enter it under **Join**. During a raid each minimap then shares its position,
direction, map and the name you typed.

The messages are encrypted with the code and pass through three public relay servers. Anyone with the
code can read your position. The relays see your internet address but not your name or position.
Nothing is sent before you join, and **Leave** stops it. A friend's marker can be several metres off,
so look before you shoot.

## If something doesn't work

| Problem | Try this |
| --- | --- |
| "Game folder not found" | **Settings > Advanced > Game logs > Change folder**, then pick the game's `Logs` folder. On Steam it is `Escape from Tarkov\build\Logs`. |
| Screenshots don't move the marker | Use the game's screenshot key, not another program's. Check the folder under **Settings > Advanced > Screenshots**. |
| The exit numbers aren't read | Windows needs a language with text recognition. English has it. You can also set PMC numbers under **Quests > Exits**. |
| The map hides behind the game | Set Tarkov to **Borderless**. |
| The marker walks through walls | **Settings > Advanced > Local walls** shows whether the walls of this map are loaded. The minimap needs the right game folder under **Settings > Advanced > Game logs**. |
| It crashes right after an update | Open it again. It goes back to the version you had. |
| It doesn't update | Look under **Settings > Preferences > Updates**. The minimap has to be in a folder it can write to, so not in `Program Files`. |
| The minimap closes by itself | Open it again. If it keeps closing, [open an issue](https://github.com/Ynd-i/tarkov-minimap/issues) and attach `crash.log` from `%APPDATA%\Tarkov Minimap`. If there is no such file, say so. |
| A friend is missing | Both of you need the same code, the same map and one screenshot after spawning. |

Still stuck? [Open an issue](https://github.com/Ynd-i/tarkov-minimap/issues). Never post your invitation
code or a `settings` file, which contains it.

## More

- [What's new](https://github.com/Ynd-i/tarkov-minimap/blob/main/CHANGELOG.md)
- [How it works](https://github.com/Ynd-i/tarkov-minimap/blob/main/docs/how-it-works.md): every source of
  information, how your position is estimated, and the known limits
- [Walls from your own game files](https://github.com/Ynd-i/tarkov-minimap/blob/main/docs/local-walls.md)
- [Development](https://github.com/Ynd-i/tarkov-minimap/blob/main/docs/development.md): build, test and
  release the app

## Credits

- Maps, quests, exits and spawns come from [tarkov.dev](https://tarkov.dev).
- The map drawings are by Shebuka and the
  [tarkov-dev-svg-maps](https://github.com/the-hideout/tarkov-dev-svg-maps) contributors, under
  [CC BY-NC-SA 4.0 with use restrictions](https://github.com/the-hideout/tarkov-dev-svg-maps#%EF%B8%8F-license--use-restrictions).
  The app downloads them on first start. The picture above shows one of them.
- Exit rules and placement times use data from [SPT](https://github.com/sp-tarkov/server-csharp).

Escape from Tarkov is a trademark of Battlestate Games.
