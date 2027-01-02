---
id: T-1654
title: The PowerShell installer's test fails now and then
milestone: none
status: open
kind: bug
area: testing
filed: 2027-01-02
---

`the_powershell_installer_deletes_only_what_it_installed` (`crates/dz/tests/install.rs`) failed once, 2027-01-02, in a full suite on Windows with the machine busy: the install of "five" into
a `home` just deleted ended with an error. Run alone afterwards it passed 11 times of 11, and nothing had changed in the installer or its test.

It failed a second time the same day, 0.40 s after it began, so at one of its first steps, run alone right after it was built; what it said was lost. Then it passed 45 times in a row, 8 times
right after being built again, and 70 times with 14 at once. So it is not only the load, and not only the step after `home` is deleted.

**Why is not known**: the step that failed printed nothing. Every step of both installers' tests now says how it ended and all that the installer wrote, so the next time says it.

Something to look at first for the first of the two, which nobody has checked: the step before it deletes `home`, and Windows keeps the name of a deleted folder in use while another program, a virus scanner say,
still has a file of it open, so making `home` again is refused. The installer itself never deletes `home`, so a user would not meet that.

| What | Where |
|---|---|
| the test, and the step | `crates/dz/tests/install.rs`, `the_powershell_installer_deletes_only_what_it_installed`, "five" |
| what it runs | `install/install.ps1`, `Move-DazzleFiles` |
