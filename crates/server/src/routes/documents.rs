//! `/v1/documents` — a tenant-scoped resource with per-document sharing.
//!
//! RLS (`begin_tenant`) scopes every row to one tenant; the `zero-authz` engine
//! then decides, within the tenant, which documents a user may see or manage. A
//! document is private to its creator (its `owner`) until explicitly shared, so
//! listing and fetching are filtered by the `view` permission, and sharing needs
//! `manage`. The document body is stored as its original bytes (round-tripped
//! through the WordCraft engine) plus engine-derived metadata.

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::response::IntoResponse;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::Row;
use tower_sessions::Session;
use uuid::Uuid;
use wordcraft_doc::StoryRef;
use zero_authz::ObjectRef;

use crate::auth::require_user;
use crate::authz;
use crate::error::{AppError, Result};
use crate::routes::AppState;

#[derive(Serialize, utoipa::ToSchema)]
pub struct CreatedDocument {
    id: Uuid,
    title: String,
    words: usize,
    byte_len: usize,
    /// Optimistic-concurrency token; a freshly created document is at version 1.
    version: i64,
}

/// `POST /v1/documents` — body is raw .docx bytes. Parses with the engine,
/// derives a title/word count, stores it under the caller's tenant, and makes
/// the caller its `owner`.
#[utoipa::path(
    post, path = "/v1/documents", tag = "documents",
    request_body(content = Vec<u8>, description = "Raw .docx bytes", content_type = "application/octet-stream"),
    params(("x-title" = Option<String>, Header, description = "Optional document title")),
    responses(
        (status = 200, description = "Document stored; caller is owner", body = CreatedDocument),
        (status = 400, description = "Body is not a parseable .docx"),
        (status = 401, description = "No active session"),
    ),
)]
pub async fn create(
    State(st): State<AppState>,
    session: Session,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<CreatedDocument>> {
    let user = require_user(&session).await?;

    let doc =
        wordcraft_docx::read(&body).map_err(|_| AppError::BadRequest("could not parse .docx"))?;
    let text = doc.plain_text(StoryRef::Body);
    let words = text.split_whitespace().count();
    let byte_len = body.len();
    let title = title_from_headers(&headers).unwrap_or_else(|| first_line(&text));

    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let id: Uuid = sqlx::query_scalar(
        "insert into documents (tenant_id, title, format, byte_len, word_count, bytes) \
         values ($1, $2, 'docx', $3, $4, $5) returning id",
    )
    .bind(user.tenant_id)
    .bind(&title)
    .bind(byte_len as i32)
    .bind(words as i32)
    .bind(body.as_ref())
    .fetch_one(&mut *tx)
    .await?;
    authz::grant_user(
        &mut tx,
        user.tenant_id,
        authz::DOCUMENT,
        id,
        "owner",
        user.user_id,
    )
    .await?;
    tx.commit().await?;

    Ok(Json(CreatedDocument {
        id,
        title,
        words,
        byte_len,
        version: 1,
    }))
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct DocumentSummary {
    id: Uuid,
    title: String,
    format: String,
    byte_len: i32,
    word_count: i32,
    created_at: String,
    /// Optimistic-concurrency token; pass it back on a write to guard against a
    /// concurrent edit (see `routes::commands`).
    version: i64,
}

fn summary(r: &sqlx::postgres::PgRow) -> DocumentSummary {
    DocumentSummary {
        id: r.get("id"),
        title: r.get("title"),
        format: r.get("format"),
        byte_len: r.get("byte_len"),
        word_count: r.get("word_count"),
        created_at: r.get("created_at"),
        version: r.get("version"),
    }
}

/// `GET /v1/documents` — the documents in the caller's tenant that the caller may
/// `view` (RLS scopes to the tenant; authz filters within it).
#[utoipa::path(
    get, path = "/v1/documents", tag = "documents",
    responses(
        (status = 200, description = "Documents the caller may view", body = Vec<DocumentSummary>),
        (status = 401, description = "No active session"),
    ),
)]
pub async fn list(
    State(st): State<AppState>,
    session: Session,
) -> Result<Json<Vec<DocumentSummary>>> {
    let user = require_user(&session).await?;

    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let engine = authz::load_engine(&mut tx, user.tenant_id).await?;
    let rows = sqlx::query(
        "select id, title, format, byte_len, word_count, created_at::text as created_at, version \
         from documents order by created_at desc",
    )
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;

    let docs = rows
        .iter()
        .filter(|r| {
            let obj = ObjectRef::new(authz::DOCUMENT, r.get::<Uuid, _>("id"));
            engine.check(user.tenant_id, user.user_id, authz::VIEW, &obj)
        })
        .map(summary)
        .collect();
    Ok(Json(docs))
}

