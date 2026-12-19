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
use wordcraft_doc::Document;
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

    /// Whether this document is safe to render on the client (the parity gate).
    ///
    /// Client rendering is only WYSIWYG-with-the-server when every font the document uses resolves
    /// to the *same face* on both sides. That holds when a font is either drawn in a
    /// metric-compatible substitute (the resolver's "line breaks don't move" case) or drawn in one
    /// of word0's bundled parity families ([`word0_fonts::PARITY_FAMILIES`]) — both of which the
    /// server has registered too, and registered faces win over its system catalog.
    ///
    /// A font that falls through to some other face (a CJK/complex-script font the client lacks the
    /// glyphs for, say) returns `false`: the server, with its full font set, would draw it
    /// differently, so the SPA keeps server-rendered pages for this document.
    #[wasm_bindgen(js_name = fontsCovered)]
    pub fn fonts_covered(&mut self) -> bool {
        let layout = self.session.layout();
        let missing = wordcraft_engine::cmd::font::missing_fonts(&self.session.doc, &layout);
        missing.iter().all(|m| {
            m.metric_compatible
                || m.shown_as.iter().all(|shown| {
                    word0_fonts::PARITY_FAMILIES
                        .iter()
                        .any(|fam| fam.eq_ignore_ascii_case(shown))
                })
        })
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
