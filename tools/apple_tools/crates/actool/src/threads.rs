//! Work on several threads with the results, and what was said on the way,
//! in the order of the work: what the actool writes and prints doesn't
//! depend on how the threads ran.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

thread_local! {
    static HELD: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

/// Whether this is one of `map`'s workers, whose thread locals aren't the
/// main thread's.
pub fn worker() -> bool {
    HELD.with(|h| h.borrow().is_some())
}

/// Prints a line, a worker's once its turn comes.
pub fn say(line: String) {
    HELD.with(|h| match h.borrow_mut().as_mut() {
        Some(held) => held.push(line),
        None => eprintln!("{line}"),
    })
}

/// At most this many at once: each may hold bitmaps of tens of megabytes.
const MOST: usize = 4;

/// `f` of each item, in the items' order; the first error of that order.
pub fn map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> Result<R, String> + Sync) -> Result<Vec<R>, String> {
    let count = std::thread::available_parallelism().map_or(1, |n| n.get()).min(MOST).min(items.len());
    if count < 2 {
        return items.iter().map(f).collect();
    }
    type Done<R> = Mutex<Option<(Vec<String>, Result<R, String>)>>;
    let done: Vec<Done<R>> = items.iter().map(|_| Mutex::new(None)).collect();
    let (next, failed) = (AtomicUsize::new(0), AtomicBool::new(false));
    std::thread::scope(|s| {
        for _ in 0..count {
            // Drawing recurses into groups, as on the main thread's stack.
            let worker = std::thread::Builder::new().stack_size(16 << 20);
            let run = || {
                // Items are taken in order, so all before a failed one are done.
                while !failed.load(Ordering::Relaxed) {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(i) else { break };
                    HELD.with(|h| *h.borrow_mut() = Some(Vec::new()));
                    let result = f(item);
                    if result.is_err() {
                        failed.store(true, Ordering::Relaxed);
                    }
                    let said = HELD.with(|h| h.borrow_mut().take()).unwrap_or_default();
                    *done[i].lock().unwrap() = Some((said, result));
                }
            };
            worker.spawn_scoped(s, run).expect("a thread");
        }
    });
    let mut out = Vec::with_capacity(items.len());
    for d in done {
        // None only after a failed one.
        let Some((said, result)) = d.into_inner().unwrap() else { break };
        said.into_iter().for_each(say);
        out.push(result?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_order_with_the_first_error() {
        let items: Vec<u64> = (0..200).collect();
        let slow = |i: &u64| std::thread::sleep(std::time::Duration::from_micros((200 - i) * 5));
        assert_eq!(map(&items, |i| { slow(i); Ok(i * 2) }).unwrap(), items.iter().map(|i| i * 2).collect::<Vec<_>>());
        assert!(!worker());
        assert_eq!(map(&items, |_| Ok(worker())).unwrap(), vec![std::thread::available_parallelism().map_or(1, |n| n.get()) > 1; 200]);
        for _ in 0..20 {
            let failing = map(&items, |i| { slow(i); if i % 50 >= 47 { Err(i.to_string()) } else { Ok(()) } });
            assert_eq!(failing, Err("47".into()));
        }
    }
}
