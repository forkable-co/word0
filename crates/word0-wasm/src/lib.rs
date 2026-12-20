//! word0's client-side engine (WASM).
//!
//! A stateful [`Editor`] wraps WordCraft's engine `Session` — the same engine
//! word0 drives server-side — so the browser can apply edits and re-lay-out/render
//! the active page locally, with no server round-trip. This is what makes typing
//! feel instant: the glyph is drawn on-device, not fetched as a server PNG. The
//! server stays the source of truth (it runs the same commands for persistence,
//! export and accessibility); the client is an instant local mirror.
//!
//! The command vocabulary is identical to the server's live session
//! (`engine.execute` with `{command, params}`), so the SPA runs each edit here
//! *and* ships it to the server over the existing session protocol.

use serde_json::Value;
use wasm_bindgen::prelude::*;
use wordcraft_doc::{Document, StoryRef};
use wordcraft_engine::Session;
use wordcraft_render::{RenderOptions, render_page};

/// One rendered page: straight (un-premultiplied) RGBA, ready for a canvas
/// `ImageData` / `createImageBitmap` — no PNG encode on the hot path.
#[wasm_bindgen]
pub struct PageImage {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

#[wasm_bindgen]
impl PageImage {
    #[wasm_bindgen(getter)]
    pub fn width(&self) -> u32 {
        self.width
    }
    #[wasm_bindgen(getter)]
    pub fn height(&self) -> u32 {
        self.height
    }
    /// The RGBA bytes (`width*height*4`). Consumes the image so the buffer moves
    /// to JS without a copy on the Rust side.
    #[wasm_bindgen(getter)]
    pub fn pixels(self) -> Vec<u8> {
        self.pixels
    }
}

/// A live editing session held in the browser.
#[wasm_bindgen]
pub struct Editor {
    session: Session,
}

#[wasm_bindgen]
impl Editor {
    /// Build an editor from stored `.docx` bytes (the document the server holds).
    #[wasm_bindgen(js_name = fromDocx)]
    pub fn from_docx(bytes: &[u8]) -> Result<Editor, JsError> {
        word0_fonts::register();
        let doc = wordcraft_docx::read(bytes)
            .map_err(|e| JsError::new(&format!("could not parse .docx: {e:?}")))?;
        Ok(Editor {
            session: Session::new(doc),
        })
    }

    /// Build an editor from plain text (for quick tests / empty documents).
    #[wasm_bindgen(js_name = fromText)]
    pub fn from_text(text: &str) -> Editor {
        word0_fonts::register();
        Editor {
            session: Session::new(Document::from_text(text)),
        }
    }

    /// The engine's document revision — bumped only by a command that actually
    /// changed the document, so the caller can tell an edit from a caret move.
    #[wasm_bindgen(getter)]
    pub fn rev(&self) -> u64 {
        self.session.rev()
    }

    /// Run an engine command (e.g. `text.insert`, `caret.set`) with JSON params,
    /// against the live session. Returns the command's JSON result plus the new
    /// revision, as a JSON string. Same vocabulary as the server's `engine.execute`.
    pub fn execute(&mut self, command: &str, params_json: &str) -> Result<String, JsError> {
        let params: Value =
            serde_json::from_str(params_json).map_err(|e| JsError::new(&e.to_string()))?;
        let result = self
            .session
            .run(command, &params)
            .map_err(|e| JsError::new(&format!("{e}")))?;
        let out = serde_json::json!({ "rev": self.session.rev(), "result": result });
        Ok(out.to_string())
    }

    /// Number of laid-out pages (uses the session's incremental layout cache).
    #[wasm_bindgen(js_name = pageCount)]
    pub fn page_count(&mut self) -> usize {
        self.session.layout().pages.len()
    }