/// `GET /v1/documents/{id}` — one document's metadata, if the caller may view it.
/// Returns 404 both when it does not exist and when the caller may not view it,
/// so the endpoint does not reveal the existence of documents not shared with them.
#[utoipa::path(
    get, path = "/v1/documents/{id}", tag = "documents",
    params(("id" = Uuid, Path, description = "Document id")),
    responses(
        (status = 200, description = "Document metadata", body = DocumentSummary),
        (status = 404, description = "Not found, or not viewable by the caller"),
    ),
)]
pub async fn get_one(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<Json<DocumentSummary>> {
    let user = require_user(&session).await?;

    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let engine = authz::load_engine(&mut tx, user.tenant_id).await?;
    let obj = ObjectRef::new(authz::DOCUMENT, id);
    if !engine.check(user.tenant_id, user.user_id, authz::VIEW, &obj) {
        return Err(AppError::NotFound);
    }
    let row = sqlx::query(
        "select id, title, format, byte_len, word_count, created_at::text as created_at, version \
         from documents where id = $1",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    tx.commit().await?;

    row.as_ref()
        .map(summary)
        .map(Json)
        .ok_or(AppError::NotFound)
}

/// `GET /v1/documents/{id}/pdf` — the document laid out and rendered to PDF, if
/// the caller may view it. This is the first "rendered" view of a document (the
/// SPA otherwise shows plain text); it is read-only. 404 both when it does not
/// exist and when the caller may not view it, matching `get_one`.
#[utoipa::path(
    get, path = "/v1/documents/{id}/pdf", tag = "documents",
    params(("id" = Uuid, Path, description = "Document id")),
    responses(
        (status = 200, description = "The document rendered to PDF",
            content_type = "application/pdf", body = Vec<u8>),
        (status = 404, description = "Not found, or not viewable by the caller"),
        (status = 500, description = "The document could not be rendered"),
    ),
)]
pub async fn get_pdf(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse> {
    let user = require_user(&session).await?;

    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let engine = authz::load_engine(&mut tx, user.tenant_id).await?;
    let obj = ObjectRef::new(authz::DOCUMENT, id);
    if !engine.check(user.tenant_id, user.user_id, authz::VIEW, &obj) {
        return Err(AppError::NotFound);
    }
    let row = sqlx::query("select title, bytes from documents where id = $1")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
    tx.commit().await?;
    let row = row.ok_or(AppError::NotFound)?;
    let title: String = row.get("title");
    let bytes: Vec<u8> = row.get("bytes");

    let doc = wordcraft_docx::read(&bytes)
        .map_err(|_| AppError::Internal(anyhow::anyhow!("stored document failed to parse")))?;
    let pdf = wordcraft_pdf::export(&doc, &Default::default())
        .map_err(|e| AppError::Internal(anyhow::anyhow!("pdf export failed: {e}")))?;

    let filename = pdf_filename(&title);
    Ok((
        [
            (CONTENT_TYPE, "application/pdf".to_string()),
            (
                CONTENT_DISPOSITION,
                format!("inline; filename=\"{filename}\""),
            ),
        ],
        pdf,
    ))
}

/// A safe ASCII `name.pdf` for the Content-Disposition header (no quotes, control
/// chars or path separators that could break the header or escape a directory).
fn pdf_filename(title: &str) -> String {
    let stem: String = title
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    let stem = stem.trim_matches('_');
    format!("{}.pdf", if stem.is_empty() { "document" } else { stem })
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct GrantReq {
    user_id: Uuid,
    /// One of `viewer`, `editor`, `owner`.
    relation: String,
}

/// `POST /v1/documents/{id}/grants` — grant a user a relation on the document.
/// Requires the caller to hold `manage` (i.e. be an owner).
#[utoipa::path(
    post, path = "/v1/documents/{id}/grants", tag = "documents",
    params(("id" = Uuid, Path, description = "Document id")),
    request_body = GrantReq,
    responses(
        (status = 200, description = "Grant applied"),
        (status = 400, description = "Unknown relation"),
        (status = 403, description = "Caller lacks manage"),
        (status = 404, description = "Not found or not viewable"),
    ),
)]
pub async fn add_grant(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
    Json(req): Json<GrantReq>,
) -> Result<Json<Value>> {
    if !authz::GRANTABLE.contains(&req.relation.as_str()) {
        return Err(AppError::BadRequest(
            "relation must be viewer, editor or owner",
        ));
    }
    let user = require_user(&session).await?;

    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    require_manage(&mut tx, &user, id).await?;
    authz::grant_user(
        &mut tx,
        user.tenant_id,
        authz::DOCUMENT,
        id,
        &req.relation,
        req.user_id,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

/// `DELETE /v1/documents/{id}/grants` — revoke a user's relation. Requires `manage`.
#[utoipa::path(
    delete, path = "/v1/documents/{id}/grants", tag = "documents",
    params(("id" = Uuid, Path, description = "Document id")),
    request_body = GrantReq,
    responses(
        (status = 200, description = "Grant revoked"),
        (status = 403, description = "Caller lacks manage"),
        (status = 404, description = "Not found or not viewable"),
    ),
)]
pub async fn remove_grant(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
    Json(req): Json<GrantReq>,
) -> Result<Json<Value>> {
    let user = require_user(&session).await?;

    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    require_manage(&mut tx, &user, id).await?;
    authz::revoke_user(&mut tx, authz::DOCUMENT, id, &req.relation, req.user_id).await?;
    tx.commit().await?;
    Ok(Json(json!({ "ok": true })))
}

