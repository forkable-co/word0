//! HTTP routes.
//!
//! `/v1/auth/*` is session-based authentication. `/v1/convert` is the stateless
//! engine proof (no DB, no auth). `/v1/documents` is the tenant-scoped resource:
//! the active tenant comes from the caller's session, and every DB access goes
//! through `zero_tenant::begin_tenant` so row-level security scopes it.

pub(crate) mod commands;
pub(crate) mod convert;
pub(crate) mod documents;
pub(crate) mod live;
pub(crate) mod pages;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Redirect};
use axum::routing::{get, post};
use sqlx::PgPool;
use tower_http::services::ServeDir;
use tower_sessions::{MemoryStore, SessionManagerLayer};

const MAX_UPLOAD_BYTES: usize = 32 * 1024 * 1024;

/// Byte cap for the rendered-page cache. ~256 MiB holds a few thousand page
/// PNGs; FIFO eviction past it only costs a re-render.
const RENDER_CACHE_BYTES: usize = 256 * 1024 * 1024;

/// How long a tenant's built permission engine is reused before it is reloaded
/// from Postgres. Short: a grant change invalidates the cache explicitly, so this
/// is only a backstop (and bounds how stale a check can be if an invalidation is
/// ever missed). Long enough that a burst of keystrokes reloads grants at most
/// once across it.
const AUTHZ_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(5);

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    /// The document backing store (ADR 0001). Today a `PgStore` over `pool`; the
    /// seam cloud/local stores will implement. Byte reads go through this; the
    /// write/create paths are migrated in later steps.
    pub store: std::sync::Arc<dyn crate::store::DocumentStore>,
    /// Live, per-document editing sessions (caret/selection persist across calls).
    pub live: crate::live::LiveStore,
    /// Per-`(tenant, document)` live patch channels: a write publishes the new
    /// version here and every watcher (the `…/session/events` SSE stream) refreshes.
    pub channels: crate::live::LiveChannels,
    /// Cache of rendered page PNGs, keyed by content fingerprint; shared across
    /// all viewers of a document (they share one live session, so one fingerprint
    /// per page), so a page is rendered once and served to everyone.
    pub render_cache: crate::render_cache::RenderCache,
    /// Bounded executor for page renders: runs them off the async workers and
    /// caps how many execute at once, so a reflow burst degrades gracefully
    /// instead of oversubscribing the CPU and starving the editing path.
    pub render_pool: crate::render_pool::RenderPool,
    /// Short-lived per-tenant cache of built permission engines, so a request
    /// (every keystroke on the live path) doesn't reload the tenant's grant set
    /// from Postgres to re-confirm a permission that hasn't changed.
    pub authz: crate::authz::AuthzCache,
    /// When set, word0 also accepts id0-issued bearer tokens (validated against
    /// id0's JWKS). `None` → password login only. The `bearer_auth` middleware
    /// reads this; everything else is unchanged.
    pub id0: Option<std::sync::Arc<crate::id0::Verifier>>,
    /// When set, word0 is a client of file0 (the suite document service): the
    /// `/v1/file0/*` routes browse and open documents from the shared content plane.
    /// `None` → those routes return empty/404 and the SPA hides the suite library.
    pub file0: Option<std::sync::Arc<crate::file0::Client>>,
}

/// Build the session-manager layer.
///
/// Uses an in-memory store: sessions are per-process and lost on restart — fine
/// for a single-process deployment. A Postgres-backed store (survives restart,
/// shared across replicas) is blocked on a session store compatible with
/// sqlx 0.9; see the note in the workspace `Cargo.toml`.
pub fn session_layer(secure_cookies: bool) -> SessionManagerLayer<MemoryStore> {
    SessionManagerLayer::new(MemoryStore::default()).with_secure(secure_cookies)
}

