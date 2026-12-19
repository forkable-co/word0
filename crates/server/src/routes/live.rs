//! HTTP surface for live, per-document editing sessions (`crate::live`).
//!
//! `POST /v1/documents/{id}/session/open` starts (or rejoins) a live session and
//! returns the current document state. `POST …/session/run` runs a command
//! against that **persistent** session, so caret, selection and multi-step edits
//! compound across requests — unlike the stateless `…/commands` path. A writing
//! command re-serializes the document and saves it under an optimistic-
//! concurrency guard, bumping the version. `POST …/session/close` drops the
//! session (its last write is already saved).
//!
//! Authorization matches the rest of the documents resource: `view` to open or
//! run, `edit` for a writing command, 404 to hide non-viewable documents.

use axum::Json;
use axum::extract::{Path, State};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;
use std::sync::atomic::Ordering;
use tower_sessions::Session;
use uuid::Uuid;
use zero_authz::ObjectRef;

use crate::auth::require_user;
use crate::authz;
use crate::commands::{DocCtx, registry};
use crate::error::{AppError, Result};
use crate::live::Handle;
use crate::routes::AppState;
use crate::routes::commands::map_cmd_err;

/// Get the live session for `(tenant, id)`, loading the document from the store
/// (RLS-scoped) into a new one if none is live yet.
pub(crate) async fn ensure_handle(
    st: &AppState,
    tenant: Uuid,
    id: Uuid,
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
) -> Result<Handle> {
    if let Some(h) = st.live.get((tenant, id)) {
        return Ok(h);
    }
    let row = sqlx::query("select bytes, version from documents where id = $1")
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?;
    let row = row.ok_or(AppError::NotFound)?;
    let bytes: Vec<u8> = row.get("bytes");
    let version: i64 = row.get("version");
    let doc = wordcraft_docx::read(&bytes)
        .map_err(|_| AppError::Internal(anyhow::anyhow!("stored document failed to parse")))?;
    Ok(st
        .live
        .get_or_insert((tenant, id), DocCtx::new(doc), version))
}

/// The document state returned by open/run, as JSON.
fn state(handle: &Handle, result: Option<Value>) -> Result<Json<Value>> {
    let (text, paragraphs, words) = handle.ctx.snapshot().map_err(map_cmd_err)?;
    // Caret/selection geometry so the canvas can draw its overlay: the caret
    // moves (caret.set, arrows) are pure commands against this live session, so
    // its selection — and hence this geometry — persists across requests.
    let selection = handle.ctx.geometry().map_err(map_cmd_err)?;
    // Active character formatting at the caret, so the toolbar can reflect it.
    let format = handle.ctx.format_state().map_err(map_cmd_err)?;
    // Paragraph formatting at the caret (alignment, spacing, indents, list, style)
    // so the Paragraph dialog can pre-fill and the ribbon can show active state.
    let paragraph = handle.ctx.paragraph_state().map_err(map_cmd_err)?;
    // Commands the engine reports disabled in the current state, so the ribbon
    // can grey them out live (the disabled subset — usually small).
    let commands_disabled = handle.ctx.commands_disabled().map_err(map_cmd_err)?;
    let mut body = json!({
        "version": handle.version.load(Ordering::SeqCst),
        "text": text,
        "paragraphs": paragraphs,
        "words": words,
        "selection": selection,
        "format": format,
        "paragraph": paragraph,
        "commandsDisabled": commands_disabled,
    });
    if let Some(r) = result {
        body["result"] = r;
    }
    Ok(Json(body))
}

