# Roguelike

![The dungeon, half explored](screenshot.png)

A dungeon crawler: six generated levels, of rooms dug at random or halls cut in a tree, a
field of view, monsters that sleep, hunt, flee and wander, some that poison, burn, slow or
cast from afar, some with tactics of their own (shamans that mend their kin, wargs that howl
up the level, trolls whose wounds close, necromancers that raise the dead), goblin war bands
that hunt as one under a chieftain and break when it falls, a din that carries, so that a
fight wakes the rooms around it, fountains, altars, chests and obelisks to walk into, though
a chest may bite, cages whose hound fights at your side, a pack of potions, elixirs,
scrolls, wands, bows, weapons and armour, shops whose keeper buys and sells, hidden traps,
stairs that lead down and at last out, and back up to a level just as it was left, and
quests that pay in gold. When a game ends, it is played again from its seed under how it
ended.

```bash
dz run examples/roguelike
dz run --target web examples/roguelike   # the same game in a browser, through Emscripten
```

In a browser it is the same game with the same keys: the save and the hall of fame are kept
in the browser and there on the next visit, and the eight games watched at once run on its
Web Workers. That needs the page served isolated across origins, which `dz run --target
web` does; `dz build --target web` names the two headers a host must send. The folder it
builds, `build/web/`, is the whole game: zipped, it uploads to itch.io as it is, with
"SharedArrayBuffer support" ticked.

The title starts a new game with `n`, takes up the saved one with `c`, watches the
autopilot play eight games at once with `w`, and quits with Escape. Beside it is the hall
of fame, the ten best games played, kept in `saves/fame.txt` by a thread of its own, so a
frame never waits on the disk; a file it cannot read or write is said under the title, and
the hall goes on in memory. In play:

| Key | |
|---|---|
| Arrows, or `hjkl` and `yubn` | walk, or strike what stands there |
| `.` | wait a turn |
| `g` | pick up, or buy in a shop |
| `1` to `9` | drink, read, wield, wear or ready what is in the pack; a scroll of blinking or firestorm is aimed first, as a wand is |
| Shift with a number | drop it, or sell it in a shop |
| Enter or `>` | take the stairs down |
| `<` | climb the stairs back up |
| `i` | the pack, with what each thing is worth |
| `q` | the quests, those to do and those done |
| `x` | look about: the walking keys move a mark, and what is under it is described |
| `f` | aim the readied bow; `z` and a number, the wand at that place in the pack. Tab moves to the next target, the walking keys move the mark, Enter shoots or reads |
| Escape | put the pack, the quests or the mark away |
| Tab, held | let the autopilot play |
| `s`, `r` | save the game to `saves/roguelike.txt`, and take it up again |
| `v` | show the scent monsters follow, the nearer the player the brighter; again, how far the last blow, shot or spell was heard; again, neither |
| `:` | the console: a line of commands, `help` to list them. Enter runs the line, Up brings back the one before, Escape closes it |

The console's commands are a table in [`game/src/console.dz`](game/src/console.dz): `quest` to list the quests or finish one, `power` to see how hard each spell,
bolt and trap strikes or change one (`power dart = 3d6`; the formulas are
[`game/data/powers.txt`](game/data/powers.txt)), `tactics` to show a creature's behaviour
tree, `odds` for how likely each treasure and each thing standing in a room is at a depth
(they are [`game/data/odds.txt`](game/data/odds.txt)), `inspect` to show yourself, the
nearest creature of a kind, or the odds, field by field, read through the type table, or
what the level's grids take, by what their types answer when the game is built, and
`help`. A line that does not parse says why in the log and changes nothing. Each line is an
action like any other, so a saved game and a replay carry it. The wizard's commands, `give` a
thing, gold or arrows, `goto` a level or a place, `reveal` the level, `heal` and `summon`
creatures, are built only with the game's flag `WIZARD` on: `dz run --flag rogue::WIZARD
examples/roguelike`.

Over the map, what each action did is shown for half a second: a number rising from whoever
was hurt or healed, `miss` where a blow went wide, a cross where someone died, and arrows and
bolts in flight, each bolt the colour of its kind. A shot lands before the next action is
taken. A frame asks the heap for nothing, which `#[no_heap]` on `draw` has the compiler
check.

Once the game is over, it says what the game scored and the place it took in the hall, if
any. Space pauses its replay, the left and right arrows step it back and on, `R` starts a
new game and Enter goes back to the title.

Watching, the eight games each take a few turns a frame, side by side on as many cores
(`parallel for`), drawn small, with the turns they have played on every core counted in one
`Atomic`: Space pauses, `R` deals eight more, and Enter or Escape goes back to the title.

The rules are the module `rogue`, in [`game/`](game), plain Dazzle over `std` with no window:
entities in a `SlotMap`, a monster's mind a `union`, effects that last a list on each actor,
the game's own random numbers so a seed and the player's actions replay a whole run
([`game/src/replay.dz`](game/src/replay.dz)). This folder draws them with raylib, through its binding,
[`dazzle-lang/raylib`](https://github.com/dazzle-lang/raylib): `rl::draw_text`, `rl::is_key_pressed`.
`tests/run/roguelike_sim` plays whole games headless with the autopilot in
[`game/src/pilot.dz`](game/src/pilot.dz), checks the world after every turn, and replays
each game to the same end.

It is also the project's large program (`docs/tasks/T-0138`): it is being grown to ten
thousand lines to see what the safety rules cost at that size, and that task keeps what it
has found.
