//! Client for **file0**, the suite's document service — word0 as a *client* of the
//! shared content plane (0-contrib `docs/content-plane-phasing.md`).
//!
//! When `FILE0_URL` is set, word0 can browse the caller's file0 library and **open**
//! a document into word0: it reads the document's `original` rendition from file0 and
//! stores it as a new word0 document (parsed by the engine, exactly like an upload).
//! word0 calls file0 with the end user's **own** Keycloak token (captured at `/enter`
//! and kept in the session), so file0 authorizes the read as it would in its own UI
//! (`view` on the document). This is the same client shape pdf0 uses; file0 owns the
//! document and its renditions, word0 is an editor over a copy it imports.
//!
//! `open` imports a copy: word0's editing model is its own stored document (live
//! collaborative sessions, write-behind), and the import carries the file0 document's
//! id (`file0_id`) so the copy remembers its content-plane origin. `save` then edits
//! that file0 document **in place** — it serialises word0's current bytes and writes
//! them back as a rendition onto the originating file0 document (as pdf0 writes a
//! `pdf` rendition), with provenance. file0 still owns the document and enforces
//! `edit`; word0 is an editor over the content plane.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use serde::{Deserialize, Serialize};
use tower_sessions::Session;
use uuid::Uuid;
use wordcraft_doc::StoryRef;
use zero_authz::ObjectRef;

use crate::auth::require_user;
use crate::authz;
use crate::error::{AppError, Result};
use crate::routes::AppState;

/// The source rendition word0 reads from a file0 document (its uploaded bytes).
const SOURCE: &str = "original";
/// The capability recorded as the producer of a rendition word0 writes back (its
/// lineage in file0): an edit saved from word0.
const CAPABILITY: &str = "doc.edit";
/// Session key holding the caller's raw Keycloak token, stashed at `/enter` so word0
/// can act on file0 as that user. (Shared name with the other suite clients.)
pub const S_TOKEN: &str = "id0_token";

/// A thin HTTP client for file0's content surface. Cheap to clone.
#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: String,
}

/// One document in the file0 library, as file0's `/v1/documents` lists it.
#[derive(Deserialize, Serialize, utoipa::ToSchema)]
pub struct DocumentMeta {
    pub id: Uuid,
    pub title: String,
    pub created_at: String,
}

