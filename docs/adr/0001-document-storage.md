# ADR 0001 — Document storage: local + cloud behind one `DocumentStore`

- **Status:** Proposed
- **Date:** 2026-12-21
- **Deciders:** word0 maintainers (platform-wide pieces need 0-libs / 0-authz sign-off)
- **Context tags:** storage, tenancy, authz, offline, enterprise

## Context

word0 must open/edit/save documents that live in very different places:

- **word0-managed** storage (the SaaS / self-host default we have today).
- **An org's own cloud** — SharePoint / OneDrive, Google Drive, **Nextcloud**, or
  plain object storage (S3 / Azure Blob / MinIO). Enterprises want the file to
  stay in *their* tenant for data residency, DLP and retention. (This is the
  "Microsoft Word + SharePoint" model.)
- **The user's local disk** — the WordCraft-style local-only use, and offline.

The editing experience must be identical regardless of where the bytes live.

### What exists today (confirmed in code)

- **Source of truth = Postgres.** `documents.bytes` (`bytea`) holds the file in
  its *original* format (docx/md/rtf/odt/…), with `title/format/word_count` and a
  monotonic `version` (`migrations/0002_documents.sql`, `0005_document_version.sql`).
  Rows are tenant-scoped by RLS; per-document sharing is ReBAC tuples
  (`authz.rs`), not columns.
- **Editing is a session over a store, not a file.** An in-memory WordCraft engine
  document is driven by the command stream and **write-behind flushed** to the
  store (`routes/live.rs::flush_once`: `update … where version = base returning
  version`; a guard miss means an external writer moved it, so the live session is
  dropped and the next open reloads). On the `feat/wasm-hybrid` branch the *same*
  engine also runs client-side in WASM.
- **The core is storage-agnostic and sandboxed.** The engine touches no
  filesystem; `file.*` / `ui.*` are refused (`commands.rs`); all I/O crosses a
  resource boundary as bytes-in / bytes-out through the format gateway
  (`doc_format`). Host-driven file ops (e.g. Insert ▸ Pictures) go: host picks a
  file → bytes → command.
- **Gaps:** there is **no storage abstraction** (sqlx is inlined in the routes),
  **no cloud connector**, and **no external (non-tenant) sharing**. Local files are
  only manual upload (create) / download (export).

Two properties make this tractable: the editor already separates *document bytes*
from *where they live*, and the WASM engine lets local files be edited **without**
shipping bytes to a server.

## Decision

Adopt a **three-layer model** and introduce **one new seam**, the
`DocumentStore` trait.

### Layer 1 — storage-agnostic engine core (already true; keep it)

The command layer, format gateway and session stay ignorant of the backing store.
No `file.*` in the engine; everything is bytes at the resource boundary.

### Layer 2 — a `DocumentStore` trait behind today's Postgres calls

Every persistence call in the routes (`create` insert, `flush_once` update, the
read on open, list, delete) moves behind one trait. Implementations:

| Store | Mechanism | Concurrency token | Driven |
|---|---|---|---|
| word0-managed (Postgres) | `bytea` rows (today) | `version` bigint | server |
| word0-managed (object) | S3 / Azure Blob / MinIO | `If-Match` ETag / versionId | server |
| **Nextcloud** | **WebDAV** (`GET`/`PUT`, `If-Match`) + metadata via PROPFIND | **ETag** | server |
| SharePoint / OneDrive | Microsoft Graph `driveItem` | item **ETag** | server |
| Google Drive | Drive v3 `files` | `headRevisionId` | server |
| Local (browser) | File System Access API + **WASM engine** | file mtime/handle | **client** |
| Local (desktop) | native FS (Tauri/Electron) | mtime | client |

Server-driven stores plug straight into `flush_once`: the write-behind persists
in place, and the optimistic `version` guard maps to the provider's ETag/revision
(`If-Match`). The "reopen if an external writer moved it" behaviour already
written is exactly the right default for a shared cloud file.

