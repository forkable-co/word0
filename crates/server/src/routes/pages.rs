//! `/v1/documents/{id}/pages` — the document laid out into pages and rasterized.
//!
//! This is the WYSIWYG substrate for the web editor: the same WordCraft layout
//! and renderer the desktop app uses, exposed one page at a time as a PNG. The
//! React canvas lays the page images out like paper and refreshes them when the
//! document's version changes after an edit. Unlike the PDF route (one opaque
//! document), per-page rasters can later carry a caret/selection overlay and
//! hit-testing, which is why the editor renders these rather than the PDF.
//!
//! Both handlers render from the document's *live session* (shared with the
//! editing path), so they reuse the engine's incremental layout cache — only the
//! paragraph an edit touched is re-shaped, never the whole document. A viewer who
//! has only `view` still ensures/shares that session (opening one is not an edit).
//! Authorization matches the rest of the resource: `view`, with 404 hiding a
//! non-viewable document.

use axum::extract::{Path, Query, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE};
use axum::response::IntoResponse;
use serde::{Deserialize, Serialize};
use tower_sessions::Session;
use uuid::Uuid;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use wordcraft_doc::Document;
use zero_authz::ObjectRef;

use crate::auth::require_user;
use crate::authz;
use crate::error::{AppError, Result};
use crate::routes::AppState;
use crate::render_cache::RenderKey;
use crate::routes::commands::map_cmd_err;
use crate::routes::live::ensure_handle;

