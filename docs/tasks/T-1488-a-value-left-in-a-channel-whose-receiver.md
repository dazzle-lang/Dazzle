---
id: T-1488
title: A value left in a channel whose receiver is gone waits for the last sender, and may hang the program
milestone: M22
status: done
kind: bug
area: std
filed: 2026-12-27
---

Found 2026-12-27 by the audit of threads. Needs the owner's word, since §22.14 says what happens now.

The usual way to ask another thread something is to send it a request with a `Sender` for the answer inside:

```dz
struct Ask {
    pub n: i32
    pub reply: Sender<i32>
}

fn answer(jobs: Receiver<Ask>) {
    let a = jobs.recv() or return
    let _ = a.reply.send(a.n * 2)
    Time::sleep(Duration::from_millis(200))
}                                           // one request answered, and the receiver goes

fn main() {
    let (jobs, inbox) = channel<Ask>()
    let mut t = spawn(answer, inbox)
    for i in 0..2 {
        let (tx, rx) = channel<i32>()
        let sent = jobs.send(Ask{ n: i, reply: tx })
        println!("{} {}", sent, rx.recv() or -1)        // the second waits for ever
    }
    t.join()
}
```

The second request is queued while the thread sleeps. The thread ends, `inbox` is dropped, and the request stays in the queue,
with the only `Sender` of the answer in it. `jobs` is alive in `main`, so the queue is not freed, so `rx.recv()` never hears that
nobody will answer. A thread that ends early for any reason hangs all who asked it, now and then, by how the threads were timed.
Sent a moment later, the same request is refused with `false` and its `Sender` dropped, and `recv` gives `none`, which is what the
program is written for.

§22.14: "What no one received is dropped with the channel, when its last end goes." D-0152 does not speak of it.

**Recommended:** what is queued is dropped when the *receiver* goes, since nobody can receive it any more. `send` says the same
already: after that moment it drops the value and gives `false`. Rust's `mpsc` does so, for this reason. It also gives back at once
the memory of a long queue whose senders live on. Nothing written today would see a difference, but for a `drop` that prints.

The change: `Receiver`'s `drop` takes `items` out under the lock (`take(&mut s.items)`), and lets them go after unlocking, since
one of them may hold a `Sender` of this same channel, whose `drop` takes the lock. The free of the state then has to be decided
after that. And the sentence of §22.14, with a row in §21.

**Done 2026-12-28**, as recommended (D-0274, r522). The receiver's `drop` takes the queue out under the lock and lets it go after giving the
lock back. `tests/run/channels` has the request that no one took, which waited for ever before, and a queue that holds the last
senders of its own channel.

## Where the code is

| What | Where |
|---|---|
| the receiver's `drop` | `crates/dz_project/src/std/sync/receiver.dz` |
| the last sender's | `crates/dz_project/src/std/sync/sender.dz` |
| the queue | `crates/dz_project/src/std/sync/channel_state.dz` |
