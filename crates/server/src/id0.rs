//! Accepting id0 identity tokens — the flagged, additive client path.
//!
//! When configured with id0's JWKS (`config.id0`, from `ID0_JWKS_JSON`), word0 ALSO
//! accepts an id0-issued RS256 JWT on the `Authorization: Bearer` header. A
//! middleware validates it against the JWKS, projects the `(user, org)` into word0's
//! own tables, and establishes the session — so `require_user` and everything
//! downstream (RLS, `zero-authz`) are unchanged. Password login (`src/auth.rs`) is
//! untouched and stays the default; this path exists only when id0 is configured.
//!
//! Projection: word0 reuses id0's `sub`/`org` uuids directly as its own
//! `users.id`/`tenants.id`, so ids are consistent suite-wide and no mapping table is
//! needed. (An app whose ids weren't uuids would add a dedicated `app_user`
//! projection table instead — see 0-contrib `docs/platform-identity-and-shell.md` §6.)

use std::collections::HashMap;

use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::Request;
use axum::http::StatusCode;
use axum::http::header::AUTHORIZATION;
use axum::middleware::Next;
use axum::response::{IntoResponse, Redirect, Response};
use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use serde::Deserialize;
use tower_sessions::Session;
use uuid::Uuid;
use zero_auth::CurrentUser;

use crate::config::Id0Config;
use crate::error::AppError;
use crate::routes::AppState;

/// The product key word0 requires in a token's entitlements before serving it.
const PRODUCT: &str = "word0";

/// The subset of the Keycloak token word0 reads. The caller's org (word0's tenant)
/// and its entitlements come from Keycloak Organization membership — the
/// `organization` claim: `{ "<alias>": { "id": <uuid>, "entitlements": [...] } }`.
#[derive(Deserialize)]
struct Id0Claims {
    sub: String,
    #[serde(default)]
    email: String,
    #[serde(default)]
    name: String,
    /// Suite-wide language preference (Keycloak suiteLocale -> `locale` claim); empty when unset.
    #[serde(default)]
    locale: String,
    #[serde(default)]
    organization: HashMap<String, OrgClaim>,
}

/// One Keycloak Organization in the token's `organization` claim.
#[derive(Deserialize)]
struct OrgClaim {
    id: String,
    #[serde(default)]
    entitlements: Vec<String>,
}

impl Id0Claims {
    /// The caller's org — word0's tenant. The suite model is one org per user; if a
    /// token ever carries several, the first is used.
    fn org(&self) -> Option<&OrgClaim> {
        self.organization.values().next()
    }
}

/// Validates id0 tokens against id0's published JWKS. Built once at startup.
pub struct Verifier {
    keys: HashMap<String, DecodingKey>,
    validation: Validation,
}

impl Verifier {
    /// Build from config: use the inline JWKS JSON if given, else fetch it from the
    /// configured JWKS URL once at startup. (Key rotation currently surfaces as a 401
    /// the operator restarts on — the same posture as id0 itself.)
    pub async fn from_config(cfg: &Id0Config) -> anyhow::Result<Self> {
        let jwks_json = match (&cfg.jwks_json, &cfg.jwks_url) {
            (Some(json), _) => json.clone(),
            (None, Some(url)) => reqwest::Client::new()
                .get(url)
                .send()
                .await
                .map_err(|e| anyhow::anyhow!("fetching ID0_JWKS_URL {url}: {e}"))?
                .error_for_status()
                .map_err(|e| anyhow::anyhow!("fetching ID0_JWKS_URL {url}: {e}"))?
                .text()
                .await
                .map_err(|e| anyhow::anyhow!("reading ID0_JWKS_URL {url}: {e}"))?,
            (None, None) => anyhow::bail!("id0 config has neither ID0_JWKS_JSON nor ID0_JWKS_URL"),
        };
        Self::from_jwks_json(&jwks_json, &cfg.issuer, &cfg.audience)
    }

    /// Build from a JWKS JSON document and the expected issuer/audience.
    pub fn from_jwks_json(jwks_json: &str, issuer: &str, audience: &str) -> anyhow::Result<Self> {
        let doc: serde_json::Value = serde_json::from_str(jwks_json)
            .map_err(|e| anyhow::anyhow!("JWKS is not valid JSON: {e}"))?;
        let mut keys = HashMap::new();
        for k in doc["keys"].as_array().into_iter().flatten() {
            let (Some(kid), Some(n), Some(e)) =
                (k["kid"].as_str(), k["n"].as_str(), k["e"].as_str())
            else {
                continue;
            };
            let key = DecodingKey::from_rsa_components(n, e)
                .map_err(|e| anyhow::anyhow!("bad RSA key in JWKS: {e}"))?;
            keys.insert(kid.to_string(), key);
        }
        anyhow::ensure!(!keys.is_empty(), "JWKS contained no usable RSA keys");

        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_issuer(std::slice::from_ref(&issuer.to_string()));
        validation.set_audience(std::slice::from_ref(&audience.to_string()));
        Ok(Self { keys, validation })
    }

