//! Work on several threads with the results, and what was said on the way,
//! in the order of the work: what the actool writes and prints doesn't
//! depend on how the threads ran.

use std::cell::RefCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

thread_local! {
    static SAID: RefCell<Vec<String>> = RefCell::default();
    static HELD: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

/// Whether this is one of `map`'s workers, whose thread locals aren't the
/// main thread's.
pub fn worker() -> bool {
    HELD.with(|h| h.borrow().is_some())
}

/// Keeps a line for `said`, a worker's once its turn comes.
pub fn say(line: String) {
    HELD.with(|h| match h.borrow_mut().as_mut() {
        Some(held) => held.push(line),
        None => SAID.with(|s| s.borrow_mut().push(line)),
    })
}

/// What was said, each line once (image sets are read twice where an app icon
/// packs with them): to be printed once it is known whose output it is about.
pub fn said() -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let lines = SAID.with(|s| std::mem::take(&mut *s.borrow_mut()));
    lines.into_iter().filter(|l| seen.insert(l.clone())).collect()
}

/// At most this many at once: each may hold bitmaps of tens of megabytes.
const MOST: usize = 4;

/// `f` of each item, in the items' order, but for those it fails for, whose
/// errors go to `errors` in that order.
pub fn map<T: Sync, R: Send>(items: &[T], errors: &mut Vec<String>, f: impl Fn(&T) -> Result<R, String> + Sync) -> Vec<R> {
    let mut keep = |result: Result<R, String>| result.map_err(|e| errors.push(e)).ok();
    let count = std::thread::available_parallelism().map_or(1, |n| n.get()).min(MOST).min(items.len());
    if count < 2 {
        return items.iter().filter_map(|i| keep(f(i))).collect();
    }
    type Done<R> = Mutex<Option<(Vec<String>, Result<R, String>)>>;
    let done: Vec<Done<R>> = items.iter().map(|_| Mutex::new(None)).collect();
    let next = AtomicUsize::new(0);
    std::thread::scope(|s| {
        for _ in 0..count {
            // Drawing recurses into groups, as on the main thread's stack.
            let worker = std::thread::Builder::new().stack_size(16 << 20);
            let run = || {
                while let Some((i, item)) = Some(next.fetch_add(1, Ordering::Relaxed)).and_then(|i| Some((i, items.get(i)?))) {
                    HELD.with(|h| *h.borrow_mut() = Some(Vec::new()));
                    let result = f(item);
                    let said = HELD.with(|h| h.borrow_mut().take()).unwrap_or_default();
                    *done[i].lock().unwrap() = Some((said, result));
                }
            };
            worker.spawn_scoped(s, run).expect("a thread");
        }
    });
    let mut out = Vec::with_capacity(items.len());
    for d in done {
        let (said, result) = d.into_inner().unwrap().expect("every item is taken");
        said.into_iter().for_each(say);
        out.extend(keep(result));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_order_with_every_error() {
        let items: Vec<u64> = (0..200).collect();
        let slow = |i: &u64| std::thread::sleep(std::time::Duration::from_micros((200 - i) * 5));
        let mut errors = Vec::new();
        assert_eq!(map(&items, &mut errors, |i| { slow(i); Ok(i * 2) }), items.iter().map(|i| i * 2).collect::<Vec<_>>());
        assert!(!worker());
        assert_eq!(map(&items, &mut errors, |_| Ok(worker())), vec![std::thread::available_parallelism().map_or(1, |n| n.get()) > 1; 200]);
        for _ in 0..20 {
            errors.clear();
            let failing = map(&items, &mut errors, |i| { slow(i); if i % 50 == 47 { Err(i.to_string()) } else { Ok(*i) } });
            assert_eq!(errors, ["47", "97", "147", "197"]);
            assert_eq!(failing, items.iter().copied().filter(|i| i % 50 != 47).collect::<Vec<_>>());
        }
        assert_eq!(said(), [""; 0]);
        map(&[2, 1, 2, 3], &mut errors, |i| { say(i.to_string()); Ok(()) });
        assert_eq!((said(), said()), (vec!["2".into(), "1".into(), "3".into()], vec![]));
        errors.clear();
        assert_eq!((map(&items[..1], &mut errors, |i| Err::<(), _>(i.to_string())), errors), (vec![], vec!["0".to_string()]));
    }
}
