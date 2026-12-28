---
id: D-0274
title: What is queued in a channel when its receiver goes
status: decided
---

**Dropped then** (the user's call, 2026-12-28). Nobody can receive it any more, and a `send` a moment later drops its value too. Kept
until the last sender went, a request queued with the `Sender` of its answer inside left whoever asked waiting for ever, when the
thread that answers ended first (T-1488). It also gives back at once the memory of a long queue whose senders live on. Rust's `mpsc`
does so. (§22.14)

Rejected: until the channel's last end goes, as D-0152's channel did.
