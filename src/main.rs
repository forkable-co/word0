//! Phase-0 spike for forking WordCraft onto the forkable/plan0 platform.
//!
//! Goal: prove WordCraft's document engine runs **server-side, per request, with
//! no GUI and no local filesystem** — the core claim behind the fork. Each request
//! builds its own `Document` from uploaded bytes, so there is no shared mutable
//! state between requests (the de-globalising story for multi-tenancy starts here).
//!
//! This is deliberately tiny: it uses only the byte-oriented `docx` codec and the
//! `doc` model. It does NOT yet touch Axum-from-the-platform, Postgres/RLS, authz,
//! or the `zero-*` crates — those are Phase 1.
#![forbid(unsafe_code)]

use axum::{
    body::Bytes,
    extract::DefaultBodyLimit,
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use serde::Serialize;
use wordcraft_doc::StoryRef;

const MAX_UPLOAD_BYTES: usize = 32 * 1024 * 1024;

#[tokio::main]
async fn main() {
    let app = Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/v1/convert", post(convert))
        .layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES));

    let port = std::env::var("PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(8099u16);
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("bind {addr} failed: {e}");
            std::process::exit(1);
        }
    };
    println!("wordcraft-cloud spike listening on http://{addr}");
    if let Err(e) = axum::serve(listener, app).await {
        eprintln!("server error: {e}");
        std::process::exit(1);
    }
}

#[derive(Serialize)]
struct ConvertResponse {
    /// The engine parsed the uploaded .docx into its document model.
    parsed: bool,
    paragraphs: usize,
    words: usize,
    chars: usize,
    /// First part of the extracted body text, for eyeballing the result.
    text_preview: String,
    /// Re-serialised the in-memory model back to .docx bytes (write path works).
    roundtrip_bytes: usize,
    /// Re-read those bytes successfully (the output is itself a valid .docx).
    roundtrip_ok: bool,
}

/// `POST /v1/convert` — body is raw .docx bytes; returns a JSON summary produced
/// entirely by WordCraft's engine, plus a write→re-read round-trip.
async fn convert(body: Bytes) -> Result<Json<ConvertResponse>, AppError> {
    let doc = wordcraft_docx::read(&body).map_err(|e| AppError::bad(format!("docx read failed: {e:?}")))?;

    let text = doc.plain_text(StoryRef::Body);
    let paragraphs = doc.para_paths(StoryRef::Body).len();
    let words = text.split_whitespace().count();
    let chars = text.chars().count();
    let text_preview: String = text.chars().take(280).collect();

    let out = wordcraft_docx::write(&doc).map_err(|e| AppError::bad(format!("docx write failed: {e:?}")))?;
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

/// Minimal error type — never leaks internals beyond the message we build.
struct AppError {
    status: StatusCode,
    message: String,
}

impl AppError {
    fn bad(message: String) -> Self {
        Self { status: StatusCode::BAD_REQUEST, message }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> axum::response::Response {
        (self.status, Json(serde_json::json!({ "error": self.message }))).into_response()
    }
}
