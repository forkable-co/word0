//! HTTP surface for the document-command registry (`crate::commands`).
//!
//! `GET /v1/commands` lists the catalog (for UIs and agents to introspect).
//! `POST /v1/documents/{id}/commands` runs one command against a document:
//! authorize (`view` to run anything, `edit` for a writing command), load the
//! document, dispatch, and — for a write — persist the edited bytes. Load, edit
//! and save happen in one tenant transaction.
//!
//! Every response carries the document's `version`, a monotonic optimistic-
//! concurrency token. A writing request may include `expected_version`: if it is
//! present and no longer matches the stored version (a concurrent editor wrote in
//! between), the write is rejected with 409 Conflict instead of silently
//! clobbering that edit. A successful write bumps the version and returns the new
//! one, so a client can chain edits. Omitting `expected_version` is an
//! unconditional write (If-Match absent), kept for simple, single-writer clients.

use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;
use tower_sessions::Session;
use uuid::Uuid;
use wordcraft_doc::StoryRef;
use zero_authz::ObjectRef;
use zero_command::{CommandError, CommandMeta};

use crate::auth::require_user;
use crate::authz;
use crate::commands::{DocCtx, registry};
use crate::error::{AppError, Result};
use crate::routes::AppState;

/// OpenAPI mirror of `zero_command::CommandMeta` (an external type that cannot
/// derive `ToSchema` here), so the catalog's shape is in the published contract.
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
pub struct CommandMetaDoc {
    /// Command id, e.g. `document.get_text` or `engine.execute`.
    id: String,
    summary: String,
    /// Human-readable parameter shape.
    params: String,
    /// Whether the command mutates the document (needs `edit`).
    writes: bool,
    /// How much care the command needs before running: `safe`, `guarded` or
    /// `costly`. This server's commands are all `safe`.
    risk: String,
    // `zero_command::CommandMeta` also carries `description`, `param_schema` and
    // `scopes`; this server leaves them empty, so they are omitted from the JSON.
}

/// `GET /v1/commands` — the command catalog (id, summary, params, writes).
#[utoipa::path(
    get, path = "/v1/commands", tag = "commands",
    responses(
        (status = 200, description = "The editing-command catalog", body = Vec<CommandMetaDoc>),
        (status = 401, description = "No active session"),
    ),
)]
pub async fn list_commands(session: Session) -> Result<Json<Vec<CommandMeta>>> {
    require_user(&session).await?;
    Ok(Json(registry().metas()))
}

#[derive(Deserialize, utoipa::ToSchema)]
pub struct RunReq {
    /// Command id to run (see `GET /v1/commands`).
    command: String,
    /// Command parameters; shape depends on the command.
    #[serde(default)]
    #[schema(value_type = Object)]
    params: Value,
    /// Optimistic-concurrency guard for a writing command: the `version` the
    /// client last read. Absent = unconditional write.
    #[serde(default)]
    expected_version: Option<i64>,
}

/// Response of a command run: the document's (possibly bumped) version and the
/// command's own result payload.
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
pub struct CommandResult {
    /// Document version after the call (bumped if the command wrote).
    version: i64,
    /// The command's result; shape depends on the command.
    #[schema(value_type = Object)]
    result: Value,
}

/// Decide an optimistic-concurrency write against the stored version.
///
/// Absent expectation: unconditional (proceed). Present and equal: proceed.
/// Present and different: a concurrent write landed in between — conflict.
fn version_ok(expected: Option<i64>, current: i64) -> bool {
    match expected {
        None => true,
        Some(v) => v == current,
    }
}

