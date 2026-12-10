---
id: T-0188
title: A panic's location names its file as the project's path was spelled on the command line
milestone: M15
status: done
kind: design
area: tooling
where: `location` in `crates/dz_c/src/lower.rs` and `Gen::location` in `crates/dz_c/src/lib.rs`; the paths `dz_project` gives the source map
---

**What it is.** A `SourceLocation` (`#location`, `#file`, a panic's "at" line) names its
file exactly as the project's path was given: `dz run game` prints `game/src/main.dz:13`,
`dz run /home/me/game` prints the full path, and `dz run .` from inside it `src/main.dz`
(checked through the C output on 2026-12-05). Spec §12.7 says only "the source file of the
current call site".

**Why it matters.** Every generated file holds these strings, so building one project by two
spellings of its path changes every file and compiles every one again; T-0012 found it. The
`#line` directives had the same problem and now always name the full path (2026-11-09),
which changes nothing a program prints. This one would.

**The question for the user.** What should a location print? Rust prints the path relative
to the package (`src/main.rs:13`). Relative to the root project's directory would be the
same however `dz` was run, and short. Since it changes what programs print, it is a
decision and a §21 row, not a compiler fix.


**Decided 2026-12-06 (the user):** a location prints its path **relative to the root project's directory**, the same however `dz` was run, and short. A §21 row when built.

**Done 2026-12-10 (r242).** Relative to the root project's directory (`Gen::location_path`, `crates/dz_c/src/lib.rs`).