pub fn router(
    pool: PgPool,
    live: crate::live::LiveStore,
    store: std::sync::Arc<dyn crate::store::DocumentStore>,
    sessions: SessionManagerLayer<MemoryStore>,
    web_dist: &str,
    id0: Option<std::sync::Arc<crate::id0::Verifier>>,
    file0: Option<std::sync::Arc<crate::file0::Client>>,
) -> Router {
    let state = AppState {
        store,
        pool,
        live,
        channels: crate::live::LiveChannels::new(),
        render_cache: crate::render_cache::RenderCache::new(RENDER_CACHE_BYTES),
        render_pool: crate::render_pool::RenderPool::new(
            crate::render_pool::default_concurrency(),
        ),
        authz: crate::authz::AuthzCache::new(AUTHZ_CACHE_TTL),
        id0,
        file0,
    };

    // The built SPA under /app: real files in /app/assets/* are served from disk;
    // any other /app path (the SPA's own client-side routes) serves index.html
    // with 200 so the app boots and routes client-side. A top-level fallback does
    // the index serving (ServeDir's own not_found_service forces a 404 status).
    // index.html is read once at build time; if the frontend isn't built it is
    // absent and /app paths 404, leaving the API unaffected. A non-/app unmatched
    // path (e.g. an unknown /v1 route) stays a plain 404.
    let i18n_dir = std::env::var("I18N_DIR").unwrap_or_else(|_| format!("{web_dist}/i18n"));
        let index_html = std::fs::read_to_string(format!("{web_dist}/index.html"))
        .ok()
        .map(inject_suite_widget)
        .map(inject_suite_locales)
        .map(|h| inject_suite_locales_index(h, &i18n_dir));
    let spa_fallback = move |uri: axum::http::Uri| {
        let html = index_html.clone();
        async move {
            match html {
                Some(h) if uri.path().starts_with("/app") => Html(h).into_response(),
                _ => StatusCode::NOT_FOUND.into_response(),
            }
        }
    };

    Router::new()
        .route("/health", get(|| async { "ok" }))
        // `/` redirects to the SPA; its hashed assets come from disk.
        .route("/", get(|| async { Redirect::temporary("/app/") }))
        // Serve a precompressed `.br`/`.gz` sibling when the browser accepts it (the
        // production build writes them, see web/scripts/compress-dist.sh) — the ~60 MB
        // wasm engine ships to the client as ~10 MB brotli. Falls back to the raw file.
        .nest_service(
            "/app/assets",
            ServeDir::new(format!("{web_dist}/assets"))
                .precompressed_br()
                .precompressed_gzip(),
        )
        .route("/v1/auth/signup", post(crate::auth::signup))
        .route("/v1/auth/login", post(crate::auth::login))
        .route("/v1/auth/logout", post(crate::auth::logout))
        .route("/v1/auth/me", get(crate::auth::me))
        .route("/v1/suite", get(crate::id0::suite))
        .route("/enter", get(crate::id0::enter))
        .route("/v1/file0/documents", get(crate::file0::library))
        .route("/v1/file0/documents/{id}/open", post(crate::file0::open))
        .route("/v1/documents/{id}/save-to-suite", post(crate::file0::save))
        .route(
            "/v1/documents/{id}/lock",
            post(crate::file0::lock).delete(crate::file0::unlock),
        )
        .route("/v1/convert", post(convert::convert))
        .route("/v1/openapi.json", get(crate::openapi::openapi_json))
        .route(
            "/v1/documents",
            post(documents::create).get(documents::list),
        )
        .route("/v1/documents/{id}", get(documents::get_one))
        .route("/v1/documents/{id}/pdf", get(documents::get_pdf))
        .route("/v1/documents/{id}/raw", get(documents::get_raw))
        .route("/v1/documents/{id}/download", get(documents::get_download))
        .route("/v1/documents/{id}/compare", post(documents::compare))
        .route(
            "/v1/documents/{id}/compare/upload",
            post(documents::compare_upload),
        )
        .route("/v1/documents/{id}/pages", get(pages::page_info))
        .route("/v1/documents/{id}/pages/{page}", get(pages::page_png))
        .route("/v1/documents/{id}/inspect", get(pages::document_inspect))
        .route(
            "/v1/documents/{id}/objects/{index}/embedded",
            get(pages::document_embedded),
        )
        .route(
            "/v1/documents/{id}/grants",
            post(documents::add_grant).delete(documents::remove_grant),
        )
        .route("/v1/commands", get(commands::list_commands))
        .route("/v1/documents/{id}/commands", post(commands::run_command))
        .route("/v1/documents/{id}/session/open", post(live::open))
        .route("/v1/documents/{id}/session/run", post(live::run))
        .route("/v1/documents/{id}/session/close", post(live::close))
        .route("/v1/documents/{id}/session/events", get(live::events))
        .nest_service("/app/i18n", ServeDir::new(&i18n_dir))
        .fallback(spa_fallback)
        .layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES))
        // Runs inside the session layer (so `Session` is available): when id0 is
        // enabled, a valid id0 bearer token establishes the session. A no-op when
        // id0 is unset or no/invalid token is present.
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            crate::id0::bearer_auth,
        ))
        .layer(sessions)
        .with_state(state)
}

