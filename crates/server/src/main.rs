//! word0 backend — WordCraft's document engine on the forkable platform.
//!
//! Phase-1 backend: Axum + Postgres with row-level-security tenant isolation
//! (`zero-tenant`), session auth (`zero-auth`), the shared error contract
//! (`zero-http`), a documents resource, and the engine `/v1/convert` proof.
//!
//! Not yet wired (next slices): the React surface.
//!
//! `word0-server openapi` prints the OpenAPI 3.1 document to stdout and exits
//! (no database needed), so CI and the client generator can snapshot the contract.
#![forbid(unsafe_code)]

mod auth;
mod authz;
mod commands;
mod config;
mod doc_format;
mod error;
mod file0;
mod id0;
mod live;
mod openapi;
mod render_cache;
mod render_pool;
mod routes;
mod store;

use anyhow::Context;
use sqlx::postgres::PgPoolOptions;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // `openapi` subcommand: dump the contract and exit, before any DB work.
    if std::env::args().nth(1).as_deref() == Some("openapi") {
        use utoipa::OpenApi;
        let doc = openapi::ApiDoc::openapi()
            .to_pretty_json()
            .context("serializing OpenAPI document")?;
        println!("{doc}");
        return Ok(());
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    // Register word0's bundled metric-compatible fonts into the process-global FontDb before any
    // render runs, so the server draws (and measures caret/selection geometry) with the same faces
    // the wasm client rasterises with — see `word0-fonts`.
    word0_fonts::register();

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

    // The document backing store (ADR 0001), built once and shared by the router
    // and the idle sweeper so both read/write through the same store.
    let store: std::sync::Arc<dyn store::DocumentStore> =
        std::sync::Arc::new(store::pg::PgStore::new(pool.clone()));

    // Live editing sessions, with a sweeper that flushes then evicts idle ones.
    // Write-behind means an idle session may still hold unsaved edits, so the
    // sweeper flushes each before removing it (bare eviction would be lossy).
    let live = live::LiveStore::new();
    {
        let live = live.clone();
        let store = store.clone();
        tokio::spawn(async move {
            let ttl = std::time::Duration::from_secs(900);
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(60));
            loop {
                tick.tick().await;
                let n = routes::live::flush_and_evict_idle(&store, &live, ttl).await;
                if n > 0 {
                    tracing::debug!("flushed and swept {n} idle editing session(s)");
                }
            }
        });
    }

    // Optional id0 client path (0-contrib docs/platform-identity-and-shell.md): when
    // id0's JWKS is configured, word0 also accepts id0 bearer tokens. Default: off,
    // password login only.
    let id0 = match cfg.id0.as_ref() {
        Some(c) => {
            tracing::info!(
                "id0 client enabled: accepting id0 bearer tokens (issuer {}, audience {})",
                c.issuer,
                c.audience
            );
            Some(std::sync::Arc::new(id0::Verifier::from_config(c).await?))
        }
        None => {
            tracing::info!(
                "id0 client disabled (neither ID0_JWKS_URL nor ID0_JWKS_JSON set): password login only"
            );
            None
        }
    };

    // Optional file0 client: when FILE0_URL is set, word0 can browse and open
    // documents from the suite content plane. Default: off (suite library absent).
    let file0 = cfg.file0_url.as_ref().map(|url| {
        tracing::info!("file0 client enabled: suite library at {url}");
        std::sync::Arc::new(file0::Client::new(url.clone()))
    });

    let sessions = routes::session_layer(cfg.secure_cookies);
    let app = routes::router(pool, live, store, sessions, &cfg.web_dist, id0, file0);

    let listener = tokio::net::TcpListener::bind(&cfg.bind_addr)
        .await
        .with_context(|| format!("binding {}", cfg.bind_addr))?;
    tracing::info!("word0-server listening on http://{}", cfg.bind_addr);

    axum::serve(listener, app).await.context("server error")?;
    Ok(())
}
