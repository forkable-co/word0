//! In-memory store of live, per-document editing sessions.
//!
//! The stateless command path (`routes::commands`) parses a fresh engine
//! `Session` per request, so the caret resets to the document start every call —
//! fine for one-shot edits, useless for interactive editing where caret and
//! selection must persist (the formatting commands act on them). This store keeps
//! one `DocCtx` (a `Mutex<Session>`) alive per `(tenant, document)` so caret,
//! selection and multi-step edits compound across requests.
//!
//! Each slot tracks the document `version` it is synced to; a write saves the
//! re-serialized `.docx` to Postgres guarded by that version (optimistic
//! concurrency), and bumps it. Save-on-write means an evicted slot never loses
//! data. Idle slots are swept so memory doesn't grow without bound.

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use uuid::Uuid;

use crate::commands::DocCtx;

/// A live session: the shared engine context, its in-memory version, and its
/// write-behind bookkeeping.
#[derive(Clone)]
pub struct Handle {
    pub ctx: Arc<DocCtx>,
    /// The in-memory, client-facing document version. Bumped immediately on every
    /// mutation so the client re-reads page fingerprints at once; the stored
    /// `documents.version` catches up via the debounced write-behind flush, which
    /// is why this is no longer the DB version directly.
    pub version: Arc<AtomicI64>,
    /// Write-behind state (see `routes::live`).
    pub flush: Arc<FlushCtl>,
}

/// Write-behind flush bookkeeping for a live session.
///
/// Mutations bump `Handle::version` and schedule a debounced flush that persists
/// the document up to that version. `persisted` is the version last written to
/// Postgres; the session is dirty while `version > persisted`. `gen` coalesces a
/// burst of edits — each mutation bumps it and only the latest scheduled flush
/// (whose `gen` still matches) runs. `lock` serializes flushes so two never race
/// the stored-version guard and read a false conflict.
pub struct FlushCtl {
    pub persisted: AtomicI64,
    pub generation: AtomicU64,
    pub lock: tokio::sync::Mutex<()>,
}

impl Handle {
    /// Whether the in-memory document is ahead of what Postgres holds.
    pub fn dirty(&self) -> bool {
        self.version.load(Ordering::SeqCst) > self.flush.persisted.load(Ordering::SeqCst)
    }
}

struct Slot {
    handle: Handle,
    last: Instant,
}

/// Key for a live session: one per document within a tenant.
pub type Key = (Uuid, Uuid);

/// A concurrent map of live sessions. Cloneable (shares one inner map).
#[derive(Clone, Default)]
pub struct LiveStore {
    inner: Arc<Mutex<HashMap<Key, Slot>>>,
}

impl LiveStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// The live handle for `key`, if one exists, marking it freshly used.
    pub fn get(&self, key: Key) -> Option<Handle> {
        let mut map = self.lock();
        map.get_mut(&key).map(|s| {
            s.last = Instant::now();
            s.handle.clone()
        })
    }

    /// Get the existing handle, or insert one built from `ctx`/`version`. The
    /// closures run only when a slot must be created, and a concurrent insert that
    /// won the race is preferred (the just-built one is dropped), so a document
    /// never has two live sessions.
    pub fn get_or_insert(&self, key: Key, ctx: DocCtx, version: i64) -> Handle {
        let mut map = self.lock();
        let slot = map.entry(key).or_insert_with(|| Slot {
            handle: Handle {
                ctx: Arc::new(ctx),
                version: Arc::new(AtomicI64::new(version)),
                flush: Arc::new(FlushCtl {
                    persisted: AtomicI64::new(version),
                    generation: AtomicU64::new(0),
                    lock: tokio::sync::Mutex::new(()),
                }),
            },
            last: Instant::now(),
        });
        slot.last = Instant::now();
        slot.handle.clone()
    }

    /// Drop a live session (e.g. on close, or after a write conflict forces a
    /// reload). Absent keys are ignored.
    pub fn remove(&self, key: Key) {
        self.lock().remove(&key);
    }

    /// Handles for sessions idle for at least `ttl`, without removing them. The
    /// caller (the sweeper) flushes each — write-behind means a session may hold
    /// unsaved edits — and then removes it, so eviction stays lossless.
    pub fn idle(&self, ttl: Duration) -> Vec<(Key, Handle)> {
        let map = self.lock();
        map.iter()
            .filter(|(_, s)| s.last.elapsed() >= ttl)
            .map(|(k, s)| (*k, s.handle.clone()))
            .collect()
    }

    /// Number of live sessions (test-only introspection).
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Key, Slot>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;
    use wordcraft_doc::Document;

    fn key() -> Key {
        (Uuid::new_v4(), Uuid::new_v4())
    }

    #[test]
    fn get_or_insert_is_idempotent_per_key() {
        let store = LiveStore::new();
        let k = key();
        let a = store.get_or_insert(k, DocCtx::new(Document::new()), 1);
        // A second get_or_insert for the same key returns the SAME session, not a
        // new one built from the passed ctx — so two editors share one caret.
        let b = store.get_or_insert(k, DocCtx::new(Document::new()), 99);
        assert!(
            Arc::ptr_eq(&a.ctx, &b.ctx),
            "same document → same live session"
        );
        assert_eq!(
            b.version.load(Ordering::SeqCst),
            1,
            "kept the first version"
        );
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn idle_lists_long_idle_sessions_without_removing() {
        // The sweeper lists idle sessions, flushes each (write-behind), then
        // removes them — so `idle` must report without evicting.
        let store = LiveStore::new();
        store.get_or_insert(key(), DocCtx::new(Document::new()), 1);
        // Nothing is idle past an hour yet.
        assert!(store.idle(Duration::from_secs(3600)).is_empty());
        // Everything is idle past zero; listing them does not remove them.
        assert_eq!(store.idle(Duration::from_secs(0)).len(), 1);
        assert_eq!(store.len(), 1, "idle() lists without evicting");
    }

    #[test]
    fn handle_is_dirty_until_flushed_up_to_the_current_version() {
        // Write-behind bookkeeping: an in-memory edit bumps `version` past
        // `persisted`, marking the session dirty; recording the flushed version in
        // `persisted` clears it. This is what the debounced flush and the
        // flush-before-read paths rely on.
        let store = LiveStore::new();
        let h = store.get_or_insert(key(), DocCtx::new(Document::new()), 5);
        assert!(!h.dirty(), "a freshly loaded session matches the stored version");
        h.version.fetch_add(1, Ordering::SeqCst);
        assert!(h.dirty(), "an in-memory edit is dirty until flushed");
        h.flush
            .persisted
            .store(h.version.load(Ordering::SeqCst), Ordering::SeqCst);
        assert!(!h.dirty(), "recording the flushed version clears dirty");
    }
}