Local files **cannot** be server-driven (the server has no path to the user's
disk). They use the WASM engine: open a local file handle → bytes → client-side
session → save back to the handle. The server becomes optional (render parity
only). The desktop build gets native open/save like WordCraft.

### Layer 3 — a uniform resource façade

Every open document is a handle `{ provider, locator, rev }`. File ▸ Open / Save /
Save As pick the provider (This PC · word0 · SharePoint · Drive · Nextcloud). The
format gateway preserves the on-disk/in-cloud format on round-trip — already how
`flush_once` behaves ("docx keeps its exact previous path, other formats
serialise through the gateway").

### Where the code lives (0-contrib core rules 8–9)

- `DocumentStore` trait + generic adapters (**object-store, WebDAV/Nextcloud**) are
  reusable plumbing → **0-libs**, as `zero-docstore`. The Postgres-blob impl is
  also generic enough for 0-libs.
- Provider OAuth wiring and *which* providers an org connects is app/tenant policy
  → stays in word0 (an adapter crate implementing the trait's ports).

## The `DocumentStore` trait (sketch)

Not yet wired — a design sketch for the 0-libs `zero-docstore` crate. `Rev` is an
opaque token so one trait spans Postgres `version` (bigint, stringified),
WebDAV/SharePoint/Drive ETags and S3 versionIds.

```rust
use async_trait::async_trait;

/// Opaque concurrency token. Postgres encodes its bigint `version`; cloud stores
/// carry an ETag / revision id. Compared only for equality by the caller.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Rev(pub String);

/// Opaque document locator within a store: a UUID (Postgres), a drive item id
/// (Graph/Drive), or a path (WebDAV/Nextcloud). The store parses it; callers
/// treat it as a handle.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DocId(pub String);

/// Per-request store context: who is asking and the tenant/credential scope. For
/// Postgres this carries the RLS tenant; for a cloud store, the resolved OAuth
/// token / drive handle for this tenant+user. Never ambient, always scoped.
pub struct StoreCtx<'a> {
    pub tenant: uuid::Uuid,
    pub user: uuid::Uuid,
    pub cred: &'a StoreCred, // Postgres pool handle, or a provider token/session
}

pub struct StoredDoc {
    pub id: DocId,
    pub title: String,
    pub format: String,      // docx | md | rtf | odt | …  (the gateway's id)
    pub bytes: Vec<u8>,      // the file, in `format`
    pub rev: Rev,
    pub word_count: u32,
}

pub struct NewDoc<'a> {
    pub title: &'a str,
    pub format: &'a str,
    pub bytes: &'a [u8],
}

pub struct DocBody<'a> {
    pub bytes: &'a [u8],
    pub word_count: u32,
}

pub struct DocSummary {
    pub id: DocId,
    pub title: String,
    pub format: String,
    pub word_count: u32,
    pub rev: Rev,
    pub updated_at: time::OffsetDateTime,
}

/// What a store can actually do, so the UI enables affordances honestly
/// (honest-state rule) rather than offering a button that will fail.
pub struct StoreCaps {
    pub versioned: bool,        // real optimistic-concurrency token
    pub lockable: bool,         // check-out / lock (SharePoint)
    pub native_share_links: bool, // provider issues external links (Nextcloud OCS)
    pub max_bytes: Option<u64>,
}

#[derive(Debug)]
pub enum StoreError {
    /// The stored revision moved since `expected`; `current` is the live rev.
    Conflict { current: Rev },
    NotFound,
    TooLarge { limit: u64 },
    /// Provider-specific (Graph 423 locked, 429 throttled, auth expired, …).
    Backend(anyhow::Error),
}

/// A backing store for document bytes. The editor never knows which one it talks
/// to: it opens by `DocId`, edits in the engine, and writes bytes back with the
/// `Rev` it read. Byte parsing/serialising is the format gateway's job, above
/// this trait — a store only moves opaque bytes + a concurrency token.
#[async_trait]
pub trait DocumentStore: Send + Sync {
    async fn read(&self, ctx: &StoreCtx<'_>, id: &DocId)
        -> Result<Option<StoredDoc>, StoreError>;

    async fn create(&self, ctx: &StoreCtx<'_>, new: NewDoc<'_>)
        -> Result<DocSummary, StoreError>;

    /// Write iff the stored rev still equals `expected`, else
    /// `Err(Conflict { current })`. Returns the new rev. This is the call
    /// `flush_once` makes; the conflict path drives "drop live session, reopen".
    async fn write(&self, ctx: &StoreCtx<'_>, id: &DocId, body: DocBody<'_>, expected: &Rev)
        -> Result<Rev, StoreError>;

    async fn list(&self, ctx: &StoreCtx<'_>, after: Option<&DocId>, limit: u32)
        -> Result<Vec<DocSummary>, StoreError>;

    async fn delete(&self, ctx: &StoreCtx<'_>, id: &DocId) -> Result<(), StoreError>;

    fn caps(&self) -> StoreCaps;
}
```

### Postgres impl (sketch, from today's queries)

```rust
pub struct PgStore { pool: sqlx::PgPool }

#[async_trait]
impl DocumentStore for PgStore {
    async fn read(&self, ctx: &StoreCtx<'_>, id: &DocId)
        -> Result<Option<StoredDoc>, StoreError> {
        let mut tx = zero_tenant::begin_tenant(&self.pool, ctx.tenant).await
            .map_err(|e| StoreError::Backend(e.into()))?;
        let row = sqlx::query(
            "select title, format, word_count, version, bytes \
               from documents where id = $1")
            .bind(uuid(id)?)
            .fetch_optional(&mut *tx).await
            .map_err(|e| StoreError::Backend(e.into()))?;
        Ok(row.map(|r| StoredDoc {
            id: id.clone(),
            title: r.get("title"),
            format: r.get("format"),
            word_count: r.get::<i32, _>("word_count") as u32,
            rev: Rev(r.get::<i64, _>("version").to_string()),
            bytes: r.get("bytes"),
        }))
    }

    async fn write(&self, ctx: &StoreCtx<'_>, id: &DocId, body: DocBody<'_>, expected: &Rev)
        -> Result<Rev, StoreError> {
        let base: i64 = expected.0.parse().map_err(|_| StoreError::NotFound)?;
        let mut tx = zero_tenant::begin_tenant(&self.pool, ctx.tenant).await
            .map_err(|e| StoreError::Backend(e.into()))?;
        // Monotonic bump; `where version = base` is the optimistic guard.
        let next: Option<i64> = sqlx::query_scalar(
            "update documents set bytes = $1, byte_len = $2, word_count = $3, \
             version = version + 1, updated_at = now() \
             where id = $4 and version = $5 returning version")
            .bind(body.bytes).bind(body.bytes.len() as i32)
            .bind(body.word_count as i32).bind(uuid(id)?).bind(base)
            .fetch_optional(&mut *tx).await
            .map_err(|e| StoreError::Backend(e.into()))?;
        tx.commit().await.map_err(|e| StoreError::Backend(e.into()))?;
        match next {
            Some(v) => Ok(Rev(v.to_string())),
            None => {
                // Re-read to report the live rev (drives the reopen path).
                let cur = self.read(ctx, id).await?.ok_or(StoreError::NotFound)?;
                Err(StoreError::Conflict { current: cur.rev })
            }
        }
    }
    // create / list / delete mirror routes/documents.rs; caps = { versioned: true,
    // lockable: false, native_share_links: false, max_bytes: Some(32 MiB) }.
}
```

A WebDAV/Nextcloud impl is the same shape: `read` = `GET` + PROPFIND for the
ETag; `write` = `PUT` with `If-Match: <etag>` (a `412 Precondition Failed` →
`Conflict`); `list` = PROPFIND on the folder. SharePoint/Drive swap WebDAV for
Graph/Drive calls and ETag/`headRevisionId`.

## External sharing — the bigger authz question (own workstream)

> *This is flagged as a 0-authz change, not a word0-local one.*

**Today:** sharing is **in-tenant ReBAC only** — `viewer`/`editor`/`owner` tuples
over `document`/`folder`, evaluated by `zero_authz::Engine`, RLS-scoped to the
tenant (`authz.rs`). There is **no principal for a non-tenant user**, so "share
with an external person by email" has nowhere to attach a grant, and the RLS
transaction would refuse to read the row for them anyway.

**What external share needs:**

1. **A capability (share-link) principal** distinct from a tenant user: a bearer
   token that grants `(object, permission)` with
   - **expiry** (time-limited),
   - optional **password** (argon2-hashed; verified with the lockout store),
   - optional **email binding** (recipient must verify that address — deferred
     verification, so it leaks nothing about who else has access),
   - **max uses** and **revocation**,
   - least privilege (a `view` link must not expose `edit`).
2. **A narrow RLS bootstrap** for the bearer: like the documented `app.user_id`
   escape hatch, a dedicated `app.share_token` context whose policy reads **only**
   the one shared object — fail-closed, audited, never a blanket cross-tenant open.
3. **Anti-abuse:** per-link lockout on password attempts (reuse
   `zero_auth::lockout`), rate limiting, no enumeration (a bad/expired token and a
   wrong password are indistinguishable), and an audit trail of link use.

**Why it belongs in the shared crate:** capability links are generic across the
0-suite (care0 shares a patient-held record the same way — grant a reader,
time-box, revoke). The token model, password/expiry/email-binding, revocation and
the RLS bootstrap pattern are reusable plumbing → **`zero-authz`** (with
`zero-auth` for the password/lockout parts). word0 keeps only its policy (which
permissions a link may carry, default expiry). This should be its **own ADR + PR
in 0-contrib/0-libs**, consumed by word0 behind a rev bump.

**Nextcloud synergy / shortcut:** when the backing store *is* Nextcloud, it already
issues **public share links with password + expiry** via the OCS Share API
(`caps.native_share_links = true`). We *could* delegate external sharing to the
provider there. But external sharing must also work on the Postgres/object store,
so the capability-link layer in `zero-authz` is the provider-agnostic answer;
Nextcloud's native links are an optional optimization, not the design.

## Concurrency & multi-user

- **Single-writer + revision guard** is the v1 everywhere and already works
  (`flush_once` + "reopen if moved", mapped to `If-Match`). For SharePoint, add
  explicit check-out/lock (`caps.lockable`).
- **Live co-editing** (the command stream, multiple editors) stays on the
  **word0-managed store**, where word0 owns the ordering. Co-editing a
  provider-locked SharePoint file is out of scope for v1 — don't promise it.
- **Local = single user.** A local file that others also co-edit is not offered.

## Consequences

**Positive**
- The editor is unchanged across local/cloud; one seam (`DocumentStore`) does it.
- Enterprises keep files in their own tenant (SharePoint/Drive/Nextcloud) →
  compliance-friendly, no migration. No-lock-in rule satisfied (open formats +
  pluggable store).
- The WASM branch gives real local/offline editing for free.

**Negative / risks**
- Provider plumbing is real work: Graph check-out/locking, large-file upload
  sessions, 429 throttling, token refresh, ETag quirks.
- External sharing is a cross-cutting authz change gated on 0-authz.
- Mapping the HTTP protocol's `expected_version: i64` to an opaque `Rev` string is
  a (small) breaking change to the live/commands routes + OpenAPI client.

## First steps (incremental, each its own PR)

1. Introduce `DocumentStore` (0-libs `zero-docstore`) + `PgStore`; route all
   persistence through it. No behaviour change — pure refactor (own PR, per the
   refactor rule).
2. Generalise `version` → opaque `Rev` at the HTTP boundary.
3. Add the **object-store** adapter (self-host without Postgres-as-blob).
4. Add the **WebDAV/Nextcloud** adapter (first "org cloud"; simplest ETag model).
5. Wire **local files** via File System Access + the WASM engine.
6. SharePoint/OneDrive + Google Drive adapters (OAuth, Graph/Drive).
7. External share links — **separate 0-authz ADR + PR**, then consume here.
