//! Runs many rides side by side.

use std::sync::atomic::{AtomicUsize, Ordering};

/// Runs jobs on `THREADS` threads, or on half of the processors, and keeps their order.
pub fn share<J: Sync, R: Send>(jobs: &[J], run: impl Fn(&J) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let threads = std::env::var("THREADS").ok();
    let half = || std::thread::available_parallelism().map_or(4, |n| n.get().div_ceil(2));
    let threads = threads.and_then(|t| t.parse().ok()).unwrap_or_else(half);
    let mut done: Vec<(usize, R)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(job) = jobs.get(i) else { return mine };
                        mine.push((i, run(job)));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().expect("a run"))
            .collect()
    });
    done.sort_by_key(|d| d.0);
    done.into_iter().map(|d| d.1).collect()
}