/// `POST /v1/documents/{id}/commands` — run one command against the document.
#[utoipa::path(
    post, path = "/v1/documents/{id}/commands", tag = "commands",
    params(("id" = Uuid, Path, description = "Document id")),
    request_body = RunReq,
    responses(
        (status = 200, description = "Command ran; current/bumped version + result", body = CommandResult),
        (status = 400, description = "Unknown command or invalid parameters"),
        (status = 403, description = "A writing command but caller lacks edit"),
        (status = 404, description = "Document not found or not viewable"),
        (status = 409, description = "Stale expected_version (concurrent write)"),
    ),
)]
pub async fn run_command(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
    Json(req): Json<RunReq>,
) -> Result<Json<Value>> {
    let user = require_user(&session).await?;
    let reg = registry();
    let writes = reg
        .get(&req.command)
        .map(|c| c.meta().writes)
        .ok_or(AppError::BadRequest("unknown command"))?;

    // If the document has a live editing session with unsaved edits, flush it
    // first (write-behind) so this stateless command runs against the current
    // document. Done before opening this handler's transaction, not nested in it.
    crate::routes::live::flush_if_dirty(&st, user.tenant_id, id).await?;

    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;

    // Authorize: `view` to run anything (404 hides non-viewable docs), `edit` for
    // a writing command.
    let engine = authz::engine_for(&st.authz, &mut tx, user.tenant_id).await?;
    let obj = ObjectRef::new(authz::DOCUMENT, id);
    if !engine.check(user.tenant_id, user.user_id, authz::VIEW, &obj) {
        return Err(AppError::NotFound);
    }
    let can_edit = engine.check(user.tenant_id, user.user_id, authz::EDIT, &obj);
    if writes && !can_edit {
        return Err(AppError::Forbidden);
    }

    // Load the document (RLS-scoped) and its current version, and parse it.
    let row = sqlx::query("select bytes, format, version from documents where id = $1")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
    let row = row.ok_or(AppError::NotFound)?;
    let bytes: Vec<u8> = row.get("bytes");
    let format: String = row.get("format");
    let mut version: i64 = row.get("version");

    // Optimistic-concurrency guard: reject a stale write before touching the
    // document, so a concurrent editor's change is never silently overwritten.
    if writes && !version_ok(req.expected_version, version) {
        return Err(AppError::Conflict(
            "document was modified by another write; re-read and retry",
        ));
    }

    let doc = crate::doc_format::read(&format, &bytes)
        .map_err(|_| AppError::Internal(anyhow::anyhow!("stored document failed to parse")))?;
    let ctx = DocCtx::new_with_format(doc, &format);

    let result = reg
        .dispatch(&ctx, &req.command, req.params, can_edit)
        .await
        .map_err(map_cmd_err)?;

    // Persist a writing command's result back to the row, bumping the version —
    // in the document's own stored format.
    if writes {
        let doc = ctx.into_doc();
        let out = crate::doc_format::write(&format, &doc)
            .map_err(|e| AppError::Internal(anyhow::anyhow!("re-serialize failed: {e}")))?;
        let words = doc.plain_text(StoryRef::Body).split_whitespace().count() as i32;
        version = sqlx::query_scalar(
            "update documents set bytes = $1, byte_len = $2, word_count = $3, \
             version = version + 1, updated_at = now() where id = $4 returning version",
        )
        .bind(&out)
        .bind(out.len() as i32)
        .bind(words)
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(Json(json!({ "version": version, "result": result })))
}

pub(crate) fn map_cmd_err(e: CommandError) -> AppError {
    match e {
        CommandError::Unknown(_) => AppError::BadRequest("unknown command"),
        CommandError::BadParams(_) => AppError::BadRequest("invalid command parameters"),
        CommandError::Denied => AppError::Forbidden,
        CommandError::NotFound => AppError::NotFound,
        CommandError::Failed(_) => AppError::Internal(anyhow::anyhow!("command failed")),
    }
}

#[cfg(test)]
mod tests {
    use super::version_ok;

    #[test]
    fn version_guard_semantics() {
        // Absent expectation is an unconditional write.
        assert!(version_ok(None, 7));
        // Matching version proceeds.
        assert!(version_ok(Some(7), 7));
        // A stale expectation (someone else wrote in between) is a conflict.
        assert!(!version_ok(Some(6), 7));
        // A future/garbage expectation is likewise refused, never a write.
        assert!(!version_ok(Some(8), 7));
    }
}
