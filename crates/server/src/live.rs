//! word0's live-session types, specialised from the shared [`zero_live`] crate
//! (forkable-co/0-libs) over word0's document context plus its write-behind
//! bookkeeping.
//!
//! [`zero_live::LiveStore`] owns the warm per-`(tenant, document)` session cache
//! and the eviction primitives; word0 keeps the engine context ([`DocCtx`]) and
//! the debounced write-behind state ([`FlushCtl`]) together in [`LiveDoc`] — its
//! session context — and layers flush-before-evict on
//! [`zero_live::LiveStore::idle`] (see [`crate::routes::live`]).
//!
//! This was word0's own `live.rs` until the model was lifted to `0-libs`
//! (forkable-co/0-libs#20) so word0 and grid0 converge instead of forking.

use std::ops::Deref;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

use crate::commands::DocCtx;

/// The live session context for a document: the warm engine [`DocCtx`] plus the
/// write-behind bookkeeping tracking how far Postgres has caught up.
///
/// Derefs to [`DocCtx`], so engine calls on a session (`handle.ctx.snapshot()`,
/// …) read exactly as before the lift — the wrapper is transparent for reads.
pub struct LiveDoc {
    /// The warm engine context: the parsed document, caret and selection.
    pub doc: DocCtx,
    /// Write-behind flush bookkeeping.
    pub flush: FlushCtl,
}

impl LiveDoc {
    /// A fresh live context for `doc`, its write-behind state synced to the
    /// `version` it was loaded at (nothing to flush yet).
    pub fn new(doc: DocCtx, version: i64) -> Self {
        Self {
            doc,
            flush: FlushCtl {
                persisted: AtomicI64::new(version),
                generation: AtomicU64::new(0),
                lock: tokio::sync::Mutex::new(()),
            },
        }
    }
}

impl Deref for LiveDoc {
    type Target = DocCtx;
    fn deref(&self) -> &DocCtx {
        &self.doc
    }
}

/// Write-behind flush bookkeeping for a live session.
///
/// Mutations bump [`Handle::version`] and schedule a debounced flush that persists
/// the document up to that version. `persisted` is the version last written to
/// Postgres; the session is dirty while `version > persisted`. `generation`
/// coalesces a burst of edits — each mutation bumps it and only the latest
/// scheduled flush (whose `generation` still matches) runs. `lock` serializes
/// flushes so two never race the stored-version guard and read a false conflict.
pub struct FlushCtl {
    pub persisted: AtomicI64,
    pub generation: AtomicU64,
    pub lock: tokio::sync::Mutex<()>,
}

/// A live session handle for a word0 document: the warm [`LiveDoc`] and its
/// in-memory, client-facing version. The key is `(tenant_id, document_id)`; its
/// `tenant_id` keeps a session from ever crossing a tenant boundary.
pub type Handle = zero_live::Handle<LiveDoc>;

/// Warm per-`(tenant, document)` editing sessions.
///
/// word0 persists **behind** the write, so a live session can hold edits not yet
/// saved; it therefore evicts via [`zero_live::LiveStore::idle`] + flush +
/// `remove` (see [`crate::routes::live::flush_and_evict_idle`]), never the bare
/// `sweep` (which would drop unsaved edits).
pub type LiveStore = zero_live::LiveStore<LiveDoc>;

/// Per-`(tenant, document)` live patch channels: on a write the new version is
/// published here and every watcher of that document (the `…/session/events` SSE
/// stream) re-opens to refresh its text and page images. Specialised from the
/// shared [`zero_live`] broadcast; the subscription key is `(tenant_id,
/// document_id)`, so a patch never crosses a tenant boundary.
pub type LiveChannels = zero_live::LiveChannels<Patch>;

/// A patch broadcast to every client watching a document: the authoritative
/// `version` the document reached after a write. The first cut carries only the
/// version — a watcher re-reads off the warm session (text, counts, and page
/// images, which are keyed by content fingerprint) rather than receiving the
/// changed region inline; a later slice can attach the changed region once the
/// engine surfaces it.
#[derive(Clone, Copy, Debug)]
pub struct Patch {
    /// The document version the write reached. This is the in-memory version the
    /// client sees at once; write-behind persists it to Postgres shortly after.
    pub version: i64,
}

/// `dirty` for a live handle: whether the in-memory document is ahead of what
/// Postgres holds (so a read of the stored bytes must flush first).
pub trait LiveHandleExt {
    fn dirty(&self) -> bool;
}

impl LiveHandleExt for Handle {
    fn dirty(&self) -> bool {
        self.version.load(Ordering::SeqCst) > self.ctx.flush.persisted.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wordcraft_doc::Document;
    use zero_live::Key;

    fn key() -> Key {
        (uuid::Uuid::new_v4(), uuid::Uuid::new_v4())
    }

    #[test]
    fn dirty_tracks_in_memory_version_against_persisted() {
        let store: LiveStore = LiveStore::new();
        let handle = store.get_or_insert(key(), LiveDoc::new(DocCtx::new(Document::new()), 1), 1);
        // Loaded in sync: version == persisted.
        assert!(!handle.dirty());
        // A mutation bumps the in-memory version ahead of what's persisted.
        handle.version.fetch_add(1, Ordering::SeqCst);
        assert!(handle.dirty());
        // The flush catches `persisted` up.
        handle.ctx.flush.persisted.store(2, Ordering::SeqCst);
        assert!(!handle.dirty());
    }

    #[test]
    fn livedoc_derefs_to_the_engine_context() {
        // The wrapper is transparent for reads: an engine method resolves through
        // the Deref to `DocCtx`.
        let ld = LiveDoc::new(DocCtx::new(Document::new()), 1);
        let _as_docctx: &DocCtx = &ld;
    }
}
