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
use std::sync::atomic::AtomicI64;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use uuid::Uuid;

use crate::commands::DocCtx;

/// A live session: the shared engine context and the DB version it is synced to.
#[derive(Clone)]
pub struct Handle {
    pub ctx: Arc<DocCtx>,
    /// The `documents.version` this in-memory document was last saved at.
    pub version: Arc<AtomicI64>,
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

    /// Evict sessions idle for at least `ttl`. Writes already persist, so eviction
    /// is lossless. Returns how many were removed.
    pub fn sweep(&self, ttl: Duration) -> usize {
        let mut map = self.lock();
        let before = map.len();
        map.retain(|_, s| s.last.elapsed() < ttl);
        before - map.len()
    }

    /// Number of live sessions (test-only introspection).
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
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
    fn sweep_evicts_only_idle_sessions() {
        let store = LiveStore::new();
        store.get_or_insert(key(), DocCtx::new(Document::new()), 1);
        // Nothing is idle past an hour yet.
        assert_eq!(store.sweep(Duration::from_secs(3600)), 0);
        assert_eq!(store.len(), 1);
        // Everything is idle past zero.
        assert_eq!(store.sweep(Duration::from_secs(0)), 1);
        assert!(store.is_empty());
    }
}