/// Load the stored document and its version, after a `view` check (404 if the
/// caller can't see it or it doesn't exist).
async fn load_viewable(
    st: &AppState,
    user: &zero_auth::CurrentUser,
    id: Uuid,
) -> Result<(Document, i64)> {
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
    let doc = crate::doc_format::read(&stored.format, &stored.bytes)
        .map_err(|_| AppError::Internal(anyhow::anyhow!("stored document failed to parse")))?;
    Ok((doc, stored.version))
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct PageSize {
    /// Page width in layout points.
    pub w: f32,
    /// Page height in layout points.
    pub h: f32,
}

#[derive(Serialize, utoipa::ToSchema)]
pub struct PageInfo {
    /// Number of laid-out pages (at least 1 for a non-empty document).
    pub count: usize,
    /// The document version these pages were laid out from; the canvas uses it to
    /// cache-bust the page images.
    pub version: i64,
    /// A content fingerprint per page (index-aligned, `count` entries). The canvas
    /// keys each page image URL on its own fingerprint, so an edit refetches only
    /// the page(s) it reflowed — unchanged pages keep an identical URL and are
    /// served from cache.
    pub keys: Vec<String>,
    /// Each page's dimensions in layout points (index-aligned). The canvas sizes a
    /// page's placeholder from these *before* its image loads, so it can render
    /// only the pages in view and leave the rest as correctly-sized blanks —
    /// keeping render load independent of document length.
    pub sizes: Vec<PageSize>,
}

/// `GET /v1/documents/{id}/pages` — how many pages the document lays out to.
#[utoipa::path(
    get, path = "/v1/documents/{id}/pages", tag = "documents",
    params(("id" = Uuid, Path, description = "Document id")),
    responses(
        (status = 200, description = "Page count and the version they were laid out from", body = PageInfo),
        (status = 404, description = "Not found or not viewable"),
    ),
)]
pub async fn page_info(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<axum::Json<PageInfo>> {
    let user = require_user(&session).await?;
    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let engine = authz::engine_for(&st.authz, &mut tx, user.tenant_id).await?;
    let obj = ObjectRef::new(authz::DOCUMENT, id);
    if !engine.check(user.tenant_id, user.user_id, authz::VIEW, &obj) {
        return Err(AppError::NotFound);
    }
    let handle = ensure_handle(&st, user.tenant_id, id, &mut tx).await?;
    tx.commit().await?;
    let descriptors = handle.ctx.page_descriptors().map_err(map_cmd_err)?;
    let version = handle.version.load(Ordering::SeqCst);
    let count = descriptors.len();
    let mut keys = Vec::with_capacity(count);
    let mut sizes = Vec::with_capacity(count);
    for (key, w, h) in descriptors {
        keys.push(key);
        sizes.push(PageSize { w, h });
    }
    Ok(axum::Json(PageInfo { count, version, keys, sizes }))
}

#[derive(Deserialize)]
pub struct PageQuery {
    /// Device pixels per layout point. Clamped to a sane range; defaults to 1.5.
    #[serde(default)]
    scale: Option<f32>,
    /// Cache-busting marker (the page's content fingerprint); changes the URL so
    /// the browser refetches, but is read only by the cache — ignored by the
    /// server. A string, since it carries the hex fingerprint, not the version.
    #[serde(default, rename = "v")]
    _v: Option<String>,
}

/// Lower/upper bounds on render scale, so a crafted query can't ask for a
/// gigapixel raster (the renderer also clamps the pixel side).
const MIN_SCALE: f32 = 0.5;
const MAX_SCALE: f32 = 4.0;
const DEFAULT_SCALE: f32 = 1.5;

/// `GET /v1/documents/{id}/pages/{page}` — one laid-out page as a PNG (`page` is
/// 0-based). Rendered with WordCraft's own layout + renderer.
#[utoipa::path(
    get, path = "/v1/documents/{id}/pages/{page}", tag = "documents",
    params(
        ("id" = Uuid, Path, description = "Document id"),
        ("page" = usize, Path, description = "0-based page index"),
        ("scale" = Option<f32>, Query, description = "Device pixels per point (0.5–4.0, default 1.5)"),
    ),
    responses(
        (status = 200, description = "The page rendered to PNG", content_type = "image/png", body = Vec<u8>),
        (status = 404, description = "Document not viewable, or page index out of range"),
    ),
)]
pub async fn page_png(
    State(st): State<AppState>,
    session: Session,
    Path((id, page)): Path<(Uuid, usize)>,
    Query(q): Query<PageQuery>,
) -> Result<impl IntoResponse> {
    let user = require_user(&session).await?;
    let scale = q
        .scale
        .filter(|s| s.is_finite())
        .unwrap_or(DEFAULT_SCALE)
        .clamp(MIN_SCALE, MAX_SCALE);

    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let engine = authz::engine_for(&st.authz, &mut tx, user.tenant_id).await?;
    let obj = ObjectRef::new(authz::DOCUMENT, id);
    if !engine.check(user.tenant_id, user.user_id, authz::VIEW, &obj) {
        return Err(AppError::NotFound);
    }
    let handle = ensure_handle(&st, user.tenant_id, id, &mut tx).await?;
    tx.commit().await?;

    // Look the render cache up by the page's current content fingerprint before
    // rendering: all viewers of a document share one live session (and so one
    // fingerprint per page), so a page rendered for anyone is reused here. The
    // fingerprint is cheap (no doc clone, no raster); only a miss renders.
    let fp = handle
        .ctx
        .page_fingerprint(page)
        .map_err(map_cmd_err)?
        .ok_or(AppError::NotFound)?;
    let scale_bits = scale.to_bits();
    let bytes = if let Some(hit) = st.render_cache.get(&RenderKey {
        doc: id,
        page,
        fingerprint: fp,
        scale_bits,
    }) {
        hit
    } else {
        // Render from the live session's cached (incremental) layout, not a fresh
        // layout of the stored bytes. A page index past the end is 404, matching
        // the old out-of-range behaviour. Key the insert on the fingerprint the
        // render was actually taken from (the same locked snapshot), so a
        // concurrent edit can never leave a stale entry.
        //
        // Run the ~100 ms raster+encode through the render pool: off the async
        // workers (via the blocking pool) and bounded in concurrency, so a burst
        // of misses queues instead of oversubscribing the CPU and starving the
        // editing path.
        let ctx = handle.ctx.clone();
        let (rendered_fp, png) = st
            .render_pool
            .run(move || ctx.render_page_png(page, scale))
            .await
            .map_err(|e| AppError::Internal(anyhow::anyhow!("render pool: {e}")))?
            .map_err(map_cmd_err)?
            .ok_or(AppError::NotFound)?;
        let arc = Arc::new(png);
        st.render_cache.insert(
            RenderKey { doc: id, page, fingerprint: rendered_fp, scale_bits },
            arc.clone(),
        );
        arc
    };

    Ok((
        [
            (CONTENT_TYPE, "image/png".to_string()),
            // Immutable per fingerprint+scale: the canvas cache-busts via `?v=`.
            (
                CACHE_CONTROL,
                "private, max-age=31536000, immutable".to_string(),
            ),
        ],
        bytes.to_vec(),
    ))
}

