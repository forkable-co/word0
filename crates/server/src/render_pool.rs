//! A bounded executor for CPU-bound page rendering.
//!
//! Rendering a page to PNG is ~100 ms of pure CPU (raster + encode). Two problems
//! follow if a render runs inline on the async runtime:
//!
//! 1. It blocks a Tokio worker thread for that whole time. With the default
//!    worker-per-core runtime, a handful of concurrent renders can occupy every
//!    worker and stall *all* other request handling — including the latency-
//!    sensitive editing path (command dispatch, caret moves) — even though those
//!    do little work.
//! 2. Nothing bounds how many renders run at once, so a reflow burst (an edit that
//!    reshapes every page below the caret, times many concurrent editors on a
//!    shared instance) oversubscribes the CPU: every core thrashing on renders
//!    makes each one slower and leaves no headroom for anything else.
//!
//! This pool addresses both: every render runs on Tokio's blocking pool (never an
//! async worker), and a semaphore bounds how many run concurrently. Excess callers
//! await a permit — the work queues instead of piling onto the CPU, so the
//! instance degrades gracefully (higher render latency under load) rather than
//! falling over. The render cache (`render_cache`) means a page is usually
//! rendered once, so this pool is entered only on a cache miss.

use std::sync::Arc;

use tokio::sync::Semaphore;

/// A render could not be run to completion — its blocking task panicked or was
/// cancelled, or the pool's semaphore was closed. Mapped to a 500 at the edge.
#[derive(Debug)]
pub struct RenderPoolError;

impl std::fmt::Display for RenderPoolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("render task did not run to completion")
    }
}

impl std::error::Error for RenderPoolError {}

/// A bounded executor for CPU-bound renders. Cloning shares one semaphore, so all
/// clones draw from the same concurrency budget.
#[derive(Clone)]
pub struct RenderPool {
    permits: Arc<Semaphore>,
}

impl RenderPool {
    /// A pool allowing `max_concurrent` renders at once (clamped to at least 1).
    pub fn new(max_concurrent: usize) -> Self {
        Self {
            permits: Arc::new(Semaphore::new(max_concurrent.max(1))),
        }
    }

    /// Run `f` under the pool's concurrency bound. Awaits a permit first (so a
    /// burst queues rather than oversubscribing the CPU), then runs `f` on a
    /// blocking thread (so it never stalls an async worker). The permit is held
    /// until `f` finishes and is released even if `f` panics.
    pub async fn run<F, T>(&self, f: F) -> Result<T, RenderPoolError>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        // `acquire_owned` errors only if the semaphore is closed; this pool never
        // closes it, so that branch is unreachable in practice. Map it to a pool
        // error rather than unwrap (house rule: no panics in shipped paths).
        let _permit = self
            .permits
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| RenderPoolError)?;
        tokio::task::spawn_blocking(f)
            .await
            .map_err(|_| RenderPoolError)
    }

    #[cfg(test)]
    pub fn available_permits(&self) -> usize {
        self.permits.available_permits()
    }
}

/// The number of concurrent renders to allow: `RENDER_POOL_CONCURRENCY` if set and
/// parseable, otherwise one less than the available parallelism — leaving a core
/// of headroom for the async runtime and the latency-sensitive editing path —
/// floored at 1.
pub fn default_concurrency() -> usize {
    if let Some(n) = std::env::var("RENDER_POOL_CONCURRENCY")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
    {
        return n.max(1);
    }
    std::thread::available_parallelism()
        .map(|n| n.get().saturating_sub(1))
        .unwrap_or(1)
        .max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[tokio::test]
    async fn runs_the_closure_and_returns_its_value() {
        let pool = RenderPool::new(2);
        let got = pool.run(|| 2 + 3).await.expect("the closure runs");
        assert_eq!(got, 5);
        assert_eq!(pool.available_permits(), 2, "the permit is returned after");
    }

    /// With a cap of 2, no more than 2 closures may run at the same instant,
    /// however many are submitted at once. Each closure bumps a live counter,
    /// records the peak, sleeps so overlap is observable, then decrements — so the
    /// peak is the most that ever ran concurrently.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn bounds_concurrency_to_the_cap() {
        let pool = RenderPool::new(2);
        let live = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let mut handles = Vec::new();
        for _ in 0..8 {
            let pool = pool.clone();
            let live = live.clone();
            let peak = peak.clone();
            handles.push(tokio::spawn(async move {
                pool.run(move || {
                    let now = live.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(now, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_millis(20));
                    live.fetch_sub(1, Ordering::SeqCst);
                })
                .await
                .expect("the closure runs");
            }));
        }
        for h in handles {
            h.await.expect("task joins");
        }
        assert!(
            peak.load(Ordering::SeqCst) <= 2,
            "never more than the cap ran at once (peak {})",
            peak.load(Ordering::SeqCst)
        );
        assert_eq!(live.load(Ordering::SeqCst), 0, "every render finished");
    }

    #[tokio::test]
    async fn a_panicking_render_is_an_error_not_a_crash() {
        let pool = RenderPool::new(1);
        let r: Result<(), _> = pool.run(|| panic!("boom")).await;
        assert!(r.is_err(), "a panicked render surfaces as an error");
        // The permit is released despite the panic, so the pool keeps working.
        assert_eq!(pool.available_permits(), 1, "the permit is reclaimed");
        let ok = pool.run(|| 7).await.expect("the pool still works after a panic");
        assert_eq!(ok, 7);
    }

    #[test]
    fn default_concurrency_is_at_least_one() {
        // Whatever the box reports, the pool always allows at least one render.
        assert!(default_concurrency() >= 1);
    }
}
