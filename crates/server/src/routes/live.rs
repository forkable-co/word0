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
use axum::response::sse::{Event, KeepAlive, Sse};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;
use std::convert::Infallible;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::{Stream, StreamExt};
use tower_sessions::Session;
use uuid::Uuid;
use zero_authz::ObjectRef;

use crate::auth::require_user;
use crate::authz;
use crate::commands::{DocCtx, registry};
use crate::error::{AppError, Result};
use crate::live::{Handle, LiveDoc, LiveHandleExt, LiveStore, Patch};
use crate::routes::AppState;
use crate::routes::commands::map_cmd_err;
use crate::store::{DocBody, DocumentStore, Written};
use zero_command::Registry;

/// How long after the last edit a live session is persisted to Postgres. Edits
/// apply to the in-memory session instantly and return; this debounce coalesces a
/// burst of keystrokes into one write-behind flush, so a document is serialized
/// and written to the database at most about once per second of active typing
/// instead of on every character. A crash loses at most this window of edits —
/// standard autosave behaviour. `close` and idle-eviction flush synchronously.
const FLUSH_DEBOUNCE: Duration = Duration::from_millis(1000);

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
    let row = sqlx::query("select bytes, format, version from documents where id = $1")
        .bind(id)
        .fetch_optional(&mut **tx)
        .await?;
    let row = row.ok_or(AppError::NotFound)?;
    let bytes: Vec<u8> = row.get("bytes");
    let format: String = row.get("format");
    let version: i64 = row.get("version");
    let doc = crate::doc_format::read(&format, &bytes)
        .map_err(|_| AppError::Internal(anyhow::anyhow!("stored document failed to parse")))?;
    Ok(st.live.get_or_insert(
        (tenant, id),
        LiveDoc::new(DocCtx::new_with_format(doc, &format), version),
        version,
    ))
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
    // The server's font-substitution set, so the client can decide whether its local render matches
    // the server's (the parity gate): it compares this with its own bundle-only substitutions.
    let font_subst = handle.ctx.missing_fonts().map_err(map_cmd_err)?;
    let mut body = json!({
        "version": handle.version.load(Ordering::SeqCst),
        "text": text,
        "paragraphs": paragraphs,
        "words": words,
        "selection": selection,
        "format": format,
        "paragraph": paragraph,
        "commandsDisabled": commands_disabled,
        "fontSubst": font_subst,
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
    let engine = authz::engine_for(&st.authz, &mut tx, user.tenant_id).await?;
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
    // Marked `writes` only means the command *may* change the document; whether it
    // actually did is decided by comparing the engine revision across the dispatch
    // (`engine.execute` carries caret moves and real edits alike). An unknown
    // command is rejected before any session or DB work.
    let writes = reg
        .get(&req.command)
        .map(|c| c.meta().writes)
        .ok_or(AppError::BadRequest("unknown command"))?;
    let obj = ObjectRef::new(authz::DOCUMENT, id);

    // Fast path: an already-open session whose tenant permissions are cached runs
    // entirely in memory — no tenant transaction, no grant reload, and (thanks to
    // write-behind) no synchronous persist even for a write. This is the
    // per-keystroke path: caret moves, selection, and typing.
    if let (Some(handle), Some(engine)) =
        (st.live.get((user.tenant_id, id)), st.authz.get(user.tenant_id))
    {
        if !engine.check(user.tenant_id, user.user_id, authz::VIEW, &obj) {
            return Err(AppError::NotFound);
        }
        let can_edit = engine.check(user.tenant_id, user.user_id, authz::EDIT, &obj);
        return run_on_session(&st, user.tenant_id, id, &handle, &reg, req, writes, can_edit).await;
    }

    // Slow path: the session isn't open yet, or the tenant's permissions aren't
    // cached (first use, or the TTL lapsed). Open a tenant transaction, load+cache
    // the engine, and ensure the session (which reads the stored document). The
    // transaction does only reads here — the edit itself is persisted later by the
    // write-behind flush.
    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let engine = authz::engine_for(&st.authz, &mut tx, user.tenant_id).await?;
    if !engine.check(user.tenant_id, user.user_id, authz::VIEW, &obj) {
        return Err(AppError::NotFound);
    }
    let can_edit = engine.check(user.tenant_id, user.user_id, authz::EDIT, &obj);
    let handle = ensure_handle(&st, user.tenant_id, id, &mut tx).await?;
    tx.commit().await?;
    run_on_session(&st, user.tenant_id, id, &handle, &reg, req, writes, can_edit).await
}

/// Run one command against an open live session (shared by both `run` paths).
/// Enforces edit permission and the optimistic-concurrency guard, dispatches, and
/// — if the document actually changed — bumps the in-memory version and schedules
/// a debounced write-behind flush. It never writes to Postgres synchronously.
#[allow(clippy::too_many_arguments)]
async fn run_on_session(
    st: &AppState,
    tenant: Uuid,
    id: Uuid,
    handle: &Handle,
    reg: &Registry<DocCtx>,
    req: RunReq,
    writes: bool,
    can_edit: bool,
) -> Result<Json<Value>> {
    if writes && !can_edit {
        return Err(AppError::Forbidden);
    }
    // Optimistic concurrency: reject a write issued against a stale version before
    // it is applied, so a stale edit is never merged into the shared session; the
    // client resyncs by reopening. Only writes are guarded — a caret move carries a
    // version too but does not need it.
    if writes
        && req
            .expected_version
            .is_some_and(|ev| ev != handle.version.load(Ordering::SeqCst))
    {
        return Err(AppError::Conflict(
            "document changed since your last sync; reopen the session",
        ));
    }

    let rev_before = handle.ctx.doc_rev().map_err(map_cmd_err)?;
    let result = reg
        .dispatch(&handle.ctx.doc, &req.command, req.params, can_edit)
        .await
        .map_err(map_cmd_err)?;
    let mutated = writes && handle.ctx.doc_rev().map_err(map_cmd_err)? != rev_before;

    if mutated {
        // Apply now (in memory), persist later. Bump the in-memory version so the
        // client refetches page fingerprints immediately, and schedule the flush.
        let v = handle.version.fetch_add(1, Ordering::SeqCst) + 1;
        schedule_flush(st, tenant, id, handle.clone());
        // Tell every other watcher of this document that it moved, so they re-open
        // and re-fetch their pages (best-effort; no watchers = no-op). The writer's
        // own `…/session/events` stream echoes this back as a version-equal patch,
        // which its client ignores.
        st.channels.broadcast((tenant, id), Patch { version: v });
    }
    state(handle, Some(result))
}

/// Schedule a debounced write-behind flush. Coalesces a burst of edits: each call
/// bumps a generation, and only the latest-scheduled flush (whose generation still
/// matches after the debounce) persists — so continuous typing writes to Postgres
/// about once per `FLUSH_DEBOUNCE`, not once per keystroke.
fn schedule_flush(st: &AppState, tenant: Uuid, id: Uuid, handle: Handle) {
    let g = handle.ctx.flush.generation.fetch_add(1, Ordering::SeqCst) + 1;
    let store = st.store.clone();
    let live = st.live.clone();
    tokio::spawn(async move {
        tokio::time::sleep(FLUSH_DEBOUNCE).await;
        if handle.ctx.flush.generation.load(Ordering::SeqCst) != g {
            return; // a newer edit arrived; its own timer will flush.
        }
        if let Err(e) = flush_once(&store, &live, tenant, id, &handle).await {
            tracing::warn!("write-behind flush failed for document {id}: {e}");
        }
    });
}

/// Persist the live document to Postgres if it is ahead of the stored version.
/// Serialized per session so two flushes never race the stored-version guard, and
/// a no-op when already clean. A guard miss means an external writer moved the
/// stored document, so the live session is dropped and the next open reloads.
async fn flush_once(
    store: &Arc<dyn DocumentStore>,
    live: &LiveStore,
    tenant: Uuid,
    id: Uuid,
    handle: &Handle,
) -> Result<()> {
    let _guard = handle.ctx.flush.lock.lock().await;
    let target = handle.version.load(Ordering::SeqCst);
    let base = handle.ctx.flush.persisted.load(Ordering::SeqCst);
    if target <= base {
        return Ok(());
    }
    let (_, _, words) = handle.ctx.snapshot().map_err(map_cmd_err)?;
    // Persist in the document's own stored format (write-behind); docx keeps its
    // exact previous path, other formats serialise through the gateway. The store
    // write is guarded on `base` (the version we last persisted); a conflict means
    // an external writer moved it, so we drop the live session and resync.
    let out = handle.ctx.serialize().map_err(map_cmd_err)?;
    let body = DocBody {
        bytes: &out,
        word_count: words as i32,
        version: target,
    };
    match store.write(tenant, id, body, base).await? {
        Written::Ok(v) => {
            handle.ctx.flush.persisted.store(v, Ordering::SeqCst);
            Ok(())
        }
        Written::Conflict => {
            live.remove((tenant, id));
            Err(AppError::Conflict("document was modified by another writer"))
        }
    }
}

/// Flush a document's live session now if it holds unsaved edits. Call before any
/// path that reads the stored bytes (export, inspect, compare, download) so those
/// never serve a document that lags the live session.
pub(crate) async fn flush_if_dirty(st: &AppState, tenant: Uuid, id: Uuid) -> Result<()> {
    if let Some(handle) = st.live.get((tenant, id)) {
        if handle.dirty() {
            flush_once(&st.store, &st.live, tenant, id, &handle).await?;
        }
    }
    Ok(())
}

/// Flush and then evict sessions idle for at least `ttl`, so write-behind eviction
/// stays lossless (a bare `LiveStore::sweep` would drop unsaved edits).
pub(crate) async fn flush_and_evict_idle(
    store: &Arc<dyn DocumentStore>,
    live: &LiveStore,
    ttl: Duration,
) -> usize {
    let idle = live.idle(ttl);
    let mut swept = 0;
    for ((tenant, id), handle) in idle {
        if let Err(e) = flush_once(store, live, tenant, id, &handle).await {
            tracing::warn!("flush before eviction failed for document {id}: {e}");
        }
        live.remove((tenant, id));
        swept += 1;
    }
    swept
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
    // Persist any unsaved edits before dropping the session (best-effort: a flush
    // conflict already dropped it).
    let _ = flush_if_dirty(&st, user.tenant_id, id).await;
    st.live.remove((user.tenant_id, id));
    Ok(Json(json!({ "ok": true })))
}

/// `GET /v1/documents/{id}/session/events` — the document's live patch stream.
///
/// A `view`-gated Server-Sent Events channel: each `version` event carries the
/// document version some writer reached, so a watcher re-opens the session to
/// refresh its text/counts and re-fetch the page images. One-way (server→client);
/// edits keep flowing through `…/session/run`. A `resync` event means this watcher
/// fell behind the channel buffer and should re-read from scratch — the same action
/// it takes for any patch, so the client treats the two alike. The stream is
/// tenant-scoped by the subscription key, so it never carries another tenant's
/// document.
#[utoipa::path(
    get, path = "/v1/documents/{id}/session/events", tag = "editing",
    params(("id" = Uuid, Path, description = "Document id")),
    responses(
        (status = 200, description = "SSE stream of version patches (text/event-stream)", content_type = "text/event-stream"),
        (status = 404, description = "Document not found or not viewable"),
    ),
)]
pub async fn events(
    State(st): State<AppState>,
    session: Session,
    Path(id): Path<Uuid>,
) -> Result<Sse<impl Stream<Item = std::result::Result<Event, Infallible>>>> {
    let user = require_user(&session).await?;
    // `view` is enough to watch; 404 hides a non-viewable document. Read the grant
    // set inside a tenant transaction so RLS scopes it to this tenant.
    let mut tx = zero_tenant::begin_tenant(&st.pool, user.tenant_id).await?;
    let engine = authz::engine_for(&st.authz, &mut tx, user.tenant_id).await?;
    let obj = ObjectRef::new(authz::DOCUMENT, id);
    if !engine.check(user.tenant_id, user.user_id, authz::VIEW, &obj) {
        return Err(AppError::NotFound);
    }
    tx.commit().await?;

    let rx = st.channels.subscribe((user.tenant_id, id));
    let stream = BroadcastStream::new(rx).map(|item| {
        Ok(match item {
            Ok(patch) => Event::default()
                .event("version")
                .data(patch.version.to_string()),
            // The watcher lagged past the buffer: tell it to re-read from scratch.
            Err(_lagged) => Event::default().event("resync").data(""),
        })
    });

    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}
