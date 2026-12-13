//! HTTP routes.
//!
//! `/v1/convert` is the stateless engine proof (no DB). `/v1/documents` is the
//! tenant-scoped resource: every DB access goes through `zero_tenant::begin_tenant`
//! so row-level security scopes it to one tenant.

mod convert;
mod documents;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::http::HeaderMap;
use axum::routing::{get, post};
use sqlx::PgPool;
use uuid::Uuid;

use crate::error::{AppError, Result};

const MAX_UPLOAD_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
}

pub fn router(pool: PgPool) -> Router {
    let state = AppState { pool };
    Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/v1/convert", post(convert::convert))
        .route(
            "/v1/documents",
            post(documents::create).get(documents::list),
        )
        .layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES))
        .with_state(state)
}

/// Resolve the active tenant for a request.
///
/// INTERIM: until `zero-auth` sessions are wired, the tenant is read from an
/// `X-Tenant-Id` header. This is scaffolding, not the auth model — it does not
/// authenticate a user or check membership; it only scopes RLS so the document
/// routes are exercisable. The auth slice replaces this with the session's
/// `CurrentUser { user_id, tenant_id }`.
pub(crate) fn tenant_from_headers(headers: &HeaderMap) -> Result<Uuid> {
    let raw = headers
        .get("x-tenant-id")
        .and_then(|v| v.to_str().ok())
        .ok_or(AppError::Unauthorized)?;
    Uuid::parse_str(raw).map_err(|_| AppError::BadRequest("invalid X-Tenant-Id"))
}