/// `GET /v1/documents/{id}/inspect` — the document's structured read-model (the
/// engine's `document.inspect`): logical blocks (paragraphs with their style,
/// runs and formatting, lists, tables), parts, sections, selection and counts.
/// View-gated and stateless over the stored document, like the page rasters.
///
/// This is the agent read-model and the source for the editor's accessible-text
/// layer over the rendered pages: the engine's layout stays the visual authority
/// (the PNGs), while this gives real, structured text for screen readers, agents
/// and search — the same decoupling the desktop app uses (opaque canvas +
/// `document.inspect` + accessibility tree).
#[utoipa::path(
    get, path = "/v1/documents/{id}/inspect", tag = "documents",
    params(("id" = Uuid, Path, description = "Document id")),
    responses(
        (status = 200, description = "Structured read-model: blocks, parts, sections, selection, counts"),
        (status = 404, description = "Document not viewable"),
    ),
)]
pub async fn document_inspect(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<axum::Json<serde_json::Value>> {
    let user = require_user(&session).await?;
    // The read-model (and the a11y text built from it) must reflect unsaved live
    // edits, so flush the live session first (write-behind).
    crate::routes::live::flush_if_dirty(&st, user.tenant_id, id).await?;
    let (doc, _version) = load_viewable(&st, &user, id).await?;
    // document.inspect is a pure read; run it against a throwaway session on the
    // stored document (no live caret needed for the read-model's content).
    let mut engine = wordcraft_engine::Session::new(doc);
    let model = engine
        .run("document.inspect", &serde_json::json!({ "text": true }))
        .map_err(|e| AppError::Internal(anyhow::anyhow!("document.inspect failed: {e}")))?;
    Ok(axum::Json(model))
}

/// Make an embedded file's stored name safe to put in a `Content-Disposition`
/// header: no quotes, backslashes or control characters (the name comes from the
/// document's relationship parts — controlled, but treat it as untrusted).
fn header_safe_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_control() || c == '"' || c == '\\' { '_' } else { c })
        .collect();
    if cleaned.trim().is_empty() {
        "embedded.bin".to_string()
    } else {
        cleaned
    }
}

