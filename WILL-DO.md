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
- [ ] Draw low obstacles as low. One that touches a tall wall is drawn as a wall now, because `join` gives
      everything connected the same kind.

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
- `tracking/floorplan.rs`: `cut` and `join`. `content/floorplan.rs` has the line styles.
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
