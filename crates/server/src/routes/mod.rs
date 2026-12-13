//! HTTP routes.
//!
//! `/v1/auth/*` is session-based authentication. `/v1/convert` is the stateless
//! engine proof (no DB, no auth). `/v1/documents` is the tenant-scoped resource:
//! the active tenant comes from the caller's session, and every DB access goes
//! through `zero_tenant::begin_tenant` so row-level security scopes it.

pub(crate) mod commands;
pub(crate) mod convert;
pub(crate) mod documents;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{get, post};
use sqlx::PgPool;
use tower_sessions::{MemoryStore, SessionManagerLayer};

const MAX_UPLOAD_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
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

pub fn router(pool: PgPool, sessions: SessionManagerLayer<MemoryStore>) -> Router {
    let state = AppState { pool };
    Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/v1/auth/signup", post(crate::auth::signup))
        .route("/v1/auth/login", post(crate::auth::login))
        .route("/v1/auth/logout", post(crate::auth::logout))
        .route("/v1/auth/me", get(crate::auth::me))
        .route("/v1/convert", post(convert::convert))
        .route("/v1/openapi.json", get(crate::openapi::openapi_json))
        .route(
            "/v1/documents",
            post(documents::create).get(documents::list),
        )
        .route("/v1/documents/{id}", get(documents::get_one))
        .route(
            "/v1/documents/{id}/grants",
            post(documents::add_grant).delete(documents::remove_grant),
        )
        .route("/v1/commands", get(commands::list_commands))
        .route("/v1/documents/{id}/commands", post(commands::run_command))
        .layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES))
        .layer(sessions)
        .with_state(state)
}