    /// The fonts this document asks for that **the client** (its bundle-only font set) draws in a
    /// substitute, each with the family shown — the same `missing_fonts` the server computes, as a
    /// JSON array `[{font, shownAs}]`.
    ///
    /// The SPA compares this with the server's list (session state `fontSubst`) to decide the parity
    /// gate: client rendering is safe only when the two lists are equal, i.e. every font the client
    /// substitutes the server substitutes identically. A font the client substitutes but the server
    /// does not — a system face the server has and the client lacks — means the two would draw it
    /// differently, so the SPA keeps the server-rendered page for this document. Deciding this on the
    /// client alone is impossible: only the server knows which faces its host actually has.
    #[wasm_bindgen(js_name = missingFonts)]
    pub fn missing_fonts(&mut self) -> String {
        let layout = self.session.layout();
        let missing = wordcraft_engine::cmd::font::missing_fonts(&self.session.doc, &layout);
        let arr: Vec<Value> = missing
            .into_iter()
            .map(|m| serde_json::json!({ "font": m.font, "shownAs": m.shown_as }))
            .collect();
        Value::Array(arr).to_string()
    }

    /// The caret + selection geometry for the live session, in layout points — the
    /// SAME shape and space as the server's `geometry()` (`{anchor, focus, collapsed,
    /// caret, rects}`), as a JSON string. This lets the SPA draw the caret/selection
    /// overlay from the local engine the instant an edit applies, with no server
    /// round-trip; the server's own geometry reconciles it later (identical engine +
    /// command stream, so they agree). Mirrors `commands.rs::geometry` byte-for-byte.
    pub fn geometry(&mut self) -> String {
        let lay = self.session.layout();
        let sel = self.session.sel.clone();

        let caret = lay.caret(&sel.focus).map(|c| {
            serde_json::json!({ "page": c.page, "x": c.x, "top": c.top, "height": c.height, "width": c.width })
        });

        let rects: Vec<Value> = if sel.is_collapsed() {
            Vec::new()
        } else {
            let (a, b) = sel.ordered();
            let hint = caret
                .as_ref()
                .and_then(|c| c["page"].as_u64())
                .map(|p| p as usize)
                .unwrap_or(0);
            // Whole selected table cells (a drag across cells widens to a CellRange)
            // shade the cells; otherwise the text, which also fills cells for a
            // stream crossing whole rows. Mirrors commands.rs::geometry and
            // WordCraft's canvas (cmd::table_mouse).
            let table_rects = match self.session.cell_range() {
                Some(range) => {
                    wordcraft_engine::cmd::table_mouse::cell_rects(&lay, &self.session.doc, range)
                }
                None => wordcraft_engine::cmd::table_mouse::selection_rects(
                    &lay,
                    &self.session.doc,
                    &a,
                    &b,
                    hint,
                ),
            };
            table_rects
                .into_iter()
                .map(|(page, r)| {
                    serde_json::json!({ "page": page, "x": r.x, "y": r.y, "w": r.w, "h": r.h })
                })
                .collect()
        };

        serde_json::json!({
            "anchor": serde_json::to_value(&sel.anchor).unwrap_or(Value::Null),
            "focus": serde_json::to_value(&sel.focus).unwrap_or(Value::Null),
            "collapsed": sel.is_collapsed(),
            "caret": caret,
            "rects": rects,
        })
        .to_string()
    }

