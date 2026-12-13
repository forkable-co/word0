//! word0 backend — WordCraft's document engine on the forkable platform.
//!
//! Phase-1 backend: Axum + Postgres with row-level-security tenant isolation
//! (`zero-tenant`), session auth (`zero-auth`), the shared error contract
//! (`zero-http`), a documents resource, and the engine `/v1/convert` proof.
//!
//! Not yet wired (next slices): the Postgres-backed `zero-authz` tuple store +
//! grant routes (per-document sharing), OpenAPI, and the React surface.
#![forbid(unsafe_code)]

mod auth;
mod authz;
mod commands;
mod config;
mod error;
mod routes;

use anyhow::Context;
use sqlx::postgres::PgPoolOptions;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let cfg = config::Config::from_env()?;

    let pool = PgPoolOptions::new()
        .max_connections(cfg.max_connections)
        .connect(&cfg.database_url)
        .await
        .context("connecting to Postgres")?;

    sqlx::migrate!("./migrations")
        .run(&pool)
        .await
        .context("running migrations")?;

    let sessions = routes::session_layer(cfg.secure_cookies);
    let app = routes::router(pool, sessions);

    let listener = tokio::net::TcpListener::bind(&cfg.bind_addr)
        .await
        .with_context(|| format!("binding {}", cfg.bind_addr))?;
    tracing::info!("word0-server listening on http://{}", cfg.bind_addr);

    axum::serve(listener, app).await.context("server error")?;
    Ok(())
}
