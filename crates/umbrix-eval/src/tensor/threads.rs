//! Splits long calculations among the processors. Each number is always calculated the same
//! way, so the result does not depend on how many threads there are.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

/// Work that pays for starting a thread, in additions and products: about 0.2 ms.
const WORTH_IT: usize = 5_000_000;
const MOST_THREADS: usize = 64;

/// 0 until somebody asks or sets it.
static THREADS: AtomicUsize = AtomicUsize::new(0);

pub fn threads() -> usize {
    if cfg!(target_family = "wasm") {
        return 1;
    }
    match THREADS.load(Ordering::Relaxed) {
        0 => {
            let n = thread::available_parallelism().map_or(1, |n| n.get());
            let n = n.min(MOST_THREADS);
            THREADS.store(n, Ordering::Relaxed);
            n
        }
        n => n,
    }
}

pub fn set_threads(n: usize) {
    THREADS.store(n.clamp(1, MOST_THREADS), Ordering::Relaxed);
}

/// Fills `out`, made of pieces of `piece` numbers. `f` receives the first piece it has to
/// fill and the place for it and the ones that follow. `work` is how long all of it takes,
/// counted in products and additions done one after another by the inner loop of `product`.
pub fn split<T: Send>(
    out: &mut [T],
    piece: usize,
    work: usize,
    f: impl Fn(usize, &mut [T]) + Sync,
) {
    let pieces = out.len().checked_div(piece).unwrap_or(0);
    let count = threads().min(work / WORTH_IT + 1).min(pieces);
    if count <= 1 {
        if !out.is_empty() {
            f(0, out);
        }
        return;
    }
    let each = pieces.div_ceil(count);
    let f = &f;
    thread::scope(|s| {
        let mut parts = out.chunks_mut(each * piece).enumerate();
        // This thread also works, on the first part.
        let first = parts.next();
        for (i, part) in parts {
            // Without more threads the work is done here, only slower.
            let place = std::sync::Mutex::new(Some(part));
            let place = std::sync::Arc::new(place);
            let theirs = std::sync::Arc::clone(&place);
            let run = move || {
                let part = theirs.lock().ok().and_then(|mut p| p.take());
                if let Some(part) = part {
                    f(i * each, part);
                }
            };
            if thread::Builder::new().spawn_scoped(s, run).is_err() {
                if let Some(part) = place.lock().ok().and_then(|mut p| p.take()) {
                    f(i * each, part);
                }
            }
        }
        if let Some((_, part)) = first {
            f(0, part);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_piece_is_filled_once() {
        for pieces in [0, 1, 3, 7, 100] {
            let mut out = vec![0usize; pieces * 5];
            split(&mut out, 5, usize::MAX / 2, |first, part| {
                for (i, piece) in part.chunks_mut(5).enumerate() {
                    piece.iter_mut().for_each(|x| *x += first + i + 1);
                }
            });
            let expected: Vec<usize> = (0..pieces * 5).map(|i| i / 5 + 1).collect();
            assert_eq!(out, expected);
        }
    }
}
