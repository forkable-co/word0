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
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::http::header::{CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::response::IntoResponse;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::Row;
use tower_sessions::Session;
use uuid::Uuid;
use wordcraft_doc::{Document, StoryRef};
use wordcraft_engine::Session as EngineSession;
use zero_auth::CurrentUser;
use zero_authz::ObjectRef;

use crate::auth::require_user;
use crate::authz;
use crate::commands::{CompareOpts, DocCtx};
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

    // The document's format: an explicit `x-format`, else the `x-filename`
    // extension, else docx (the historical default). Unknown extensions fall back
    // to docx so an unlabelled upload behaves exactly as before.
    let explicit = header_str(&headers, "x-format")
        .map(|f| crate::doc_format::normalize(&f))
        .filter(|f| crate::doc_format::is_supported(f));
    // A bare `.xml` upload is a Word XML file (Flat OPC or Word 2003) whose flavour
    // the name can't reveal; the bytes are sniffed to pick it. An explicit
    // `x-format` always wins over this.
    let is_bare_xml = explicit.is_none()
        && header_str(&headers, "x-filename")
            .and_then(|n| n.rsplit_once('.').map(|(_, e)| crate::doc_format::normalize(e)))
            .as_deref()
            == Some("xml");
    let mut format = explicit
        .or_else(|| header_str(&headers, "x-filename").and_then(|n| crate::doc_format::detect_from_filename(&n)))
        .unwrap_or_else(|| crate::doc_format::DEFAULT_FORMAT.to_string());

    // Four create paths: from a named template (`x-template`, the File ▸ New
    // gallery — WordCraft's `file.new {template}`), a Word XML (`.xml`) upload
    // whose flavour is sniffed, uploaded bytes of a known format, or a blank
    // document from an empty body.
    let (doc, body) = match header_str(&headers, "x-template") {
        Some(template) => document_from_template(&template, &format)?,
        None if is_bare_xml && !body.is_empty() => {
            // Store it verbatim at its real flavour, so later edits round-trip to
            // the same `.xml` format rather than silently changing it.
            format = crate::doc_format::sniff_word_xml(&body)
                .ok_or(AppError::BadRequest("unrecognised .xml upload (not a Word XML file)"))?
                .to_string();
            read_or_blank(&format, body)?
        }
        None => read_or_blank(&format, body)?,
    };
    let text = doc.plain_text(StoryRef::Body);
    let words = text.split_whitespace().count();
    let byte_len = body.len();
    let title = title_from_headers(&headers).unwrap_or_else(|| first_line(&text));

    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let id: Uuid = sqlx::query_scalar(
        "insert into documents (tenant_id, title, format, byte_len, word_count, bytes) \
         values ($1, $2, $3, $4, $5, $6) returning id",
    )
    .bind(user.tenant_id)
    .bind(&title)
    .bind(&format)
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
    // Drop the tenant's cached permission engine so the owner grant is visible at
    // once (a check within the cache TTL would otherwise miss it).
    st.authz.invalidate(user.tenant_id);

    Ok(Json(CreatedDocument {
        id,
        title,
        words,
        byte_len,
        version: 1,
    }))
}

/// Parse an uploaded document, or synthesise a blank one when the body is empty.
///
/// An empty body is the "New ▸ Blank document" path: zero bytes would otherwise
/// fail to parse, so instead we create the engine's empty [`Document`] and store
/// it serialised to `format` (default docx) — a real, round-trippable file of
/// that format, not zero bytes — so a blank document behaves like any other and
/// keeps full fidelity on later edits and download. A non-empty body is parsed
/// and its bytes are kept verbatim.
fn read_or_blank(format: &str, body: Bytes) -> Result<(Document, Bytes)> {
    if body.is_empty() {
        let doc = Document::new();
        let bytes = crate::doc_format::write(format, &doc).map_err(|e| {
            AppError::Internal(anyhow::anyhow!("blank {format} document serialise failed: {e}"))
        })?;
        Ok((doc, Bytes::from(bytes)))
    } else {
        let doc = crate::doc_format::read(format, &body)
            .map_err(|_| AppError::BadRequest("could not parse document in the given format"))?;
        Ok((doc, body))
    }
}

