---
id: T-1666
title: Every release publishes the VS Code extension to the Marketplace
milestone: M9
status: done
kind: feature
area: editor
filed: 2027-01-02
---

**The owner asked, 2027-01-02**, having uploaded 0.6.0 by hand: "then i will need to manually upload myself every time".

- `.github/workflows/marketplace.yml` packages the extension and publishes it with `vsce publish --oidc`: the Marketplace trusts that file in this repository by a policy on the publisher's page, so no token is stored. It needs vsce 4.
- `release.yml` starts it as its last step, once the release is out. By hand, `gh workflow run marketplace.yml` publishes a fix between releases, after the version's last number is raised.
- A version that is there already is skipped.

The first run with the policy is the test of it: until then only the packaging is checked.