/// `POST /v1/documents/{id}/session/open` — start or rejoin a live editing session.
#[utoipa::path(
    post, path = "/v1/documents/{id}/session/open", tag = "editing",
    params(("id" = Uuid, Path, description = "Document id")),
    responses(
        (status = 200, description = "Live session state: version, text, counts"),
        (status = 404, description = "Not found or not viewable"),
    ),
)]
pub async fn open(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>> {
    let user = require_user(&session).await?;
    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let engine = authz::load_engine(&mut tx, user.tenant_id).await?;
    let obj = ObjectRef::new(authz::DOCUMENT, id);
    if !engine.check(user.tenant_id, user.user_id, authz::VIEW, &obj) {
        return Err(AppError::NotFound);
    }
    let handle = ensure_handle(&st, user.tenant_id, id, &mut tx).await?;
    // Sign this session's comments and tracked changes as the authenticated user
    // (server-side, so a tenant peer can't spoof another author). Read within the
    // tenant tx so RLS scopes it to this tenant. Re-applied on every open, so a
    // shared document attributes edits to whoever currently holds it open.
    let display_name: Option<String> =
        sqlx::query_scalar("select display_name from users where id = $1")
            .bind(user.user_id)
            .fetch_optional(&mut *tx)
            .await?;
    if let Some(name) = display_name {
        handle.ctx.set_author(&name).map_err(map_cmd_err)?;
    }
    tx.commit().await?;
    state(&handle, None)
}

#[derive(Deserialize)]
pub struct RunReq {
    command: String,
    #[serde(default)]
    params: Value,
    #[serde(default)]
    expected_version: Option<i64>,
}

/// `POST /v1/documents/{id}/session/run` — run a command against the live session.
#[utoipa::path(
    post, path = "/v1/documents/{id}/session/run", tag = "editing",
    params(("id" = Uuid, Path, description = "Document id")),
    responses(
        (status = 200, description = "Updated state: version, result, text, counts"),
        (status = 400, description = "Unknown command or invalid parameters"),
        (status = 403, description = "A writing command but caller lacks edit"),
        (status = 404, description = "Document not found or not viewable"),
        (status = 409, description = "Concurrent write; session dropped, reopen"),
    ),
)]
pub async fn run(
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
    let engine = authz::load_engine(&mut tx, user.tenant_id).await?;
    let obj = ObjectRef::new(authz::DOCUMENT, id);
    if !engine.check(user.tenant_id, user.user_id, authz::VIEW, &obj) {
        return Err(AppError::NotFound);
    }
    let can_edit = engine.check(user.tenant_id, user.user_id, authz::EDIT, &obj);
    if writes && !can_edit {
        return Err(AppError::Forbidden);
    }

    let handle = ensure_handle(&st, user.tenant_id, id, &mut tx).await?;

    // The engine's document revision before the command: comparing it afterwards
    // tells a command that actually changed the document from one that didn't.
    // `engine.execute` is marked `writes` because it *can* write, but most calls
    // through it are pure caret/selection moves; persisting (and bumping the
    // version) on those made every click re-serialize the whole .docx and forced
    // the client to re-render every page. Only a real change persists now.
    let rev_before = handle.ctx.doc_rev().map_err(map_cmd_err)?;

    // Run against the persistent session: the caret/selection it left after the
    // last call are still in place, so edits compound.
    let result = reg
        .dispatch(handle.ctx.as_ref(), &req.command, req.params, can_edit)
        .await
        .map_err(map_cmd_err)?;

    let mutated = writes && handle.ctx.doc_rev().map_err(map_cmd_err)? != rev_before;

    if mutated {
        let base = handle.version.load(Ordering::SeqCst);
        if req.expected_version.is_some_and(|ev| ev != base) {
            // Another writer moved the stored version; the live doc is now ahead of
            // a document it no longer matches. Drop it so the next open reloads.
            st.live.remove((user.tenant_id, id));
            return Err(AppError::Conflict(
                "document was modified by another write; reopen the session",
            ));
        }
        let (_, _, words) = handle.ctx.snapshot().map_err(map_cmd_err)?;
        let out = handle.ctx.serialize_docx().map_err(map_cmd_err)?;
        let new_version: Option<i64> = sqlx::query_scalar(
            "update documents set bytes = $1, byte_len = $2, word_count = $3, \
             version = version + 1, updated_at = now() where id = $4 and version = $5 \
             returning version",
        )
        .bind(&out)
        .bind(out.len() as i32)
        .bind(words as i32)
        .bind(id)
        .bind(base)
        .fetch_optional(&mut *tx)
        .await?;
        match new_version {
            Some(v) => handle.version.store(v, Ordering::SeqCst),
            None => {
                st.live.remove((user.tenant_id, id));
                return Err(AppError::Conflict(
                    "document was modified by another write; reopen the session",
                ));
            }
        }
    }
    tx.commit().await?;
    state(&handle, Some(result))
}

/// `POST /v1/documents/{id}/session/close` — drop the live session (its last
/// write is already persisted). Idempotent.
#[utoipa::path(
    post, path = "/v1/documents/{id}/session/close", tag = "editing",
    params(("id" = Uuid, Path, description = "Document id")),
    responses((status = 200, description = "Session closed (or was not open)")),
)]
pub async fn close(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>> {
    let user = require_user(&session).await?;
    st.live.remove((user.tenant_id, id));
    Ok(Json(json!({ "ok": true })))
}