/// The built-in templates `file.new` understands (WordCraft's File ▸ New gallery).
/// Kept here so an unknown id is rejected rather than silently falling back to a
/// blank document (the engine's own default for an unrecognised template).
const TEMPLATES: [&str; 5] = ["blank", "sample", "letter", "resume", "report"];

/// Create a new document from a built-in template, serialised to `format`.
///
/// Runs the engine's `file.new {template}` on a fresh session — the same command
/// WordCraft's File ▸ New uses — then serialises the resulting document so the
/// stored file is a real, round-trippable document of that format. `file.new` is
/// refused over `engine.execute` (it is session/app-level, not a DocCtx edit), so
/// document creation from a template lives here, at the resource boundary.
fn document_from_template(template: &str, format: &str) -> Result<(Document, Bytes)> {
    if !TEMPLATES.contains(&template) {
        return Err(AppError::BadRequest("unknown template"));
    }
    let mut session = EngineSession::new(Document::new());
    session
        .run("file.new", &json!({ "template": template }))
        .map_err(|e| AppError::Internal(anyhow::anyhow!("template {template} failed: {e}")))?;
    let doc = session.doc.clone();
    let bytes = crate::doc_format::write(format, &doc).map_err(|e| {
        AppError::Internal(anyhow::anyhow!("template {template} serialise failed: {e}"))
    })?;
    Ok((doc, Bytes::from(bytes)))
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct DocumentSummary {
    id: Uuid,
    title: String,
    format: String,
    /// Whether the stored format is lossy (md, txt, …): saving keeps only what the
    /// format can represent, so the UI can warn before an edit/download discards
    /// formatting. Derived from `format`; see `crate::doc_format::is_lossy`.
    lossy: bool,
    byte_len: i32,
    word_count: i32,
    created_at: String,
    /// Optimistic-concurrency token; pass it back on a write to guard against a
    /// concurrent edit (see `routes::commands`).
    version: i64,
    /// Set when this document was opened from a file0 library document (its
    /// content-plane origin). The SPA shows "Save to suite" only when present;
    /// see `crate::file0::save`.
    #[serde(skip_serializing_if = "Option::is_none")]
    file0_id: Option<Uuid>,
}

fn summary(d: &crate::store::DocSummary) -> DocumentSummary {
    DocumentSummary {
        id: d.id,
        title: d.title.clone(),
        lossy: crate::doc_format::is_lossy(&d.format),
        format: d.format.clone(),
        byte_len: d.byte_len,
        word_count: d.word_count,
        created_at: d.created_at.clone(),
        version: d.version,
        file0_id: d.file0_id,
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

    // Authz engine (built from the tenant's grants) filters within the tenant;
    // the store returns the tenant's documents (RLS-scoped).
    let engine = {
        let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
        let engine = authz::engine_for(&st.authz, &mut tx, user.tenant_id).await?;
        tx.commit().await?;
        engine
    };
    let docs = st
        .store
        .list(user.tenant_id)
        .await?
        .iter()
        .filter(|d| {
            let obj = ObjectRef::new(authz::DOCUMENT, d.id);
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

    // Report counts/version at the document's current state, flushing any unsaved
    // live edits first (write-behind).
    crate::routes::live::flush_if_dirty(&st, user.tenant_id, id).await?;

    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let engine = authz::engine_for(&st.authz, &mut tx, user.tenant_id).await?;
    let obj = ObjectRef::new(authz::DOCUMENT, id);
    let can_view = engine.check(user.tenant_id, user.user_id, authz::VIEW, &obj);
    tx.commit().await?;
    if !can_view {
        return Err(AppError::NotFound);
    }

    st.store
        .head(user.tenant_id, id)
        .await?
        .as_ref()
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

    // Export the document at its current state: flush unsaved live edits first so
    // the PDF isn't rendered from a stale saved copy (write-behind).
    crate::routes::live::flush_if_dirty(&st, user.tenant_id, id).await?;

    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let engine = authz::engine_for(&st.authz, &mut tx, user.tenant_id).await?;
    let obj = ObjectRef::new(authz::DOCUMENT, id);
    let can_view = engine.check(user.tenant_id, user.user_id, authz::VIEW, &obj);
    tx.commit().await?;
    if !can_view {
        return Err(AppError::NotFound);
    }
    let stored = st
        .store
        .read(user.tenant_id, id)
        .await?
        .ok_or(AppError::NotFound)?;
    let title = stored.title;

    let doc = crate::doc_format::read(&stored.format, &stored.bytes)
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

/// `GET /v1/documents/{id}/raw` — the stored document's raw `.docx` bytes, if the
/// caller may view it. The SPA uses this to seed the client-side (WASM) engine; it
/// also doubles as the open-format export (no lock-in). Flushes the live session
/// first so the bytes reflect unsaved edits (write-behind). 404 hides a
/// non-viewable document, matching `get_one`/`get_pdf`.
#[utoipa::path(
    get, path = "/v1/documents/{id}/raw", tag = "documents",
    params(("id" = Uuid, Path, description = "Document id")),
    responses(
        (status = 200, description = "The stored .docx bytes",
            content_type = "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
            body = Vec<u8>),
        (status = 404, description = "Not found, or not viewable by the caller"),
    ),
)]
pub async fn get_raw(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<impl IntoResponse> {
    let user = require_user(&session).await?;
    // Seed / export at the document's current state (write-behind).
    crate::routes::live::flush_if_dirty(&st, user.tenant_id, id).await?;

    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let engine = authz::engine_for(&st.authz, &mut tx, user.tenant_id).await?;
    let obj = ObjectRef::new(authz::DOCUMENT, id);
    let can_view = engine.check(user.tenant_id, user.user_id, authz::VIEW, &obj);
    tx.commit().await?;
    if !can_view {
        return Err(AppError::NotFound);
    }
    // Bytes come from the document store (ADR 0001), not an inline query. 404 both
    // when it doesn't exist and when the caller may not view it (above).
    let doc = st
        .store
        .read(user.tenant_id, id)
        .await?
        .ok_or(AppError::NotFound)?;
    let stored: Vec<u8> = doc.bytes;
    let format: String = doc.format;
    // The client-side (WASM) engine always reads .docx, so hand it docx whatever
    // the document is stored as. A docx document returns its stored bytes
    // unchanged (the previous behaviour); other formats are parsed and re-written
    // as docx for the session seed.
    let bytes = if crate::doc_format::normalize(&format) == crate::doc_format::DEFAULT_FORMAT {
        stored
    } else {
        let doc = crate::doc_format::read(&format, &stored)
            .map_err(|_| AppError::Internal(anyhow::anyhow!("stored document failed to parse")))?;
        wordcraft_docx::write(&doc)
            .map_err(|e| AppError::Internal(anyhow::anyhow!("docx seed failed: {e:?}")))?
    };
    Ok((
        [(
            CONTENT_TYPE,
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document".to_string(),
        )],
        bytes,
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

/// A safe ASCII filename stem (no quotes, control chars or path separators), for a
/// `Content-Disposition` filename.
fn safe_stem(title: &str) -> String {
    let stem: String = title
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(80)
        .collect();
    let stem = stem.trim_matches('_');
    if stem.is_empty() { "document".to_string() } else { stem.to_string() }
}

/// Query for [`get_download`]: an optional target format to convert to.
#[derive(Deserialize)]
pub struct DownloadQuery {
    /// Format extension to convert to (`md`, `txt`, `rtf`, `odt`, `tex`, `docx`…).
    /// Omitted: the document's own stored format.
    pub format: Option<String>,
}

/// `GET /v1/documents/{id}/download[?format=ext]` — the document as a downloadable
/// file: its own stored format by default, or converted to `format`. This is the
/// user-facing "Save a copy / Download as…" (PDF has its own `/pdf` endpoint).
/// Flushes the live session first so the bytes reflect unsaved edits (write-behind).
#[utoipa::path(
    get, path = "/v1/documents/{id}/download", tag = "documents",
    params(
        ("id" = Uuid, Path, description = "Document id"),
        ("format" = Option<String>, Query, description = "Target format (docx, md, txt, rtf, odt, tex, html, flatopc, word2003); flatopc and word2003 are served as .xml; default is the stored format"),
    ),
    responses(
        (status = 200, description = "The document's bytes in the chosen format", body = Vec<u8>),
        (status = 400, description = "Unsupported target format"),
        (status = 404, description = "Not found, or not viewable by the caller"),
    ),
)]
pub async fn get_download(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
    Query(q): Query<DownloadQuery>,
) -> Result<impl IntoResponse> {
    let user = require_user(&session).await?;
    crate::routes::live::flush_if_dirty(&st, user.tenant_id, id).await?;

    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let engine = authz::engine_for(&st.authz, &mut tx, user.tenant_id).await?;
    let obj = ObjectRef::new(authz::DOCUMENT, id);
    let can_view = engine.check(user.tenant_id, user.user_id, authz::VIEW, &obj);
    tx.commit().await?;
    if !can_view {
        return Err(AppError::NotFound);
    }
    // Bytes come from the document store (ADR 0001), not an inline query.
    let doc = st
        .store
        .read(user.tenant_id, id)
        .await?
        .ok_or(AppError::NotFound)?;
    let title: String = doc.title;
    let stored: Vec<u8> = doc.bytes;
    let stored_format = crate::doc_format::normalize(&doc.format);

    let target = match q.format {
        Some(f) => {
            let n = crate::doc_format::normalize(&f);
            if !crate::doc_format::is_supported(&n) {
                return Err(AppError::BadRequest("unsupported download format"));
            }
            n
        }
        None => stored_format.clone(),
    };

    let bytes = if target == stored_format {
        stored
    } else {
        let doc = crate::doc_format::read(&stored_format, &stored)
            .map_err(|_| AppError::Internal(anyhow::anyhow!("stored document failed to parse")))?;
        crate::doc_format::write(&target, &doc)
            .map_err(|_| AppError::BadRequest("could not convert to the requested format"))?
    };

    let filename = format!("{}.{}", safe_stem(&title), crate::doc_format::file_extension(&target));
    Ok((
        [
            (CONTENT_TYPE, crate::doc_format::content_type(&target).to_string()),
            (CONTENT_DISPOSITION, format!("attachment; filename=\"{filename}\"")),
        ],
        bytes,
    ))
}

/// Compare or Combine. Both run the engine's diff; Word treats Combine as the
/// merge of two reviewers' tracked changes and Compare as a blackline of two
/// drafts.
#[derive(Deserialize, Default, Clone, Copy, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum CompareMode {
    #[default]
    Compare,
    Combine,
}

impl CompareMode {
    fn is_combine(self) -> bool {
        matches!(self, CompareMode::Combine)
    }

    fn verb(self) -> &'static str {
        if self.is_combine() { "Combine" } else { "Compare" }
    }
}

/// `POST /v1/documents/{id}/compare` body — compare the document at `{id}` (the
/// original) against another stored document (the revised), chosen from the
/// tenant's list. The caller must be able to `view` both.
#[derive(Deserialize, utoipa::ToSchema)]
pub struct CompareReq {
    /// The revised document to compare against, by id.
    revised_id: Uuid,
    /// Compare (default) or Combine.
    #[serde(default)]
    mode: CompareMode,
    /// Title for the result document (default: `"<Compare|Combine>: <original>"`).
    title: Option<String>,
    /// Label the tracked changes with this author (default: the engine's).
    author: Option<String>,
    /// Count letter-case-only differences as changes.
    case_changes: Option<bool>,
    /// Count white-space-only differences as changes.
    white_space: Option<bool>,
    /// Turn formatting differences into tracked formatting changes.
    formatting: Option<bool>,
    /// `"word"` (default) or `"character"` granularity.
    level: Option<String>,
}

/// `POST /v1/documents/{id}/compare/upload` query — the same options as
/// [`CompareReq`], for the upload variant whose body carries the revised `.docx`
/// bytes directly (Word's "browse to a file" path).
#[derive(Deserialize, utoipa::IntoParams)]
pub struct CompareUploadQuery {
    #[serde(default)]
    mode: CompareMode,
    title: Option<String>,
    author: Option<String>,
    case_changes: Option<bool>,
    white_space: Option<bool>,
    formatting: Option<bool>,
    level: Option<String>,
}

/// The stored result of a Compare/Combine: a new tracked-changes document owned
/// by the caller, plus the engine's change report.
#[derive(Serialize, utoipa::ToSchema)]
pub struct CompareResult {
    id: Uuid,
    title: String,
    words: usize,
    byte_len: usize,
    /// Optimistic-concurrency token; a freshly created document is at version 1.
    version: i64,
    /// How many changes the comparison produced.
    changes: u64,
    /// The author the tracked changes are labelled with.
    author: String,
    /// Compare options the engine accepted but cannot honour yet.
    not_honoured: Vec<String>,
}

/// `POST /v1/documents/{id}/compare` — compare/combine against another stored
/// document and store the tracked-changes result as a new document. Word's
/// "new third document", with the revised side picked from the tenant's list.
#[utoipa::path(
    post, path = "/v1/documents/{id}/compare", tag = "documents",
    params(("id" = Uuid, Path, description = "The original document's id")),
    request_body = CompareReq,
    responses(
        (status = 200, description = "Result stored; caller is owner", body = CompareResult),
        (status = 400, description = "A document is not a parseable .docx"),
        (status = 404, description = "The original or revised is not viewable by the caller"),
        (status = 401, description = "No active session"),
    ),
)]
pub async fn compare(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
    Json(req): Json<CompareReq>,
) -> Result<Json<CompareResult>> {
    let user = require_user(&session).await?;

    // Both sides are read from the stored bytes, so flush any live edits first —
    // a document being edited must compare at its current state, not its last
    // saved one (write-behind means the two can differ).
    crate::routes::live::flush_if_dirty(&st, user.tenant_id, id).await?;
    crate::routes::live::flush_if_dirty(&st, user.tenant_id, req.revised_id).await?;

    // Load both sides (view-checked) and release the tenant transaction before
    // the CPU-bound compare, which touches no DB.
    let (orig_title, orig_bytes, rev_bytes) = {
        // View-check both sides, then load their bytes from the store.
        let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
        let engine = authz::engine_for(&st.authz, &mut tx, user.tenant_id).await?;
        for did in [id, req.revised_id] {
            let obj = ObjectRef::new(authz::DOCUMENT, did);
            if !engine.check(user.tenant_id, user.user_id, authz::VIEW, &obj) {
                return Err(AppError::NotFound);
            }
        }
        tx.commit().await?;
        let orig = st
            .store
            .read(user.tenant_id, id)
            .await?
            .ok_or(AppError::NotFound)?;
        let rev = st
            .store
            .read(user.tenant_id, req.revised_id)
            .await?
            .ok_or(AppError::NotFound)?;
        (orig.title, orig.bytes, rev.bytes)
    };

    let opts = CompareOpts {
        author: req.author,
        case_changes: req.case_changes,
        white_space: req.white_space,
        formatting: req.formatting,
        level: req.level,
    };
    let (bytes, words, report) = run_compare(&orig_bytes, &rev_bytes, req.mode.is_combine(), &opts)?;
    let title = req.title.unwrap_or_else(|| format!("{}: {orig_title}", req.mode.verb()));
    store_compare_result(&st, &user, title, bytes, words, &report).await.map(Json)
}

/// `POST /v1/documents/{id}/compare/upload` — like [`compare`], but the revised
/// side is uploaded `.docx` bytes in the request body (Word's "browse to a
/// file"); options come from the query string.
#[utoipa::path(
    post, path = "/v1/documents/{id}/compare/upload", tag = "documents",
    params(("id" = Uuid, Path, description = "The original document's id"), CompareUploadQuery),
    request_body(content = Vec<u8>, description = "Raw .docx bytes of the revised document", content_type = "application/octet-stream"),
    responses(
        (status = 200, description = "Result stored; caller is owner", body = CompareResult),
        (status = 400, description = "A document is not a parseable .docx"),
        (status = 404, description = "The original is not viewable by the caller"),
        (status = 401, description = "No active session"),
    ),
)]
pub async fn compare_upload(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
    Query(q): Query<CompareUploadQuery>,
    body: Bytes,
) -> Result<Json<CompareResult>> {
    let user = require_user(&session).await?;

    // Compare the original at its current (possibly unsaved) state.
    crate::routes::live::flush_if_dirty(&st, user.tenant_id, id).await?;

    let (orig_title, orig_bytes) = {
        let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
        let engine = authz::engine_for(&st.authz, &mut tx, user.tenant_id).await?;
        let obj = ObjectRef::new(authz::DOCUMENT, id);
        if !engine.check(user.tenant_id, user.user_id, authz::VIEW, &obj) {
            return Err(AppError::NotFound);
        }
        let orig = sqlx::query("select title, bytes from documents where id = $1")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(AppError::NotFound)?;
        tx.commit().await?;
        let orig_title: String = orig.get("title");
        let orig_bytes: Vec<u8> = orig.get("bytes");
        (orig_title, orig_bytes)
    };

    let opts = CompareOpts {
        author: q.author,
        case_changes: q.case_changes,
        white_space: q.white_space,
        formatting: q.formatting,
        level: q.level,
    };
    let (bytes, words, report) = run_compare(&orig_bytes, body.as_ref(), q.mode.is_combine(), &opts)?;
    let title = q.title.unwrap_or_else(|| format!("{}: {orig_title}", q.mode.verb()));
    store_compare_result(&st, &user, title, bytes, words, &report).await.map(Json)
}

