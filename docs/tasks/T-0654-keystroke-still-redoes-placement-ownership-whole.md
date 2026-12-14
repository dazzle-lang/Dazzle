---
id: T-0654
title: A keystroke still redoes placement's and ownership's whole-program facts
milestone: M9
status: open
kind: feature
area: lsp
---

After T-0653 a keystroke in `examples/roguelike` (release, typing in `main`) is 33.8 ms and
265M instructions; on 2026-12-06 it was 7.6 ms (T-0428), on a smaller roguelike. Bodies are
kept (type checking, ownership's findings, instantiation walks), but several facts read
every body of the program, `std`'s included, and are worked out afresh each time.

Measured with callgrind, a run of 16 keystrokes minus a run of 6, divided by 10, so the first
analysis cancels out (`valgrind --tool=callgrind` on `target/release/examples/keystroke
examples/roguelike src/main.dz "fn main() {" N`; `callgrind_annotate --inclusive=yes`):

| Per keystroke | Instructions | What it is |
|---|---|---|
| `placement::place_inner`, for `#[no_heap]` | 73.4M | only 45 bodies placed (5.2M); the rest is what it reads of every body: `staying_params`' region analysis 27.9M, `storing_params` 23.2M, `skipped_drops` 7.1M, `owner_arenas` 2.7M, `result_functions` 2.1M |
| `dz_flow::check_files_cached` | 57.6M | 687 of 688 bodies reused; `RcWrites::of` and `Births::of` read every body for the cache's salt (T-0544, T-0543) |
| `dz_macro::expand` | 18.4M | the edited file is the program's only one; `Arc::make_mut` copies its shared tree (6.6M) |
| `dz_mono::monomorphize_with` | 15.2M | |

What to try first: `staying_params` is settled module by module, each module's summary a
function of its own bodies and its dependencies' summaries (T-0142), so `std`'s summary, and
any dependency's, is the same on every keystroke and can be kept with the editor's other
caches (`KEPT` in `crates/dz_driver/src/lib.rs`), keyed as the kept `std` check is. See
whether `storing_params`, `RcWrites` and `Births` split by module the same way; where they
do, keep the dependencies' part. Then `#[no_heap]`'s placement reads only the root module's
bodies again. Hold each to a fresh analysis, as `crates/dz_driver/tests/editor_caches.rs`
does, and measure with the `keystroke` example before and after.

| What | Where |
|---|---|
| What a keystroke runs, by phase | `crates/dz_driver/src/lib.rs`: `analyse_selecting` |
| Placement's facts from every body | `crates/dz_flow/src/placement.rs`: `place_inner`, `staying_params`, `result_functions`; `crates/dz_flow/src/storing.rs`: `storing_params`; `crates/dz_flow/src/arenas.rs`: `owner_arenas`; `crates/dz_flow/src/release.rs`: `skipped_drops` |
| Ownership's salt | `crates/dz_flow/src/lib.rs`: `check_files_cached`; `crates/dz_flow/src/rc_writes.rs`, `crates/dz_flow/src/births.rs` |
| The editor's caches | `crates/dz_driver/src/lib.rs`: `Kept`, `with_kept` |
| The measurement | `crates/dz_driver/examples/keystroke.rs` |