    /// Validate a token (signature, `kid`, `iss`, `aud`, `exp`) and return its claims.
    fn verify(&self, token: &str) -> Result<Id0Claims, AppError> {
        let header = jsonwebtoken::decode_header(token).map_err(|_| AppError::Unauthorized)?;
        let kid = header.kid.ok_or(AppError::Unauthorized)?;
        let key = self.keys.get(&kid).ok_or(AppError::Unauthorized)?;
        let data = jsonwebtoken::decode::<Id0Claims>(token, key, &self.validation)
            .map_err(|_| AppError::Unauthorized)?;
        Ok(data.claims)
    }
}

/// Middleware: when id0 is enabled and the request carries a valid id0 bearer token
/// (and isn't already session-authenticated), project the identity and set the
/// session so `require_user` picks it up. An absent or invalid token passes through
/// untouched — password-session auth still applies, so this never breaks a request.
pub async fn bearer_auth(
    State(state): State<AppState>,
    session: Session,
    req: Request<Body>,
    next: Next,
) -> Response {
    if let Some(verifier) = &state.id0 {
        let already = session.get::<Uuid>("uid").await.ok().flatten().is_some();
        if !already && let Some(token) = bearer(&req) {
            match verifier.verify(token) {
                Ok(claims) => match establish(&state, &session, &claims).await {
                    // Keep the raw token so word0 can act on file0 as this user
                    // (opening a suite-library document forwards it). Best-effort.
                    Ok(()) => {
                        let _ = session.insert(crate::file0::S_TOKEN, token).await;
                    }
                    Err(e) => {
                        tracing::debug!("id0 token validated but not established: {e:?}");
                    }
                },
                Err(_) => tracing::debug!("id0 bearer token rejected"),
            }
        }
    }
    next.run(req).await
}