/// Compare/combine `original` against `revised` (both raw `.docx`), returning the
/// result's `.docx` bytes, its word count and the engine's change report. Pure
/// and synchronous (no DB, no `.await`), so its owned result can cross the later
/// insert's await without holding the engine `Session`.
fn run_compare(
    original: &[u8],
    revised: &[u8],
    combine: bool,
    opts: &CompareOpts,
) -> Result<(Vec<u8>, usize, Value)> {
    let doc = wordcraft_docx::read(original)
        .map_err(|_| AppError::BadRequest("the original document is not a parseable .docx"))?;
    // Fail fast with a 400 on a bad revised side (an upload or a corrupt stored
    // file), rather than letting the engine surface it as a 500.
    wordcraft_docx::read(revised)
        .map_err(|_| AppError::BadRequest("the revised document is not a parseable .docx"))?;
    let ctx = DocCtx::new(doc);
    let report = ctx
        .compare_into(revised, combine, opts)
        .map_err(|e| AppError::Internal(anyhow::anyhow!("compare failed: {e:?}")))?;
    let bytes = ctx
        .serialize_docx()
        .map_err(|e| AppError::Internal(anyhow::anyhow!("result serialize failed: {e:?}")))?;
    let (_text, _paras, words) = ctx
        .snapshot()
        .map_err(|e| AppError::Internal(anyhow::anyhow!("result snapshot failed: {e:?}")))?;
    Ok((bytes, words, report))
}

