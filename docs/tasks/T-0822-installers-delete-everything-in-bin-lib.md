---
id: T-0822
title: The installers delete everything in `bin` and `lib` under `DAZZLE_HOME`
milestone: none
status: done
kind: bug
area: packaging
---

From the audit of 2026-12-22, [AUD-59](../audit-2026-12-22.md#aud-59): **high**, found by reading, never run. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `install/install.sh`, about line 100
- `install.ps1`, about line 43

**Done** (2026-12-22): `install.sh` and `install.ps1` write the files they place to `.dazzle-files` in `DAZZLE_HOME`, and an update deletes the files of that list and nothing else. A file in the way that is not on it stops the install before anything has changed, and says to set `DAZZLE_HOME` to a folder of its own. An install older than the list is known by its `bin/dz`: its files are replaced one by one, and one a release no longer has stays. `crates/dz/tests/install.rs` runs the shell installer whole, with `curl` stood in for, and the function that places the files of the PowerShell one on Windows, which has been run by CI alone.
