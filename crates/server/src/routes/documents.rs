//! `/v1/documents` — a tenant-scoped resource. The active tenant comes from the
//! caller's authenticated session; the document is stored as its original bytes
//! (round-tripped through the WordCraft engine) plus engine-derived metadata.
//! Every statement runs inside a `begin_tenant` transaction, so RLS — not a WHERE
//! clause — enforces tenant isolation.

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::Serialize;
use sqlx::Row;
use tower_sessions::Session;
use uuid::Uuid;
use wordcraft_doc::StoryRef;

use crate::auth::require_user;
use crate::error::{AppError, Result};
use crate::routes::AppState;

#[derive(Serialize)]
pub struct CreatedDocument {
    id: Uuid,
    title: String,
    words: usize,
    byte_len: usize,
}

/// `POST /v1/documents` — body is raw .docx bytes. Validates and parses with the
/// engine, derives a title/word count, and stores it under the caller's tenant.
pub async fn create(
    State(st): State<AppState>,
    session: Session,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<CreatedDocument>> {
    let tenant = require_user(&session).await?.tenant_id;

    let doc =
        wordcraft_docx::read(&body).map_err(|_| AppError::BadRequest("could not parse .docx"))?;
    let text = doc.plain_text(StoryRef::Body);
    let words = text.split_whitespace().count();
    let byte_len = body.len();
    let title = title_from_headers(&headers).unwrap_or_else(|| first_line(&text));

    let mut tx = zero_tenant::begin_tenant(&st.pool, tenant).await?;
    let id: Uuid = sqlx::query_scalar(
        "insert into documents (tenant_id, title, format, byte_len, word_count, bytes) \
         values ($1, $2, 'docx', $3, $4, $5) returning id",
    )
    .bind(tenant)
    .bind(&title)
    .bind(byte_len as i32)
    .bind(words as i32)
    .bind(body.as_ref())
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;

    Ok(Json(CreatedDocument {
        id,
        title,
        words,
        byte_len,
    }))
}

#[derive(Serialize)]
pub struct DocumentSummary {
    id: Uuid,
    title: String,
    format: String,
    byte_len: i32,
    word_count: i32,
    created_at: String,
}

/// `GET /v1/documents` — the caller's tenant's documents (RLS scopes the rows; the
/// query carries no tenant filter of its own, by design).
pub async fn list(
    State(st): State<AppState>,
    session: Session,
) -> Result<Json<Vec<DocumentSummary>>> {
    let tenant = require_user(&session).await?.tenant_id;

    let mut tx = zero_tenant::begin_tenant(&st.pool, tenant).await?;
    let rows = sqlx::query(
        "select id, title, format, byte_len, word_count, created_at::text as created_at \
         from documents order by created_at desc",
    )
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;

    let docs = rows
        .iter()
        .map(|r| DocumentSummary {
            id: r.get("id"),
            title: r.get("title"),
            format: r.get("format"),
            byte_len: r.get("byte_len"),
            word_count: r.get("word_count"),
            created_at: r.get("created_at"),
        })
        .collect();
    Ok(Json(docs))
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