/// Store a Compare/Combine result as a new document owned by the caller, and
/// build its [`CompareResult`] (merging the engine's change `report`). Mirrors
/// [`create`]'s insert + owner grant.
async fn store_compare_result(
    st: &AppState,
    user: &CurrentUser,
    title: String,
    bytes: Vec<u8>,
    words: usize,
    report: &Value,
) -> Result<CompareResult> {
    let byte_len = bytes.len();
    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let id: Uuid = sqlx::query_scalar(
        "insert into documents (tenant_id, title, format, byte_len, word_count, bytes) \
         values ($1, $2, 'docx', $3, $4, $5) returning id",
    )
    .bind(user.tenant_id)
    .bind(&title)
    .bind(byte_len as i32)
    .bind(words as i32)
    .bind(&bytes)
    .fetch_one(&mut *tx)
    .await?;
    authz::grant_user(&mut tx, user.tenant_id, authz::DOCUMENT, id, "owner", user.user_id).await?;
    tx.commit().await?;
    // Make the owner grant visible immediately (see `create`).
    st.authz.invalidate(user.tenant_id);

    let changes = report.get("changes").and_then(Value::as_u64).unwrap_or(0);
    let author = report
        .get("author")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let not_honoured = report
        .get("notHonoured")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default();

    Ok(CompareResult {
        id,
        title,
        words,
        byte_len,
        version: 1,
        changes,
        author,
        not_honoured,
    })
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
    // The grant set changed, so any cached permission engine for this tenant is
    // stale — drop it so the new share takes effect on the next check.
    st.authz.invalidate(user.tenant_id);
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
    // The grant set changed, so drop any cached permission engine for this tenant.
    st.authz.invalidate(user.tenant_id);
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

/// A trimmed, non-empty request-header value (ASCII-safe), capped for safety.
fn header_str(headers: &HeaderMap, name: &str) -> Option<String> {
    let v = headers.get(name).and_then(|v| v.to_str().ok())?.trim();
    (!v.is_empty()).then(|| v.chars().take(200).collect())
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

    // An empty upload (the "New ▸ Blank document" path) must become a real,
    // round-trippable docx — not zero bytes, which previously failed to parse.
    #[test]
    fn blank_body_synthesises_a_round_trippable_docx() {
        use axum::body::Bytes;
        use wordcraft_doc::StoryRef;

        let (doc, bytes) = super::read_or_blank("docx", Bytes::new()).expect("blank docx");
        assert!(!bytes.is_empty(), "a blank doc serialises to real bytes");
        assert_eq!(doc.plain_text(StoryRef::Body).trim(), "", "the blank doc has no text");
        // The stored bytes re-read as an (empty) docx — they are a genuine file.
        let reparsed = crate::doc_format::read("docx", &bytes).expect("re-read blank docx");
        assert_eq!(reparsed.plain_text(StoryRef::Body).trim(), "");
    }

    // A non-empty upload is parsed and its bytes stored unchanged (not replaced).
    #[test]
    fn nonempty_body_is_parsed_and_kept_verbatim() {
        use axum::body::Bytes;
        use wordcraft_doc::StoryRef;

        let md = Bytes::from_static(b"# Title\n\nHello.");
        let (doc, bytes) = super::read_or_blank("md", md.clone()).expect("md parses");
        assert_eq!(bytes, md, "the uploaded bytes are stored unchanged");
        assert!(doc.plain_text(StoryRef::Body).contains("Hello"));
    }

    // Every built-in template produces a real, round-trippable docx; the content
    // templates (not "blank") actually carry text.
    #[test]
    fn templates_produce_round_trippable_docx() {
        use wordcraft_doc::StoryRef;

        for t in super::TEMPLATES {
            let (doc, bytes) = super::document_from_template(t, "docx")
                .unwrap_or_else(|_| panic!("template {t} creates a doc"));
            assert!(!bytes.is_empty(), "template {t} serialises to real bytes");
            let reparsed =
                crate::doc_format::read("docx", &bytes).unwrap_or_else(|_| panic!("re-read {t}"));
            let a = doc.plain_text(StoryRef::Body);
            let b = reparsed.plain_text(StoryRef::Body);
            assert_eq!(a, b, "template {t} round-trips through docx");
            if t != "blank" {
                assert!(!a.trim().is_empty(), "content template {t} carries text");
            }
        }
    }

    #[test]
    fn unknown_template_is_rejected() {
        assert!(super::document_from_template("nope", "docx").is_err());
    }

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
