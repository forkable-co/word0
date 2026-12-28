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
    /// Base URL of the suite document service (file0), e.g. `http://file0:8100`. When
    /// set, word0 can browse and open documents from the shared content plane. Unset
    /// → the suite-library features are simply absent.
    pub file0_url: Option<String>,
}

/// Settings for accepting identity-provider (Keycloak) tokens. Enabled by providing
/// the provider's JWKS — either a URL to fetch at startup (`ID0_JWKS_URL`, e.g.
/// `{keycloak}/realms/forkable/protocol/openid-connect/certs`) or the JSON inline
/// (`ID0_JWKS_JSON`). The URL is preferred: no paste, and it tracks key material.
pub struct Id0Config {
    /// The JWKS as JSON, if configured inline.
    pub jwks_json: Option<String>,
    /// The JWKS URL to fetch at startup, if configured.
    pub jwks_url: Option<String>,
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
            id0: {
                let jwks_json = std::env::var("ID0_JWKS_JSON").ok().filter(|s| !s.is_empty());
                let jwks_url = std::env::var("ID0_JWKS_URL").ok().filter(|s| !s.is_empty());
                (jwks_json.is_some() || jwks_url.is_some()).then(|| Id0Config {
                    jwks_json,
                    jwks_url,
                    issuer: std::env::var("ID0_ISSUER").unwrap_or_else(|_| "id0".to_string()),
                    audience: std::env::var("ID0_AUDIENCE").unwrap_or_else(|_| "0-suite".to_string()),
                })
            },
            file0_url: std::env::var("FILE0_URL").ok().filter(|s| !s.is_empty()),
        })
    }
}