/// Inject the suite monitor-widget config into the served index.html, if configured.
/// When TYPE0_WIDGET_URL + TYPE0_WIDGET_CHANNEL are set, emit a window.__TYPE0_WIDGET__
/// global that the shared kit's autoMountSupportWidget (@forkable-co/ui) reads to load
/// type0's widget with telemetry. Unset => unchanged. Values are operator-set env.
fn inject_suite_widget(html: String) -> String {
    let (Ok(url), Ok(channel)) = (
        std::env::var("TYPE0_WIDGET_URL"),
        std::env::var("TYPE0_WIDGET_CHANNEL"),
    ) else {
        return html;
    };
    if url.is_empty() || channel.is_empty() {
        return html;
    }
    let telemetry = std::env::var("TYPE0_WIDGET_TELEMETRY")
        .map(|v| v != "false" && v != "0")
        .unwrap_or(true);
    let cfg = serde_json::json!({ "baseUrl": url, "channelToken": channel, "telemetry": telemetry });
    let snippet = format!("<script>window.__TYPE0_WIDGET__={cfg};</script>");
    match html.rfind("</head>") {
        Some(i) => { let mut s = html; s.insert_str(i, &snippet); s }
        None => format!("{snippet}{html}"),
    }
}


/// Inject the install's enabled-locales allowlist into the served index.html.
///
/// `SUITE_LOCALES` (comma-separated locale codes, operator-set env) emits a
/// `window.__SUITE_LOCALES__` global that the i18n runtime reads to restrict the
/// language picker to exactly the locales this install enables. Unset or empty =>
/// returned unchanged (the app offers every embedded locale). English is always
/// available regardless. Values are operator-set env, not user input.
/// Inject the central-serving locale index into the served index.html.
///
/// Central serving does not bake catalogs into the image: an init-container (the
/// 0-i18n catalog image) writes the enabled locales to the I18N_DIR volume, whose
/// `locales.json` ([{locale,name}]) we serve at <base>/i18n and also inject here as
/// `window.__SUITE_LOCALES_INDEX__` so the runtime can build the picker before any
/// catalog fetch. Absent (an embedded/standalone build) => returned unchanged and
/// the SPA uses its bundled index. The file is operator-provisioned, not user input.
fn inject_suite_locales_index(html: String, i18n_dir: &str) -> String {
    let Ok(raw) = std::fs::read_to_string(format!("{i18n_dir}/locales.json")) else {
        return html;
    };
    let raw = raw.trim();
    if raw.is_empty() || raw == "[]" {
        return html;
    }
    let snippet = format!("<script>window.__SUITE_LOCALES_INDEX__={raw};</script>");
    match html.rfind("</head>") {
        Some(i) => {
            let mut s = html;
            s.insert_str(i, &snippet);
            s
        }
        None => format!("{snippet}{html}"),
    }
}

fn inject_suite_locales(html: String) -> String {
    let Ok(raw) = std::env::var("SUITE_LOCALES") else {
        return html;
    };
    let locales: Vec<String> = raw
        .split(',')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if locales.is_empty() {
        return html;
    }
    let snippet = format!(
        "<script>window.__SUITE_LOCALES__={};</script>",
        serde_json::json!(locales)
    );
    match html.rfind("</head>") {
        Some(i) => {
            let mut s = html;
            s.insert_str(i, &snippet);
            s
        }
        None => format!("{snippet}{html}"),
    }
}
