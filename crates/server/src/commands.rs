//! Document-editing commands as a `zero-command` registry — the platform's moat.
//!
//! Every edit to a document goes through a registered, named, documented command
//! run against the WordCraft engine's document model. The same registry can be
//! driven by HTTP (today), and later by a CLI and an MCP/agent surface, so all
//! three share one code path and one place to gate writes. The HTTP layer
//! (`routes/commands.rs`) loads the document, authorizes, dispatches here, and
//! persists the result; this module is transport- and storage-agnostic.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde_json::{Value, json};
use wordcraft_doc::{Block, CharProps, Document, Paragraph, StoryRef};
use zero_command::{Command, CommandError, CommandMeta, Registry};

/// What a document command runs against: the in-memory document for one request.
pub struct DocCtx {
    doc: Mutex<Document>,
}

impl DocCtx {
    pub fn new(doc: Document) -> Self {
        Self {
            doc: Mutex::new(doc),
        }
    }

    /// Take the (possibly edited) document back out after dispatch.
    pub fn into_doc(self) -> Document {
        self.doc.into_inner().unwrap_or_else(|e| e.into_inner())
    }
}

/// Build the document-command registry.
pub fn registry() -> Registry<DocCtx> {
    let mut r = Registry::new();
    r.register(Arc::new(GetText));
    r.register(Arc::new(AppendParagraph));
    r
}

/// `document.get_text` — read the body as plain text, with counts.
struct GetText;

#[async_trait]
impl Command<DocCtx> for GetText {
    fn meta(&self) -> CommandMeta {
        CommandMeta {
            id: "document.get_text",
            summary: "Read the document body as plain text, with paragraph/word/char counts.",
            params: "{}",
            writes: false,
        }
    }

    async fn run(&self, ctx: &DocCtx, _params: Value) -> Result<Value, CommandError> {
        let doc = ctx
            .doc
            .lock()
            .map_err(|_| CommandError::Failed("document lock poisoned".into()))?;
        let text = doc.plain_text(StoryRef::Body);
        let paragraphs = doc.para_paths(StoryRef::Body).len();
        let words = text.split_whitespace().count();
        let chars = text.chars().count();
        Ok(json!({ "text": text, "paragraphs": paragraphs, "words": words, "chars": chars }))
    }
}

/// `document.append_paragraph` — append a paragraph of text to the end of the body.
struct AppendParagraph;

#[async_trait]
impl Command<DocCtx> for AppendParagraph {
    fn meta(&self) -> CommandMeta {
        CommandMeta {
            id: "document.append_paragraph",
            summary: "Append a paragraph of text to the end of the document body.",
            params: "{ text: string }",
            writes: true,
        }
    }

    async fn run(&self, ctx: &DocCtx, params: Value) -> Result<Value, CommandError> {
        let text = params
            .get("text")
            .and_then(|v| v.as_str())
            .ok_or_else(|| CommandError::BadParams("`text` (string) is required".into()))?;
        let mut doc = ctx
            .doc
            .lock()
            .map_err(|_| CommandError::Failed("document lock poisoned".into()))?;
        doc.body.push(Arc::new(Block::Para(Paragraph::with_text(
            text,
            CharProps::default(),
        ))));
        let paragraphs = doc.para_paths(StoryRef::Body).len();
        Ok(json!({ "paragraphs": paragraphs }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn append_then_read_round_trips() {
        let ctx = DocCtx::new(Document::default());
        let reg = registry();
        reg.dispatch(
            &ctx,
            "document.append_paragraph",
            json!({ "text": "Hello brave world" }),
            true,
        )
        .await
        .expect("append");
        let out = reg
            .dispatch(&ctx, "document.get_text", json!({}), false)
            .await
            .expect("get_text");
        assert!(out["text"].as_str().unwrap().contains("Hello brave world"));
        assert!(
            out["words"].as_u64().unwrap() >= 3,
            "the appended words are counted"
        );
    }

    #[tokio::test]
    async fn a_write_command_needs_write_scope() {
        let ctx = DocCtx::new(Document::default());
        let err = registry()
            .dispatch(
                &ctx,
                "document.append_paragraph",
                json!({ "text": "x" }),
                false,
            )
            .await
            .unwrap_err();
        assert!(
            matches!(err, CommandError::Denied),
            "read-only scope cannot write"
        );
    }
}
