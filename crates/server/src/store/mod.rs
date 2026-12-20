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
//! (so the two never hold a pool connection at once). Deliberately **not** moved
//! yet, because each is entangled with a decision a later step makes:
//!   - the live-session open read + flush + the stateless command write — the two
//!     writers disagree on who owns the version (the engine *sets* it; the
//!     stateless path *increments* it), and the open read seeds the version into
//!     the live session, so the whole session unit moves together with the
//!     version-model unification (step 2, "generalise `version` → opaque `Rev`");
//!   - `create` / `compare_upload` — they write the document and its authz
//!     owner-tuple in one transaction, and a store can't share that tx (a cloud
//!     store has none), so the create flow is designed with the first cloud store;
//!   - the stateless command *read* — it is part of that read-modify-write
//!     transaction, so it stays with its write.
//!
//! The trait grows `write`/`create`/`delete` and moves to 0-libs
//! (`zero-docstore`) as those land. `version` is an `i64` while Postgres is the
//! only store; it becomes an opaque `Rev` in step 2 so a cloud store can carry an
//! ETag instead.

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
}
