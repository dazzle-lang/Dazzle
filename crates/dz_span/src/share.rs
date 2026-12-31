//! Work on every body of a program, shared out over the machine's cores (T-1458).
//!
//! A body is checked and placed by what it says and by what is known of the others before, so any
//! thread may do any of them, and what they find is put in the order of the bodies: nothing that is
//! said depends on which thread was first. Type checking the bodies (`dz_check`), ownership and placement
//! (`dz_flow`) and the C's texts (`dz_c`) are shared out by it.

use std::sync::atomic::{AtomicUsize, Ordering};

/// The most threads that share one piece of work.
const MOST_THREADS: usize = 8;
/// How many expressions make a thread worth starting. The tests start one for any.
const WORTH_A_THREAD: usize = if cfg!(debug_assertions) { 1 } else { 2_000 };
/// As the command's own thread has: a check recurses into what is nested (T-0270). It is reserved, and
/// committed only as it is touched.
const STACK: usize = 256 << 20;

/// What `here` and `beside` give, `beside` on another core where there is one.
pub fn both<A, B: Send>(here: impl FnOnce() -> A, beside: impl FnOnce() -> B + Send) -> (A, B) {
    // Without threads, as on the web, it is done after.
    if std::thread::available_parallelism().map_or(1, |n| n.get()) < 2 {
        return (here(), beside());
    }
    let beside = std::sync::Mutex::new(Some(beside));
    let run = || beside.lock().ok().and_then(|mut b| b.take()).map(|b| b());
    std::thread::scope(|scope| {
        let other = std::thread::Builder::new().stack_size(STACK).spawn_scoped(scope, run);
        let a = here();
        let b = match other.map(|o| o.join()) {
            Ok(Ok(b)) => b,
            Ok(Err(panic)) => std::panic::resume_unwind(panic),
            // No thread to be had.
            Err(_) => run(),
        };
        (a, b.expect("done once"))
    })
}

/// `work` of each of `items`, in their order. `size` is how large one is, in expressions.
pub fn on_each<T: Sync, R: Send>(
    items: &[T],
    size: impl Fn(&T) -> usize,
    work: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    on_each_with(items, size, || (), |(), item| work(item))
}

/// [`on_each`], `work` also given what `start` makes once on each thread.
pub fn on_each_with<S, T: Sync, R: Send>(
    items: &[T],
    size: impl Fn(&T) -> usize,
    start: impl Fn() -> S + Sync,
    work: impl Fn(&mut S, &T) -> R + Sync,
) -> Vec<R> {
    // The largest first, so that no thread is left with one at the end.
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by_cached_key(|at| std::cmp::Reverse(size(&items[*at])));
    let taken = AtomicUsize::new(0);
    let run = &|| {
        let mut out = Vec::new();
        let mut own = None;
        while let Some(at) = order.get(taken.fetch_add(1, Ordering::Relaxed)) {
            out.push((*at, work(own.get_or_insert_with(&start), &items[*at])));
        }
        out
    };
    let mut out = std::thread::scope(|scope| {
        // This thread is one of them. Where another cannot be had, those there are do its part.
        let others: Vec<_> = (1..threads(items.iter().map(size).sum()).min(items.len()))
            .filter_map(|_| {
                std::thread::Builder::new().stack_size(STACK).spawn_scoped(scope, run).ok()
            })
            .collect();
        let mut out = run();
        for other in others {
            match other.join() {
                Ok(more) => out.extend(more),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        out
    });
    out.sort_by_key(|(at, _)| *at);
    out.into_iter().map(|(_, found)| found).collect()
}

/// How many threads so many expressions are worth. The web build has only this one.
fn threads(size: usize) -> usize {
    if cfg!(target_family = "wasm") {
        return 1;
    }
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    cores.min(MOST_THREADS).min(size / WORTH_A_THREAD + 1)
}

#[cfg(test)]
mod tests {
    use super::{both, on_each};

    #[test]
    fn both_are_done_and_a_panic_beside_is_not_lost() {
        let word = String::from("beside");
        assert_eq!(both(|| 1, || word.len()), (1, 6));
        let lost = std::panic::catch_unwind(|| both(|| 1, || -> i32 { panic!("said") }));
        assert_eq!(lost.unwrap_err().downcast_ref::<&str>(), Some(&"said"));
    }

    #[test]
    fn each_is_done_once_and_told_in_order() {
        let items: Vec<usize> = (0..500).collect();
        let out = on_each(&items, |n| n % 7, |n| n * n);
        assert!(out.iter().enumerate().all(|(i, n)| *n == i * i));
        assert!(on_each(&[], |_: &usize| 1, |n| *n).is_empty());
    }
}