    /// Serialize the current document to `.docx` bytes — so a document opened from
    /// the local disk can be saved straight back to its file from the client, with
    /// no server round-trip (the foundation of fully-offline local editing,
    /// ADR 0001). The engine's native format is docx; a non-docx local file is
    /// still saved through the server to preserve its stored format.
    /// The full editor state as a JSON string, in the SAME shape the server's live
    /// session returns (`{version, text, paragraphs, words, selection, format,
    /// paragraph, commandsDisabled, fontSubst}`), so the SPA can drive the editor
    /// entirely from the client engine for a locally-opened file — no server. This
    /// is the state half of fully-offline editing (ADR 0001); `serialize` is the
    /// save half.
    ///
    /// `paragraph` (ribbon paragraph active-state / Paragraph-dialog pre-fill) and
    /// `commandsDisabled` (live greying) are not computed here yet — the SPA
    /// degrades gracefully without them — and are a follow-up that should share the
    /// server's `DocCtx` builders rather than duplicate them.
    pub fn state(&mut self) -> String {
        // Reuse the existing geometry/missing-fonts JSON (parsed back to values).
        let selection: Value = serde_json::from_str(&self.geometry()).unwrap_or(Value::Null);
        let font_subst: Value =
            serde_json::from_str(&self.missing_fonts()).unwrap_or_else(|_| Value::Array(Vec::new()));
        let format = self
            .session
            .run("format.state", &serde_json::json!({}))
            .unwrap_or(Value::Null);
        let text = self.session.doc.plain_text(StoryRef::Body);
        let paragraphs = self.session.doc.para_paths(StoryRef::Body).len();
        let words = text.split_whitespace().count();
        serde_json::json!({
            "version": self.session.rev(),
            "text": text,
            "paragraphs": paragraphs,
            "words": words,
            "selection": selection,
            "format": format,
            "paragraph": Value::Null,
            "commandsDisabled": Vec::<String>::new(),
            "fontSubst": font_subst,
        })
        .to_string()
    }

    /// Serialize the current document to `.docx` bytes — so a document opened from
    /// the local disk can be saved straight back to its file from the client, with
    /// no server round-trip (the foundation of fully-offline local editing,
    /// ADR 0001). The engine's native format is docx; a non-docx local file is
    /// still saved through the server to preserve its stored format.
    pub fn serialize(&self) -> Result<Vec<u8>, JsError> {
        wordcraft_docx::write(&self.session.doc)
            .map_err(|e| JsError::new(&format!("could not serialize .docx: {e:?}")))
    }

    /// Rasterise one page locally to straight RGBA. `None` if the page is out of
    /// range. Reuses the incremental layout, so only an edited paragraph re-shapes.
    #[wasm_bindgen(js_name = renderPage)]
    pub fn render_page(&mut self, page: usize, scale: f32) -> Option<PageImage> {
        let layout = self.session.layout();
        let page_ref = layout.pages.get(page)?;
        let rendered = render_page(&self.session.doc, page_ref, scale, &RenderOptions::default());
        Some(PageImage {
            width: rendered.width,
            height: rendered.height,
            pixels: rendered.to_straight(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wordcraft_doc::StoryRef;

    #[test]
    fn serialize_round_trips_an_edit() {
        let mut ed = Editor::from_text("alpha");
        ed.execute("text.insert", r#"{"text":"beta"}"#)
            .map_err(|_| "insert failed")
            .unwrap();
        let bytes = ed.serialize().map_err(|_| "serialize failed").unwrap();
        let reopened = Editor::from_docx(&bytes).map_err(|_| "reopen failed").unwrap();
        let text = reopened.session.doc.plain_text(StoryRef::Body);
        assert!(
            text.contains("beta"),
            "the inserted text survived the docx round-trip: {text:?}"
        );
    }

    #[test]
    fn state_reports_text_selection_and_version() {
        let mut ed = Editor::from_text("gamma");
        let before: Value = serde_json::from_str(&ed.state()).unwrap();
        assert!(before["text"].as_str().unwrap_or_default().contains("gamma"));
        assert!(before["selection"].is_object(), "selection geometry present");
        let v0 = before["version"].as_u64().unwrap_or(0);

        ed.execute("text.insert", r#"{"text":"delta"}"#)
            .map_err(|_| "insert failed")
            .unwrap();
        let after: Value = serde_json::from_str(&ed.state()).unwrap();
        assert!(
            after["version"].as_u64().unwrap_or(0) > v0,
            "an edit bumps the reported version"
        );
        assert!(after["text"].as_str().unwrap_or_default().contains("delta"));
    }
}