impl Client {
    /// Build a client for the file0 base URL (e.g. `http://file0:8100`).
    pub fn new(base: String) -> Self {
        Self {
            http: reqwest::Client::new(),
            base: base.trim_end_matches('/').to_string(),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    /// The documents in the caller's file0 library they may view.
    pub async fn list_documents(&self, token: &str) -> Result<Vec<DocumentMeta>> {
        let resp = self
            .http
            .get(self.url("/v1/documents"))
            .bearer_auth(token)
            .send()
            .await
            .map_err(net)?;
        check(resp.status())?;
        resp.json().await.map_err(net)
    }

    /// A rendition's bytes (word0 reads the `original`).
    async fn read_rendition(&self, token: &str, doc: Uuid, format: &str) -> Result<Vec<u8>> {
        let resp = self
            .http
            .get(self.url(&format!("/v1/documents/{doc}/renditions/{format}")))
            .bearer_auth(token)
            .send()
            .await
            .map_err(net)?;
        check(resp.status())?;
        Ok(resp.bytes().await.map_err(net)?.to_vec())
    }

    /// A document's renditions, used to find the `original`'s id for lineage.
    async fn list_renditions(&self, token: &str, doc: Uuid) -> Result<Vec<RenditionInfo>> {
        let resp = self
            .http
            .get(self.url(&format!("/v1/documents/{doc}/renditions")))
            .bearer_auth(token)
            .send()
            .await
            .map_err(net)?;
        check(resp.status())?;
        resp.json().await.map_err(net)
    }

    /// Create or replace a rendition on a file0 document, recording its lineage
    /// (producer capability + the source rendition it derives from). Needs `edit`
    /// on the document, enforced by file0.
    async fn put_rendition(&self, token: &str, doc: Uuid, r: NewRendition<'_>) -> Result<()> {
        let mut req = self
            .http
            .put(self.url(&format!("/v1/documents/{doc}/renditions/{}", r.format)))
            .bearer_auth(token)
            .header("x-produced-by", r.produced_by)
            .header("x-content-type", r.content_type);
        if let Some(src) = r.derived_from {
            req = req.header("x-derived-from", src.to_string());
        }
        let resp = req.body(r.bytes).send().await.map_err(net)?;
        check(resp.status())?;
        Ok(())
    }

    /// Acquire (or refresh) the advisory edit lock on a document's `format`
    /// rendition, so word0 holds it live while editing in place. A `409` (another
    /// editor holds it) surfaces as `AppError::Conflict`. Needs `edit`.
    async fn acquire_lock(&self, token: &str, doc: Uuid, format: &str) -> Result<()> {
        let resp = self
            .http
            .post(self.url(&format!("/v1/documents/{doc}/locks/{format}")))
            .bearer_auth(token)
            .send()
            .await
            .map_err(net)?;
        check(resp.status())
    }

    /// Release word0's edit lock on `format` (idempotent on file0's side).
    async fn release_lock(&self, token: &str, doc: Uuid, format: &str) -> Result<()> {
        let resp = self
            .http
            .delete(self.url(&format!("/v1/documents/{doc}/locks/{format}")))
            .bearer_auth(token)
            .send()
            .await
            .map_err(net)?;
        check(resp.status())
    }
}

/// One rendition, as file0's `/renditions` endpoint lists it (word0 reads only the
/// id, to record lineage, and the format, to find the source).
#[derive(Deserialize)]
struct RenditionInfo {
    id: Uuid,
    format: String,
}

/// A rendition to write back to file0: the bytes plus the metadata file0 records.
struct NewRendition<'a> {
    /// Rendition format key (the word0 document's stored format, e.g. `docx`).
    format: &'a str,
    /// MIME type stored in the rendition's meta.
    content_type: &'a str,
    bytes: Vec<u8>,
    /// Producer capability, for lineage.
    produced_by: &'a str,
    /// Source rendition this derives from, when known.
    derived_from: Option<Uuid>,
}

/// The configured client plus the caller's token, or an error when file0 isn't
/// configured (`NotFound`) or the session carries no suite token (`Unauthorized`).
async fn ctx(state: &AppState, session: &Session) -> Result<(Arc<Client>, String)> {
    let client = state.file0.clone().ok_or(AppError::NotFound)?;
    let token: String = session
        .get(S_TOKEN)
        .await
        .ok()
        .flatten()
        .ok_or(AppError::Unauthorized)?;
    Ok((client, token))
}

/// `GET /v1/file0/documents` — the caller's file0 library, surfaced inside word0 so
/// you can open a document that lives in the content plane. Empty (a clean 200) when
/// file0 isn't configured, so the SPA simply hides the section.
pub async fn library(State(state): State<AppState>, session: Session) -> Result<Json<Vec<DocumentMeta>>> {
    let Some(client) = state.file0.clone() else {
        return Ok(Json(Vec::new()));
    };
    let token: String = match session.get(S_TOKEN).await.ok().flatten() {
        Some(t) => t,
        None => return Ok(Json(Vec::new())),
    };
    Ok(Json(client.list_documents(&token).await?))
}

/// What `open` returns: the new word0 document created from the file0 original.
#[derive(Serialize, utoipa::ToSchema)]
pub struct OpenedDocument {
    pub id: Uuid,
    pub title: String,
}

/// `POST /v1/file0/documents/{id}/open` — read a file0 document's `original`
/// rendition and store it as a NEW word0 document under the caller's tenant (the
/// caller becomes its owner), exactly as an upload would. Returns the new word0 id;
/// the SPA then opens it. A document whose original word0 can't parse (e.g. a PDF)
/// is a `400` — word0 opens word-processing formats.
pub async fn open(
    State(state): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<Json<OpenedDocument>> {
    let user = require_user(&session).await?;
    let (client, token) = ctx(&state, &session).await?;

    // Resolve the title (for the format hint and the new document's name), then read
    // the source bytes. Both go through file0 with the user's token, so file0's own
    // authz gates them.
    let title = client
        .list_documents(&token)
        .await?
        .into_iter()
        .find(|m| m.id == id)
        .map(|m| m.title)
        .ok_or(AppError::NotFound)?;
    let bytes = client.read_rendition(&token, id, SOURCE).await?;

    let format = crate::doc_format::detect_from_filename(&title)
        .unwrap_or_else(|| crate::doc_format::DEFAULT_FORMAT.to_string());
    let doc = crate::doc_format::read(&format, &bytes)
        .map_err(|_| AppError::BadRequest("file0 document is not a format word0 can open"))?;
    let text = doc.plain_text(StoryRef::Body);
    let words = text.split_whitespace().count();
    let byte_len = bytes.len();

    let mut tx = zero_tenant::begin_tenant(&state.pool, user.tenant_id).await?;
    let new_id: Uuid = sqlx::query_scalar(
        "insert into documents (tenant_id, title, format, byte_len, word_count, bytes, file0_id) \
         values ($1, $2, $3, $4, $5, $6, $7) returning id",
    )
    .bind(user.tenant_id)
    .bind(&title)
    .bind(&format)
    .bind(byte_len as i32)
    .bind(words as i32)
    .bind(bytes.as_slice())
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    authz::grant_user(
        &mut tx,
        user.tenant_id,
        authz::DOCUMENT,
        new_id,
        "owner",
        user.user_id,
    )
    .await?;
    tx.commit().await?;
    // The owner grant just committed; drop the tenant's cached permission engine so
    // the caller can open the new document immediately (otherwise a session/open
    // within the cache TTL sees a stale engine and 404s — the "not found" seen when
    // opening a file0 document straight after import).
    state.authz.invalidate(user.tenant_id);

    Ok(Json(OpenedDocument { id: new_id, title }))
}

/// What `save` wrote back to the content plane.
#[derive(Serialize, utoipa::ToSchema)]
pub struct SavedToSuite {
    /// The file0 document the rendition was written onto.
    pub file0_id: Uuid,
    /// The rendition format written (the document's stored format, e.g. `docx`).
    pub format: String,
    /// Size of the bytes written, in bytes.
    pub bytes: usize,
}

/// `POST /v1/documents/{id}/save-to-suite` — write word0's current bytes for a
/// document back onto the file0 document it was opened from, as a rendition of the
/// document's stored format (`docx`, `md`, …) — "edit in place" over the content
/// plane, the same write-back pdf0 does for `pdf`.
///
/// The caller must be able to `view` the word0 document (its own copy), and file0
/// enforces `edit` on the originating document (a `403` surfaces unchanged). A
/// document that was not opened from file0 (no `file0_id`) is a `400`; a word0 that
/// isn't configured as a file0 client is a `404`.
pub async fn save(
    State(state): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<Json<SavedToSuite>> {
    let user = require_user(&session).await?;
    let (client, token) = ctx(&state, &session).await?;

    // Capture unsaved edits first (write-behind), exactly as the raw/export path
    // does, so we save the document's current state.
    crate::routes::live::flush_if_dirty(&state, user.tenant_id, id).await?;

    // The caller must be able to view their own word0 document.
    let mut tx = zero_tenant::begin_tenant(&state.pool, user.tenant_id).await?;
    let engine = authz::engine_for(&state.authz, &mut tx, user.tenant_id).await?;
    let can_view = engine.check(
        user.tenant_id,
        user.user_id,
        authz::VIEW,
        &ObjectRef::new(authz::DOCUMENT, id),
    );
    tx.commit().await?;
    if !can_view {
        return Err(AppError::NotFound);
    }

    let doc = state
        .store
        .read(user.tenant_id, id)
        .await?
        .ok_or(AppError::NotFound)?;
    let file0_id = doc.file0_id.ok_or(AppError::BadRequest(
        "document was not opened from the suite library",
    ))?;

    // Record lineage: the rendition derives from the file0 document's `original`
    // (best-effort — provenance is optional at file0).
    let derived_from = client
        .list_renditions(&token, file0_id)
        .await?
        .into_iter()
        .find(|r| r.format == SOURCE)
        .map(|r| r.id);

    let content_type = crate::doc_format::content_type(&doc.format).to_string();
    let n = doc.bytes.len();
    client
        .put_rendition(
            &token,
            file0_id,
            NewRendition {
                format: &doc.format,
                content_type: &content_type,
                bytes: doc.bytes,
                produced_by: CAPABILITY,
                derived_from,
            },
        )
        .await?;

    Ok(Json(SavedToSuite {
        file0_id,
        format: doc.format,
        bytes: n,
    }))
}

/// The file0 document a word0 document was opened from, and the rendition format
/// word0 writes back (its stored format). `400` if it was not opened from file0.
async fn file0_target(
    state: &AppState,
    user: &zero_auth::CurrentUser,
    id: Uuid,
) -> Result<(Uuid, String)> {
    let doc = state
        .store
        .read(user.tenant_id, id)
        .await?
        .ok_or(AppError::NotFound)?;
    let file0_id = doc.file0_id.ok_or(AppError::BadRequest(
        "document was not opened from the suite library",
    ))?;
    Ok((file0_id, doc.format))
}

/// `POST /v1/documents/{id}/lock` — acquire or refresh the edit lock on the file0
/// document this word0 document was opened from (on its stored-format rendition).
/// Held for the editing session and heartbeated by the client, so a second editor
/// is turned away with `409`. A document not opened from file0 is a `400`.
#[utoipa::path(post, path = "/v1/documents/{id}/lock", tag = "content-plane",
    responses((status = 204), (status = 400), (status = 401), (status = 403), (status = 404), (status = 409)))]
pub async fn lock(
    State(state): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<axum::http::StatusCode> {
    let user = require_user(&session).await?;
    let (client, token) = ctx(&state, &session).await?;
    let (file0_id, format) = file0_target(&state, &user, id).await?;
    client.acquire_lock(&token, file0_id, &format).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// `DELETE /v1/documents/{id}/lock` — release word0's edit lock on close
/// (idempotent: releasing a lock you do not hold still succeeds).
#[utoipa::path(delete, path = "/v1/documents/{id}/lock", tag = "content-plane",
    responses((status = 204), (status = 400), (status = 401), (status = 404)))]
pub async fn unlock(
    State(state): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<axum::http::StatusCode> {
    let user = require_user(&session).await?;
    let (client, token) = ctx(&state, &session).await?;
    let (file0_id, format) = file0_target(&state, &user, id).await?;
    client.release_lock(&token, file0_id, &format).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// A network/transport failure talking to file0.
fn net(e: reqwest::Error) -> AppError {
    AppError::Internal(anyhow::anyhow!("file0 request failed: {e}"))
}

/// Map a non-success file0 status onto word0's error contract.
fn check(status: reqwest::StatusCode) -> Result<()> {
    if status.is_success() {
        Ok(())
    } else if status == reqwest::StatusCode::UNAUTHORIZED {
        Err(AppError::Unauthorized)
    } else if status == reqwest::StatusCode::FORBIDDEN {
        Err(AppError::Forbidden)
    } else if status == reqwest::StatusCode::NOT_FOUND {
        Err(AppError::NotFound)
    } else if status == reqwest::StatusCode::CONFLICT {
        Err(AppError::Conflict("the document is being edited by someone else"))
    } else {
        Err(AppError::Internal(anyhow::anyhow!(
            "file0 returned status {status}"
        )))
    }
}