/// `GET /v1/documents/{id}/objects/{index}/embedded` — the file an embedded
/// object carries (a workbook, a document…), handed back as a download. `index`
/// is the object's position in `document.objects` (the Alt-Text pane's list).
/// A pure read over the stored bytes: the file already lives in the document's
/// `passthrough`, so this bypasses WordCraft's filesystem `object.saveEmbedded`
/// and streams the bytes in memory, the same stateless pattern as the other
/// reads here.
#[utoipa::path(
    get, path = "/v1/documents/{id}/objects/{index}/embedded", tag = "documents",
    params(
        ("id" = Uuid, Path, description = "Document id"),
        ("index" = usize, Path, description = "Object index, as listed by document.objects"),
    ),
    responses(
        (status = 200, description = "The embedded file's bytes", body = Vec<u8>),
        (status = 400, description = "The object carries no savable embedded file"),
        (status = 404, description = "Document not viewable, or no object at that index"),
    ),
)]
pub async fn document_embedded(
    State(st): State<AppState>,
    session: Session,
    Path((id, index)): Path<(Uuid, usize)>,
) -> Result<impl IntoResponse> {
    let user = require_user(&session).await?;
    // Reflect unsaved live edits (write-behind), matching the other reads here.
    crate::routes::live::flush_if_dirty(&st, user.tenant_id, id).await?;
    let (doc, _version) = load_viewable(&st, &user, id).await?;
    let (name, bytes) = crate::commands::embedded_file_at(&doc, index).map_err(|e| match e {
        crate::commands::EmbeddedError::OutOfRange => AppError::NotFound,
        crate::commands::EmbeddedError::Unsupported(why) => AppError::BadRequest(why),
    })?;
    let disposition = format!("attachment; filename=\"{}\"", header_safe_filename(&name));
    Ok((
        [
            (CONTENT_TYPE, "application/octet-stream".to_string()),
            (CONTENT_DISPOSITION, disposition),
        ],
        bytes.to_vec(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use wordcraft_doc::{Block, CharProps, Paragraph};
    use wordcraft_layout::{LayoutCache, LayoutOptions, layout};
    use wordcraft_render::{RenderOptions, render_page};

    /// Lay the document out in print view (paginated pages), from scratch — the
    /// render handlers use the live session's cached layout, but these pipeline
    /// smokes exercise a standalone layout+raster.
    fn paginate(doc: &Document) -> wordcraft_layout::DocLayout {
        layout(doc, &mut LayoutCache::new(), &LayoutOptions::default())
    }

    /// The whole layout+render pipeline must actually produce a PNG raster in
    /// this build — it exercises WordCraft's layout, the renderer, and their
    /// image/krilla pins (the same reason the PDF route has its own smoke). A
    /// reader can't confirm by inspection that these pins render here, so the
    /// test earns its place.
    // Where the page-render time goes: parse vs. layout vs. rasterize.
    // cargo test -p word0-server page_render_breakdown -- --ignored --nocapture
    #[test]
    #[ignore]
    fn page_render_breakdown() {
        use std::time::Instant;
        let text = (0..40)
            .map(|i| format!("Sample paragraph {i} with some words to lay out on the page."))
            .collect::<Vec<_>>()
            .join("\n");
        let doc0 = Document::from_text(&text);
        let bytes = wordcraft_docx::write(&doc0).unwrap();
        let iters = 20u32;
        let bench = |label: &str, f: &dyn Fn()| {
            let t = Instant::now();
            for _ in 0..iters {
                f();
            }
            println!("  {label:<26} {:8.2} ms", t.elapsed().as_secs_f64() * 1000.0 / iters as f64);
        };
        println!("--- page render pipeline ({} paragraphs) ---", 40);
        bench("docx parse (read)", &|| {
            let _ = wordcraft_docx::read(&bytes).unwrap();
        });
        let doc = wordcraft_docx::read(&bytes).unwrap();
        bench("layout (paginate)", &|| {
            let _ = paginate(&doc);
        });
        let lay = paginate(&doc);
        println!("  ({} pages)", lay.pages.len());
        bench("render page0 raster only", &|| {
            let _ = render_page(&doc, &lay.pages[0], 2.0, &RenderOptions::default());
        });
        let raster = render_page(&doc, &lay.pages[0], 2.0, &RenderOptions::default());
        // Rasterize + PNG-encode dominates (~115ms); encode alone is ~70ms and the
        // engine's encoder beats the `image` crate's fast settings, so the lever is
        // rendering fewer pages per edit, not faster encoding.
        bench("to_png (encode) @2.0", &|| {
            let _ = raster.to_png();
        });
        bench("full: parse+layout+raster", &|| {
            let d = wordcraft_docx::read(&bytes).unwrap();
            let l = paginate(&d);
            let _ = render_page(&d, &l.pages[0], 2.0, &RenderOptions::default()).to_png();
        });
    }

    #[test]
    fn a_page_renders_to_a_png() {
        let mut doc = Document::new();
        doc.body.push(Arc::new(Block::Para(Paragraph::with_text(
            "Hello from word0.",
            CharProps::default(),
        ))));

        let lay = paginate(&doc);
        assert!(
            !lay.pages.is_empty(),
            "a non-empty document lays out to at least one page"
        );

        let png = render_page(
            &doc,
            &lay.pages[0],
            DEFAULT_SCALE,
            &RenderOptions::default(),
        )
        .to_png();
        // PNG magic number.
        assert!(
            png.starts_with(&[0x89, b'P', b'N', b'G']),
            "output is a PNG"
        );
        assert!(png.len() > 1000, "a rendered page is a non-trivial image");
    }

    #[test]
    fn page_png_accepts_a_hex_fingerprint_as_the_cache_buster() {
        // Regression: the canvas cache-busts each page image with that page's hex
        // content fingerprint (?v=1a2b…), not the numeric version. If `v` is typed
        // as an integer the Query extractor rejects every page request with 400,
        // and the canvas shows only broken images (alt text) instead of pages.
        use axum::extract::Query;
        let uri: axum::http::Uri = "/p?v=1a2b3c4d5e6f7a8b&scale=2".parse().unwrap();
        let q: Query<PageQuery> = Query::try_from_uri(&uri).expect("a hex `v` must parse");
        assert_eq!(q.0.scale, Some(2.0), "scale still parses alongside a string v");
    }

    #[test]
    fn scale_is_clamped_to_bounds() {
        // A crafted query can't drive the renderer to a gigapixel raster, nor to
        // a zero/negative scale.
        let bounded = |s: Option<f32>| s.unwrap_or(DEFAULT_SCALE).clamp(MIN_SCALE, MAX_SCALE);
        assert!(bounded(Some(1000.0)) <= MAX_SCALE);
        assert!(bounded(Some(0.0)) >= MIN_SCALE);
        assert_eq!(bounded(None), DEFAULT_SCALE);
    }
}
