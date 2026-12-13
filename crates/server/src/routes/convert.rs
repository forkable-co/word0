//! `POST /v1/convert` — stateless engine proof carried over from the Phase-0
//! spike: raw .docx bytes in, a JSON summary out, plus a write→re-read round-trip.
//! No database, no tenant: this just proves the engine runs in a request.

use axum::Json;
use axum::body::Bytes;
use serde::Serialize;
use wordcraft_doc::StoryRef;

use crate::error::{AppError, Result};

#[derive(Serialize, utoipa::ToSchema)]
pub struct ConvertResponse {
    parsed: bool,
    paragraphs: usize,
    words: usize,
    chars: usize,
    text_preview: String,
    roundtrip_bytes: usize,
    roundtrip_ok: bool,
}

#[utoipa::path(
    post, path = "/v1/convert", tag = "engine",
    request_body(content = Vec<u8>, description = "Raw .docx bytes", content_type = "application/octet-stream"),
    responses(
        (status = 200, description = "Parse summary + round-trip proof", body = ConvertResponse),
        (status = 400, description = "Body is not a parseable .docx"),
    ),
)]
pub async fn convert(body: Bytes) -> Result<Json<ConvertResponse>> {
    let doc =
        wordcraft_docx::read(&body).map_err(|_| AppError::BadRequest("could not parse .docx"))?;

    let text = doc.plain_text(StoryRef::Body);
    let paragraphs = doc.para_paths(StoryRef::Body).len();
    let words = text.split_whitespace().count();
    let chars = text.chars().count();
    let text_preview: String = text.chars().take(280).collect();

    let out = wordcraft_docx::write(&doc)
        .map_err(|e| AppError::Internal(anyhow::anyhow!("docx write failed: {e:?}")))?;
    let roundtrip_ok = wordcraft_docx::read(&out).is_ok();

    Ok(Json(ConvertResponse {
        parsed: true,
        paragraphs,
        words,
        chars,
        text_preview,
        roundtrip_bytes: out.len(),
        roundtrip_ok,
    }))
}
