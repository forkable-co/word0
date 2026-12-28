//! Pluggable document backing store (ADR 0001).
//!
//! The editor operates on document *bytes* through this trait, never on a
//! concrete store. Today the only implementation is [`pg::PgStore`] — the
//! Postgres `bytea` rows that have always held documents — but the trait is the
//! seam that cloud and local stores will implement: object storage
//! (S3/Azure/MinIO), SharePoint/OneDrive (Graph), Google Drive, Nextcloud
//! (WebDAV), or a local file handed in by the client.
//!
//! **This is the first slice of the refactor (ADR 0001, step 1):** it introduces
//! the trait + the Postgres impl and routes every standalone **read** through it
//! — `read` (bytes) for the session seed (`get_raw`), download, PDF, compare and
//! page layout; `head`/`list` for the metadata endpoints — with no behaviour
//! change. A routed read commits its authz transaction *before* calling the store
//! (so the two never hold a pool connection at once).
//!
//! `write` is used by the live-session **write-behind flush** (the primary write
//! path), which runs standalone (its own tenant transaction), so routing it has no
//! transaction entanglement. `write` is guarded + supplies the version to store
//! because the engine owns it on the live path (see [`DocBody::version`]).
//!
//! Deliberately **not** moved yet, because each is entangled with a decision a
//! later step makes:
//!   - the **stateless command** read + write — both sit in one read-modify-write
//!     transaction (so the read can't move to its own-tx store call without
//!     weakening the guard), and that path *increments* the version where the live
//!     path *sets* it; reconciling the two is the version-model unification (step
//!     2, "generalise `version` → opaque `Rev`");
//!   - the live-session **open read** (`ensure_handle`) — it runs inside request
//!     transactions that also do other work, so moving it needs those restructured
//!     to avoid holding two pool connections; it moves with the version work;
//!   - `create` / `compare_upload` — they write the document and its authz
//!     owner-tuple in one transaction a store can't share (a cloud store has
//!     none), so the create flow is designed with the first cloud store.
//!
//! The trait grows `create`/`delete` and moves to 0-libs (`zero-docstore`) as
//! those land. `version` is an `i64` while Postgres is the only store; it becomes
//! an opaque `Rev` in step 2 so a cloud store can carry an ETag instead.

pub mod pg;

use async_trait::async_trait;
use uuid::Uuid;

use crate::error::Result;

/// A document's stored bytes plus the metadata byte consumers need.
pub struct StoredDoc {
    pub title: String,
    /// The gateway format id the bytes are in (`docx`, `md`, …).
    pub format: String,
    pub bytes: Vec<u8>,
    /// Optimistic-concurrency version. Becomes an opaque `Rev` in step 2.
    pub version: i64,
    /// The file0 document this was opened from (content-plane origin), or `None`
    /// for a document created or uploaded directly in word0. Lets the save path
    /// write back to file0 — see `crate::file0`.
    pub file0_id: Option<Uuid>,
}

/// New bytes to persist for a document, plus the metadata stored alongside them.
pub struct DocBody<'a> {
    pub bytes: &'a [u8],
    pub word_count: i32,
    /// The version to store. On the live path the engine owns the version (it is
    /// the command count), so the caller supplies it rather than the store
    /// incrementing — see the module note. Becomes caller-opaque when `version`
    /// generalises to `Rev` and a cloud store assigns its own (ETag).
    pub version: i64,
}

/// Outcome of a guarded [`DocumentStore::write`].
pub enum Written {
    /// Persisted; the new stored version.
    Ok(i64),
    /// The stored version no longer matched `expected` — another writer moved it
    /// first. Not an error: the caller resyncs (the live session drops and
    /// reopens; a stateless write returns 409).
    Conflict,
}

/// One document's metadata, without its bytes (for list/metadata endpoints).
pub struct DocSummary {
    pub id: Uuid,
    pub title: String,
    pub format: String,
    pub byte_len: i32,
    pub word_count: i32,
    /// `created_at` rendered as text (`YYYY-MM-DD HH:MM:SS…`), as the API returns it.
    pub created_at: String,
    pub version: i64,
    /// The file0 document this was opened from (content-plane origin), or `None`.
    /// The SPA shows "Save to suite" only when it is set.
    pub file0_id: Option<Uuid>,
}

/// A backing store for document bytes, addressed by tenant + document id. The
/// editor never knows which store it is talking to.
///
/// Authorization (can this user view it?) is the caller's responsibility, above
/// the store; the store enforces only tenant isolation.
#[async_trait]
pub trait DocumentStore: Send + Sync {
    /// The document's bytes + metadata, or `None` if it does not exist in the
    /// caller's tenant.
    async fn read(&self, tenant: Uuid, id: Uuid) -> Result<Option<StoredDoc>>;

    /// One document's metadata (no bytes), or `None` if it does not exist in the
    /// caller's tenant.
    async fn head(&self, tenant: Uuid, id: Uuid) -> Result<Option<DocSummary>>;

    /// Every document in the tenant, newest first (RLS-scoped). Per-document
    /// authorization filtering is the caller's job.
    async fn list(&self, tenant: Uuid) -> Result<Vec<DocSummary>>;

    /// Persist new bytes for a document iff its stored version still equals
    /// `expected`; returns [`Written::Conflict`] (not an error) when another
    /// writer has moved it. The caller authorizes the write above the store.
    async fn write(
        &self,
        tenant: Uuid,
        id: Uuid,
        body: DocBody<'_>,
        expected: i64,
    ) -> Result<Written>;
}
