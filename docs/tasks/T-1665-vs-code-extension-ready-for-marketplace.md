---
id: T-1665
title: The VS Code extension is ready for the Marketplace
milestone: M9
status: done
kind: feature
area: editor
filed: 2027-01-02
---

**The owner asked for it, 2027-01-02**: "we also need to publish this extension on vs code marketplace".

- It is **`dazzle-lang.dazzle-lang`, "Dazzle Language"**: a colour theme has the name `dazzle` there, and a name is one extension's.
- The old one, `dazzle-lang.dazzle`, has the same commands, so the new one asks to uninstall it and does nothing beside it.
- With no `dz` on `PATH` it says Dazzle is not installed and opens the install page, where it said `cargo build`.
- The README is its page there: getting started first, building from source last, whole links only.

Checked in VS Code with a profile of its own: alone (hover and symbols from `dz lsp`), with no `dz`, and beside the old one.

The first upload is by hand, on the publisher's page. Later ones can come from `release.yml` by the Marketplace's trusted publishing, which needs the publisher to exist.
