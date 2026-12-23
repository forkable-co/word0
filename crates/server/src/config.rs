//! Process configuration, entirely from the environment (12-factor; Docker-friendly).

/// Server configuration.
pub struct Config {
    /// Postgres connection string. MUST point at the NOSUPERUSER app role so RLS
    /// is enforced (a superuser connection silently bypasses row-level security).
    pub database_url: String,
    /// Address to bind the HTTP server to.
    pub bind_addr: String,
    /// Postgres connection-pool size.
    pub max_connections: u32,
    /// Mark the session cookie `Secure` (set in production behind HTTPS).
    pub secure_cookies: bool,
    /// Directory holding the built SPA (`web/dist`), served under `/app`. When it
    /// does not exist (e.g. the frontend hasn't been built), `/app` simply 404s.
    pub web_dist: String,
    /// When set, word0 also accepts an id0-issued session token (0-contrib
    /// `docs/platform-identity-and-shell.md`). Unset (the default) → word0 runs its
    /// own password login exactly as before; this is purely additive.
    pub id0: Option<Id0Config>,
}

/// Settings for accepting id0 identity tokens. Enabled by providing id0's JWKS
/// (the public keys that validate its tokens). Phase 0: the JWKS is configured
/// statically; a later slice can fetch and rotate it from id0's JWKS URL.
pub struct Id0Config {
    /// id0's JWKS document (JSON) — the public keys word0 validates tokens with.
    pub jwks_json: String,
    /// The `iss` claim word0 requires.
    pub issuer: String,
    /// The `aud` claim word0 requires.
    pub audience: String,
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        Ok(Self {
            database_url: std::env::var("DATABASE_URL")
                .map_err(|_| anyhow::anyhow!("DATABASE_URL must be set"))?,
            bind_addr: std::env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:8099".to_string()),
            max_connections: std::env::var("MAX_CONNECTIONS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(5),
            secure_cookies: std::env::var("SECURE_COOKIES")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false),
            web_dist: std::env::var("WEB_DIST").unwrap_or_else(|_| "web/dist".to_string()),
            id0: std::env::var("ID0_JWKS_JSON").ok().map(|jwks_json| Id0Config {
                jwks_json,
                issuer: std::env::var("ID0_ISSUER").unwrap_or_else(|_| "id0".to_string()),
                audience: std::env::var("ID0_AUDIENCE").unwrap_or_else(|_| "0-suite".to_string()),
            }),
        })
    }
}
