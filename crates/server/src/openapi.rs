//! The OpenAPI 3.1 contract, derived from the handler/type annotations.
//!
//! `utoipa` collects each `#[utoipa::path]` and `#[derive(ToSchema)]` into one
//! document; `ApiDoc::openapi()` builds it. It is the single source of truth for
//! the HTTP contract — served live at `GET /v1/openapi.json` (so a client can
//! fetch it) and snapshotted to `openapi.json` at the repo root by a test, so the
//! contract is reviewable in diffs and the TypeScript client (React slice) can be
//! generated from it.

use utoipa::OpenApi;

use crate::{
    auth, routes::commands, routes::convert, routes::documents, routes::live, routes::pages,
};

#[derive(OpenApi)]
#[openapi(
    info(
        title = "word0 API",
        description = "Multi-tenant WordCraft document service on the forkable platform.",
        version = "0.0.0",
    ),
    tags(
        (name = "auth", description = "Session authentication"),
        (name = "documents", description = "Tenant-scoped documents with per-document sharing"),
        (name = "commands", description = "Document-editing command catalog and execution"),
        (name = "editing", description = "Live per-document editing sessions (caret/selection persist)"),
        (name = "engine", description = "Stateless engine proof"),
    ),
    paths(
        auth::signup,
        auth::login,
        auth::logout,
        auth::me,
        convert::convert,
        documents::create,
        documents::list,
        documents::get_one,
        documents::get_pdf,
        documents::get_raw,
        documents::get_download,
        documents::compare,
        documents::compare_upload,
        pages::page_info,
        pages::page_png,
        pages::document_inspect,
        pages::document_embedded,
        documents::add_grant,
        documents::remove_grant,
        commands::list_commands,
        commands::run_command,
        live::open,
        live::run,
        live::close,
        live::events,
    ),
    components(schemas(
        auth::AuthResponse,
        auth::SignupReq,
        auth::LoginReq,
        convert::ConvertResponse,
        documents::CreatedDocument,
        documents::DocumentSummary,
        documents::GrantReq,
        documents::CompareReq,
        documents::CompareResult,
        documents::CompareMode,
        commands::CommandMetaDoc,
        commands::RunReq,
        commands::CommandResult,
        pages::PageInfo,
    )),
)]
pub struct ApiDoc;

/// `GET /v1/openapi.json` — the live OpenAPI document.
pub async fn openapi_json() -> axum::Json<utoipa::openapi::OpenApi> {
    axum::Json(ApiDoc::openapi())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The contract publishes every route, tagged, with the concurrency fields
    /// a client must understand. A route added without an annotation (or a schema
    /// dropped) is a contract regression this guards against.
    #[test]
    fn contract_is_complete() {
        let doc = ApiDoc::openapi();
        let json = serde_json::to_value(&doc).expect("serialize openapi");

        let paths = json["paths"].as_object().expect("paths object");
        for expected in [
            "/v1/auth/signup",
            "/v1/auth/login",
            "/v1/auth/logout",
            "/v1/auth/me",
            "/v1/convert",
            "/v1/documents",
            "/v1/documents/{id}",
            "/v1/documents/{id}/pdf",
            "/v1/documents/{id}/compare",
            "/v1/documents/{id}/compare/upload",
            "/v1/documents/{id}/pages",
            "/v1/documents/{id}/pages/{page}",
            "/v1/documents/{id}/inspect",
            "/v1/documents/{id}/grants",
            "/v1/commands",
            "/v1/documents/{id}/commands",
            "/v1/documents/{id}/session/open",
            "/v1/documents/{id}/session/run",
            "/v1/documents/{id}/session/close",
            "/v1/documents/{id}/session/events",
        ] {
            assert!(paths.contains_key(expected), "missing path {expected}");
        }

        // The optimistic-concurrency contract must be expressed in the schema:
        // the request carries `expected_version`, the response carries `version`.
        let schemas = &json["components"]["schemas"];
        assert!(
            !schemas["RunReq"]["properties"]["expected_version"].is_null(),
            "RunReq must document expected_version"
        );
        assert!(
            !schemas["CommandResult"]["properties"]["version"].is_null(),
            "CommandResult must document version"
        );
    }
}