/// Error unless the caller may `manage` the document. 404 (not 403) when they
/// cannot even view it, so the endpoint does not confirm the document exists.
async fn require_manage(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    user: &zero_auth::CurrentUser,
    doc_id: Uuid,
) -> Result<()> {
    let engine = authz::load_engine(tx, user.tenant_id).await?;
    let obj = ObjectRef::new(authz::DOCUMENT, doc_id);
    if engine.check(user.tenant_id, user.user_id, authz::MANAGE, &obj) {
        Ok(())
    } else if engine.check(user.tenant_id, user.user_id, authz::VIEW, &obj) {
        Err(AppError::Forbidden)
    } else {
        Err(AppError::NotFound)
    }
}

/// A title from an optional `X-Title` header, if present and non-empty.
fn title_from_headers(headers: &HeaderMap) -> Option<String> {
    let t = headers.get("x-title").and_then(|v| v.to_str().ok())?.trim();
    (!t.is_empty()).then(|| t.chars().take(200).collect())
}

/// First non-empty line of the body, as a fallback title.
fn first_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| l.chars().take(120).collect::<String>())
        .unwrap_or_else(|| "Untitled".to_string())
}

#[cfg(test)]
mod tests {
    use super::pdf_filename;

    #[test]
    fn pdf_filename_is_sanitized() {
        assert_eq!(pdf_filename("Quarterly Report"), "Quarterly_Report.pdf");
        // No quotes/slashes/control chars survive to break the header or escape a dir.
        assert_eq!(pdf_filename("../../etc/passwd"), "etc_passwd.pdf");
        assert_eq!(pdf_filename(" \"weird\" "), "weird.pdf");
        // Empty or all-stripped titles fall back to a default.
        assert_eq!(pdf_filename(""), "document.pdf");
        assert_eq!(pdf_filename("///"), "document.pdf");
    }

    /// The engine's PDF path actually renders in *this* build — guarding the
    /// `[patch.crates-io] krilla` pin (crates.io krilla broke craft-pdf's API, so
    /// a wrong pin would fail here, not just in wordcraft). A reader can't verify
    /// that by inspection, so the test earns its place.
    #[test]
    fn export_produces_a_pdf() {
        use std::sync::Arc;
        use wordcraft_doc::{Block, CharProps, Document, Paragraph};

        let mut doc = Document::new();
        doc.body.push(Arc::new(Block::Para(Paragraph::with_text(
            "Hello from word0.",
            CharProps::default(),
        ))));
        let pdf = wordcraft_pdf::export(&doc, &Default::default()).expect("export");
        assert!(pdf.starts_with(b"%PDF"), "output is a PDF document");
        assert!(pdf.len() > 500, "a rendered page is non-trivial");
    }
}