fn bearer(req: &Request<Body>) -> Option<&str> {
    req.headers()
        .get(AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
}

/// Project an id0 identity into word0's tables and set the session. Idempotent: a
/// returning user just refreshes their profile. `CurrentUser` and RLS are unchanged
/// — word0's `tenant_id` is the id0 `org`, its `user_id` the id0 `sub`.
async fn establish(
    state: &AppState,
    session: &Session,
    claims: &Id0Claims,
) -> Result<(), AppError> {
    let Some(org) = claims.org() else {
        return Err(AppError::Forbidden); // no org membership → no tenant for the suite
    };
    if !org.entitlements.iter().any(|e| e == PRODUCT) {
        return Err(AppError::Forbidden); // the org isn't entitled to word0
    }
    let user_id: Uuid = claims.sub.parse().map_err(|_| AppError::Unauthorized)?;
    let org_id: Uuid = org.id.parse().map_err(|_| AppError::Unauthorized)?;

    // Org (tenant) + user are the global directory (no RLS); membership is tenant data.
    sqlx::query("insert into tenants (id, slug, name) values ($1, $2, $2) on conflict (id) do nothing")
        .bind(org_id)
        .bind(org_id.to_string())
        .execute(&state.pool)
        .await?;
    sqlx::query(
        "insert into users (id, email, display_name) values ($1, $2, $3) \
         on conflict (id) do update set email = excluded.email, display_name = excluded.display_name",
    )
    .bind(user_id)
    .bind(&claims.email)
    .bind(&claims.name)
    .execute(&state.pool)
    .await?;
    let mut tx = zero_tenant::begin_tenant(&state.pool, org_id).await?;
    sqlx::query(
        "insert into memberships (tenant_id, user_id, role) values ($1, $2, 'member') \
         on conflict (tenant_id, user_id) do nothing",
    )
    .bind(org_id)
    .bind(user_id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    // Stash the suite context the token carried (profile + the org's entitled
    // products) so `/v1/suite` can serve it to an in-app shell without re-reading
    // id0. Best-effort: failures here don't block the sign-in.
    let _ = session.insert(S_ENT, &org.entitlements).await;
    let _ = session.insert(S_EMAIL, &claims.email).await;
    let _ = session.insert(S_NAME, &claims.name).await;
    let _ = session.insert(S_LOCALE, &claims.locale).await;

    crate::auth::set_session(session, CurrentUser { user_id, tenant_id: org_id }).await
}

/// Session keys for the suite context an id0 token carried (read by `/v1/suite`).
const S_ENT: &str = "id0_ent";
const S_EMAIL: &str = "id0_email";
const S_NAME: &str = "id0_name";
const S_LOCALE: &str = "id0_locale";

/// `GET /v1/suite` — the signed-in user's cross-product context: profile, active
/// org, and the products the org is entitled to (so an in-app shell can render the
/// app switcher). Populated by the id0 client path; empty `products` for a plain
/// password session (no id0 token), where the suite shell simply shows this app.
#[derive(serde::Serialize)]
pub struct SuiteContext {
    authenticated: bool,
    org: Option<Uuid>,
    email: Option<String>,
    name: Option<String>,
    products: Vec<String>,
    /// The user's suite-wide language preference (`locale` claim), for the SPA to default to.
    locale: Option<String>,
}

pub async fn suite(session: Session) -> axum::Json<SuiteContext> {
    let org: Option<Uuid> = session.get("tid").await.unwrap_or(None);
    let products: Vec<String> = session.get(S_ENT).await.unwrap_or(None).unwrap_or_default();
    let email: Option<String> = session.get(S_EMAIL).await.unwrap_or(None);
    let name: Option<String> = session.get(S_NAME).await.unwrap_or(None);
    let locale: Option<String> = session
        .get::<String>(S_LOCALE)
        .await
        .unwrap_or(None)
        .filter(|s| !s.is_empty());
    axum::Json(SuiteContext {
        authenticated: org.is_some(),
        org,
        email,
        name,
        products,
        locale,
    })
}

/// `GET /enter?token=…` — a browser entry point for the Phase-0 portal/iframe flow:
/// validate an id0 token, establish the session, and redirect into the app. A
/// production gateway injects the token as a header instead of a URL parameter (a
/// token in a query is visible in logs), and full OIDC replaces this with the
/// authorization-code redirect — so this endpoint only does anything when id0 is
/// configured, and is the one browser-facing concession of the flagged client.
#[derive(Deserialize)]
pub struct EnterQuery {
    token: String,
    /// Optional deep-link: a file0 document id the shell asks word0 to open on
    /// arrival (clicking a `.docx` in the file0 library routes here). Threaded onto
    /// the post-login redirect as a query — a URL `#fragment` would be dropped across
    /// the server redirect — and the SPA reads `?open=` to import + open it. Validated
    /// as a uuid so it can't inject anything into the redirect target.
    #[serde(default)]
    open: Option<String>,
}

pub async fn enter(
    State(state): State<AppState>,
    session: Session,
    Query(q): Query<EnterQuery>,
) -> Response {
    if let Some(verifier) = &state.id0
        && let Ok(claims) = verifier.verify(&q.token)
        && establish(&state, &session, &claims).await.is_ok()
    {
        // Keep the raw token for later cross-app calls (opening a file0 document).
        let _ = session.insert(crate::file0::S_TOKEN, &q.token).await;
        let dest = match q.open.as_deref().and_then(|s| Uuid::parse_str(s).ok()) {
            Some(id) => format!("/app/?open={id}"),
            None => "/app/".to_string(),
        };
        return Redirect::to(&dest).into_response();
    }
    (StatusCode::UNAUTHORIZED, "id0 token rejected").into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    // A JWKS with one RSA key builds a verifier; an empty/garbage JWKS is rejected,
    // and a non-token string never validates. (The positive validate+project path is
    // covered end-to-end by the live id0↔word0 integration test — see the PR.)
    const SAMPLE_JWKS: &str = r#"{"keys":[{"kty":"RSA","use":"sig","alg":"RS256","kid":"id0-1","n":"0vx7agoebGcQSuuPiLJXZptN9nndrQmbXEps2aiAFbWhM78LhWx4cbbfAAtVT86zwu1RK7aPFFxuhDR1L6tSoc_BJECPebWKRXjBZCiFV4n3oknjhMstn64tZ_2W-5JsGY4Hc5n9yBXArwl93lqt7_RN5w6Cf0h4QyQ5v-65YGjQR0_FDW2QvzqY368QQMicAtaSqzs8KJZgnYb9c7d0zgdAZHzu6qMQvRL5hajrn1n91CbOpbISD08qNLyrdkt-bFTWhAI4vMQFh6WeZu0fM4lFd2NcRwr3XPksINHaQ-G_xBniIqbw0Ls1jF44-csFCur-kEgU8awapJzKnqDKgw","e":"AQAB"}]}"#;

    fn mkv(jwks: &str) -> anyhow::Result<Verifier> {
        Verifier::from_jwks_json(jwks, "id0", "0-suite")
    }

    #[test]
    fn builds_a_verifier_from_a_jwks() {
        let v = mkv(SAMPLE_JWKS).expect("verifier");
        assert!(v.keys.contains_key("id0-1"));
    }

    #[test]
    fn rejects_an_empty_or_garbage_jwks() {
        assert!(mkv(r#"{"keys":[]}"#).is_err());
        assert!(mkv("not json").is_err());
    }

    #[test]
    fn a_non_token_never_validates() {
        let v = mkv(SAMPLE_JWKS).unwrap();
        assert!(v.verify("not.a.jwt").is_err());
        assert!(v.verify("").is_err());
    }
}
