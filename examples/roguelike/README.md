# Roguelike

![The dungeon, half explored](screenshot.png)

A dungeon crawler: six generated levels, a field of view, monsters that sleep, hunt, flee
and wander, a pack of potions, scrolls, weapons and armour, and stairs that lead down and
at last out.

```bash
dz run examples/roguelike
```

| Key | |
|---|---|
| Arrows, or `hjkl` and `yubn` | walk, or strike what stands there |
| `.` | wait a turn |
| `g` | pick up |
| `1` to `9` | drink, read, wield or wear what is in the pack |
| Shift with a number | drop it |
| Enter | take the stairs |
| Tab, held | let the autopilot play |
| F5, F9 | save the game to `saves/roguelike.txt`, and take it up again |
| `R` | start again, once the game is over |

The rules are the module `rogue`, in [`game/`](game), plain Dazzle over `std` with no window:
entities in a `SlotMap`, a monster's mind a `union`, the game's own random numbers so a seed
replays a run. This folder draws them with raylib. `tests/run/roguelike_sim` plays whole
games headless with the autopilot in [`game/src/pilot.dz`](game/src/pilot.dz) and checks the
world after every turn.

It is also the project's large program (`docs/tasks/T-0138`): it is being grown to ten
thousand lines to see what the safety rules cost at that size, and that task keeps what it
has found.
