//! word0 backend — WordCraft's document engine on the forkable platform.
//!
//! Phase-1 skeleton: Axum + Postgres with row-level-security tenant isolation
//! (`zero-tenant`), the shared error contract (`zero-http`), a documents resource,
//! and the engine `/v1/convert` proof carried over from the Phase-0 spike.
//!
//! Not yet wired (next slices): `zero-auth` sessions/signup/login (the document
//! routes take the tenant from a header as an explicit interim), the
//! Postgres-backed `zero-authz` tuple store + grant routes, OpenAPI, and the
//! React surface.
#![forbid(unsafe_code)]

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

    let app = routes::router(pool);

    let listener = tokio::net::TcpListener::bind(&cfg.bind_addr)
        .await
        .with_context(|| format!("binding {}", cfg.bind_addr))?;
    tracing::info!("word0-server listening on http://{}", cfg.bind_addr);

    axum::serve(listener, app).await.context("server error")?;
    Ok(())
}
