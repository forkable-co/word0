//! HTTP surface for the document-command registry (`crate::commands`).
//!
//! `GET /v1/commands` lists the catalog (for UIs and agents to introspect).
//! `POST /v1/documents/{id}/commands` runs one command against a document:
//! authorize (`view` to run anything, `edit` for a writing command), load the
//! document, dispatch, and — for a write — persist the edited bytes. Load, edit
//! and save happen in one tenant transaction.

use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::Value;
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

/// `GET /v1/commands` — the command catalog (id, summary, params, writes).
pub async fn list_commands(session: Session) -> Result<Json<Vec<CommandMeta>>> {
    require_user(&session).await?;
    Ok(Json(registry().metas()))
}

#[derive(Deserialize)]
pub struct RunReq {
    command: String,
    #[serde(default)]
    params: Value,
}

/// `POST /v1/documents/{id}/commands` — run one command against the document.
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

    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;

    // Authorize: `view` to run anything (404 hides non-viewable docs), `edit` for
    // a writing command.
    let engine = authz::load_engine(&mut tx, user.tenant_id).await?;
    let obj = ObjectRef::new(authz::DOCUMENT, id);
    if !engine.check(user.tenant_id, user.user_id, authz::VIEW, &obj) {
        return Err(AppError::NotFound);
    }
    let can_edit = engine.check(user.tenant_id, user.user_id, authz::EDIT, &obj);
    if writes && !can_edit {
        return Err(AppError::Forbidden);
    }

    // Load the document (RLS-scoped) and parse it with the engine.
    let bytes: Option<Vec<u8>> = sqlx::query_scalar("select bytes from documents where id = $1")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
    let bytes = bytes.ok_or(AppError::NotFound)?;
    let doc = wordcraft_docx::read(&bytes)
        .map_err(|_| AppError::Internal(anyhow::anyhow!("stored document failed to parse")))?;
    let ctx = DocCtx::new(doc);

    let result = reg
        .dispatch(&ctx, &req.command, req.params, can_edit)
        .await
        .map_err(map_cmd_err)?;

    // Persist a writing command's result back to the row.
    if writes {
        let doc = ctx.into_doc();
        let out = wordcraft_docx::write(&doc)
            .map_err(|e| AppError::Internal(anyhow::anyhow!("re-serialize failed: {e:?}")))?;
        let words = doc.plain_text(StoryRef::Body).split_whitespace().count() as i32;
        sqlx::query(
            "update documents set bytes = $1, byte_len = $2, word_count = $3, updated_at = now() \
             where id = $4",
        )
        .bind(&out)
        .bind(out.len() as i32)
        .bind(words)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(Json(result))
}

fn map_cmd_err(e: CommandError) -> AppError {
    match e {
        CommandError::Unknown(_) => AppError::BadRequest("unknown command"),
        CommandError::BadParams(_) => AppError::BadRequest("invalid command parameters"),
        CommandError::Denied => AppError::Forbidden,
        CommandError::NotFound => AppError::NotFound,
        CommandError::Failed(_) => AppError::Internal(anyhow::anyhow!("command failed")),
    }
}
