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
//! "Open" imports a copy rather than editing in place: word0's editing model is its
//! own stored document (live collaborative sessions, write-behind). Editing a file0
//! document in place — writing a `docx` rendition back, as pdf0 does for `pdf` — is a
//! follow-on once word0's save path can target a file0 rendition.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use serde::{Deserialize, Serialize};
use tower_sessions::Session;
use uuid::Uuid;
use wordcraft_doc::StoryRef;

use crate::auth::require_user;
use crate::authz;
use crate::error::{AppError, Result};
use crate::routes::AppState;

/// The source rendition word0 reads from a file0 document (its uploaded bytes).
const SOURCE: &str = "original";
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
        "insert into documents (tenant_id, title, format, byte_len, word_count, bytes) \
         values ($1, $2, $3, $4, $5, $6) returning id",
    )
    .bind(user.tenant_id)
    .bind(&title)
    .bind(&format)
    .bind(byte_len as i32)
    .bind(words as i32)
    .bind(bytes.as_slice())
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

    Ok(Json(OpenedDocument { id: new_id, title }))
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
    } else {
        Err(AppError::Internal(anyhow::anyhow!(
            "file0 returned status {status}"
        )))
    }
}
