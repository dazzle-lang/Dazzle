# The VS Code extension — notes for Claude Code

Plain JavaScript (`extension.js`), a TextMate grammar (`syntaxes/`), `language-configuration.json`
and `dazzle.natvis` for the Visual Studio debugger. It starts `dz lsp`; every answer comes from
the compiler, so a feature that needs analysis belongs in `crates/dz_lsp`, not here.

```bash
cd editors/vscode && npm install && npm run deploy    # build dazzle.vsix and install it
```

`deploy` installs with `--force`: the extension's version changes only when it is published, so
a plain `code --install-extension` sees the same version and silently does nothing.

**On the Marketplace it is `dazzle-lang.dazzle-lang`, "Dazzle Language"**: another extension has the
name `dazzle`. It was `dazzle-lang.dazzle` until 2027-01-02, which `extension.js` asks to uninstall.
Its README is its page there, so links in it are whole `https` ones and no image is an SVG. A version
is published once: a second upload needs a higher one.

`.github/workflows/marketplace.yml` publishes it, started by every release, with no token. For a fix
between releases, raise the last number of the version (`npm version patch --no-git-tag-version`), push,
and run `gh workflow run marketplace.yml` when the user asks. The first two numbers are the language's;
a release sets a version higher than the last one published.

A new keyword needs adding to the grammar here and to completion in `dz_lsp` — `static`,
`virtual`, `override` and `protected` were once missed in both.
