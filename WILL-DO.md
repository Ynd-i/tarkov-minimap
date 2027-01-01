# WILL DO

## 1. One-way walls and obstacles you can jump or vault

**Status:** WILL DO · **Created:** 31 December 2026 · **Area:** `desktop/src/tracking`, map drawing

The walls come with real heights on both sides, so the app can tell three kinds apart. Heights are
measured from the floor the player stands on.

| Kind | Marker should |
|---|---|
| **Wall**, blocked on both sides | Stop, however long the player walks |
| **One way**, a drop of 1.7 m or more | Pass from the top, stop from below |
| **Low**, under 1.7 m | Wait briefly, then pass if the player keeps walking at it |

### A. Let the marker through one-way walls in the right direction

From the code, the marker should already walk off a ledge, because it only looks for obstacles 0.9 m above
its own floor. No test covers this, and the map draws a ledge like any wall, or not at all.

- [ ] Add tests: walking off a ledge passes and the floor follows, and walking back is blocked. Fix what fails.
- [ ] A railing on top counts as a low obstacle (part B), then the drop applies.
- [ ] Decide what to do with drops over 8 m (`FALL`). The marker passes, but its floor stays at the old height.
- [ ] Draw one-way walls in their own style, with ticks towards the side you drop to.

### B. Let the marker over things the player can jump or vault

Today a low obstacle holds the marker forever unless the jump key was pressed in the last 1.5 s
(`VAULT_MS`).

- [ ] If the player keeps walking at a low obstacle, treat it as jumped or vaulted after a short delay and let
      the marker through. The delay stands for the time the jump or vault takes.
- [ ] Restart the delay when the player stops or turns away.
- [ ] Only pass if nothing blocks at 1.7 m in the same place. Real walls must never open.
- [ ] Raise the floor when the player ends up on top, such as on a crate or platform. It only follows steps up to
      0.55 m (`STEP_UP`) now, so the marker can get stuck inside the outline after a jump.
- [ ] Draw low obstacles as low. One that touches a tall wall is drawn as a wall now, because `leave_small`
      gives everything connected the same kind. The other way round, about a tenth of the thin lines have a wall right
      above them, because `cut` looks at one triangle at a time. A second cut at 1.7 m would find these.

### Done when

- Tests cover each kind from both sides, with and without the jump key.
- Replaying the recorded raids shows no passes through real walls, and the position error is no worse than before.
- Saved maps are drawn again (raise `VERSION` in `floorplan.rs`), and `docs/local-walls.md` and the changelog match.

### To decide

- **How long the delay is.** Tune it with recorded raids. Too short, and a player leaning on cover slides through it.
- **Vault or walk round.** The marker now looks for a way round as soon as it's blocked. Suggestion: for low
  obstacles, prefer the vault.
- **The 1.7 m limit.** It is the app's assumption. Measure in the game what can be climbed.

### Where to look

- `tracking/solid.rs`: `Solid::step` picks the obstacles, `Window::under` follows the floor, and `Assist::lost`
  already counts how far the player has pushed into something.
- `tracking/motion.rs`: `jumping` and `VAULT_MS`. Steps are undone and replayed, so keep the delay in `Assist`.
- `tracking/floorplan/walls.rs`: `cut`, `join` and `leave_small`. `content/floorplan.rs` has the line styles.
- The test `a_jump_clears_a_barrier_but_not_a_wall` expects a 1.2 m barrier to hold without a jump. Change it with
  part B.

### Background

A quick check on 31 December 2026 of part of two maps, counting only floors connected on foot to the main
walkable area. The spots weren't checked in the game.

| | Factory, 70 × 70 m | Customs, 150 × 150 m |
|---|---:|---:|
| Wall | 49% | 57% |
| Low | 27% | 31% |
| One way | 20% | 11% |
| One way with a railing | 3% | 2% |

## 2. Known faults of the drawn maps

**Status:** WILL DO · **Created:** 1 January 2027 · **Area:** `desktop/src/tracking/floorplan`

Found when all 14 maps were checked against the published drawings and the game's geometry. They only concern what you
see: the marker uses the walls themselves, not the drawing. Coordinates are game X and Z, on the ground floor unless a
floor is named.

- **Closed, but light.**
  - Customs: the garages of Storage. 97 of 139 have a shut gate, and nearly all look open. The leaf in the gate counts
    as a small door that may open. Idea: where only such a door leads in, follow the published drawing, which has
    93 of them right. Also the space under the boiler building on Underground.
  - Interchange: (68, -44), (-45, 120) and (-132, 98), on the 2nd Floor (-1, -153), (-30, -76), (56, 30) and
    (-78, -167), and on the 3rd Floor (21, -100), (41, -84) and (94, -172).
  - Streets of Tarkov, 2nd Floor: (-29, -107). Reserve, Bunkers: (-169, -9), (37, -75) and (-94, 85).
  - The Lab, Technical Level: (-274, -378) and (-229, -411), behind a gap of 0.22 m between two walls.
  - Icebreaker: a part of the engine hall on Helipad, and a strip beside the hull on Storage at (-17, -42).
- **Open, but dark.**
  - Rooms whose door is shut in the export, such as Customs (239, 160) and (584, 5) and Streets of Tarkov (99, 310).
    Opening such doors on the ground floor also opens blocks that are closed in the game.
  - Streets of Tarkov: a side room of the cinema at (-191, 384), half a storey above the slab below it.
  - The huts at Reserve (-198, -103), behind a landing, and Terminal (-13, 236).
  - Interchange: the way to the exit Scav Camp at (-97, -73).
- **Missing or hidden.** Streets of Tarkov: the footbridge and both galleries of the cinema on the 2nd Floor.
  Lighthouse: the side tunnel. Woods: the bunkers ZB-014 and ZB-016 lie below the ground that is drawn.
- **Wrong kind.** Roofs with four slopes in the villages of Shoreline, Lighthouse and Woods are drawn as rocks, and so
  is rubble on the roof of a garage on Customs at (-315, -109). Dark patches without a house: Customs (561, -124) and
  Lighthouse (359, 585). Factory: the slope beside the hall.
- **Walls that nobody sees.** They are left out from 30 m height on (`TOWER`). Lower ones still show in the river of
  Lighthouse at (-123, -401) and (-66, -352) and beside the hull of Icebreaker. Some lines lie in the sea of
  Lighthouse.
- **Names.** On the ramps of Reserve, the measured floors win over the floors of the plan.

## 3. Small gaps in the app

**Status:** WILL DO · **Created:** 1 January 2027 · **Area:** `desktop/src/platform`

Found in the last check before 0.3.0. None of them was seen on a real PC.

- [ ] Try the graphics card again after a while. When it fails, the processor draws the map until the window is hidden
      or changes its size.
- [ ] Catch a panic in the map builder (`background.rs`, `plan`). No other map is drawn until the app restarts now.
- [ ] Say so when a wall file gives an empty map. That happens when its meshes are not stored one after the other, so
      only with walls from another tool.
- [ ] After an update that changes the maps, draw those that were open before while no raid is on. The first raid on
      each map shows the published drawing for some seconds now.
