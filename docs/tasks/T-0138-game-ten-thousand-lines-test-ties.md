---
id: T-0138
title: A game of ten thousand lines, to test ties and placement at scale
milestone: none
status: done
kind: feature
area: language
---

**In the 0.5 plan** (set by the user on 2026-12-09), its second part: finished to ten
thousand lines, then played in a browser ([T-0506](T-0506-roguelike-in-browser.md)). It was
in the 0.3 plan from 2026-11-29, as its seventh part, and carried through 0.4
(`docs/tasks/README.md`). **The program is a roguelike**, the user's choice that day:
`examples/roguelike`: **9,742 lines, the game and the window, and 11,021 with the sim and
the frame loop** (2026-12-15), so the ten thousand is reached.

**What the game is for (the user's call, 2026-12-15):** to show that Dazzle has no trouble
with a large project, so it uses nearly every feature of the language, each where a game
would. It is not to be a good game: no time goes on balance, on tuning creatures or on how
often the autopilot wins. A feature is finished when the game uses it, the sim covers it, and
it found what it found about the language; whether it is fun is not asked. What is left is
the features of the language the game does not use yet, in "What is left" below, and then
the task closes.

**Done (2026-12-15).** The game uses nearly every feature of the language, each where a game
would, the sim covering each: what "What is left" listed, twenty-seven of its twenty-eight
items, went in one commit each, from `import` in a file to type queries, each a row of
"Every feature, where a game wants it" with what it found. One was left out with why
(`ImplicitAs` of the game's own), beside the twelve that list's "Left out" gives. The
game, its window, the sim and the frame loop are 11,536 lines of Dazzle (the game 8,945 and
the window 1,266), and every one of them checks with no warning.

What the features found about the language, filed as tasks:

- [T-0686](T-0686-dz0506-labels-protected-or-pub-module.md): `DZ0506`'s label says
  "private field" of a `protected` or `pub(module)` one.
- [T-0687](T-0687-user-type-index-or-indexmut-by.md): a type's `Index` by anything but an
  integer is refused at every use, "an index must be an integer".
- [T-0689](T-0689-list-trait-object-references-generates-c.md): a `List<&Trait>` checks, and
  its C does not compile.
- [T-0690](T-0690-indexed-element-type-with-eq-cannot.md): `xs[i] == v` is refused for an
  element of a type with `Eq`, where a number's compares.

The last three are worked around in the game, each with a comment naming its task. Met and not filed: `Rc` has no
`==` of identity; a pattern over a pack must return something to stand in its tuple, and as
a statement is `let _ = (..f(x),)`; `insert` into a `BitSet` made for every bit still kills
its words, so the map ties them; a `BinaryHeap` ordered by a struct's own `Ord` cost the
sim 10% where a key packed into an `i64` cost 1.4%; and a `SlotMap` lends one `&mut` at a
time, so the plan's `Party` of two was not built (it is not needed: `step` writes each
through its key).

The plan's remaining "Next" sections below are history: what is still worth building of
them (a hireling, an ally on the panel, a level's change and a spell's cells as events) is
a game's, not the language's, and goes with the game's next owner, if it has one.

The game's history below was written while Dazzle compiled through C++; where it says a
construct "did not compile to C++", that bug is fixed and the case is in the C build's tests
too.

## Where the code is

| Piece | Location |
|---|---|
| The rules, over `std` only: module `rogue` | `examples/roguelike/game/src/` — `world.dz` (the `World`, a turn), `combat.dz` (blows), `effect.dz` (what lasts: poison, haste, …), `ranged.dz` (bows, arrows, wands, a missile's flight), `shop.dz`, `trap.dz`, `replay.dz` (a game as its seed and actions), `describe.dz` (a cell, and the quests, in words), `quest.dz` (goals, their progress noted where things happen, rewards), `grid.dz` (a value per cell; the scent and safety maps, flooded over a closure), `ai.dz`, `pack.dz` (items and spells), `save.dz` (a game as text, and read back), `fov.dz`, `dungeon.dz`, `map.dz`, `actor.dz`, `item.dz`, `log.dz`, `rng.dz`, `point.dz` |
| Every breed and piece of gear, as data read by `#load` when a game begins: `Bestiary` of `Rc<Breed>`, `Armoury` of `Gear`, each read line by line into an `Error` naming the line | `examples/roguelike/game/src/bestiary.dz`, `examples/roguelike/game/data/breeds.txt`, `gear.txt` |
| An autopilot that knows only what the player has seen, steering by closures | `examples/roguelike/game/src/pilot.dz` |
| The console's commands, a table of fallible function values, and `World::command`, which runs a line; `Action::Command` and going to a level (`arrive`, `go_to_level`) in `world.dz`, the line in a replay in `replay.dz` | `examples/roguelike/game/src/console.dz` |
| The window, with raylib: a pack screen, a look command, aiming, eight games watched at once, the console on `:` | `examples/roguelike/src/main.dz` |
| Whole games played headless, eight at once in a `parallel for`, the world checked after every turn and each game replayed to the same world; games saved on levels 1 to 5, read back, replayed, and played on beside the ones never put down; the console typed into a game (`console`) | `tests/run/roguelike_sim/` |
| The window's loop without the window, for `tools/bench_regions.py`; each game begins with two lines typed at the console | `tests/bench_programs/roguelike_frames/` |
| War bands: an `Rc<Band>` each member holds, its state behind a `Mutex`, the world's list of them by `Weak`, a quest to break one; a chief's death routs them | `examples/roguelike/game/src/band.dz`; `Mind::Routed` in `actor.dz`, `rally` called from `think` in `ai.dz`, `mourn` from `slay` in `combat.dz`, `Goal::Break` in `quest.dz`, the `bands` section of a save in `save.dz` |
| Fixtures: an abstract `Fixture` and its kinds, kept as `List<Box<Fixture>>` in the world and each kept level; what using one does, as `Boon`s the world does | `examples/roguelike/game/src/fixture.dz`; walked into in `step` (`combat.dz`), stopping missiles in `fly` (`ranged.dz`), saved after the traps in `save.dz`, used by the autopilot's `tempting` in `pilot.dz`, drawn in `draw_map` (`src/main.dz`) |
| Halls: a level cut by binary space partition, a tree of `Box<Split>` | `examples/roguelike/game/src/bsp.dz`; chosen in `build_level` (`world.dz`); `halls()` in the sim |
| Powers: how hard each spell, bolt, trap and drink strikes, a formula in `data/powers.txt` read into a tree of `Box<Expr>` by a fallible reader, once for the program in a `Once` | `examples/roguelike/game/src/powers.dz`, `examples/roguelike/game/data/powers.txt`; rolled in `cast_spell`, `cast_at` (`pack.dz`), `bolt_hits` (`ranged.dz`), `spring` (`trap.dz`), a fountain's `Draught` (`fixture.dz`); the console's `power` (`console.dz`); the `powers` section of a save (`save.dz`); `powers()` in the sim |
| Tactics: a behaviour tree for each way of fighting, a `union Node` of `Box`ed children whose leaves are plain `fn` tests and deeds, planted once in a `Once`; a breed names its tactics in `breeds.txt` | `examples/roguelike/game/src/tactics.dz`; run from `think` in `ai.dz`, before `follow_mind`; `tactics` in `bestiary.dz` and `data/breeds.txt`; the console's `tactics` (`console.dz`); `describe` (`describe.dz`) |
| Noise: the din of the player's action, flooded each round beside the scent in a `parallel { }` block; what a sleeper or a wanderer hears | `examples/roguelike/game/src/noise.dz`; `din` set in `act` (`world.dz`), heard in `think` (`ai.dz`), drawn by F3 in `draw_fields` (`src/main.dz`); `noise()` in the sim |
| Drafts: each level drafted four times in a `parallel for`, each draft with random numbers of its own, the best kept | `examples/roguelike/game/src/drafts.dz`; called from `build_level` (`world.dz`); `drafts()` in the sim |
| The hall of fame: the best games, in a file a keeper thread owns | `examples/roguelike/game/src/fame.dz`; `Hall`, `hear_keeper`, the title's and the game-over box's lines, `WATCHED_TURNS` in the window (`src/main.dz`); the sim's `fame` |
| Inspect: the console shows any value field by field, through the type table | `examples/roguelike/game/src/inspect.dz`; the console's `inspect` (`console.dz`) |
| Odds: what is found and what stands in a room, drawn by weights that shift with depth | `examples/roguelike/game/src/odds.dz` and `game/data/odds.txt`; drawn in `random_item` (`item.dz`) and `place_fixtures` (`fixture.dz`), `odds` on `World` (`world.dz`), the console's `odds` (`console.dz`) |
| Events: what each action did, a list of a `union`'s values, shown as sparks over the map | `examples/roguelike/game/src/events.dz`; `events` on `World`, emptied in `act` (`world.dz`), written in `strike`, `hurt` and `slay` (`combat.dz`), `shoot` and `zap` (`ranged.dz`), `think` (`ai.dz`), `mend` (`tactics.dz`), `bestow` (`fixture.dz`) and drinking (`pack.dz`); `Spark`, `age_sparks` and `draw_sparks` in the window (`src/main.dz`) and the frame bench; `in_the_air`, which `update` asks before it takes an action, and the frame bench's `shot` |
| The frame drawn with nothing on the heap: `#[no_heap]` on the window's `draw`, which reaches every screen's drawing, and on the frame bench's `draw_` functions | `draw` in `examples/roguelike/src/main.dz`; `tests/bench_programs/roguelike_frames/src/main.dz`; the check is `crates/dz_flow/src/no_heap.rs` |
| Allies: a `Cage`, a fifth kind of `Fixture`, whose hound follows the player, fights at their side, and goes down the stairs with them | `examples/roguelike/game/src/allies.dz`; `ally` and `Mind::Following` in `actor.dz`, `ally_turn` from `think` (`ai.dz`), both sides in `step`, `strike`, `hurt` and `slay` (`combat.dz`), `gather_party` and `bring_party` from `leave_level`, `build_level` and `enter_kept` (`world.dz`), version 9 of a save (`save.dz`) |
| The game's macros: `say!` for a log line, `#table` for a function that is a table of an enum's variants | `examples/roguelike/game/src/macros.dz` |

## Every feature, where a game wants it (from 2026-12-13)

**The user's call, 2026-12-13:** the game did not use every feature of the language, "things
like Rc, Box, errors, enums, unions, structs, inheritance, optionals, function pointers,
parallel execution". So the rest of the way to 10,000 lines is gameplay that needs what the
game did not use yet, each feature where a game would want it.

**What it used, counted at 5,942 lines** (the game and the window; the sim and the frame
loop 818 more): `enum` 8, `union` 6, `switch` 94, `if let` 74, `!->` 32 with `error(…)` 81,
`or` 253, `Rc<Breed>` (12), closures as `view fn` (4) and fallible `fn` values in a table
(the console), a generic `Grid<T>`, `impl Add`/`Sub`/`Eq`/`Hash` for `Point`, ties on `Log`
and `Grid`, `#load`, `parallel for` over eight worlds (the window and the sim) and a
`parallel` block of two (the sim). **What it did not:** `Weak`, `Box`, inheritance
(`virtual`, `override`, an abstract base), a trait of its own, a generic function of its own
over a bound, a `Drop` or `Clone` of its own, a macro, `#[no_heap]`, reflection, `Once`,
channels or atomics, and no `parallel` inside the rules themselves.

| Feature | Where in the game | Commit |
|---|---|---|
| `macro … -> stmt` with a format string handed on, a `decl` macro with a `syntax` row, `#for` and `#if` | `say!(self.log, "You hit the {}.", name)`, 72 log lines; `#table effect_name(Effect) -> const &str { Poisoned => "poisoned", … }` for the seven enum-to-text functions | macros |
| `Rc` shared and written through a `Mutex`, `Weak` that keeps nothing alive, `Weak::guard`, `Rc` counts, a closure `view fn(s: &mut BandState) kills s.alarm` | war bands (`band.dz`): a goblin chieftain and followers share an `Rc<Band>`, call each other when one sees the player, fight harder while the chief lives and run when it dies or enough of them have; the world lists its bands by `Weak`, a quest to break one holds a `Weak`; saved (version 6) | bands |
| inheritance: an abstract `struct Fixture` (body-less `virtual fn`s), four kinds `: Fixture(at, uses)` with `override`s, a derived type adding an owning field; `Box<Chest>` taken as `Box<Fixture>`, dropped through the vtable; a `union Boon` a fixture hands back, done by a `switch` | fixtures (`fixture.dz`): fountains (heal, cure, quicken, or foul), altars (gold for a blessing), chests (what is in them, or a mimic), obelisks (the level shown); kept with each level, walked into to use, in the way of walking and of missiles, used by the autopilot when they tempt it; saved (version 7) | fixtures |
| `Box` for recursive data: a tree whose nodes own their halves, `Box<Split>` null in a leaf, walked by recursion through `if let &f = front` and `or return` | halls (`bsp.dz`): from level 3 down, half the levels are a binary space partition of the map, a room in each leaf and each node's halves joined, so the corridors follow the cuts; the sim floods 20 and finds every room | halls |
| a recursive `union Expr` through `Box<Expr>`, evaluated and copied by recursion; `!->` and `error(…)` through a recursive-descent reader, each error at its line and column; a `static` `Once<Powers>` built on first use by whichever of the sim's eight threads asks; `impl Clone` for a type holding a `Box`; `#load` of a data file | powers (`powers.dz`): every spell's, bolt's, trap's and drink's strength a formula, `fire_bolt = 2d6 + depth / 2`, so bolts strike harder deeper down; the console's `power` shows each one's range or changes one, `power dart = 3d6`, saying where a formula it cannot read goes wrong; saved (version 8) | powers |
| behaviour trees: a `union` whose variants hold plain function values, `fn(w: &World, s: &Sense) -> bool` and `fn(w: &mut World, s: &Sense) -> bool kills w`, called through the field, and `Box<Node>` children in a `List`; a builder whose result says `in (a@home, b@home)`; a `static` `Once<List<Box<Node>>>`; the tree walked by recursion to run it and to print it | tactics (`tactics.dz`): a kobold shaman mends the hurt of its kind near it (by the `mending` formula) and backs off now and then, a new warg howls up what sleeps in earshot, a troll's wounds close as it fights and it backs off to let them when badly hurt, an archer steps back from a blow, a new necromancer raises skeletons about it; the console's `tactics` shows a creature's tree; four of the sim's eight games are won | tactics |
| `parallel { }` of two calls that write two fields of one value and read a third (`flood_open(&mut self.scent, &self.map, …)` beside `flood_open(&mut self.noise, &self.map, …)`), and the `lends self` that then climbs to `act` and its callers, written by `dz fix`; `parallel for &mut d in drafts` over a `List<Draft>`, each pass writing its own element, an `Option<Level>` taken after | noise (`noise.dz`): a blow carries four steps, a shot three, a spell eight, and a sleeper it reaches may wake, a wanderer comes; F3 shows it. Drafts (`drafts.dz`): every level is the best of four, drafted at once, scored by its rooms and the walk to the stairs; the same seed drafts the same level on any number of cores. The autopilot now walks into a monster asleep in the only way on (`Caution::Through`, `pilot.dz`), which it had waited behind for ever; three of the sim's eight games are won | noise, drafts |
| inheritance grown by a kind in a file of its own (`struct Cage : Fixture`, its `override`s, a `Box<Cage>` among the `List<Box<Fixture>>`); a union variant added (`Mind::Following`, `Boon::Free`) and every `switch` that missed it named by the checker; a `List<Actor>` moved off one level and onto the next | allies (`allies.dz`): a cage holds a hound, stronger the deeper it is kept, that walks out at the player's side, bites what comes at them, is bitten when the player is out of reach, trades places with the player, and goes down the stairs within six steps, or stays on the level, which the log says; the autopilot lets them out; three of the sim's eight games are won, and the deepest save carries one | allies |
| a `union` of plain-data variants as a value a front end reads (`List<Event>`), with an optional (`Bolt?`) in one; `#[no_heap]` on code run every frame, checked to allocate nothing on the heap, its `format!`s included; `List::retain` with a named function | events (`events.dz`): blows, misses, deaths, healings and missiles, written by the rules as they happen and shown by the window as numbers that rise and fade, crosses and missiles in flight; the sim checks every foe slain is a death among the events, and the frame bench draws them every frame | events |
| a trait of the game's own (`Weighed`), a generic type bounded by it (`Odds<T: Weighed>`), a generic `impl<K> Weighed for OddsRow<K>` making both tables' rows one type, a generic function taking a plain `fn` (`odds_text<K: Clone>`), `Enum::variants()` to read a kind by its `#table` word, `!->` errors that name a data file's line | odds (`odds.dz`): treasure and the things standing in rooms drawn from `data/odds.txt`, whose weights rise or fall with depth (less gold and more healing, wands and elixirs deeper, no altars on the first level), shown by the console's `odds`; the sim draws ten thousand of each table and checks each kind comes about as often as its weight, and refuses eight wrong tables | odds |
| reflection (§13): `typeof<T>()` in a generic `inspect<view T>`, a value walked by `Type::fields`, `variants`, `tag_offset`, `generic_type() == typeof<List>()`, `count`, `element`, `has_value` and `value_of`, each `unsafe` read with the reason it is sound beside it | the console's `inspect`: yourself, the nearest creature of a kind in sight, or the odds, each public field on a line, a union by the variant it holds, a list by its first few elements; nothing in it names `Actor`, so a field added to a creature shows with no change; the sim inspects a rat, the player and the odds | inspect |
| a thread of its own (`spawn`) owning a file, spoken to through two channels (`Sender<Order>`, `Receiver<News>`), `try_recv` so a frame never waits and `recv` where the sim does; `!->` file reading and writing (`File`, `Directory`, `Path`) whose every failure is an `Error` naming its line; `Atomic` statics, added to by eight cores in a `parallel for` and by the keepers; `defer` to stop the keeper as the window closes | the hall of fame (`fame.dz`): each game that ends is sent to the keeper, which puts it in its place among the ten best and writes `saves/fame.txt`; the title lists the best five, the game-over box the score and place; watching counts the turns played on every core; the sim sends its sixteen games to a keeper, reads the file back best first, and refuses eight damaged halls | hall of fame |
| `import` in a file (§3.2): `import rogue::{ Map }`, a bare name from a dependency in one file where two opened dependencies export it | the sim's `tiles_text` and `stairs_of` take a `&Map`, which `std`'s iterator `Map` made ambiguous (`DZ0310`) and the file wrote `rogue::Map` | import |
| `#[inline]` (§12.8) on a trait implementation's methods and a generic struct's | `Point`'s `+`, `-` and `==`, and `Grid<T>`'s `contains`, `get` and its private `index`, which every flood, field of view and autopilot search calls in its inner loop, from the sim's module as well as the game's | inline |
| a labelled loop and `continue` naming it (§10.2), in place of a flag set in the inner loop and read after it | `generate` (`dungeon.dz`): a room that crowds one already dug goes on to the next attempt, `continue attempt` from the loop over the rooms; every level is the same, so the sim prints the same | labels |
| `or ignore` (§9.4), a failure dropped on purpose, in a statement | the sim's `fame`: the hall's file is removed once it has been read back, `File::remove(&path) or ignore`, since one left behind is removed before the next run's; it was `or return`, which on a failure skipped the eight damaged halls checked after it | ignore |
| a trait with a function of no receiver (`K::table()`), a default function calling the supertrait's (`Self::variants()`), and supertraits (`Drawn : Enum + Eq + Clone`); a trait's default method (`Weighed::drawn_at`); an associated constant (`Chances::FILE`); generic functions over the trait | the odds' reader (`odds.dz`): the two tables' lines are read by one `read_row<K: Drawn>` and checked whole by one `every_kind<K: Drawn>`, where `read_odds` had an arm of twenty lines for each; `Treasure` and `Site` say their table's name and their words; the sim refuses its eight wrong tables with the same words | traits |
| `protected` (§4) on a base's field and methods, reached from derived kinds in two files | `Fixture::uses` is `protected`, spent through the base's `protected fn spend` and `spend_all` by each kind's `touch` (`fixture.dz`, the cage in `allies.dz`); the save reads it through `uses_left()` and gives it back through the kinds' constructors; the sim's games use fountains, altars, chests and cages, and save and read them back | protected |
| a union variant that is an existing struct, `Run` bare in `union Order`, built by wrapping a value made already (`Order::Run(run)`) and bound as that struct (`case Run(r)`); a union's own methods, `switch self` (`Event::is_flight`, `foe_died`) | the hall of fame's keeper is sent a game's `Run` as it is (`fame.dz`); the window's `in_the_air`, the frame loop's `shot` and the sim's `foes_died` ask an `Event` what it is, where each had a `switch` of its own | unions |
| `impl Format` for a type of the game's own (§12.9), writing itself through a `Formatter` | a `Point` is written `(3, 4)` by `{}`: the console's `goto` to a cell and its refusal (`console.dz`), and the sim's checks of fixtures and its line of a creature's flight, which prints the same twelve cells | format |
| `Neg`, `Mul<i32>` and `AddAssign` of the game's own (§11.2), an implementation of a compound assignment that kills nothing beside the trait's `kills self` | `Point` (`point.dz`): `a - b` is `a + -b`, so every subtraction of cells and steps goes through `Neg`; the window's `glyph` and `rising` put a cell in pixels as `at * CELL`; the sim walks a creature's flight with `at += dir` | operators |
| `Index` and `IndexMut` of the game's own on a generic type (§11.2), forwarding the caller's `#location` to `List`'s own `index`, so a place past the end panics where the grid was indexed | `Grid<T>` by a cell's place in row-by-row order (`grid.dz`): `safety_from` seeds the safety map with `safety[i] = -d * 12` from the loop over the steps' cells, and the sim prints its field of steps with `steps[i]` | index |
| `Eq` and `Ord` of the game's own (§11.2), `>` between two of its values, `List::sort` through `Ord`, `reverse`, and `==` of two lists of them | a `Run` of the hall of fame ranks by its score (`fame.dz`): `Fame::add` puts a game before the first it beats, `run > r`, and `read_fame` refuses a game better than the one above it, `run > last`; the sim checks the hall is best first by sorting a copy and turning it round | ord |
| `impl Drop` of the game's own (§6.1, §6.5) on a struct owning a thread and two channels, calling a method of its own from `drop` | the hall of fame's `Keeper` (`fame.dz`) stops its thread and waits for it when it is dropped, unless it was stopped already, so the window no longer stops it by hand (its `defer keeper.stop()` went; `defer` still closes the window); the sim drops a keeper it never stopped, in a block, and reads back the game it was sent | drop |
| an iterator of the game's own (§8.5): `impl Iterate for RoomCells` choosing its associated `type Item = Point`, and `impl Iterable for Room` choosing `type Iter`, a plain struct where `std`'s are view structs; `for p in room`, and `filter` from `Iterable`'s default methods with no more written | a room's floor cell by cell (`dungeon.dz`): `dig_room` digs `for p in room`, where it had two ranges; the sim walks every cell of the 292 rooms of its twenty halls through the iterator, and `filter`s each room for cells left in rock | iterate |
| a method with a type parameter of its own (§8.1), `Grid<T>::fold<A: Clone>`, whose `A` is inferred from the call, taking a closure over `self`; a generic function as a value, instantiated where it is named (`drawn_word<Treasure>`) | `World::heard_on` (`noise.dz`) counts the cells the din reached by folding the noise grid, which the sim's `noise` asks where it had a loop over the map; the console's `odds` hands `odds_text` `drawn_word<Treasure>` and `drawn_word<Site>`, a kind's word through `Drawn`, where it named each `#table` function | generics |
| variadic parameters, `effects: ..Effect` (§7.2), the body looping over the slice, and a parameter after one passed by name, `charges = 1`, with no default, so every call says it | the autopilot (`pilot.dz`): `elixir_slot(hero, Effect::Hasted, Effect::Mighty, Effect::Shielded)` takes the first elixir it has of any of them and is not under, where it looped over an array calling for one effect, and `wand_slot(hero, Bolt::Sleep, …, charges = 1)` where it took an array; every game of the sim is played by it | variadic |
| the intrinsics as defaults and in a macro (§12.7): `#function` and `#location` as a parameter's default, so they are the caller's, a `SourceLocation` handed to `panic!` last, `#expr_text($cond)` in a macro's expansion, and `std::assert` | `Bestiary::get` (`bestiary.dz`) names the function that asked for a breed it has not, and the line, where it named itself; the sim's `holds!` asserts what it cannot go on without (a flood starts at 0 and stops at a wall, a hall's start is floor and its stairs are stairs, a world begins on level 1, where the player was), and fails with the condition as written | intrinsics |
| a type parameter pack with a bound (§8.7), `write_line<..T: Format>(out, key, fields: ..T)`, inferred from each call's fields, and a pattern over the pack, `(..write_field(out, fields),)`, calling a generic function once per element, with a parameter (`out`) that is not the pack's | a save's lines of numbers (`save.dz`): `write_line(out, "trap", t.at.x, t.at.y, t.kind as i32, t.found as i32)` for effects, trails, the map's size, loot, traps, shops and levels, where each was a `format!` whose `{}` were kept in step with its arguments by hand; the sim saves and reads back games at every depth | packs |
| a trait implemented by four unrelated types, one of them an abstract base whose implementation calls its `virtual` method, and each passed as a `&Sight`, a trait object, to one function (§7.6) | looking at a cell (`describe.dz`): `Sight` is implemented by `Actor`, `Loot`, `Fixture` (whose `sight` calls the virtual `describe`, so each kind of fixture says its own) and `Trap`, and `describe` hands each thing on the cell to `say_sight(out, thing: &Sight, world)`; the sim looks at cells and checks fixtures through it | trait objects |
| `#if` on a package's own flag (§12.10), registered under `[flags]` with a `doc`, around statements and around declarations, and turned on by what depends on the package, `flags = ["WIZARD"]` (§3.1) | the console's wizard commands (`console.dz`), `give`, `goto`, `reveal`, `heal` and `summon` and what only they use, are built only with the game's `WIZARD` on: the sim and the frames turn it on, since they type them, and the window leaves it off, so a player's build has none; `dz run --flag rogue::WIZARD examples/roguelike` turns them on for one build (`README.md` says so) | flags |
| `BinaryHeap` with `Reverse` (§14.2), the smallest first, for a Dijkstra-like search | the safety map (`grid.dz`): `safety_from` settles its cells lowest first from a `BinaryHeap<Reverse<i64>>`, each key a value above a place, where it went round a `Deque` until nothing changed; fleeing monsters walk down it in every game of the sim | heap |
| `BitSet` (§14.2), made with room for every bit at once, `insert`, `contains` and `len`, a population count, behind a tie of the type's own, `tie @seen = m_seen@items` (§6.7) | the cells the player has seen (`map.dz`): `Map`'s `m_seen` is a bit a cell where it was a `Grid<bool>`, a byte; `seen_count` is the set's `len` where it counted the grid's `true`s. Every game of the sim, its saves and its "see 2900 places" quests read it | bitset |
| `HashMap<String, Rc<Breed>>` looked up by a `str` through `StrKeys::get_str`, and `HashSet<String>` asked through `StrSet::contains_str` (§14.2, §14.4), behind a tie of the type's own and a `sends` clause | the bestiary (`bestiary.dz`) finds a breed by its id in a table, where it walked the list, and `read_bestiary` refuses a second breed of a name the player reads, which `summon` and the quests find breeds by; the sim's new `bestiary` finds every breed by its id and reads two files refused, an id twice and a name twice | hash |
| a `view struct` of the game's own holding two `&str` (§6.7), a tie on each, built by a literal naming both | the formula reader (`powers.dz`): `Reader` views the formula's text and the place an error names, where it copied both into `String`s; every power of the data and of the console's `power … = …` is read through it, in the sim's `powers` section and its refusals | view |
| field tags (§13.1), `` `inspect:"-"` `` and `` `inspect:"most hp"` ``, read through `FieldInfo::tag_value` | the console's `inspect` (`inspect.dz`) leaves out a field tagged `inspect:"-"`, a monster's `trail`, bookkeeping of where it last stood, and shows one tagged with a label under it, `max_hp` as `most hp`; the sim inspects a rat and the player | tags |
| declarations in a function body (§7.9): a `const`, a `struct` with defaults whose list is walked by a `parallel for`, and a `fn` taking a trait object | `World::draft_level` (`drafts.dz`) declares `DRAFTS` and its `Draft` inside itself, where they were the module's, and `World::describe` (`describe.dz`) its `say_sight`; every level of the sim is drafted, and its cells looked at, through them | locals |
| `#[test]` and `#[bench]` beside the code (§17.3), run by `dz test` and `dz bench` on the game's own module, with `std::assert`; a `#[thread_local]` static (§7.7), written with no clause, read by a function, and a thread made by `spawn` and heard from down a `channel` | `game/src/grid_test.dz`: five tests of the fields (a flood's steps round a wall and its reach, the safety map running away, a room's cells in order) and a benchmark of a level-sized flood (18.6 µs here); `flood` counts itself in `FLOODS`, one count a thread, since floods run on several at once, and a test floods on a thread of its own and checks the counts are each thread's | tests |
| type queries in a generic body (§5.5), `T::name` and `T::size` of a grid's cell type, answered when the game is built | the console's `inspect fields` (`console.dz`) says what each of the level's grids takes, through `Grid<T>::footprint` (`grid.dz`): `scent: 72 by 32 of i32, 9216 bytes`, the tiles of `Tile`, what is in sight of `bool`; the sim types it | queries |

## What is left (2026-12-15)

The language as the spec has it (§0.1, then §3 to §15 and §22 section by section), against
the game, the window, the sim and the frame loop, at f312087b. Each line is a feature the
game did not use, and where in the game it goes; each becomes a row of the table above, one
commit each, with the sim covering it. Done ones say so.

To add:

1. **`import` in a file** (§3.2): the sim writes `rogue::Map` twice, where `std` has a `Map`
   too; `import rogue::{ Map }` in its file. **Done**: it cost nothing. `DZ0310`'s help
   offers `std::Map` or `rogue::Map`, or `[names]` in the manifest for the whole module, and
   not `import` for one file, which is the narrowest of the three; a note, not a task.
2. **`#[inline]`** (§12.8): `Point`'s operators and `Grid`'s `get`, called from every
   flood's inner loop in another module than the one that calls them. **Done**: it cost
   nothing and changed nothing the sim prints. The sim's release build (clang, five
   alternating runs each, at load 1) went from 0.787 s to 0.772 s, 2% and about the noise:
   an optimised build links with link-time optimisation, which inlined most of these
   already.
3. **A labelled `break` and `continue`** (§10.2): a search over two loops that leaves both
   at once. **Done**: four lines fewer, and nothing to say. The game needed `continue` to a
   label and no `break` to one: its other searches over two loops are in functions that
   `return` what they find.
4. **`or ignore`** (§9.4): a fallible call whose failure the caller deliberately drops.
   **Done**: nothing to say of the language. The game itself has no failure to drop: each
   fallible call it makes is the player's to hear about (a save, the hall of fame) or ends a
   read with the error.
5. **A trait's default method, a trait function with no receiver, and an associated
   constant** (§7.3, §7.6): on `Weighed` and the odds' rows. **Done**: `Self` in a trait's
   default body is a type parameter, so it is never plain (§8.2), though every implementer
   here is an enum: `called` could not return a variant it read from `Self::variants()`
   without `.clone()`, and so `Drawn` needs `Clone`; nor is `Eq` implied by `Enum`, though
   every enum is one. Each is the rule as written, and each cost a supertrait. `dz fix`
   wrote `read_row`'s `kills odds.rows@items`.
6. **`protected`** (§4): what every `Fixture` kind may call on its base and nothing else
   may. **Done**: it held, and found a diagnostic bug: `DZ0506` at `o.uses = 3` in the save
   labels the field "private field", though the help beside it rightly says what `protected`
   opens it to: [T-0686](T-0686-dz0506-labels-protected-or-pub-module.md), filed. Making the
   field `protected` meant two constructors, `Chest` and `Obelisk`, take the uses a save
   read back, where the save had written the field.
7. **A union variant that is an existing struct, and a union's own methods** (§7.5): the
   keeper's `Order` carrying a `Run` as it is; `Event`'s cell, asked of the union. **Done**:
   both checked and ran the first time, and nothing to say. Nine lines of `switch` went from
   three programs.
8. **`impl Format` for a type of the game's own** (§12.9): a `Point` written `{}` in the
   console's and the log's lines. **Done**: nothing to say: it took the spec's example as it
   is, and five `format!`s lost an argument each.
9. **`Neg`, `Mul` and a compound assignment of the game's own, `AddAssign`** (§11.2): on
   `Point`, for a step turned round, a step taken twice, and `at += dir`. **Done**: nothing
   to say: each checked the first time, and `add_assign` with no clause, narrower than the
   trait's `kills self`, was taken as D-0131 says. `Mul` is the window's alone, checked by
   `dz check` and built, since the sim draws nothing.
10. **`Index` and `IndexMut`** (§11.2): `grid[p]` on `Grid<T>`. **Done**: valid code
    refused, a compiler bug: [T-0687](T-0687-user-type-index-or-indexmut-by.md), filed. The
    grid was to be indexed by a `Point`, `steps[p]`, which every flood would read: the `impl
    Index<Point>` checks, and every use is `DZ0501`, "an index must be an integer", since
    the checker refuses a non-integer index before it looks for the type's `Index`. The game
    takes `Index<usize>` instead, with a comment naming the task, and reaches a cell by a
    point through `get` and `set` as before. The grid's private `index(p)` had to be renamed
    `slot`: a type's own method wins over a trait's (§7.6), so it would have hidden
    `Index::index`.
11. **`Ord` of the game's own, and `sort`** (§11.2, §14.4): a `Run` of the hall of fame
    ordered by score. **Done**: nothing to say: `<` and `>` on a type of its own, `sort()`
    and a list's `==` all reached the one `cmp` and the one `eq` written. Ranking alike is
    not being alike, and `Eq` by score says two games of one score are equal, which is what
    the hall's order needs and no more.
12. **`impl Drop` of the game's own** (§6.1, §6.5): the keeper stops its thread when it is
    dropped, which the window and the sim did by hand. **Done**: it checked and ran the
    first time, with no leak under `--track-memory`. `expected.txt` gains the sim's one new
    line, `fame: a keeper dropped unstopped wrote 1 of 1`, and no other.
13. **An iterator of the game's own, with an associated type** (§8.5, `Iterate` and
    `Iterable`): `for p in room`, a room's cells. **Done**: it checked the first time but
    for one thing, the rule as written: the iterator's fields are private to it, so
    `Room::iter`, beside it in the file, could not build it with a literal (`DZ0506`), and
    it has a `pub(module)` constructor. Every level is dug the same, so the games are;
    `expected.txt`'s `halls:` line gains `their 10619 cells all dug true`.
14. **A method with type parameters of its own, and a generic function as a value** (§8.1):
    `Grid<T>::map<U>`, a grid of one type made from another. **Done**: nothing to say. `dz
    fix` wrote `fold`'s `in start@home`, which `List::fold` in the spec has too: the result
    is `start`'s, moved through every step. The sim prints the same, the noise line and the
    console's `odds` among it.
15. **Variadic parameters and arguments by name** (§7.2): a creature asked whether it has
    any of several effects. **Done**: nothing to say: both checked and ran the first time,
    and the games are the same.
16. **Intrinsics `#location`, `#expr_text` and `#function`** (§12.7), with `std::assert`:
    the sim's checks name the expression and the line that failed. **Done**: nothing wrong:
    made to fail on purpose, `get("dragon")` panics `the bestiary has no \`dragon\`, which
    main asked for` at the caller's line, and a `holds!` with its condition as written at
    the invocation's line, `#location` in `std::assert`'s default being the macro
    invocation's. The sim prints the same.
17. **Generic packs** (§8.7): the save's lines written by one function of any number of
    fields, each of its own type. **Done**: nothing wrong, and one thing to say: a pattern
    is made of calls, so writing each field, which takes a `format!`, is a function of its
    own, and it must return something to stand in the tuple the pattern makes; `write_field`
    returns a `bool` nobody reads. A pattern as a statement, for its effects, has no
    spelling but `let _ = (..f(x),)`. Every save is written the same, so the sim prints the
    same.
18. **Trait objects** (`&Trait`, dynamic dispatch, §7.6): what the look command says of a
    creature, an item, a fixture and a trap, each through one trait. **Done**: a compiler
    bug: [T-0689](T-0689-list-trait-object-references-generates-c.md), filed. Gathering the
    things as a `List<&Sight>` checks, and its C does not compile (`SliceIter<&Sight>::get`
    takes no address of the element). The game says each thing as it is found, with a
    comment naming the task. The sim prints the same.
19. **`ImplicitAs`** (§7.2): a type of the game's own handed where a `&str` is wanted.
    **Left out**: the game passes `String`s where `&str` and `&cstr` are wanted everywhere,
    through `std`'s own `ImplicitAs`, so the call side is in use. An implementation of its
    own wants a game type that stands for text or for a place another type takes, and the
    game has none: its names are `String`s, its places `Point`s, and a wrapper made only to
    convert would be the one reason for the wrapper.
20. **`#if` on a package's own flag**, turned on by what depends on it (§12.10, §3.1): the
    console's wizard commands. **Done**: nothing wrong: the window's C has none of the five,
    the sim's has them, and both check with no warning, the helpers only the wizard's
    commands use inside the `#if` with them. A replay or save that uses one, read where they
    are not built, says the command is unknown, as any other unknown command. The sim prints
    the same.
21. **`BinaryHeap` and `Reverse`** (§14.2): the safety map settled lowest first. **Done**:
    nothing wrong; the map is the same fixed point either way, so the games are. One thing
    measured: the heap first held a `Settle` struct of the game's own, a value and a
    `Point`, with an `Ord` of three comparisons, and the sim's release build took 10% longer
    (0.84 s against 0.76 s, clang, Linux, five runs each); packing the two into an `i64`
    brings it within 1.4% of the `Deque` (0.77 s), so the cost is the comparison through
    `Reverse` to a struct's `cmp`, not the heap. Not filed: whether the compiler should make
    the struct's as cheap is a question for when speed is the work.
22. **`BitSet`** (§14.2): which cells the player has seen. **Done**: one thing: `insert`
    kills the set's words, since it may grow them, and the map's never grows, made for every
    cell, which nothing tells the checker. So the map ties `@seen` to them, and `remember`,
    `reveal`, `remember_all`, the field of view, `look` and the console's `reveal` say
    `kills …@seen`, written by `dz fix` (the console's only by fixing the sim, which builds
    the wizard's commands, since `dz fix` on the window leaves inactive `#if`s alone, as it
    must). The sim prints the same, and is no slower.
23. **`HashMap`, `HashSet` and `StrSet`** (§14.2): the bestiary found by id, and a breed
    named twice refused. **Done**: nothing wrong; two things met. `Rc` has no `==`, not even
    of identity, so the sim compares what it found by name; and `let &r = … or return` is
    not a binding (`DZ0207`, whose help says to write `if let &r`), which reads well enough
    once said. `Bestiary::add` needed `tie @found` and `sends b to self`, which the
    checker's help spelled out. `expected.txt` gains the three `bestiary` lines and no
    other; the sim is no slower.
24. **A view struct over two entries of one `SlotMap`** (§6.7, "Views in structs and
    containers"): `struct Party`, the player and an ally at once, `&mut` to both, where the
    two trade places. **Done**: nothing wrong: the struct was a view by changing two field
    types, its methods' results already `in` the text, and it checked the first time. The
    plan's first use, a `Party` holding the player and an ally `&mut` both where they trade
    places, cannot be: a `SlotMap` lends one `&mut` element at a time, as it must, and `std`
    has no `get_pair_mut`, so `step` writes each through its key in turn, which is all it
    needs. The sim prints the same.
25. **Field tags** (§13.1): a field the console's `inspect` leaves out. **Done**: nothing
    wrong: the tags are read at run time as the spec says, with no change to anything but
    the two fields and one function the inspector asks. `expected.txt`'s four inspect lines
    change, two renamed and two gone, and no other.
26. **Declarations in a function body** (§7.9): a local `struct` and `fn` in one function.
    **Done**: nothing wrong: moved in, each checked and built the first time, a local
    struct's list crossing to the `parallel for`'s workers included. The local `fn` takes
    the world as a parameter, as a local function must (`DZ0326`, it cannot read the
    enclosing function's locals yet), which `say_sight` did already. The sim prints the
    same.
27. **`#[test]`, `#[bench]` and `#[thread_local]`** (§12.8): tests and a benchmark of the
    rules' own, run by `dz test` and `dz bench`, and a static per thread. **Done**: a
    checker bug: [T-0690](T-0690-indexed-element-type-with-eq-cannot.md), filed. `cells[0]
    == Point{ … }` is `DZ0514`, "cannot compare `&mut Point` with `Point`": an indexed
    element of a type with `Eq` is typed as the reference `index_mut` returns, where a
    number's is read through (T-0079); the test binds it first, with a comment naming the
    task. Made to fail on purpose, a test reports its assertion's text and the others still
    run. Nothing but the tests reads the count yet: the sim's games run eight to a pool of
    threads, so a thread's count is no game's. The sim prints the same.
28. **Type queries** (§5.5): a type's name and size where the console reports one. **Done**:
    nothing wrong: each instance answers its own. `T::name` is the type's bare name, `Tile`,
    not `rogue::Tile`, which is what a reader wants here. `expected.txt` gains the five
    `inspect fields` lines, `help`'s line for `inspect` changes, and the console counts 56
    commands, not 55; every size is a C `int32_t` or `bool`, the same on every system.

Left out, each with why:

- **`own ^mut T` and `^mut T`** (§5.2), and raw memory from C (§14): an owning pointer is
  for memory a C library hands over, and the window's raylib hands it none: it loads no
  file, font or texture. The rules are over `std` alone, whose containers own their memory.
- **`extern fn`** (§7.2): only `std` may write one (`DZ0317`).
- **`#[export]`, `#[derive]`, `#[raw]`, `#[align]`, `#[packed]`, `#[deprecated]`,
  `#[persist]`** (§12.8): not built yet (`DZ0316`). **`#[parallel]`** is `std`'s own.
- **`Allocator` and `#placement`** (§14): `std`'s alone (`DZ0301`, `DZ0917`).
- **`TypeMap`, queries keyed by type and `ref` parameters** (§22.8): an ECS's; the game's
  creatures are one type, `Actor`, in a `SlotMap`, with no storage per component to key.
- **`Send` and `Share` written by hand** (§22.2): only `std` implements them (`DZ0596`); the
  game's types cross threads by their fields, as the tournament and the drafts show.
- **Compile-time branches** (§8.3): the game's one generic container, `Grid<T>`, holds plain
  cells and a `Clone` bound, and has no fast path to take for some `T`.
- **`std`'s vectors, `Quat` and `Mat4`** (§14.4): the game is cells and the window integer
  pixels; nothing turns or moves between cells.
- **`Duration` and `Time`** (§14.4): the rules are turn-based and must replay the same,
  so nothing reads a clock; the frame loop times its frames with `Instant` already.
- **C++ classes, overloads and templates** (§15.2 to §15.4, §15.6): raylib is C.
- **`move` and `copy`**: no longer in the language (`move(x)` is `DZ0423`, `copy` is
  `.clone()`, r135); the game clones where it copies.
- **`#[not_inherited]`** (§12.8): for a trait a derived struct must implement itself; the
  game's one hierarchy, `Fixture`, describes itself through `virtual` methods.

## Next, from 2026-12-06: six features toward 10,000 lines

**Chosen from what the last three found.** Quests, aimed spells and the menus each came to
about 130 lines of rules and taught the clauses nothing new: every body they changed already
killed most of the world, `look` gained the one-path clause D-0142's measurement predicted,
and two worlds in one function cost nothing. **D-0142 did not hurt**: no `kills self` a
reader wanted listed, no `DZ0413`, no signature changed by a field of `World`. So there is
no reason to stop and write it up, and little left to learn from more of the same kind of
feature. What the three met instead was what the language did not have yet: a closure for a
helper reading a function's locals (Aimed spells, T-0259, built since), a `for` over what a
call returned (Quests, `DZ0403`), and a frame that allocates (T-0334, fixed since). Since
then the language has grown what no program of this size has tried: closures (r207), `map`
and `filter` (r214), function types that may fail (r213), `parallel` blocks that hand back
results (r211), per-type atomic counts (r212), `Once` and channels (r209), and `#[no_heap]`
(r186). Each feature below is aimed at one of those, or at ties and placement where the game
has not yet gone. The game is about 5,500 lines with its sim and frame loop; the six come to
about 3,500, and the sim and `roguelike_frames` grow with each.

**How**, for each: as "Next, from 2026-11-30" says (clauses counted before and after with
`tools/clause_count.py`, bodies written without clauses and `dz fix` left to write them, the
three questions since r183, the sim covering the feature headless with the world checked
every turn and each game replayed and saved). Add to that: `dz check` of the game with no
warning, `tests/bench_programs/roguelike_frames` still building, and
`python3 tools/bench_regions.py --quick roguelike_frames` showing a frame allocates nothing
on the heap, or why not. The window is checked by eye on display `:0`. Each feature records
what it found about the language under a heading of its own.

1. **Steering by maps, with closures** (about 500 lines). **Done 2026-12-06**, "Steering by
   maps" above. *In the game:* a generic `Grid<T>`
   over the level (`game/src/grid.dz`) with a Dijkstra flood, `flood(sources, passable)`,
   taking where to walk as a closure. The scent monsters follow becomes one; a fleeing
   monster walks a safety map, the scent turned over and flooded again, so it runs to open
   ground instead of the nearest corner; an archer keeps its range. The autopilot's
   `first_step_to` takes a `view fn(Point) -> bool` instead of `fn(&World, Point) -> bool`,
   so its three free helpers become closures over `self`, and the autopilot begins to chase
   quests: a `Find` quest's name, a `Slay` quest's kind, captured by a closure. The pilot's
   foes are gathered with `filter` and kept as a `List<&Actor>`, a container of views
   (r175), where it now keeps keys. *In the language:* closures capturing `self` and locals
   while `self` is borrowed, a closure given to a user generic's method, `view fn` in a
   generic's signature, `map` and `filter` over a `SlotMap`'s values in a 5,000-line
   program, generic code of the program's own beside `std`'s, and a container of views held
   across a decision of 100 lines.

2. **A tournament on every core** (about 300 lines). **Done 2026-12-06**, "A tournament on
   every core" above. *In the game:* the sim's eight games
   play at once, a `parallel for` over a `List` of games (a seed in, the finished `World`
   and its summary out), printed in order after, with the same `expected.txt`. The window's
   title gains `w`, watching the autopilot play eight seeds at once, each a small map
   advanced a turn a frame by a `parallel for &mut g in games`, and a `parallel { }` block
   checking the leader's replay beside it, its result handed back by a `let` (r211). The
   time of eight games one after another against the same on four cores is recorded.
   *In the language:* the whole of the rules on worker threads: whether a `World` is `Send`
   (`DZ0599`), whether anything in 4,000 lines needs the main thread (`DZ0598`), what a pass
   that allocates a whole game does under placement (§22.6), and a `parallel` block's `let`
   at this size.

3. **A console of commands** (about 400 lines). **Done 2026-12-07**, "A console of
   commands" above. *In the game:* `:` in the window opens a
   line; `give`, `goto`, `reveal`, `heal`, `summon`, `quest` and `help` are a table in
   `game/src/console.dz`, each a `struct Command { name, help, run }` whose `run` is a
   `fn(w: &mut World, args: &str) kills w !-> String`: an argument that does not parse is an
   `Error` the console prints. A command is an action (`Action::Command { text }`), so the
   replay and the save carry it and a game played with it plays again the same; the sim
   drives it headless. *In the language:* function types that may fail (r213), stored in a
   struct in a `List`, called with `or`; a function type's `kills` clause (D-0129) on a
   value held in a table; what fits such a type and what is refused.

4. **Breeds and items from data, shared in `Rc`** (about 600 lines, a third of it data).
   **Done 2026-12-11**, "Breeds and gear from data" below.
   *In the game:* the 160-line `breed(kind)` switch and the items' tables become text
   (`game/data/`), read once into a `Bestiary` of `Rc<Breed>`, which every `Actor` holds;
   reading it is fallible line by line, a wrong line an `Error` naming it. The save writes
   a breed's name, so the save's version rises. *In the language:* `Rc` in a `SlotMap`'s
   entries and in kept levels, a `World` cloned for a replay sharing them, a text read by
   `#load` if T-0441 is built by then (else read from the file), and r212's counts: the
   tournament's passes reach a `Breed`, so its counts turn atomic; time a game before and
   after.

5. **Animations from a turn's events, in frames that allocate nothing** (about 500 lines).
   *In the game:* a turn records what happened as `List<Event>` (a blow, a missile's path, a
   death, a spell's cells, a level's change), which the window plays over a few frames, an
   arrow crossing the map, a flash where a blow landed, before it takes the next action;
   `roguelike_frames` plays them too. Then the window's per-frame functions are marked
   `#[no_heap]` (r186). *In the language:* a container of events cleared every frame
   (T-0120's case at last in a real program), placement over a long loop, and `#[no_heap]`
   on 800 lines of drawing: each allocation it refuses is the finding, kept or fixed.

6. **Allies** (about 700 lines). *In the game:* a companion, a dog found asleep or a hireling
   bought in a shop, that follows the player (`Mind::Follow { leader: Key<Actor> }`), fights
   what the player fights, comes along when the player takes the stairs (`leave_level` and
   `enter_kept` carry it), is saved, and is shown on the panel; the autopilot keeps it near.
   *In the language:* ties again, on what the first 5,000 lines did not do: an entity naming
   another by key across levels, a monster's mind holding a key the level's change
   invalidates, and a view struct over parts of `World` (`struct Party` holding the player
   and the ally at once, `&mut` to two entries of one `SlotMap`): what it takes to hold
   both is the finding.

**Where to stop.** After the six, measure the build again ("The build, measured") at about
9,000 lines and the frame loop's memory, and write the next "Next". As before: if a feature
finds that D-0142 hurts, stop growing and write that up first.

## What it has found (2026-11-29, at 2,500 lines)

Written by someone with the primer and `dz api`, clauses left to `dz fix`.

**It ran right the first time it compiled.** Eight games by the autopilot, one of them won
after 1,868 turns, and no check of the world failed: nobody in rock, no two in one cell,
nothing worn that is not in the pack. No `unsafe` anywhere. Holding a `&mut Actor` while
reading the map, the random numbers and the player, which Rust refuses, is on every page of
`combat.dz` and `ai.dz` and cost nothing.

**Two bugs in the tie check**, both "no clause can be written":
[T-0306](T-0306-no-kills-clause-exact-for-kill.md), a kill inside a `SlotMap` entry, fixed,
and [T-0307](T-0307-no-kills-clause-exact-for-kill.md), the same in a `HashMap` value, fixed too.
An entity that owns a list was the first thing the game needed and nothing had tried it.

**For [T-0137](T-0137-kills-clause-must-be-exact-so.md), the clauses:**

- 15 of 110 functions carry a `kills` clause, 4 an `in`, 2 a `sends`, and one struct a
  `tie`. `dz fix` wrote every `kills` and `sends`; the `in`s and the `tie` were written by
  hand.
- Eight of the fifteen are the same four paths, `world.log@lines, world.actors@items,
  world.actors[*], world.loot@items`, in three orders: everything from `step` up to
  `run_monsters`. A clause that every function on the way shares tells a reader nothing,
  and it is what option A or B of T-0137 would spare writing.
- **Writing a union or an optional through a reference is a kill** (§6.7, the payload), so
  `me.mind = Mind::Fleeing{}` puts `world.actors[*]` in the clause of every function that
  can change a monster's mind, and `hero.wielded = none` puts `hero.wielded` in `take`'s.
  A state machine in an entity, the commonest thing in a game, is therefore always in the
  clause. Since a `SlotMap`'s entries are named whole, it reads as "kills everything every
  actor owns".
- **Ripples, counted from 2,000 lines to 2,500:** two features, poison and saved games,
  changed four bodies that had clauses (`hurt`, `use_item`, `act`, and `Actor` itself) and
  added seventeen functions. **No existing signature changed.** Three new functions took a
  clause (`wither` the shared four paths, two writers `kills out@text`). The reason is not
  comforting: the bodies that changed already killed nearly everything, so nothing was left
  to add. Ripples will show where a function that kills nothing starts to, and none did
  yet. Keep counting: `python3 tools/clause_count.py examples/roguelike/game/src` prints
  every function's clauses, to `diff` before and after a change.

**One disagreement inside placement**, harmless to the program:
[T-0309](T-0309-string-returned-from-inside-loop-placed.md), a `String` returned from
inside a loop, which the proposer places and the region check refuses. Fixed.

**An elided `in` is the widest one.** `hero_mut(&mut self) -> &mut Actor` tied the hero to
the whole world, so adding a line to the log ended it: seven `DZ0413`s, gone with `in
self.actors@items`. The message did not point at the cure; since 2026-11-30 it names the
clause ([T-0308](T-0308-dz-fix-writes-clauses-one-call.md), row 2). The default is not as
safe as it was taken to be: a view taken through such a result survives a real kill
([T-0324](T-0324-view-taken-through-result-with-no.md)).

**T-0123's rule, one argument per kill, refused nothing** in these 2,000 lines.

**Saved games (2,500 lines).** A game written as text and read back is the same text, and
the game read back plays on exactly as the one never put down, for 200 turns. Reading is
sixteen functions and two clauses. A wrong save is an `Error` that says what is wrong, and
the first one met was the writer's own bug: a `bool` written as `true` where a number was
read, reported as "`true` is not a number, on a `actor` line". Views held up: a line from
`Lines` kept while the next is read, and `split_once` halves, with no clause and no
complaint. `for c in text` over a `&str` was refused against §10.4
([T-0310](T-0310-for-c-in-text-refused-for.md), fixed).

**Smaller things:** T-0308's table.

## Next (left 2026-11-29, when the session stopped)

1. [T-0311](T-0311-land-roguelike-branch-one-commit-pull.md): the game and its fixes are on
   a local branch, pushed nowhere. Land it first.
2. [T-0312](T-0312-roguelike-under-sanitizers-its-memory-over.md): the game under the
   sanitizers, and its memory over a frame loop. Done 2026-11-29: clean under both; a
   frame allocates nothing on the heap with regions, the peak is the same, and with g++ an
   unused region costs what regions save ([T-0315](T-0315-scope-region-that-allocates-nothing-still.md)).
3. Grow it from 2,500 lines to about 5,000, choosing what makes a function that kills
   nothing begin to: ranged attacks with a target, shops, effects that last. Count the
   clauses before and after each (`tools/clause_count.py`). **Done to 4,632 lines,
   2026-11-29**: "Growing it" below.
4. Then decide [T-0137](T-0137-kills-clause-must-be-exact-so.md) and
   [T-0314](T-0314-payload-kill-without-clause-tie-path.md) together, from that count. **T-0137
   done 2026-11-30**: a clause may be wider than its body (D-0135, r174); T-0314 left open.

**Still to write, toward 10,000 lines:** what would make a function that kills nothing
begin to, which none of the features below did: state a helper keeps and changes (a quest
log, a container of containers that is read and rebuilt; a monster's memory of where it has
been is done, above, and changed no clause but its own); a second level kept while the
player is away (done, above), so a level is not the whole
world; spells the player chooses targets for; the window's own menus and a game over screen
with the replay. The build time (T-0012) has not been measured.

## Next, from 2026-11-30: three features, in order

Written so a session can start without asking. The game is a test program: what it should
do is the session's to choose, within what is below. What is the user's to decide is the
language, and the rule for that is the last item under "How".

**How, for each feature.**

1. Before: `python3 tools/clause_count.py examples/roguelike/game/src > before.tsv`, and the
   same for `examples/roguelike/src` and `tests/run/roguelike_sim/src`, into the scratchpad.
2. Write the bodies with no `kills`, `sends` or `in` clause, as someone with the primer and
   `dz api` would, then `dz fix tests/run/roguelike_sim` and `dz fix examples/roguelike`.
   Never write a clause by hand to get past an error: the error is the finding.
3. After: the counts again, and `diff`. Record under a heading of the feature's own, as the
   sections below do: functions and clauses before and after, each signature that changed
   and why (a body, or a type gaining a field), and in how many modules.
4. Since r183 (D-0142) three more things to record each time: whether `dz fix` wrote `kills
   self` anywhere a reader would have wanted the list; whether any `DZ0413` came with the
   offer of a narrower clause, and whether taking it was right; and whether a new field on
   `World` changed any signature at all.
5. The sim covers the feature: the world is checked after every turn (`broken`), every game
   replays to the same world, and a save made with the feature in play reads back, replays
   and plays on the same. Update `expected.txt` only after reading its diff.
6. `cargo test -p dz --test run roguelike` and `every_example_builds`; then the game under
   the sanitizers as [T-0312](T-0312-roguelike-under-sanitizers-its-memory-over.md) ran it
   (`docs/testing.md`, "Checking under the sanitizers").
7. A compiler bug met is fixed in the same session if it is small, with a test, and is a
   task of its own either way. A rule of the language that is in the way is **not** worked
   around silently and **not** changed: write it as a task with the program that met it,
   as T-0308 and T-0327 were, go round it in the game, and carry on. Proposals wait for the
   user; the game does not.

**Feature 1: quests. Done 2026-12-01**, "Quests" below. State a helper keeps and changes, reached from functions that kill
nothing today, which is what no feature so far has done.

- A new `game/src/quest.dz`: `pub union Goal { Slay { kind: Kind, wanted: i32 }, Reach {
  depth: i32 }, Explore { cells: i32 }, Find { name: String } }` and `pub struct Quest {
  goal, progress: i32, done: bool, reward: i32 }`. `World` gains `pub quests: List<Quest>`,
  three or four of them made in its constructor from the seed.
- Progress is noted where the thing happens, in an `impl World` block in `quest.dz`:
  `note_slain(kind)` from `slay`, `note_depth()` from `descend`, `note_found(&item)` from
  `pick_up`, and **`note_seen(cells)` from `look`**, in `fov.dz`. `look` kills nothing today
  and is called after every move, so this is the case to watch: D-0142's measurement says
  `look` gains a clause of its own and nothing above it changes. Check that against what
  happens.
- A quest done gives its reward in gold and a line in the log. `describe.dz` lists the
  quests in words; the window shows them on a screen of their own, on `q`.
- The save goes to version 4 and carries each quest; version 3 saves are refused as other
  old versions are. The sim checks that no quest's progress goes down, that a `Slay`
  quest's count is never more than `world.slain`, and that one done stays done.
- The autopilot does not chase quests. It finishes some by playing, which is enough.

**Feature 2: spells the player aims. Done 2026-12-01**, "Aimed spells" below. Every scroll
today acts around the reader. Two that take a target, as a wand's bolt does:

- `Spell::Blink`, to an open cell in sight within six, and `Spell::Firestorm`, the fire of
  `Fireball` centred on a cell in sight. `Action::Cast { slot: usize, at: Point }` beside
  `Action::Zap`; the replay and the save's history carry it.
- In the window, reading such a scroll begins aiming as zapping a wand does (`begin_aim`,
  `Ui`). The `Ui` gains what it aims with. This is the one place so far where a body change
  gave a function with no clause one (`read_action`, `ui.wand`): watch what it does now.
- The autopilot reads `Firestorm` at the nearest group of two or more in sight, and
  `Blink` away when hurt and cornered. The sim's games change, as they should; read the
  diff of `expected.txt` for a game that ends differently for a reason that is not this.

**Feature 3: the window's menus, and a game over screen with the replay. Done 2026-12-01**,
"Menus and the replay" below. Only `examples/roguelike/src`, and the first feature with
state outside `World`.

- A `Screen` union in the window: `Title`, `Playing`, `Pack`, `Quests`, `Over { replay:
  World, step: usize }`. The title offers a new game, the saved one if there is one, and
  quitting. When the game ends, the screen shows how (won, or what killed the player), the
  turns, the depth, the quests done, and plays the game back from its seed and `history`,
  a few actions a frame, with space to pause and the arrows to step.
- The replay is a second `World` alive beside the first, each with its own references:
  what the tie check says of two worlds in one function is the thing to record.
- It is a window, so it is checked by eye: build it, run it on display `:0`, press through
  every screen, and take a screenshot of each (`maim`). `tests/bench_programs/
  roguelike_frames` keeps the loop without the window: add the menu's and the replay's
  frames to it, and run `tools/bench_regions.py` to see a frame still allocates nothing on
  the heap with regions.

**Then measure the build.** Not done at any size so far: `dz build` of the game cold and
warm, and one edit to a body then a rebuild, with the numbers beside
[T-0012](T-0012-measure-compile-time-at-scale.md)'s. Write them in a section here.

**Where to stop.** After feature 3 the game should be near 6,500 lines. What comes after
that, toward 10,000, is chosen from what those three found: write it as the next "Next".
If a feature finds that D-0142 hurts (a caller that wanted the list, an offer that was
wrong), stop growing and write that up first, since the user decided it from 4,500 lines.

## The heap sites, gone through (2026-12-15)

The user asked, after the frame was found to allocate nothing, whether the heap the game
still uses is expected. `dz placements --heap tests/bench_programs/roguelike_frames` (the
rules and the frame loop, at 546fa935) lists 92 of 930 allocation sites on the heap and 3 in
a shared region. Every one, by group:

| Sites | Why on the heap | Expected? |
|---|---|---|
| 12 | An `Rc` or a `Weak`, or a part of what one holds: the bestiary's breeds, a war band, a band read from a save | Yes: §14.6 puts `Rc`, `Weak` and statics on the heap |
| 7 | Given to another thread: the hall of fame's news down its channel, a level drafted on a worker and kept after its pass, a replay's world lent to `act`'s `parallel` block | Yes, §14.6 and §22.6; the 3 shared-region sites are the drafts and the frame loop's two worlds lent to `parallel` blocks |
| 12 | Built, then put into one of the world's containers on only some paths (`self.actors`, `self.loot`, `self.fixtures`, `self.kept`): a monster, a shop's ware, a chest, a level put away | T-0398's reason 2, decided and not built |
| 12 | Taken out of a container and moved on: a save read back (`moved to _, once taken out of world`, eight sites and the `World` itself), a kept level taken back, a striker's name | T-0398's reason 3 |
| 8 | A container stored into a container, or a value stored in two places: a member's arrows, a chest's contents, a level read from a save | T-0398's reason 4 |
| 8 | Given to a container lent through a field of `self` or a parameter (`hero.pack.push`, `w.powers.set`, `self.map`), or to an element of a local list | T-0398's reason 1, what it left: "a field of `self` or of a parameter" |
| 6 | Made on every pass of a loop and kept by what the loop outlives: a breed's name as it is read, a save's items, the frame loop's `world = World(seed)` for each game | T-0398's reason 5, replaced values, the user's call and not decided |
| 1 | `let _ = take(hero, slot)` | Moves an item already made; allocates nothing |
| **23** | **What a block's value is built from**: `tree_for`'s `when`, `sometimes` and `deed` built in a `switch` arm and handed to `first`, and an arm's local in `read_formula` | **No: [T-0670](T-0670-what-block-value-built-from-goes.md)**, filed |
| **3** | **Passed by value to a constructor of the game's own**: `Formula(root, text)`, `Actor(breed, at)` | **No: [T-0671](T-0671-value-passed-by-value-constructor-program.md)**, filed |

**What it costs, measured.** Sites are not the cost (T-0398 says it too): DHAT over the frame
loop's 2,000 turns at four frames a turn counts **689 heap allocations in the whole run**,
about one every three turns, where T-0398 counted one a turn on 2026-12-05. By the first
frame of the game's own: **263 build levels** (four drafts a level, each a map, its grids
and a halls tree), **222 are `World::step`'s**, `realloc`s of about 43 bytes from a monster's
move, the line a blow writes into the log as it is formatted (`strike`, inlined into `step`;
`events.clear()` keeps its list's room, so the events are not it), **126 read the powers'
formulas** and copy them into the world, 37 are `act`'s, 20 the bestiary's and 15 the
threads'. The log's lines are "where `self.log` lives", a home and not a heap site: the
world is on the heap because each game replaces it, so all it holds is too. None of the 92
sites is in that count in a way that fixing it would change for this game: a game's whole
`World` is a value replaced as a whole, which is T-0398's open question, and the trees and
formulas go to a static first.

**What it found in the language, beyond the game.** Three placements worse than §14.6's own
rules, each filed as a bug in M22 with a small program and a "Where the code is" table:

- [T-0669](T-0669-plain-field-local-read-as-if.md): a plain field of a local read as an
  `if`'s value (`if a > b { x.score } else { y.score }`) sends the whole local to the heap.
  Not in the game; `tests/run/breakout_sim`'s two `Game`s, found looking for the same reason
  in the corpus snapshot.
- [T-0670](T-0670-what-block-value-built-from-goes.md): what a block's value is built from
  is not followed out with it, as T-0334 followed the value itself. The game's trees, and
  the `json` benchmark's `Plan::Object` built in an `else`.
- [T-0671](T-0671-value-passed-by-value-constructor-program.md): an argument a constructor
  moves into `self` is on the heap even when `self` is in a region. Whether that needs a
  clause on constructors, which would be the user's call, is in the task.

## The whole frame `#[no_heap]`, and shots that land (2026-12-15)

The rest of feature 5 of "Next, from 2026-12-06", whose events and sparks were built on
2026-12-13 with `#[no_heap]` on `draw_sparks` alone. The window's `draw`, which draws every
screen (the title, the map, the panel, the log, the pack, the quests, the aiming mark, the
console, the game-over box over its replay and the eight watched games), is `#[no_heap]`,
and so it is checked that nothing it does or calls, through `World::describe`,
`quest_lines`, `bands_in_sight`, `path`, `Item::label` and the rest of the rules it reads,
allocates on the heap; `draw_sparks`' own mark went, `draw` covering it. And the window
takes no action while an arrow or a bolt is in the air (`in_the_air`, read in `update`), the
autopilot's included, so a shot is seen to land before what it did is followed by more.
`roguelike_frames` does both: its five `draw_` functions are `#[no_heap]`, its panel reads
the bands in sight as the window's does, and a turn that shot something is drawn eight
frames, at least, as the window draws it while the missile flies. The rules did not change.
The window 1,243 lines to 1,265, the frame loop 376 to 409.

**What the language did.** **Valid code refused, a compiler bug**,
[T-0668](T-0668-no-heap-refuses-call-function-that.md), fixed first in a commit of its own:
`#[no_heap]` on `draw` was `DZ0437` at three calls, `bands_in_sight`, `quest_lines` and
`path`, each labelled "a copy, built on the heap" on its `return out`. Placement builds each
of those lists where the caller keeps it and the C builds it in the caller's result, so no
copy is made; the check took a returned local as a copy where placement takes it as moved.
`draw_sparks` had held on the first try only because it calls no function of the game's that
builds a value. Once fixed, the whole frame checked with no change to it: 600 lines of
drawing and every function of the rules they reach, which `format!` and build lists and
strings, all in a region. Nothing else hurt.

**The three questions.** `dz fix` wrote nothing: the window gained one function,
`in_the_air`, and the frame loop one, `shot`, neither with a clause, and no signature
changed. No `DZ0413`. No field of `World` was added. Clauses counted with
`tools/clause_count.py` before and after over the game, the window, the sim and the frame
loop: 464 functions to 466, 123 with a clause both times.

**The checks.** The frame loop, built at 6cd9a719 the same day before the change and after
it, heap and regions, the four run alternating twenty times each (`2000 4`) from a small C
launcher, `fork`, `exec`, `wait4` (a launcher in Python counts its own 11 MB in the child's
peak, which it has before the `exec`): **peak the same**. On a machine at load 11, heap
3,496 KB before and 3,532 after, regions 3,618 and 3,656, each build ranging over 0.4 to
0.5 MB from run to run; at load 20 to 30, before the other sessions' tests ended, the gap
read 100 to 200 KB, and builds without the bands line, without the hold, or without the
`#[no_heap]` marks each read the same as the change, while the unchanged source rebuilt
was byte for byte the build before. Time 1 to 4% more, the frame loop drawing 8,696 frames
where it drew 8,076. `bench_regions --quick roguelike_frames` at load 8: regions against
heap 1.013 with clang and 1.004 with gcc, not slower, peak 3.2 / 3.4 MiB and 3.0 / 3.3, within
10%; run first at load 28 it said 1.056 and 1.121, which the second run did not repeat. **A
frame allocates nothing on the heap**: under valgrind the frame loop's 2,000 turns make 691
to 699 heap allocations at no frames and at 8,696, the count moving from run to run and not
with the frames; 155 of its turns shot something and were drawn eight frames. The sim is
untouched, the rules being so; `cargo test --workspace` passes whole (T-0668's commit), and
`cargo test -p dz --test run` with this, 111 tests, `every_example_builds` and the sim's
`expected.txt` among them. `dz check` of the game, the window, the sim and the frame loop
shows no warning, and `dz fmt` is clean on the window and the frame loop. The window, by
eye on display `:0`: a crossbow and a goblin given through the console, the bow readied and
fired with `f` and Enter, the arrow caught halfway to the goblin, then its damage rising
where it landed, and the autopilot, held on Tab, playing on after it.

## Breeds and gear from data (2026-12-11)

Feature 4 of "Next, from 2026-12-06". The 160-line `breed(kind)` switch, `random_kind`'s
thresholds and the gear tables of `random_item` and the console's `give` are text:
`game/data/breeds.txt` (158 lines) and `gear.txt` (58), put in the program with `#load`
([T-0441](T-0441-load-load-bytes-file-contents-as.md), built first for it)
and read when a `World` is made into a `Bestiary` of `Rc<Breed>` and an `Armoury`, by
`read_bestiary` and `read_armoury` in `game/src/bestiary.dz` (408 lines). A wrong line is an
`Error` naming its file and line. Every `Actor` holds its breed's `Rc`, a `Slay` quest holds
one, a breed's rank in the file says how deep it is met, and an archer's quiver is its
breed's `arrows 2 7`. The save names a breed by its id, `actor goblin …`, so it is version 5.
The games are the same: the sim prints its `expected.txt` unchanged, byte for byte. The game
and the window are 5,942 lines (5,782 before), 6,760 with the sim and the frame loop, and
the data 216 more.

**What the language did:**

- **Two worlds sharing `Rc<Breed>`s could not be played side by side**, the sim's two
  `parallel` blocks (DZ0424) and the window's eight watched games (DZ0599), though nothing
  writes a `Breed`: T-0266's rules took a handle lent as `&mut` as written, from its type,
  while D-0162's analysis from the bodies already knew better. **The user's call: refine
  §22.4**, [T-0558](T-0558-two-calls-lent-holders-rcs-sharing.md), D-0165, r257: a handle is
  written only where a body writes through it. Both now build, and `Breed`'s counts are
  atomic, as the brief predicted.
- **No method can hand back a view of an `Rc`'s value** (§14.5: what `or` takes lives in its
  guard, a local count), so `Actor::breed() -> &Breed` was refused (DZ0413), whatever its
  clause. The field is `pub breed: Rc<Breed>` and each reader takes its own guard,
  `let b = a.breed or unreachable`, at 18 places; `name()` returns a `String`. As the
  language means it, not a bug, but it is the first place the game wanted an accessor the
  language cannot write.
- **An `or` on a handle in a writable place is a write**, even when only read through: its
  result is `&mut Breed`, and `rc_writes::guard_writes` takes the type, not the use. Five
  readers where the actor is `&mut` (`me`, `victim`, `dead`, `monster`, the AI's `me`) made
  `advance` write every `Breed` and brought DZ0424 and DZ0430 back; each takes `&me.breed or
  unreachable` instead, and was tested one by one. The other thirteen need no `&`. A use
  that only reads could be taken as a read: [T-0561](T-0561-or-on-handle-in-writable-place.md).
- **Two compiler bugs, both silent**: a `switch` on a payload reached through a reference
  wrote a copy, so every weapon read from data had an attack of 0 and the games changed
  ([T-0559](T-0559-switch-on-payload-reached-through-reference.md)); and `let (_, rest) =
  actor_breed(…)` never dropped the discarded `Rc`, so each world read back from a save leaked
  its breeds, which LeakSanitizer and `--track-memory` found
  ([T-0560](T-0560-tuple-part-discarded-with-in-let.md)). And one in definite return:
  `panic!("none")` at a function's end was DZ0405 where `panic!("{}", x)` was not
  ([T-0557](T-0557-function-whose-last-statement-panic-with.md)); the user's call: a panic
  ends a path, so the trait fix's stub now checks clean and panics if called.

**The three questions:**

- `dz fix` wrote no `kills` at all: nothing the feature changed in a body rippled into a
  signature. The one clause it wrote is `word_of`'s `in line`, narrower than the `in line@*`
  of the first draft, which was taken out to let it.
- One DZ0413 came: `let (word, rest) = line.split_once(" ") or (line, "")`, where the
  fallback tuple made `rest` a value of its own, so `rest.trim()` returned a view of a local.
  `or return (line, "")` says the same and builds; no clause was on offer or wanted.
- Two fields on `World`, `bestiary` and `armoury`, changed no signature: the clause counts of
  the game, the window, the sim and the frame loop differ only by the functions added and
  removed.

**The checks.** At 3c8e28dd the same day, before the feature: the frame loop's regions build
196 ms, peak 2.2–2.4 MiB; the sim 0.675 s. After it:

- The sim under ASan and UBSan, `DZ_REGIONS` 1 and 0, prints its `expected.txt` with no
  report, and `--track-memory` reports no leak (after T-0560).
- `bench_regions --quick roguelike_frames`: 191–194 ms, regions not slower; its peak column
  said 2.6 MiB for regions against 2.2 for the heap, past the 10% line. Not real: ten runs
  of each of the four builds, alternating, from a small C launcher
  (`peak.c`, `fork`, `wait4`): before, heap 2,301 KB and regions 2,400 on average; after,
  2,316 and 2,335, every build ranging over 0.4 MB from run to run. A frame allocates
  nothing on the heap: valgrind counts 321 allocations over 2,000 turns at four frames a turn
  and at none. The run allocates 11 more than before, the breeds' `Rc`s, and 178 KB in all
  where it was 405 KB; the program is 34 KB more code.
- A game costs the same with `Breed`'s counts atomic: the sim's release build, six
  alternating runs each, 675 ms before and 678 after.
- `cargo test -p dz --test run` passes whole, 104 tests, `every_example_builds` and the
  sim's `expected.txt` among them; `dz check` of the game, the sim and the frame loop shows
  no warning, and `dz fix` has nothing to apply.
- The window, by eye: a new game's `@` and its stats from data, `summon cave spider 2` and
  `give crossbow` through the console, and the eight watched games playing on every core.

## A console of commands (2026-12-07)

Feature 3 of "Next, from 2026-12-06". `game/src/console.dz`: a `struct Command { name, usage,
help, run }` whose `run` is a `fn(w: &mut World, args: &str) !-> String kills w`, seven of
them in a `List<Command>` that `commands()` builds: `give` a thing, gold or arrows by name
and count, `goto` a level or a cell, `reveal` the level, `heal`, `summon` creatures, awake,
beside the player, `quest` to list the quests or finish one, and `help`. `World::command(line)`
finds the command named and runs it, `c.run(&mut self, args) or { e -> … }`; what it says,
or the error, goes in the log a line at a time. An argument that does not parse is an
`Error` that names it ("`x` is not a number, for a column", "a level must be from 1 to 6,
not 9", "your pack has room for 12 more, not 40"), and the world is as it was. A line is
`Action::Command { text: String }`, taking no time: the replay writes `command <line>`, the
rest of the line read back exactly, so a version 4 save carries it with no new version.
`goto` to a level needed `arrive` and `go_to_level` in `world.dz`: a level goes into `kept`
and comes out as `descend` and `ascend` do, and one never reached is made, above as well as
below, so `ascend`, which took the level above `or unreachable`, now makes it when `goto`
skipped it and puts the player on its stairs down.

The window: `:` opens the console over the bottom of the map, the log's last sixteen lines
above the line being typed (`Mode::Console`; `Ui` gains `line` and `last`). Enter runs the
line, Up brings back the last one, Backspace and Escape do what they say. Seen on display
`:0`: `help`, `give arrows 20`, `summon goblin 2`, `goto 3`, `reveal`, two lines refused with
their reasons, Up and Backspace making `heal 5` of `heal x`, then Escape; F5 saved a
history with the eight lines in it, and F9 read it back. The sim's `console(3)` types 33
lines into a game forty turns in, 15 that work and 18 refused, prints what the log said of
each and checks the world after each; goes from level 3 to 6 and up to a level never made,
landing on its stairs down; goes back to level 1, and the autopilot plays to turn 1,500
through the levels `goto` made and kept, the world checked every turn; then the game
replays to the same world, its save reads back the same, and both play on 200 turns the
same, 35 commands in their histories. The eight games and the saves are turn for turn what
they were: `expected.txt` gained the console's 46 lines and changed no other.
`roguelike_frames` begins each game by typing `give arrows 12` and `help` a character a
frame, the console drawn over the map. 5,911 lines to 6,540 with the sim and frame loop:
`console.dz` is 364, of which the table is 50 once `dz fmt` puts a field to a line.

**For the clauses.** The game, functions 211 to 229, with a clause 57 to 66. The commands'
own are exact, since a function used as a value is never collapsed (D-0142): `give` three
paths (`w.actors[*].pack[*].kind, w.actors[*].pack@items, w.log@lines`), `heal`, `summon`
and `quest` one each, `goto` `kills w` (it moves the whole level), and `reveal` and `help`
none; `World::command`, which calls through the table, `kills self`. **One existing
signature changed, by a type and not a body:** `act` gained `sends action to self`, since an
`Action` now owns a `String` that goes into the history. `arrive` is `kills self sends hero
to self`, as `enter_kept` is; `go_to_level` `kills self`. The window, 33 to 35 functions,
clauses 7 to 8: `read_play` gained `ui.line@text` (`:` clears the line), `read_action`
`ui.line@text, ui.last`, and the new `read_console` `kills ui.last, ui.line`. The sim 16 to
17, clauses 1; `roguelike_frames` 8 to 10, clauses 0 to 1 (`type_command` `kills world`).
The three questions since r183: no `kills self` a reader would have wanted listed (`command`
calls a function that may move every level); no `DZ0413`; `World` gained no field.

**Function types that may fail, in a table (r213, D-0129).** They cost nothing: the struct,
the `List` of it, `run: give` for a function with a narrower clause, and a call through a
field, `c.run(&mut self, args) or { e -> … }`, all checked the first time, with no local to
copy the function into and no parentheses around the field. Tried beside the game, in a
small program: a function that cannot fail fits the field (`fn(…) -> String`), and so does
a method value (`World::shout`, a `!->` method); a function killing `w.log@items` in a type
with no clause is `DZ0568`, with a help that says to name the kill in the type or store a
function that kills less; a function that may fail in a field typed `-> String kills w` is
`DZ0501`, which names both types and has no help (the reason, that a caller through the
field would never see the failure, is in §8.1); and a closure, even one capturing nothing,
is `DZ0501` "this may be a closure", whose help is right: the struct is not a view, so it
holds a named function. **A table's type is as wide as its widest entry**: `goto` moves
levels, so the field says `kills w`, and every call through it kills the whole world, though
four of the seven commands kill one path or none. That cost nothing here, since `act`, which
runs every command, already said `kills self`; a table called from a function that killed
little would carry the widest command into it, which D-0129 says.

**What it met.**

- **An action that owns text is not plain data.** `Action::Command { text: String }` made
  `Action` move-only, and each place that copied an action out of the history said so
  (`DZ0403`, with the right help): the window's replay twice, `roguelike_frames`' replay, and
  `replay` itself, each now `.clone()`; `for a in actions` over a local `List` is refused too,
  since a `List` is not an array whose elements a loop takes (§6.4); and `act` had to push
  the action after its `switch` rather than before, since the `switch` reads it, and gained
  `sends action to self`. Six lines and one clause. In memory an `Action` went from 32 bytes
  to 48 (a `String` is 40 in C: its store, its length and its allocator).
- **Taking the typed line out of `Ui` into an action was placement's business**:
  `std::take(&mut ui.line)` made `read_console` and `read_action` return `Action? in
  ui@home` and `update` `sends ui to world` (D-0097), each written by `dz fix`, since the
  line's memory was the `Ui`'s and ends in the world's history. Right, and what placement
  must know. The game makes a new `String` of the line trimmed instead, which a replay needs
  anyway (the save reads the line back exactly), and the three went.
- **A diagnostic bug**, [T-0453](T-0453-dz0415-labels-first-kill-under-path.md), fixed:
  `DZ0415` for `read_console` said it kills `ui.line`, labelled on `ui.line.clear()`, which
  kills only `ui.line@text`; the assignment `ui.line = ui.last.clone()` that does kill it had
  no label. The label now goes where the path itself is killed.
- **[T-0454](T-0454-str-has-no-empty-dz0505-calls.md), open:** a `&str` has no `is_empty`
  (a `String` has), and `text.is_empty()` is "`&str` has no field `is_empty`", labelled "not
  a struct", for a method call, as a slice's `filter` was in "Steering by maps". The console
  writes `text.len() == 0` six times.
- **`if let (x, y) = text.split_once(" ")` does not parse**: "expected a name, found `(`".
  `if let` binds one name, where `let (name, args) = … or (text, "")` takes a tuple; `goto`
  binds the pair and takes it apart on the next line. **The user, 2026-12-07: it should
  parse**, `if let` taking the patterns `let` does: [T-0455](T-0455-if-let-takes-patterns-let-does.md).
- A game bug the console showed: `ascend` assumed the level above was kept, which only
  stairs guaranteed. `goto` made it false, and it is `arrive` now.
- **The checks.** At 215a363b, before the feature, the main session ran both checks the last
  feature skipped, and both passed. After it: the sim under ASan and UBSan (`DZ_CC=clang
  DZ_CFLAGS="-fsanitize=address,undefined -fno-sanitize-recover=all -g -O1" target/debug/dz
  run tests/run/roguelike_sim`), with `DZ_REGIONS` 1 and 0, prints its `expected.txt` with no
  report, and `--track-memory` reports no leak. `tools/bench_regions.py --quick
  roguelike_frames`: heap and regions agree, regions not slower, and **the peak is 2.1–2.3
  MiB in both builds, where the commit before was 1.7–1.8 the same day**. Not a frame: under
  valgrind the program allocates 313 times on the heap with no frames and with four a turn,
  the same, and run with no frames its peak is the same 2.2 MiB; nor the two lines typed,
  since without them it is the same too. It is there from the first turn (1.7 against 2.0
  MiB at one turn): the program is 85 KB more code (`text` 238 KB to 323 KB, the console
  linked into it) and allocates 135 KB more over the run, an `Action` of 48 bytes in a
  history of 2,000 among it. Run it again at feature 4 against this.
- `cargo test -p dz --test run` passes whole, 95 tests (`every_example_builds` and the
  sim's `expected.txt` among them; the CMake one that failed before passed this time);
  `dz check` of the game, the sim and the frame loop has no warning, and the window builds
  through TCC with none.

## A tournament on every core (2026-12-06)

Feature 2 of "Next, from 2026-12-06". The sim's eight games play at once: `play(seed, turns)`
returns its lines as a `String` instead of printing them, a `List<Game>` of seeds goes
through `parallel for &mut g in games { g.said = play(g.seed, 6000) }`, and the lines are
printed in order after, with the same `expected.txt`. A save checked against the game never
put down plays both on at once, `parallel { let on = advance(&mut first, 200) let back =
advance(&mut second, 200) }`, the turns each reached handed back by the `let`s and compared.
The window's title gains `w`: eight new games drawn small, four to a row, each taking three
turns a frame in a `parallel for &mut g in w.games`, with Space to pause and `R` for eight
more. Seen on display `:0`: it holds 60 frames a second, 180 turns a second a game, and pauses,
deals and goes back to the title. 154 lines added, 16 changed; about 5,900 with the sim and
frame loop. The plan's `parallel { }` block in the window, checking the leader's replay, went
to the sim's saves instead, where there are two worlds to advance and an answer to compare.

**The time.** The sim (release, clang): **1.05 s** with the eight games one after another,
**0.62 s** on four cores, and still 0.62 s on sixteen: it is the longest game (seed 1, 2,327
turns) plus the saves after, not the cores.

**For the clauses.** The window 30 to 33 functions, 7 with a clause, as before: `update`'s
grew `lends screen`, which `dz fix` wrote for the `parallel for` over `w.games`, the games
reached through `screen` (`DZ0425`). `deal(seed: &mut u64) -> List<World>` needs none. The
sim 16 functions, clauses 1, unchanged: `advance` returning the turn kept its `kills world`.
The three questions since r183: no `kills self` written; no `DZ0413`; no field changed
anything.

**What it met.**

- **The whole of the rules runs on worker threads with no complaint.** A `World` is `Send`
  (no `DZ0599`), nothing in the 4,000 lines of rules needs the main thread (no `DZ0598`;
  only the window's drawing is `#[main_thread]`, and the `parallel for` sits inside
  `update`, which is), and a pass that allocates a whole game (§22.6) checks as any other.
  The checker said nothing about either `parallel` until the one `lends` clause.
- **A compiler bug**, [T-0452](T-0452-temporary-right-side-or-makes-dropped.md), fixed:
  `on == back && first.save_text().as_str() == second.save_text().as_str()` did not compile
  to C: the right side of `&&` is run in an `if`, and the `String`s it made were dropped after
  it, out of their scope. Any `&&` or `||` whose right side makes a value to drop met it.
- Testing the window by `xdotool key`, a press and release in one frame is missed by raylib's
  `IsKeyPressed`; a held key works. Not the game's or the language's.

## Steering by maps (2026-12-06)

Feature 1 of "Next, from 2026-12-06". `game/src/grid.dz`: a `Grid<T: Clone>`, a value for
each cell, and three free functions that take where to walk as a `view fn(Point) -> bool`:
`flood` (steps from the nearest of some cells), `safety_from` (the scent turned over, in tenths
of a step, settled so a creature runs round walls to open ground) and `downhill`. The `Map` is
three grids, `Grid<Tile>` and two `Grid<bool>`; the scent monsters follow is a `Grid<i32>`
flooded with `fn(p) { return self.map.walkable(p) }`, and a fleeing monster walks down a
safety map worked out the first time one asks in a round. The autopilot's `first_step_to`
takes a `view fn(Point) -> bool`, so its three free helpers became closures over `self`; it
chases what its quests want (a `Slay` quest's kind in sight, a `Find` quest's name lying
seen), each a closure capturing the quest's own data; it goes after what shoots or casts at
it from afar, which it never did; and it gathers its foes with `filter` over the `SlotMap`,
counts with `filter` over a `List` and finds the nearest with `map`. The window shows the
scent on F3. The sim prints a small room's step and safety fields and a creature's flight
round a wall, headless; seen on display `:0`, the scent fading from the player through the
doors. 5,536 lines to 5,777 with the sim and frame loop: `grid.dz` is 160, and `map.dz` lost
40 to it.

**For the clauses.** The game, functions 199 to 211, with a clause 54 to 57, all three in
`grid.dz`: `get_or`'s `in outside@home` and `set`'s and `fill`'s `kills self@cells`, which
`dz fix` wrote once the grid declared `tie @cells = m_cells[*]`, as `DZ0415`'s help said to
(the tie by hand, as `Log`'s was). Writing an element of a `Grid<T>` kills what it owned, but
**on `Grid<Tile>` and `Grid<bool>` the clause cost `Map` nothing**: `Map::set` and `reveal` call
`m_tiles.set` and have no clause, since a plain element owns nothing. No existing signature
changed. `World` gained two fields (`safety`, `safety_fresh`) and `scent` changed type: no
signature changed. The window 29 to 30 functions, clauses 7; the sim 15 to 16, clauses 1. The
three questions since r183: no `kills self` written; no `DZ0413`; `World`'s new fields changed
nothing.

**Closures at this size.** Eleven closures, every one capturing `self` and most a local too,
in five files. **They cost nothing in the checker**: a closure reading `self.map` handed
beside `&mut self.scent` is accepted (`flood(&mut self.scent, [origin], SCENT_REACH, fn(p) {
return self.map.walkable(p) })`), and so is one capturing the `&str` of a quest's name while
`first_step_to` walks. What failed was below the checker.

**What it met.**

- **A compiler bug, a crash**, [T-0450](T-0450-closure-capturing-local-that-view-text.md),
  fixed: a closure capturing a local that is a reference to a struct read the struct's first
  bytes as the reference, and the sim crashed in `storm_centre` on its first `filter`; one
  capturing a `&str` did not compile to C. The checker had passed both.
- **A compiler bug**, [T-0446](T-0446-tuple-holding-view-as-parameter-not.md), fixed: `filter`
  over a `SlotMap` hands its closure `(Key<Actor>, &Actor)`, and both ways to read the actor,
  `entry.1` and `let (_, a) = entry`, were refused as code the ties check cannot follow
  (`DZ0436`). So `filter` and `map` over any keyed container could not be written.
- **A compiler bug, open**, [T-0449](T-0449-list-references-struct-does-not-compile.md): a
  `List<&Actor>` of foes, the container of views the plan asked for, checks and does not
  compile to C (a reference to a reference is one pointer in some places and two in others).
  The foes stay keys, as before.
- **A compiler bug, open**, [T-0448](T-0448-named-function-passed-filter-or-map.md): a
  function's name handed to `filter` is refused (`DZ0436`); a closure calling it is not.
- **A formatter bug**, [T-0447](T-0447-dz-fmt-put-multi-line-closure.md), fixed: a closure of
  two lines in a `for` head was put at column 0.
- **The bundled TCC warns**, [T-0451](T-0451-bundled-tcc-warns-function-whose-switch.md),
  open, that the window's `read_action`, one `switch` returning on every arm, might return no
  value. It did before this feature.
- **A slice has no `map` or `filter`.** `SlotMap::values()` and the grid's cells were slices,
  and `cells.filter(…)` said "`&[]bool` has no field `filter`: not a struct", which calls a
  method a field. A `List` and a `SlotMap` have them, as `Iterable`s; a slice is not one, though
  `indexed()` works on it in a loop's head. The grid hands out `&List<T>` instead. For the user:
  whether a slice should be `Iterable`.
- **A `filter` over a `SlotMap` is tied to the map whole**, where `get` is tied to its
  `@items`: `foes_in_sight(&self) -> List<&Actor> in self.actors@items`, written as `hero()`'s
  is, was `DZ0414`, "points into `self.actors`". With no `in` it is accepted, tied to `self`.
- `{:>3}` from Rust is `DZ0526`, whose help says `{:3}` pads: right.
- **The games end differently**, for the feature's reasons, each read in its log: a fleeing
  monster that reaches open ground lives to come back; making archers step back from the
  player, tried first, killed the autopilot in two of its four winning games, since it never
  went after an archer, so archers do not, and the autopilot now goes after what shoots at
  it; seed 1, which died to an archer on turn 28, now wins, and seed 2 dies chasing a kobold
  shaman while slowed. Seeds 1, 7 and 8 win. The deep saves moved to seeds 7 and 1, and seed
  8's at turn 1700 still holds a shop.
- `roguelike_frames` builds; under valgrind (clang `--release`) 6,000 turns allocate 3,034
  times on the heap with no frames and with four a turn: **a frame allocates nothing**.
  `tools/bench_regions.py --quick roguelike_frames` agrees, heap and regions, peak 1.8 MiB; it
  looked for the program in `build/bin`, where C puts it in `build/c/bin` (fixed; its
  `--cxx` names only the C++ compiler now). The sim under ASan and UBSan, regions on and off,
  prints its `expected.txt` with no report, and `--track-memory` finds no leak.

## The build, measured (2026-12-06)

`dz build examples/roguelike --timings`, a release `dz` (commit 8dbb5040), on 4 of the 16
threads of the Ryzen 7 H 255 (`taskset -c 0-3`, another build ran beside it): from clean (no
`build/`, so raylib's seven C files are compiled too), with nothing changed, and after a
one-line edit to one body (`act`'s `turn % 10` to `% 11`, in `game/src/world.dz`, the module
`rogue`). The median of three each; the script, which puts the line back, was
`measure.py` in the session's scratchpad. The game is 4,990 lines of Dazzle in two modules
(the rules, 4,199, and the window, 791), and 47,000 lines of C with its `#line`s, `rogue.c`
17,500 of them.

| `dz build` of the game | from clean | nothing changed | one body changed |
|---|---:|---:|---:|
| debug, the TCC a release ships (what `dz` picks with one) | 0.42 s | 0.004 s | 0.30 s |
| debug, clang (`--cc clang`) | 2.27 s | 0.004 s | 0.57 s |
| debug, gcc (what a `cargo build` `dz`, which ships no TCC, picks) | 3.19 s | 0.004 s | 0.67 s |
| release, clang (`--release --cc clang`) | 10.50 s | 0.005 s | 2.77 s |

Where the time goes, from `--timings`:

- **Dazzle's own phases are about 260 ms from clean and 230 ms after an edit**, in every
  mode: lexing and parsing 12, resolving 7, checking types 45, placement 40, ownership 67 (59
  after the edit), instantiating 24 (19), emitting C 60 (46). The whole program is analysed
  again after any edit (the CLI keeps no analysis between runs; T-0023's layers are the
  editor's), so this is the floor of every rebuild.
- **raylib is most of a build from clean**: 2.38 s of gcc's 3.19, 1.60 s of clang's 2.27,
  7.6 s of clang's release 10.5, and 92 ms through TCC. It lives in `build/c/obj/raylib`, so
  only a build from clean pays it; `dz fetch` can pay it ahead (T-0418).
- **After the edit, the C compiler rebuilds the module the body is in**, `rogue.c` with its
  17,500 lines, whatever the edit: 16 ms through TCC, 276 ms clang, 392 ms gcc, 760 ms clang
  `--release`. A release build then links with ThinLTO, 1.75 s of its 2.77, from clean or not.
- With nothing changed the build stamp answers in 2 ms.

**Beside [T-0012](T-0012-measure-compile-time-at-scale.md)'s.** Its generated project of 10
modules is about this size (5,100 lines), and of 100 modules, 51,000 lines, is ten times it.
Per line, the game costs Dazzle's phases what the generated project does: 260 ms for 5,000
lines here, 1.72 s for 51,000 there (SCALE.md, 2026-12-06). An edit there, 0.84 s through
TCC at 100 modules, is 0.30 s here. What the game has that the generated project lacks is a
C library: from clean it is two thirds of every build but TCC's. The window's frame loop
alone, timed by D-0145 and T-0341 (`roguelike_frames`, a one-function edit, 263 ms through
TCC, 511 ms through clang), is in the same place as the whole game.

**What it says for 10,000 lines.** A debug rebuild through TCC is the analysis plus one
module's C. At twice the lines, if the analysis stays linear, an edit is about 0.5 s through
TCC and about 1 s through clang; the C compiler's part grows with the module edited, not
the program, so splitting the rules into more than one module would keep it down. Measure
again at 10,000 lines.

## Menus and the replay (2026-12-01)

The window has a `union Screen { Title {}, Playing {}, Pack {}, Quests {}, Over { replay:
World, step: usize, paused: bool } }`, a local of `main` beside the game. The pack and the
quests moved out of `Mode`, which keeps what the keys do in play (looking, choosing a wand,
aiming). One function, `update`, reads each screen's keys: the title starts a game (`n`),
takes up the saved one (`c`, offered only when there is one) or quits (Escape); in play,
`i` and `q` put up their screens through `read_play`'s `next`; when the game ends, `Over`
holds a second `World` made from the game's seed, which plays the game's `history`
`REPLAY_SPEED` (4) actions a frame under how it ended: won or the level died on, the last
blow as the log says it, turns, slain, gold and quests done. Space pauses, the right arrow
plays one action, the left one goes back one by playing the game again to there
(`replay_to`), `R` plays a new game and Enter goes to the title.

Seen on display `:0`, a screenshot of each: the title with and without a save; the pack and
the quests as screens, and F5; a game the autopilot won, its replay behind the summary, then
paused, three steps back and one on; a death ("The poison finishes you." on level 1, and on
level 2, "The goblin archer hits you for 2.", where the replay ended on the game's own last
turn, health -1, "You die."); `R`; Enter to the title, and Escape quitting from there and
nowhere else.

**For the clauses.** The game's rules did not change: 199 functions, 54 with a clause. The
window, 23 to 29, clauses 6 to 7: `read_action` and `read_play` gained `next`, beside
`ui.aiming`, since they now put up the pack and the quests; `update` has `kills world, ui,
screen`, the one function that holds both worlds. **Two worlds in one function cost
nothing:** `update` reads `world.history` while it plays `o.replay`, bound by `&mut` from
`screen`'s `Over`, and assigns `world` and `screen` both, and the tie check said nothing,
each being a root of its own; `replay_to` builds a third from the first's seed and history
by `&`. `roguelike_frames` gained four functions, none with a clause. The three questions:
no `kills self` written anywhere; no `DZ0413`; `World` gained no field.

**The frame loop allocates on the heap again**, and did before this feature:
[T-0334](T-0334-frame-allocates-on-heap-again-call.md). `roguelike_frames` now begins each
game under the title and plays each finished game again, `REPLAY_SPEED` actions a frame,
drawing the replay and the summary as the window does. Over 6,000 turns of 4 frames
(valgrind, clang++ `--release`, regions on), a frame adds 2.1 heap allocations, and the
committed program, without the new frames, adds the same: T-0312's "a frame allocates
nothing" held at 2,500 lines and stopped when `Item::label` came, its `name.clone()` a
temporary in the pack's `format!`, which the placement rules put on the heap, as they do a
`let` given a `switch`'s value. Heap and regions builds still agree, peak 1.8 MiB each
(`tools/bench_regions.py --quick roguelike_frames`).

**What it met.**

- **A formatter bug**, [T-0333](T-0333-dz-fmt-kept-long-array-on.md), fixed: an array whose
  last element was a `format!` with an `if` in it stayed on one line of 250 columns.
- **T-0334**, above: two placement rules a frame of a real game meets.
- At 5,300 lines with its sim, the game is short of the 6,500 this section expected: the
  three features came to about 400 lines, and the window grew most.

## Aimed spells (2026-12-01)

`Spell::Blink`, to an open cell in sight within `BLINK_RANGE` (6), and `Spell::Firestorm`,
`Fireball`'s fire centred on a cell in sight; `is_aimed` says which spells these are.
`Action::Cast { slot, at }` reads one at a place (`cast_at` in `pack.dz`): a place unseen,
too far or taken is refused in the log, taking no time and keeping the scroll, as a wand
zapped at the player is. `use_item` refuses an aimed scroll, which says to aim it. The
replay writes `cast <slot> <x> <y>`, so the save's history carries it, with no new save
version: a version 4 save without a cast reads as before. Scrolls are drawn from seven
spells instead of five, appended so a saved spell's number keeps its meaning.

The window: a `union Aiming { Bow {}, Wand { slot }, Scroll { slot, spell } }` in `Ui`
where `wand: usize?` was, and a number on an aimed scroll, in play or on the pack screen,
begins aiming (`use_or_aim`). Blinking starts the mark on the player; a firestorm draws the
cells it would burn. Seen on display `:0`, with the two scrolls written into a save and
loaded: the pack says "read at a place"; a blink three cells right moves the player and
takes a turn; a firestorm at an unseen place says "You cannot see that place." and takes
none; one in the room reads.

The autopilot reads `Firestorm` at the first foe in sight, nearest first, with the most
others within two cells, when two or more are in sight, before `Slumber`; and `Blink` to
the open cell in sight farthest from the nearest foe when two stand beside it and its
health is under half, before `Teleport`. In the eight games it cast six times: Firestorm
four times, Blink twice.

**For the clauses.** In the game, functions 193 to 199, with a clause 53 to 54: `cast_at`
has `kills self`, as `zap` and `use_item` beside it do, and the list would be most of
`World` (the hero's pack and place, everyone hurt, the log, the random numbers), so no
reader wanted it. `act` already said `kills self` and did not change. The window, 22 to 23,
clauses 5 to 6: `ui.wand` became `ui.aiming` on `begin_aim`, `read_action` and
`read_play`, the three functions it was on, and the new `use_or_aim` has the same. The body
change that gave `read_action` a clause in the first place ran the other way here: a field
replaced by one of another type, and every clause naming it followed, written by `dz fix`.
The sim, 14 to 15, no clause changed. The three questions since r183: no `kills self` a
reader would have wanted listed; no `DZ0413`, so nothing narrower was offered; `World`
gained no field, and `Ui`'s new one changed only the clauses that named the old one.

**The games end differently**, because a scroll's kind is drawn from seven spells now: the
same number from the same stream picks another spell, so the first scroll a game finds
differs and the game goes on another way. Seed 1's first is now fire, kept for a crowd, and
its player, with no bow, explores while a goblin archer shoots it from across a room and
dies on turn 28; the autopilot has never gone after an archer it cannot reach, so this is
the pilot's, not the spells'. Seed 1 had been the game the sim climbed back up in and saved
at turn 900, so those moved to seed 6, which now wins. Each game and save line counts its
casts, and seed 8's save at turn 1700 holds one: it reads back, replays and plays on the
same. `expected.txt` was taken after reading that.

**What it met.**

- **A formatter bug**, [T-0332](T-0332-dz-fmt-moved-comment-written-above.md), fixed: a
  comment above `case Blink, Firestorm {}` was moved after the `switch`. Any comment above
  an arm moved, into the next body or out of the `switch`.
- A Rust closure for a helper reading the function's locals: no closures yet (T-0259), and
  two diagnostics that do not say so, written in
  [T-0059](T-0059-diagnostics-for-habits-from-rust-c.md). The helper is a method.
- The game under ASan and UBSan, with regions and without, prints its `expected.txt` with no
  report, and `--track-memory` reports nothing.

## Quests (2026-12-01)

`game/src/quest.dz`: `Goal` (slay so many of a kind, reach a depth, see so many places, find a
thing by name) and `Quest` (its progress, whether done, its reward). `World` gains `quests`,
four of them made in its constructor from a stream of numbers of their own, `Rng(seed ^^ …)`,
so the same seed makes the same dungeon. Progress is noted where the thing happens:
`note_slain` from `slay`, `note_depth` from `descend`, `note_found` from `pick_up`, and
`note_seen` from `look`, the places `map.seen_count()` grew. A quest done pays its gold and
says so in the log. `describe.dz`'s `quest_lines` lists them in words, and the window shows
them on `q`. The save is version 4, the quests before the history; version 3 is refused as
other old versions are. The sim checks after every turn that no quest's progress goes down,
none done is undone, and no `Slay` quest counts more than `world.slain`, prints the quests
each game finished, and each save line says how many were begun; the saves read back, replay
and play on the same, quests and all.

**For the clauses.** In the game, functions 181 to 193, with a clause 46 to 53; the window 21
to 22 and the sim 11 to 14, with no clause changed in either. Every clause written is one path:
`look` gains `kills self.log@lines`, from `note_seen` paying a quest and saying so, and the
five quest methods have the same; `write_quest` has `kills out@text`. **Nothing above `look`
changed**: its callers, `act`, `descend`, `ascend` and `World`'s constructor, already said
`kills self`, and `load_text` is a function whose world is its own local. That is what
D-0142's measurement said a function that killed nothing would do. The three questions since
r183: `dz fix` wrote no `kills self` a reader would have wanted listed (it wrote no four-path
clause at all); no `DZ0413` came, so no narrower clause was offered; and `World`'s new field
changed no signature.

**The games end differently**, and only because of the gold: with every reward set to 0,
each of the eight games is turn for turn the old one, its log longer by its "Quest done"
lines. The rewards buy other things in shops. `expected.txt` was taken after reading that.

**What it met.**

- **A compiler bug**, [T-0331](T-0331-union-payload-field-type-named-kind.md), fixed: `Slay {
  kind: Kind }` did not compile to C++, since inside a union's C++ `Kind` is its tag. The
  payload's types are written with their namespaces now; `tests/run/unions` has the case.
- `seed ^ x` for xor, C's and Rust's habit, got only "expected `)`": written in
  [T-0059](T-0059-diagnostics-for-habits-from-rust-c.md). In Dazzle it is `^^`.
- `case Find(f)` on a payload holding a `String` is `DZ0403`, whose help, `Find(&f)`, is
  right; `dz fix` does not apply it, as it applies no guess. And `for line in
  world.quest_lines()` is `DZ0403` too: a `List<String>` a call returned is not an array the
  function owns, so its elements are not moved into the loop (§6.4), and `&line` is the help.
  Both are the rules working; neither is a task.
- The game under ASan and UBSan, with regions and without, prints its `expected.txt` with no
  report, and `--track-memory` finds no leak.

## Its long clauses collapsed (2026-11-30)

D-0142 (r183), from [T-0328](T-0328-lighter-kills-clauses-analyse-why-they.md)'s analysis of
what the sections below counted: `dz fix` writes the parameter, `kills self`, once a clause
would list four paths. The game's 22 clauses of four paths or more, and the sim's `advance`,
are written that way now, and most of those signatures fit on one line. A new field on
`World`, which changed 4 or 13 signatures in two modules before, changes none.

## Levels kept while the player is away (2026-11-30)

A level the player leaves is kept as it was (`KeptLevel`: its map, everyone on it in order,
its loot, traps and shop), in the world's `kept`, a `List<KeptLevel?>` by depth: the
container of containers read and rebuilt that the list below asked for. Every level past the
first has stairs up (`Tile::Upstairs`, `<`), `Action::Ascend` climbs them, and a save
(version 3) carries every kept level. The window takes `<` and `>`. The sim goes down to
level 2 and back up for three seeds: each level is as it was left, the player on its stairs,
and a game saved up there reads back the same and replays, the climb in its history.

**For the clauses.** Functions 170 to 181, with a clause 39 to 46; `act` and `descend` gained `self.kept@items,
self.kept[*]`, and so did the sim's `advance`, in another module, which `dz fix` wrote in
full, twelve paths, rather than `kills world`. The new functions' clauses are their own.
This is the first feature since 2,500 lines whose clause rippled into a caller, and it is the
kind T-0137 was about: a new field of `World` every whole-world function now kills.

**What it met:** a field behind `&mut self` cannot be moved out, even to be written again
at once, and `std` has no `take` (the map is cloned); `kept[i] != none` is a confusing
`DZ0521`; `&Key == Key`'s help says to cast. All three are
[T-0327](T-0327-what-growing-roguelike-met-no-take.md). Taking a `SlotMap`'s entries from
the front reorders them, since `remove` moves the last into the gap: the sim caught a level
coming back in another order, and the keys are now taken first.

**And a compiler bug**, the placement test's: `kept_text` makes its text with a `let`
inside a loop and returns it from the same block, which the proposer placed where the
caller keeps the result and the region check refused as made on every pass. The check now
knows that form is made at most once (`let_returned_at_once`), beside T-0309's `return
format!(…)`; `placement.rs` has the twin with a `continue` between, still refused.

## Its rules as methods, and a monster's memory (2026-11-30)

**The rules moved into `impl World` blocks** (r180, D-0139). Every function whose first
parameter was `world: &World` or `&mut World`, 46 of them in 12 files, is a method in an
`impl World { … }` block in the file it was in, and every call `f(world, a)` is
`world.f(a)`, the window's and the sim's included. Three stay free: the autopilot passes
`has_loot`, `is_frontier` and `is_stairs` as `fn(&World, Point) -> bool` values, which a
method cannot be. Done by a script, then `dz check`: two things needed a hand. A clause that
named the world bare, `sends item to world`, and one function that was private to the
module as a free function and private to `World` as a method, `affordable`, called from a
free function: `pub(module)` now. Its `DZ0506` pointed "declared here" at `world.dz`, at
the method's offset in `pilot.dz`: a compiler bug in T-0325, fixed the same day (the
struct's `method_files` in each report that names a method's declaration, and a test). The
clauses did not move: 167 functions, 38 with a clause, the same paths spelt `self.`; every
game the sim plays ends exactly as before.

**A monster remembers where it has been.** An `Actor` keeps the last twelve cells it stood
on (`trail`), `step` records a monster's move, and a wandering monster, or a hunting one
that has lost the scent, steps onto the open cell nearest its goal that it has not just been
on (`fresh_step`). The save writes each trail, and a saved game still reads back, replays
and plays on the same. State a helper keeps and changes, which the list below asked for, and
**it rippled into no clause**: one new clause, `remember`'s own `kills self.trail@items`,
since `step` and `think` already kill each actor's memory (`self.actors[*]`). The same
finding as 2,500 to 4,632 lines below: a body that already kills most of the world has
nothing to add.

**A game bug it showed:** seed 1 ran out its 6,000 turns waiting at full health on level 6.
The autopilot walks around a trap it knows of, and a teleport rune it had found stood in the
only way on, so nothing was reachable and it waited for ever. It now steps over a known trap
when there is no other way, and seed 1 wins. The games differ from before, as they should:
monsters move differently.



Written as before: bodies first, every clause left to `dz fix`. Six features, each counted
with `tools/clause_count.py` before and after: effects that last (poison became one of eight,
with elixirs and three new monsters), ranged attacks (bows, stacked arrows, wands of four
bolts, a shaman that casts), shops (a peaceful keeper, buying and selling), traps, a replay
of a game from its seed and actions (the save carries it too), and in the window a pack
screen, a look command and aiming. Every game is now played again from its replay to the
same world, and saves made on levels 4 and 5, with a shop and traps, read back, replay and
play on the same. Clean under ASan and UBSan with regions on and off.

**For T-0137, the clauses.** Functions 113 to 175; with a `kills` clause 18 to 35, every one
written by `dz fix`; `in` 4 to 4, `sends` 2 to 3.

- **No function that killed nothing began to.** Every body the features changed (`step`,
  `hurt`, `pick_up`, `discard`, `use_item`, `run_monsters`, `think`) already killed most of
  the world, so its clause had nothing to add. Changing `hurt`'s parameter from `Key<Actor>`
  to `Key<Actor>?`, for a trap's blow, rippled into no caller.
- **The signatures that changed were from types, not bodies.** `take` gained
  `hero.launcher` (a new optional field it writes). `build_level`, `descend` and `act`
  changed only because `World` gained `shop`, `traps` and `history`.
- **A collapsed clause breaks when its type grows.** `dz fix` collapsed `act` and `descend`
  to `kills self` once `world.shop` made them kill everything (T-0308's row). Then a field
  they do not kill (`traps` before `lay_traps` had a clause, `history` for `descend`) made
  each `kills self` "wider than what the body kills", DZ0417, a compile error in a body that
  did not change, and the same in `tests/run/roguelike_sim`'s `advance`, another module.
  `dz fix` answers DZ0417 with the exact list and does not collapse it again, so `act` went
  from seven paths to `kills self` to ten paths. An exact clause naming `self` ties every
  caller's clause to the type's field list.

**Three compiler bugs, all fixed:** [T-0316](T-0316-reference-temporary-on-branch-or-or.md),
a `&` of a temporary on a branch of an `or` or an `if` (`m.get(&k) or &0`) reached C++ as the
address of an rvalue; [T-0317](T-0317-dz-fmt-dropped-parentheses-around-cast.md), `dz fmt`
dropped the parentheses of `(n as i32) < m`, which then did not parse; and
[T-0318](T-0318-return-inside-call-argument-made-region.md), `n.push(x or return …)` made the
region check refuse the region the proposer gave `n`, the second disagreement inside
placement after T-0309.

**Smaller things:** indexing a `List<i64>` gives a `&i64` that a range will not take beside a
literal (`0..a[7]` is DZ0501; `0..a[7] as i64` is how the save is written). A field with no
`= …` must be written in a struct literal even when its type has defaults (`cursor: Point`,
§6.2), which the window met with `Ui{}`.

**What the language did about it (2026-11-30).** From this review the user chose four
changes: every enum is `Enum` (D-0130), `+=` appends to a `String` (D-0131), the three small
rules above (D-0132), and `dz fmt` keeps a one-value arm on its line (D-0133). Rewritten with
them, the game is 4,194 lines from 4,632, a tenth less, with the sim's output byte for byte
the same: `save.dz` went from 618 lines to 421, losing its six tables from a number back to
an enum, its thirty `push_str(format!(…).as_str())` and its `as i64` on range bounds, and the
`holds` helper went from the pack and the window.

**What it is.** The largest Dazzle program is about 1,000 lines (`examples/sdl3`), and all
the examples together are about 3,100 (2026-11-29). Ties and placement were designed against scenarios
(T-0107) and checked on that corpus. Neither has met a program the size of a real game,
which is where their costs show:

- how often a `kills` clause changes when a body does ([T-0137](T-0137-kills-clause-must-be-exact-so.md));
- how often [T-0123](T-0123-call-may-reach-memory-it-kills.md)'s rule refuses code that is fine;
- how much `unsafe` real code needs, and where;
- what regions do to speed and peak memory over a whole frame loop
  ([T-0117](T-0117-memory-placed-by-compiler-regions-result.md),
  [T-0139](T-0139-frame-regions-one-region-per-pass.md));
- how long a build takes ([T-0012](T-0012-measure-compile-time-at-scale.md)).

**Why it matters.** It is the difference between a design that works on examples and a
language people can use. Every open question about the cost of ties is answered by this,
and no other way. It is also the "real program with a container of owning values cleared
each frame" that [T-0120](T-0120-owner-arenas-for-containers-cleared-all.md) waits for.

**What it would take.** A game of 10,000 lines or more, written the way Dazzle means to be
written: entities in a `SlotMap`, assets in `Rc`, per-frame scratch data, and a few C
libraries through `import cpp`. Whatever hurts is recorded as a task. Best done after
D-0094's call-site rule (T-0123), so it meets the rules as they will be.

**Placement (2026-12-15, at the merge).** `what_the_corpus_sends_out_of_a_region_is_pinned`
moved by line shifts in `roguelike_sim` and `roguelike_frames`, and gained two sites in the
sim, both new code of the kinds already pinned: a second `Keeper` built from a copy of its
path (the drop test, as the first is), and `read_bestiary`'s result not kept by `let`, as
`read_fame`'s and `read_odds`' are. No site that was in a region moved to the heap.
