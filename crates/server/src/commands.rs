//! Document-editing commands as a `zero-command` registry — the platform's moat.
//!
//! Every edit goes through a registered, named command run against a headless
//! WordCraft engine `Session`. The same registry is drivable by HTTP today and by
//! a CLI or MCP/agent surface later, so all share one code path and one place to
//! gate writes. The HTTP layer (`routes/commands.rs`) loads the document,
//! authorizes, dispatches here, and persists the result.
//!
//! `engine.execute` bridges the engine's **entire** command catalog
//! (`Session::run`): rather than hand-wrapping each of its ~40 command modules,
//! one command forwards a `{ command, params }` call to the engine. `engine.commands`
//! lists that catalog. `document.get_text`/`append_paragraph` are convenience
//! wrappers over the same session.

use std::collections::hash_map::DefaultHasher;
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde_json::{Value, json};
use wordcraft_doc::{Block, CharProps, Document, Paragraph, StoryRef};
use wordcraft_engine::Session;
use wordcraft_engine::cmd::table_mouse;
use wordcraft_layout::{Page, Placed};
use wordcraft_render::{RenderOptions, render_page};
use zero_command::{Command, CommandError, CommandMeta, Registry, Risk};

/// How long a computed `commands_disabled` set is reused before recomputing. The
/// set drives greying-out of ribbon buttons; evaluating it walks every command's
/// `enabled` predicate (the object/shape ones each scan the document), which costs
/// tens of milliseconds on a multi-page document. Recomputing it on every live
/// command — caret moves included — put that cost on the per-keystroke path. A
/// short throttle keeps the hot path cheap; the greyed state lags reality by at
/// most this interval, which is imperceptible for a toolbar.
const DISABLED_THROTTLE: Duration = Duration::from_millis(250);

/// How long a computed font-substitution set (for the client-render parity gate) is reused before
/// recomputing. Like `commands_disabled`, it walks the laid-out pages, so recomputing it on every
/// keystroke would put that cost on the hot path; it only changes when a font edit lands, which a
/// short throttle surfaces within an imperceptible lag.
const SUBST_THROTTLE: Duration = Duration::from_millis(250);

struct DisabledCache {
    at: Instant,
    list: Vec<String>,
}

struct SubstCache {
    at: Instant,
    value: Value,
}

/// What a document command runs against: a headless engine session for one request.
pub struct DocCtx {
    session: Mutex<Session>,
    /// Throttled cache of the last `commands_disabled` result (see
    /// `DISABLED_THROTTLE`).
    disabled_cache: Mutex<Option<DisabledCache>>,
    /// Throttled cache of the last font-substitution set (see `SUBST_THROTTLE`).
    subst_cache: Mutex<Option<SubstCache>>,
    /// The file format this document is stored as (`docx`, `md`, `rtf`, …).
    /// Write-behind serialises back to it; see `crate::doc_format`.
    format: String,
}

impl DocCtx {
    /// A session for a `.docx` document (the default format). Used widely by tests;
    /// the live route uses [`DocCtx::new_with_format`] with the stored format.
    pub fn new(doc: Document) -> Self {
        Self::new_with_format(doc, crate::doc_format::DEFAULT_FORMAT)
    }

    /// A session for a document stored as `format`.
    pub fn new_with_format(doc: Document, format: &str) -> Self {
        Self {
            session: Mutex::new(Session::new(doc)),
            disabled_cache: Mutex::new(None),
            subst_cache: Mutex::new(None),
            format: crate::doc_format::normalize(format),
        }
    }

    /// The engine's document revision (`Session::rev`), bumped only by a command
    /// that actually changes the document — not by caret moves, selection or any
    /// read. The live-session route reads it around a dispatch to tell a real
    /// edit from a pure navigation command (both arrive as `engine.execute`), so
    /// it persists and bumps the stored version only on a genuine change.
    pub fn doc_rev(&self) -> Result<u64, CommandError> {
        Ok(self.lock()?.rev())
    }

    /// Take the (possibly edited) document back out after dispatch, to persist it.
    pub fn into_doc(self) -> Document {
        let session = self.session.into_inner().unwrap_or_else(|e| e.into_inner());
        session.doc
    }

    /// Serialize the current document to its stored format's bytes without
    /// consuming the ctx, so a long-lived (cached) session can be persisted after
    /// each write (write-behind). Dispatches on [`DocCtx::format`].
    pub fn serialize(&self) -> Result<Vec<u8>, CommandError> {
        let session = self.lock()?;
        crate::doc_format::write(&self.format, &session.doc).map_err(CommandError::Failed)
    }

    /// Serialize the current document to `.docx` bytes regardless of its stored
    /// format — used to seed the client-side engine, which always reads docx.
    pub fn serialize_docx(&self) -> Result<Vec<u8>, CommandError> {
        let session = self.lock()?;
        wordcraft_docx::write(&session.doc)
            .map_err(|e| CommandError::Failed(format!("docx write failed: {e:?}")))
    }

    /// Render page `page` (0-based) to a PNG at `scale` device pixels per layout
    /// point, from the session's *cached* layout. The engine keeps that layout up
    /// to date incrementally — only the paragraph an edit touched is re-shaped —
    /// so a render after an edit no longer re-lays-out the whole document, which
    /// is what the old stateless `/pages` path did (a fresh `LayoutCache` every
    /// request). One shared layout cache behind both editing and painting is how
    /// WordCraft's desktop app stays responsive.
    ///
    /// The session lock is held only long enough to take the cached layout (a
    /// cheap `Arc` clone) and a snapshot of the document the rasterizer reads for
    /// media and page colours; the raster itself runs without the lock, so a
    /// render never blocks a concurrent edit for its full (~100 ms) cost.
    /// `Ok(None)` if `page` is past the last laid-out page. Returns the page's
    /// content fingerprint alongside the PNG, taken from the *same* locked
    /// snapshot as the render, so the fingerprint always matches the bytes — the
    /// render cache keys an entry on it, so an entry can never be stale.
    pub fn render_page_png(
        &self,
        page: usize,
        scale: f32,
    ) -> Result<Option<(String, Vec<u8>)>, CommandError> {
        let (lay, salt, doc) = {
            let mut session = self.lock()?;
            (session.layout(), render_inputs_salt(&session.doc), session.doc.clone())
        };
        let Some(p) = lay.pages.get(page) else {
            return Ok(None);
        };
        let fp = page_fp(salt, p);
        let png = render_page(&doc, p, scale, &RenderOptions::default()).to_png();
        if png.is_empty() {
            return Err(CommandError::Failed("page render produced no image".into()));
        }
        Ok(Some((fp, png)))
    }

    /// The content fingerprint of one page, from the cached layout, without
    /// cloning the document or rendering — cheap enough to compute on every page
    /// request to look the render cache up before deciding to render. `Ok(None)`
    /// if `page` is past the last laid-out page.
    pub fn page_fingerprint(&self, page: usize) -> Result<Option<String>, CommandError> {
        let (lay, salt) = {
            let mut session = self.lock()?;
            (session.layout(), render_inputs_salt(&session.doc))
        };
        Ok(lay.pages.get(page).map(|p| page_fp(salt, p)))
    }

    /// Per page, its `(content fingerprint, width, height)` — the fingerprint is
    /// a hex hash, the dimensions are layout points — taken from the cached
    /// layout in one pass.
    ///
    /// The client keys each page image URL on its fingerprint, so an edit
    /// refetches only the page(s) it actually reflowed — the same thing
    /// WordCraft's desktop canvas does, where each page's cached raster is keyed
    /// on `page_content_key` plus the render inputs. Unchanged paragraphs keep the
    /// same `Arc<ParaLayout>` (a layout-cache hit returns the same pointer), which
    /// is what makes a key stable across renders; this is only meaningful because
    /// renders share the live session's incremental cache.
    ///
    /// The dimensions let the client size each page's placeholder *before* its
    /// image loads, so it can render only the pages in view and leave the rest as
    /// correctly-sized blanks — keeping render load independent of document
    /// length.
    pub fn page_descriptors(&self) -> Result<Vec<(String, f32, f32)>, CommandError> {
        let (lay, salt) = {
            let mut session = self.lock()?;
            let lay = session.layout();
            let salt = render_inputs_salt(&session.doc);
            (lay, salt)
        };
        Ok(lay
            .pages
            .iter()
            .map(|p| (page_fp(salt, p), p.w, p.h))
            .collect())
    }

    /// Compare or combine this document (the *original*) against a *revised*
    /// `.docx` given as bytes, turning this session's document into the
    /// tracked-changes result — the engine's `review.compare` / `review.combine`,
    /// which Word presents as a new "third" document. `combine` selects Combine
    /// over Compare (both share the engine's diff). Options mirror Word's `More >>`
    /// settings; `author` labels the changes (default: the session author).
    /// Returns the engine's own result (`changes`, `author`, `notHonoured`, …).
    ///
    /// The engine reads the revised side from a file path while the server holds
    /// it as bytes (a stored document or an upload), so the bytes are written to a
    /// short-lived temp `.docx` removed as soon as the command returns. The path
    /// read is unconfined here (the server installs no automation roots), so any
    /// readable path is accepted.
    pub fn compare_into(
        &self,
        revised: &[u8],
        combine: bool,
        opts: &CompareOpts,
    ) -> Result<Value, CommandError> {
        let tmp = TempDocx::write(revised)?;
        let mut params = json!({ "path": tmp.path_str(), "showIn": "original" });
        if let Some(a) = opts.author.as_deref().map(str::trim).filter(|a| !a.is_empty()) {
            params["author"] = json!(a);
        }
        if let Some(b) = opts.case_changes {
            params["caseChanges"] = json!(b);
        }
        if let Some(b) = opts.white_space {
            params["whiteSpace"] = json!(b);
        }
        if let Some(b) = opts.formatting {
            params["formatting"] = json!(b);
        }
        if let Some(l) = opts.level.as_deref().filter(|l| !l.is_empty()) {
            params["level"] = json!(l);
        }
        let id = if combine { "review.combine" } else { "review.compare" };
        let out = {
            let mut session = self.lock()?;
            session.run(id, &params).map_err(|e| CommandError::Failed(e.to_string()))?
        };
        drop(tmp);
        Ok(out)
    }

    /// A plain-text snapshot of the body (text, paragraph count, word count), for
    /// the editing UI to show without a separate command round-trip.
    pub fn snapshot(&self) -> Result<(String, usize, usize), CommandError> {
        let session = self.lock()?;
        let text = session.doc.plain_text(StoryRef::Body);
        let paragraphs = session.doc.para_paths(StoryRef::Body).len();
        let words = text.split_whitespace().count();
        Ok((text, paragraphs, words))
    }

    /// Every drawing (picture, shape, chart, text box, group) in the body with
    /// its current alternative text, for the Alt-Text pane. A non-writing read:
    /// it walks the document and returns, per object, its kind, description,
    /// title, whether it is marked decorative or floating, and a `select` range
    /// (anchor/focus spanning the object's placeholder) the pane hands to
    /// `select.range` before writing alt text with `object.altText`. Ink strokes
    /// (one object per stroke) and hidden drawings are skipped. Body only for
    /// now; other stories (headers, footers, notes) are a follow-up.
    pub fn document_objects(&self) -> Result<Value, CommandError> {
        use wordcraft_doc::Pos;
        use wordcraft_doc::para::OBJ;

        let session = self.lock()?;
        let doc = &session.doc;
        let mut objects = Vec::new();
        for path in doc.para_paths(StoryRef::Body) {
            let probe = Pos::new(StoryRef::Body, path.clone(), 0);
            let Some(para) = doc.para_at(&probe) else {
                continue;
            };
            for off in para.object_offsets() {
                let Some(o) = para.object_at(off) else {
                    continue;
                };
                if !is_listed_drawing(o) {
                    continue;
                }
                let title = o.frame().map(|(_, _, f)| f.alt.title.clone()).unwrap_or_default();
                let anchor = Pos::new(StoryRef::Body, path.clone(), off);
                let focus = Pos::new(StoryRef::Body, path.clone(), off + OBJ.len_utf8());
                objects.push(json!({
                    // Position in this list; the embedded-file route addresses an
                    // object by it (both walk the body with `is_listed_drawing`).
                    "index": objects.len(),
                    "kind": object_kind(o),
                    "description": o.alt_text(),
                    "title": title,
                    "decorative": o.is_decorative(),
                    "floating": o.is_floating(),
                    // Save-name of the file this object carries, or null if none;
                    // the pane offers a Download action when present.
                    "embedded": embedded_name(doc, o),
                    "select": { "anchor": anchor, "focus": focus },
                }));
            }
        }
        Ok(json!({ "objects": objects }))
    }

    /// Caret and selection geometry for the current selection, in layout points,
    /// so the web canvas can draw a caret/selection overlay over the page images
    /// it renders separately. Positions are in the same coordinate space as the
    /// `/pages` rasters (layout points; the client multiplies by its render
    /// scale). Uses the session's cached layout, so repeated calls are cheap
    /// until the next edit invalidates it.
    pub fn geometry(&self) -> Result<Value, CommandError> {
        let mut session = self.lock()?;
        let lay = session.layout();
        let sel = session.sel.clone();

        let caret = lay.caret(&sel.focus).map(|c| {
            json!({ "page": c.page, "x": c.x, "top": c.top, "height": c.height, "width": c.width })
        });

        // Highlight rectangles for a non-collapsed selection, one per line it
        // crosses, each tagged with its page.
        let rects: Vec<Value> = if sel.is_collapsed() {
            Vec::new()
        } else {
            let (a, b) = sel.ordered();
            let hint = caret
                .as_ref()
                .and_then(|c| c["page"].as_u64())
                .map(|p| p as usize)
                .unwrap_or(0);
            // When the selection is whole table cells (a drag from one cell into
            // another widens to a CellRange), shade the cells themselves; otherwise
            // shade the text, which for a stream crossing whole table rows also
            // fills those cells. Mirrors WordCraft's canvas (cmd::table_mouse).
            let table_rects = match session.cell_range() {
                Some(range) => table_mouse::cell_rects(&lay, &session.doc, range),
                None => table_mouse::selection_rects(&lay, &session.doc, &a, &b, hint),
            };
            table_rects
                .into_iter()
                .map(|(page, r)| json!({ "page": page, "x": r.x, "y": r.y, "w": r.w, "h": r.h }))
                .collect()
        };

        Ok(json!({
            "anchor": serde_json::to_value(&sel.anchor).unwrap_or(Value::Null),
            "focus": serde_json::to_value(&sel.focus).unwrap_or(Value::Null),
            "collapsed": sel.is_collapsed(),
            "caret": caret,
            "rects": rects,
        }))
    }

    /// Every laid-out drawing frame (picture, shape, text box, chart) with its
    /// page geometry, for in-canvas selection (Tier C). A non-writing read over
    /// the cached layout: per object its `page`, unrotated `rect` (layout points,
    /// the same space as `geometry`), `spin` (clockwise degrees + mirror flags),
    /// `story`, its text-box story id if any, its text-wrap, and a `select` range
    /// over the object's placeholder. The web hit-tests clicks against these
    /// rects, selects the object with `select.range`, and draws the selection box
    /// over it. Body and header/footer items are included; a drawing canvas is
    /// one frame (its members are not enumerated separately).
    pub fn object_layout(&self) -> Result<Value, CommandError> {
        use wordcraft_doc::Pos;
        use wordcraft_doc::para::OBJ;

        let mut session = self.lock()?;
        let lay = session.layout();
        let mut objects = Vec::new();
        for (page, p) in lay.pages.iter().enumerate() {
            for it in p.items.iter().chain(p.header.iter()).chain(p.footer.iter()) {
                let Placed::Object { rect, spin, story, path, off, text_box, wrap, .. } = it else {
                    continue;
                };
                let anchor = Pos::new(*story, path.clone(), *off);
                let focus = Pos::new(*story, path.clone(), off + OBJ.len_utf8());
                objects.push(json!({
                    "page": page,
                    "rect": { "x": rect.x, "y": rect.y, "w": rect.w, "h": rect.h },
                    "spin": { "deg": spin.deg, "flipH": spin.flip_h, "flipV": spin.flip_v },
                    "story": serde_json::to_value(story).unwrap_or(Value::Null),
                    "textBox": text_box,
                    "wrap": format!("{wrap:?}"),
                    "select": { "anchor": anchor, "focus": focus },
                }));
            }
        }
        Ok(json!({ "objects": objects }))
    }

    /// The active character formatting at the caret/selection (bold, italic,
    /// underline, strike, font, size, colour, style…), so the formatting toolbar
    /// can show which marks are on. This is the engine's own `format.state` (a
    /// pure, non-document-mutating command), run against the live session.
    pub fn format_state(&self) -> Result<Value, CommandError> {
        let mut session = self.lock()?;
        session
            .run("format.state", &json!({}))
            .map_err(|e| CommandError::Failed(e.to_string()))
    }

    /// Paragraph-level formatting at the caret, resolved through the style chain:
    /// alignment, line spacing, indents, spacing, list membership and the active
    /// style. `format.state` covers character marks and the style *name*, but not
    /// the paragraph geometry the Paragraph dialog pre-fills from and the ribbon's
    /// alignment/list buttons reflect. Reads the session's cached layout — the
    /// same resolved props the renderer uses — like `geometry`, so it is cheap and
    /// reflects style-inherited values, not just directly-set ones. `Null` when
    /// the focus has no paragraph (e.g. an empty document part).
    pub fn paragraph_state(&self) -> Result<Value, CommandError> {
        use wordcraft_doc::props::{Align, LineSpacing};

        let mut session = self.lock()?;
        let focus = session.sel.focus.clone();
        let lay = session.layout();
        let page = lay.caret(&focus).map(|c| c.page).unwrap_or(0);
        let Some(rp) = lay.para_props_at(&focus, page).cloned() else {
            return Ok(Value::Null);
        };
        drop(lay);

        let style_name = session
            .doc
            .styles
            .get(&rp.style)
            .map(|st| st.name.clone())
            .unwrap_or_else(|| rp.style.clone());

        let align = match rp.align {
            Align::Left => "left",
            Align::Center => "center",
            Align::Right => "right",
            Align::Justify => "justify",
            Align::Distribute => "distribute",
        };
        let line_spacing = match rp.line_spacing {
            LineSpacing::Multiple(m) => json!({ "rule": "multiple", "value": m }),
            LineSpacing::AtLeast(p) => json!({ "rule": "atLeast", "value": p }),
            LineSpacing::Exactly(p) => json!({ "rule": "exactly", "value": p }),
        };
        let list = rp
            .numbering
            .map(|n| json!({ "num": n.num, "level": n.level }));

        Ok(json!({
            "style": rp.style,
            "styleName": style_name,
            "align": align,
            "lineSpacing": line_spacing,
            "indentLeft": rp.indent_left,
            "indentRight": rp.indent_right,
            "indentFirst": rp.indent_first,
            "spaceBefore": rp.space_before,
            "spaceAfter": rp.space_after,
            "contextualSpacing": rp.contextual_spacing,
            "outlineLevel": rp.outline_level,
            "list": list,
            "keepNext": rp.keep_next,
            "keepLines": rp.keep_lines,
            "pageBreakBefore": rp.page_break_before,
            "widowControl": rp.widow_control,
            "tabs": serde_json::to_value(&rp.tabs).unwrap_or_else(|_| Value::Array(Vec::new())),
        }))
    }

    /// The ids of commands the engine reports as disabled in the current session
    /// state (selection, caret, document), so the UI can grey out the matching
    /// ribbon buttons live. Computed by the engine itself — each command's own
    /// `enabled` predicate (`CommandSpec.enabled(&Session)`), the same one the
    /// desktop ribbon uses — not reimplemented here. The list is the disabled
    /// subset (usually small) rather than a flag per command.
    pub fn commands_disabled(&self) -> Result<Vec<String>, CommandError> {
        // Serve a recent result if one is still within the throttle window, so a
        // burst of commands (typing, caret moves) doesn't re-walk every command's
        // `enabled` predicate each time.
        {
            let cache = self.disabled_cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(c) = cache.as_ref() {
                if c.at.elapsed() < DISABLED_THROTTLE {
                    return Ok(c.list.clone());
                }
            }
        }
        let list: Vec<String> = {
            let session = self.lock()?;
            let sess: &Session = &session;
            sess.registry
                .all()
                .iter()
                .filter(|c| (c.enabled)(sess).is_some())
                .map(|c| c.id.to_string())
                .collect()
        };
        let mut cache = self.disabled_cache.lock().unwrap_or_else(|e| e.into_inner());
        *cache = Some(DisabledCache {
            at: Instant::now(),
            list: list.clone(),
        });
        Ok(list)
    }

    /// The fonts this document's text asks for that **the server** draws in a substitute, each with
    /// the family it is shown in — the server's own `missing_fonts`, as a JSON array
    /// `[{font, shownAs}]` (throttled; see `SUBST_THROTTLE`).
    ///
    /// This is the parity signal for client-side rendering. The client computes the *same* list over
    /// its bundle-only font set and compares: a font the client substitutes that the server does not
    /// (or substitutes to a different face) means the two would draw it differently, so the client
    /// must fall back to the server-rendered page. Because the server has every system font and the
    /// client only the bundled twins, the server's list is a subset of the client's; they are equal
    /// exactly when every font resolves to the same face on both sides.
    pub fn missing_fonts(&self) -> Result<Value, CommandError> {
        {
            let cache = self.subst_cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(c) = cache.as_ref() {
                if c.at.elapsed() < SUBST_THROTTLE {
                    return Ok(c.value.clone());
                }
            }
        }
        let value = {
            let mut session = self.lock()?;
            let layout = session.layout();
            let missing = wordcraft_engine::cmd::font::missing_fonts(&session.doc, &layout);
            Value::Array(
                missing
                    .into_iter()
                    .map(|m| json!({ "font": m.font, "shownAs": m.shown_as }))
                    .collect(),
            )
        };
        let mut cache = self.subst_cache.lock().unwrap_or_else(|e| e.into_inner());
        *cache = Some(SubstCache {
            at: Instant::now(),
            value: value.clone(),
        });
        Ok(value)
    }

    /// Sign this session's comments and tracked changes as `name`, so a
    /// multi-user document attributes edits to whoever made them. word0 sets
    /// this from the authenticated user (server-side) rather than trusting a
    /// client-supplied author, which a tenant peer could spoof. Initials are
    /// left empty so the engine derives them from the name. A blank name signs
    /// as the default (anonymous), matching the engine's own behaviour.
    pub fn set_author(&self, name: &str) -> Result<(), CommandError> {
        let mut session = self.lock()?;
        session.author = normalize_author(name);
        session.initials = String::new();
        Ok(())
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Session>, CommandError> {
        self.session
            .lock()
            .map_err(|_| CommandError::Failed("session lock poisoned".into()))
    }
}

/// Normalize an author name for signing: trimmed and capped at 200 characters,
/// mirroring the engine control-protocol's `author` handling.
fn normalize_author(name: &str) -> String {
    name.trim().chars().take(200).collect()
}

/// A drawing's kind for the Alt-Text pane, mirroring the engine accessibility
/// checker's `what` labels (the engine's own `kind_of` is private).
/// Streams `Debug` output straight into a hasher without an intermediate
/// `String` (mirrors WordCraft's canvas `HashFmt`).
struct HashFmt<'a>(&'a mut DefaultHasher);

impl std::fmt::Write for HashFmt<'_> {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.0.write(s.as_bytes());
        Ok(())
    }
}

/// Fingerprint of a page's laid-out content — a port of WordCraft's
/// `page_content_key` (its ui-egui canvas), the hash its own renderer keys each
/// page's cached texture on. `Placed::Lines` is keyed on the `Arc<ParaLayout>`
/// pointer: an unchanged paragraph is a layout-cache hit that returns the same
/// `Arc`, so its contribution is stable; a reflowed paragraph gets a fresh `Arc`
/// (and/or new x/y) and the key changes. `Cell`/`Object` carry no pixels of their
/// own (their contents are placed separately), so they add nothing.
fn page_content_key(page: &Page) -> u64 {
    let mut h = DefaultHasher::new();
    (page.w.to_bits(), page.h.to_bits()).hash(&mut h);
    for list in [&page.items, &page.header, &page.footer] {
        list.len().hash(&mut h);
        for it in list.iter() {
            std::mem::discriminant(it).hash(&mut h);
            match it {
                Placed::Lines { para, l0, l1, x, y, turn, .. } => {
                    (Arc::as_ptr(para) as usize, l0, l1, x.to_bits(), y.to_bits(), turn)
                        .hash(&mut h);
                }
                Placed::Fill { rect, color } => {
                    (
                        rect.x.to_bits(), rect.y.to_bits(), rect.w.to_bits(), rect.h.to_bits(),
                        color.0, color.1, color.2,
                    )
                        .hash(&mut h);
                }
                Placed::Rule { x0, y0, x1, y1, border } => {
                    (x0.to_bits(), y0.to_bits(), x1.to_bits(), y1.to_bits()).hash(&mut h);
                    let _ = write!(HashFmt(&mut h), "{border:?}");
                }
                Placed::Image { rect, media, crop, spin, fx, .. } => {
                    (rect.x.to_bits(), rect.y.to_bits(), rect.w.to_bits(), rect.h.to_bits())
                        .hash(&mut h);
                    media.hash(&mut h);
                    for c in crop {
                        c.to_bits().hash(&mut h);
                    }
                    let _ = write!(HashFmt(&mut h), "{spin:?}|{fx:?}");
                }
                Placed::Shape {
                    rect, kind, fill, stroke, stroke_width, effects, freeform, spin, extra, ..
                } => {
                    (
                        rect.x.to_bits(), rect.y.to_bits(), rect.w.to_bits(), rect.h.to_bits(),
                        stroke_width.to_bits(),
                    )
                        .hash(&mut h);
                    freeform.as_ref().map(|f| Arc::as_ptr(f) as usize).hash(&mut h);
                    let _ = write!(
                        HashFmt(&mut h),
                        "{kind:?}|{fill:?}|{stroke:?}|{effects:?}|{spin:?}|{extra:?}"
                    );
                }
                Placed::Graphic { rect, graphic, spin, .. } => {
                    (
                        Arc::as_ptr(graphic) as usize,
                        rect.x.to_bits(), rect.y.to_bits(), rect.w.to_bits(), rect.h.to_bits(),
                    )
                        .hash(&mut h);
                    let _ = write!(HashFmt(&mut h), "{spin:?}");
                }
                Placed::Clip { rect, spin, items } => {
                    (rect.x.to_bits(), rect.y.to_bits(), rect.w.to_bits(), rect.h.to_bits())
                        .hash(&mut h);
                    let _ = write!(HashFmt(&mut h), "{spin:?}|{items:?}");
                }
                Placed::Cell { .. } | Placed::Object { .. } => {}
            }
        }
    }
    h.finish()
}

/// The page's full content fingerprint as a hex string: the document-wide render
/// inputs ([`render_inputs_salt`]) folded with the page's laid-out content
/// ([`page_content_key`]). Stable across renders while the content is unchanged,
/// so it is both the client's per-page cache-buster and the render cache's key.
fn page_fp(salt: u64, page: &Page) -> String {
    let mut h = DefaultHasher::new();
    (salt, page_content_key(page)).hash(&mut h);
    format!("{:016x}", h.finish())
}

/// Fingerprint of the document-wide inputs that change how any page rasterizes
/// but don't reshape paragraphs — so they would not show up in
/// [`page_content_key`]: page colour, page picture, watermark and the media set.
/// Folded into every page key so e.g. a page-colour change refetches all pages.
/// Mirrors the render-input half of WordCraft's `view_key`.
fn render_inputs_salt(doc: &Document) -> u64 {
    let mut h = DefaultHasher::new();
    doc.settings.page_color.map(|c| (c.0, c.1, c.2)).hash(&mut h);
    let _ = write!(
        HashFmt(&mut h),
        "{:?}|{:?}",
        doc.settings.page_picture, doc.settings.watermark
    );
    doc.media.len().hash(&mut h);
    for k in doc.media.keys() {
        k.hash(&mut h);
    }
    h.finish()
}

fn object_kind(o: &wordcraft_doc::InlineObject) -> &'static str {
    use wordcraft_doc::InlineObject as O;
    match o {
        O::Image { ole: Some(_), .. } => "object",
        O::Image { .. } => "picture",
        O::Graphic { .. } => "chart",
        O::Shape { story: Some(_), .. } => "textBox",
        O::Shape { .. } => "shape",
        O::Group { .. } => "group",
        _ => "object",
    }
}

/// The relationship an embedded object's own file is reached by: the file as it
/// was (a workbook, a document), not wrapped in OLE storage.
const EMBEDDED_PACKAGE_REL: &str = "/relationships/package";
/// The relationship of an object kept in OLE storage, or of a linked one.
const EMBEDDED_OLE_REL: &str = "/relationships/oleObject";

/// The Alt-Text pane's object filter: a visible, non-ink drawing.
/// [`DocCtx::document_objects`] and the embedded-file route ([`embedded_file_at`])
/// walk the body with this same predicate, so an object's position in that walk
/// is a stable index both agree on.
fn is_listed_drawing(o: &wordcraft_doc::InlineObject) -> bool {
    o.is_drawing() && o.ink().is_none() && !o.frame().is_some_and(|(_, _, f)| f.hidden)
}

/// Why a listed object has no embedded file to hand back.
pub enum EmbeddedError {
    /// No listed drawing at that index.
    OutOfRange,
    /// The object exists but its file can't be saved (the engine's own reason).
    Unsupported(&'static str),
}

/// The embedded file a drawing holds — its save-name and bytes — resolved from
/// the document's `passthrough` parts. Mirrors WordCraft's `object.saveEmbedded`
/// (`embedded_file`), but purely in memory over the public document model: the
/// headless server hands the file back over HTTP instead of writing it to disk.
fn embedded_file<'a>(
    doc: &'a Document,
    o: &wordcraft_doc::InlineObject,
) -> Result<(String, &'a Arc<Vec<u8>>), &'static str> {
    use wordcraft_doc::InlineObject as O;
    let O::Image { ole: Some(object), .. } = o else {
        return Err("this object holds no embedded file");
    };
    if object.is_odf_object() {
        return Err("files embedded in OpenDocument files can't be saved yet");
    }
    let package = object
        .refs
        .iter()
        .filter(|r| !r.external && r.kind.ends_with(EMBEDDED_PACKAGE_REL))
        .find_map(|r| {
            let part = r.target.trim_start_matches('/');
            doc.passthrough.get(part).map(|bytes| (part.to_string(), bytes))
        });
    if let Some((part, bytes)) = package {
        let name = part.rsplit('/').next().unwrap_or(&part).to_string();
        return Ok((name, bytes));
    }
    let ole = object.refs.iter().filter(|r| r.kind.ends_with(EMBEDDED_OLE_REL));
    match ole.map(|r| r.external).reduce(|a, b| a || b) {
        Some(true) => Err("this object is linked to a file outside the document, not stored in it"),
        Some(false) => Err("this object is stored in an older format whose file can't be saved yet"),
        None => Err("this picture holds no embedded file"),
    }
}

/// The name of the embedded file a listed drawing holds, if any — for the
/// Alt-Text pane to offer a Download action. `None` when the object carries no
/// savable file.
fn embedded_name(doc: &Document, o: &wordcraft_doc::InlineObject) -> Option<String> {
    embedded_file(doc, o).ok().map(|(name, _)| name)
}

/// The embedded file of the `index`-th listed drawing (the Alt-Text pane's walk
/// order, see [`is_listed_drawing`]), for the embedded-file route. Clones the
/// bytes `Arc` (cheap).
pub fn embedded_file_at(doc: &Document, index: usize) -> Result<(String, Arc<Vec<u8>>), EmbeddedError> {
    use wordcraft_doc::Pos;
    let mut seen = 0usize;
    for path in doc.para_paths(StoryRef::Body) {
        let probe = Pos::new(StoryRef::Body, path.clone(), 0);
        let Some(para) = doc.para_at(&probe) else {
            continue;
        };
        for off in para.object_offsets() {
            let Some(o) = para.object_at(off) else {
                continue;
            };
            if !is_listed_drawing(o) {
                continue;
            }
            if seen == index {
                return embedded_file(doc, o)
                    .map(|(name, bytes)| (name, Arc::clone(bytes)))
                    .map_err(EmbeddedError::Unsupported);
            }
            seen += 1;
        }
    }
    Err(EmbeddedError::OutOfRange)
}

/// Word's `More >>` Compare/Combine settings, as [`DocCtx::compare_into`] takes
/// them. `None` leaves the engine's default (all comparisons on, word level).
#[derive(Default)]
pub struct CompareOpts {
    /// Label the tracked changes with this author (default: the session author).
    pub author: Option<String>,
    /// Count letter-case-only differences as changes.
    pub case_changes: Option<bool>,
    /// Count white-space-only differences as changes.
    pub white_space: Option<bool>,
    /// Turn formatting differences into tracked formatting changes.
    pub formatting: Option<bool>,
    /// `"word"` (default) or `"character"` granularity.
    pub level: Option<String>,
}

/// A revised `.docx` written to a uniquely-named temp file for the engine to
/// open by path, removed on drop. The engine has no bytes-input for
/// `review.compare`/`review.combine` (unlike `file.open`'s `data`), so the
/// server's in-memory bytes take this short round-trip through disk.
struct TempDocx {
    path: std::path::PathBuf,
}

impl TempDocx {
    fn write(bytes: &[u8]) -> Result<Self, CommandError> {
        let path = std::env::temp_dir()
            .join(format!("word0-compare-{}.docx", uuid::Uuid::new_v4()));
        std::fs::write(&path, bytes)
            .map_err(|e| CommandError::Failed(format!("temp docx write failed: {e}")))?;
        Ok(Self { path })
    }

    fn path_str(&self) -> String {
        self.path.to_string_lossy().into_owned()
    }
}

impl Drop for TempDocx {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Build the document-command registry.
pub fn registry() -> Registry<DocCtx> {
    let mut r = Registry::new();
    r.register(Arc::new(GetText));
    r.register(Arc::new(AppendParagraph));
    r.register(Arc::new(EngineCommands));
    r.register(Arc::new(EngineExecute));
    r.register(Arc::new(DocumentFonts));
    r.register(Arc::new(DocumentStyles));
    r.register(Arc::new(DocumentWordCount));
    r.register(Arc::new(DocumentPageSetup));
    r.register(Arc::new(DocumentChanges));
    r.register(Arc::new(DocumentAccessibility));
    r.register(Arc::new(DocumentProofing));
    r.register(Arc::new(DocumentObjects));
    r.register(Arc::new(DocumentObjectLayout));
    r
}

/// Build a [`CommandMeta`] for this server's DocCtx commands, filling the
/// optional fields (`description`, `param_schema`, `risk`, `scopes`) with their
/// neutral defaults. These commands expose only id/summary/params/writes; the
/// helper keeps them building as `zero_command::CommandMeta` grows fields.
fn doc_meta(id: &str, summary: &str, params: &str, writes: bool) -> CommandMeta {
    CommandMeta {
        id: id.into(),
        summary: summary.into(),
        description: String::new(),
        params: params.into(),
        param_schema: Vec::new(),
        writes,
        risk: Risk::Safe,
        scopes: Vec::new(),
    }
}

/// `document.get_text` — read the body as plain text, with counts.
struct GetText;

#[async_trait]
impl Command<DocCtx> for GetText {
    fn meta(&self) -> CommandMeta {
        doc_meta(
            "document.get_text",
            "Read the document body as plain text, with paragraph/word/char counts.",
            "{}",
            false,
        )
    }

    async fn run(&self, ctx: &DocCtx, _params: Value) -> Result<Value, CommandError> {
        let session = ctx.lock()?;
        let text = session.doc.plain_text(StoryRef::Body);
        let paragraphs = session.doc.para_paths(StoryRef::Body).len();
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
        doc_meta(
            "document.append_paragraph",
            "Append a paragraph of text to the end of the document body.",
            "{ text: string }",
            true,
        )
    }

    async fn run(&self, ctx: &DocCtx, params: Value) -> Result<Value, CommandError> {
        let text = params
            .get("text")
            .and_then(|v| v.as_str())
            .ok_or_else(|| CommandError::BadParams("`text` (string) is required".into()))?;
        let mut session = ctx.lock()?;
        session
            .doc
            .body
            .push(Arc::new(Block::Para(Paragraph::with_text(
                text,
                CharProps::default(),
            ))));
        let paragraphs = session.doc.para_paths(StoryRef::Body).len();
        Ok(json!({ "paragraphs": paragraphs }))
    }
}

/// `engine.commands` — list the WordCraft engine's full command catalog, with
/// each command's current enabled-state (the engine's own `CommandSpec.enabled`
/// predicate against the live session, as the desktop ribbon uses). The React
/// ribbon uses this for labels, shortcut hints and enablement rather than
/// duplicating them. Shape mirrors the engine's control-protocol `engine.commands`.
struct EngineCommands;

#[async_trait]
impl Command<DocCtx> for EngineCommands {
    fn meta(&self) -> CommandMeta {
        doc_meta(
            "engine.commands",
            "List the WordCraft engine's command catalog (id, label, location, shortcut, params, enabled).",
            "{}",
            false,
        )
    }

    async fn run(&self, ctx: &DocCtx, _params: Value) -> Result<Value, CommandError> {
        let session = ctx.lock()?;
        let sess: &Session = &session;
        let list: Vec<Value> = sess
            .registry
            .all()
            .iter()
            .map(|c| {
                json!({
                    "id": c.id,
                    "label": c.label,
                    "location": c.location,
                    "shortcut": c.shortcut,
                    "params": c.params,
                    "mutates": c.mutates,
                    "enabled": (c.enabled)(sess).is_none(),
                })
            })
            .collect();
        Ok(Value::Array(list))
    }
}

/// `engine.execute` — run any engine command by id against the document. This is
/// the bridge to the whole catalog; it is treated as a write (gated by `edit`).
struct EngineExecute;

#[async_trait]
impl Command<DocCtx> for EngineExecute {
    fn meta(&self) -> CommandMeta {
        doc_meta(
            "engine.execute",
            "Run a WordCraft engine command by id against the document.",
            "{ command: string, params?: object }",
            true,
        )
    }

    async fn run(&self, ctx: &DocCtx, params: Value) -> Result<Value, CommandError> {
        let command = params
            .get("command")
            .and_then(|v| v.as_str())
            .ok_or_else(|| CommandError::BadParams("`command` (string) is required".into()))?;
        // File and window commands aren't meaningful (or safe) in this headless,
        // no-filesystem path: documents come from the store, not disk, and `ui.*`
        // needs a real window.
        if command.starts_with("file.") || command.starts_with("ui.") {
            return Err(CommandError::BadParams(
                "file.* and ui.* commands are not available here".into(),
            ));
        }
        let inner = params
            .get("params")
            .cloned()
            .filter(|v| !v.is_null())
            .unwrap_or_else(|| json!({}));
        let mut session = ctx.lock()?;
        session
            .run(command, &inner)
            .map_err(|e| CommandError::Failed(e.to_string()))
    }
}

/// `document.fonts` — the available font families, for the Font dialog and the
/// ribbon's font picker. A dedicated **read** (writes = false) so listing fonts
/// neither needs `edit` nor bumps the document version — unlike routing the
/// engine's `font.list` through the uniformly write-gated `engine.execute`.
/// Wraps the engine's own `font.list { all: true }` (a pure command over the
/// global font db), so the catalog matches what the engine lays text out with.
struct DocumentFonts;

#[async_trait]
impl Command<DocCtx> for DocumentFonts {
    fn meta(&self) -> CommandMeta {
        doc_meta(
            "document.fonts",
            "List the available font families (for the Font dialog / picker).",
            "{}",
            false,
        )
    }

    async fn run(&self, ctx: &DocCtx, _params: Value) -> Result<Value, CommandError> {
        let mut session = ctx.lock()?;
        let listed = session
            .run("font.list", &json!({ "all": true }))
            .map_err(|e| CommandError::Failed(e.to_string()))?;
        let families = listed
            .get("families")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new()));
        // The families that render identically in the client's bundle-only engine, so the picker
        // can surface them first: resolve each the way the server draws it and keep those whose
        // drawn face is one the client also bundles (`word0_fonts::is_client_renderable`). A font
        // installed only on the server (a system face the client lacks) resolves to itself and is
        // left out; a core font with a bundled twin (Calibri → Carlito, Aptos → Inter) resolves
        // into the renderable set and is kept.
        let renderable: Vec<Value> = families
            .as_array()
            .map(|a| a.as_slice())
            .unwrap_or(&[])
            .iter()
            .filter_map(|v| v.as_str())
            .filter(|fam| {
                let drawn = wordcraft_layout::para::substitute_face(&session.doc, fam)
                    .map(|f| f.get().family.clone())
                    .unwrap_or_else(|| (*fam).to_string());
                word0_fonts::is_client_renderable(&drawn)
            })
            .map(|fam| Value::String(fam.to_string()))
            .collect();
        Ok(json!({ "families": families, "renderable": renderable }))
    }
}

/// `document.styles` — the document's styles (`{ id, name, kind, quick, basedOn,
/// builtin, next }` each), for the Styles pane and the Quick-Styles gallery. A
/// dedicated **read** (writes = false), read straight off the document so it also
/// carries `builtin` (built-in styles can't be deleted) and `next` (the following
/// paragraph's style), which the engine's `styles.list` omits. Applying, modifying
/// or deleting a style is a separate write via `engine.execute`.
struct DocumentStyles;

#[async_trait]
impl Command<DocCtx> for DocumentStyles {
    fn meta(&self) -> CommandMeta {
        doc_meta(
            "document.styles",
            "List the document's styles (for the Styles pane / Quick-Styles gallery).",
            "{}",
            false,
        )
    }

    async fn run(&self, ctx: &DocCtx, _params: Value) -> Result<Value, CommandError> {
        let session = ctx.lock()?;
        let styles: Vec<Value> = session
            .doc
            .styles
            .styles
            .iter()
            .map(|st| {
                json!({
                    "id": st.id,
                    "name": st.name,
                    "kind": st.kind,
                    "quick": st.quick,
                    "basedOn": st.based_on,
                    "builtin": st.builtin,
                    "next": st.next,
                })
            })
            .collect();
        Ok(json!({ "styles": styles }))
    }
}

/// `document.wordCount` — document statistics (words, characters, paragraphs,
/// lines, pages) for the Word Count dialog. A dedicated **read** (writes = false)
/// wrapping the engine's `review.wordCount` with no params (which then only reads
/// counts), so it needs no `edit` and bumps no version.
struct DocumentWordCount;

#[async_trait]
impl Command<DocCtx> for DocumentWordCount {
    fn meta(&self) -> CommandMeta {
        doc_meta(
            "document.wordCount",
            "Document statistics (words, characters, paragraphs, lines, pages).",
            "{}",
            false,
        )
    }

    async fn run(&self, ctx: &DocCtx, _params: Value) -> Result<Value, CommandError> {
        let mut session = ctx.lock()?;
        session
            .run("review.wordCount", &json!({}))
            .map_err(|e| CommandError::Failed(e.to_string()))
    }
}

/// `document.pageSetup` — the current section's margins, page size and
/// orientation, so the Page Setup dialog can pre-fill. A **read** (writes =
/// false) over the engine's `layout.pageSetup` (no `section` arg returns the
/// current `SectionProps`), reduced to the fields the dialog needs.
struct DocumentPageSetup;

#[async_trait]
impl Command<DocCtx> for DocumentPageSetup {
    fn meta(&self) -> CommandMeta {
        doc_meta(
            "document.pageSetup",
            "Current section margins, page size and orientation (for the Page Setup dialog).",
            "{}",
            false,
        )
    }

    async fn run(&self, ctx: &DocCtx, _params: Value) -> Result<Value, CommandError> {
        let mut session = ctx.lock()?;
        let s = session
            .run("layout.pageSetup", &json!({}))
            .map_err(|e| CommandError::Failed(e.to_string()))?;
        Ok(json!({
            "marginTop": s.get("marginTop").cloned().unwrap_or(Value::Null),
            "marginBottom": s.get("marginBottom").cloned().unwrap_or(Value::Null),
            "marginLeft": s.get("marginLeft").cloned().unwrap_or(Value::Null),
            "marginRight": s.get("marginRight").cloned().unwrap_or(Value::Null),
            "gutter": s.get("gutter").cloned().unwrap_or(Value::Null),
            "pageWidth": s.get("pageW").cloned().unwrap_or(Value::Null),
            "pageHeight": s.get("pageH").cloned().unwrap_or(Value::Null),
            "landscape": s.get("landscape").cloned().unwrap_or(Value::Null),
        }))
    }
}

/// `document.changes` — the tracked changes in the document plus whether tracking
/// and markup display are on, for the Reviewing pane. A **read** (writes = false)
/// over the engine's pure `review.changes` (the reviewing-pane list), with the
/// two view/settings flags read off the session. Accepting/rejecting a change is
/// a separate write via `engine.execute`.
struct DocumentChanges;

#[async_trait]
impl Command<DocCtx> for DocumentChanges {
    fn meta(&self) -> CommandMeta {
        doc_meta(
            "document.changes",
            "Tracked changes and tracking/markup flags (for the Reviewing pane).",
            "{}",
            false,
        )
    }

    async fn run(&self, ctx: &DocCtx, _params: Value) -> Result<Value, CommandError> {
        let mut session = ctx.lock()?;
        let tracking = session.doc.settings.track_changes;
        let show_markup = session.view.show_markup;
        let changes = session
            .run("review.changes", &json!({}))
            .map_err(|e| CommandError::Failed(e.to_string()))?;
        Ok(json!({ "changes": changes, "tracking": tracking, "showMarkup": show_markup }))
    }
}

/// `document.accessibility` — the accessibility checker's findings, for the
/// Accessibility pane. A **read** (writes = false) over the engine's pure
/// `file.accessibility` (the Check Accessibility analysis — despite its name it
/// touches no filesystem). word0's `engine.execute` refuses `file.*`, so this
/// dedicated command reaches it directly. Returns `{ ok, issues }`, each issue
/// `{ kind, rule, issue, fix, where?, pos?, select?, action? }`.
/// `document.objectLayout` — laid-out drawing frames with page geometry, for
/// in-canvas object selection (see [`DocCtx::object_layout`]). A non-writing read.
struct DocumentObjectLayout;

#[async_trait]
impl Command<DocCtx> for DocumentObjectLayout {
    fn meta(&self) -> CommandMeta {
        doc_meta(
            "document.objectLayout",
            "Laid-out drawing frames with page geometry (for in-canvas selection).",
            "{}",
            false,
        )
    }

    async fn run(&self, ctx: &DocCtx, _params: Value) -> Result<Value, CommandError> {
        ctx.object_layout()
    }
}

/// `document.objects` — the body's drawings and their alt text, for the
/// Alt-Text pane. A non-writing read (see [`DocCtx::document_objects`]).
struct DocumentObjects;

#[async_trait]
impl Command<DocCtx> for DocumentObjects {
    fn meta(&self) -> CommandMeta {
        doc_meta(
            "document.objects",
            "The document's drawings and their alt text (for the Alt-Text pane).",
            "{}",
            false,
        )
    }

    async fn run(&self, ctx: &DocCtx, _params: Value) -> Result<Value, CommandError> {
        ctx.document_objects()
    }
}

struct DocumentAccessibility;

#[async_trait]
impl Command<DocCtx> for DocumentAccessibility {
    fn meta(&self) -> CommandMeta {
        doc_meta(
            "document.accessibility",
            "Accessibility checker findings (for the Accessibility pane).",
            "{}",
            false,
        )
    }

    async fn run(&self, ctx: &DocCtx, _params: Value) -> Result<Value, CommandError> {
        let mut session = ctx.lock()?;
        session
            .run("file.accessibility", &json!({}))
            .map_err(|e| CommandError::Failed(e.to_string()))
    }
}

/// `document.proofing` — the spelling/grammar issues in the document, each with
/// its suggestions, for the Proofing pane. A **read** (writes = false) over the
/// engine's pure `review.issues`. English spelling is embedded in every engine
/// build, so this works without an installed proofing pack. Applying a
/// suggestion / ignoring / adding to the dictionary is a separate write.
struct DocumentProofing;

#[async_trait]
impl Command<DocCtx> for DocumentProofing {
    fn meta(&self) -> CommandMeta {
        doc_meta(
            "document.proofing",
            "Spelling and grammar issues with suggestions (for the Proofing pane).",
            "{}",
            false,
        )
    }

    async fn run(&self, ctx: &DocCtx, _params: Value) -> Result<Value, CommandError> {
        let mut session = ctx.lock()?;
        let issues = session
            .run("review.issues", &json!({}))
            .map_err(|e| CommandError::Failed(e.to_string()))?;
        Ok(json!({ "issues": issues }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn format_state_reflects_active_marks() {
        // The toolbar highlights B/I/U from this; it must track the engine's
        // actual formatting state, which a reader can't verify by inspection.
        let ctx = DocCtx::new(Document::new());
        let reg = registry();
        let before = ctx.format_state().expect("format_state");
        assert_eq!(before["bold"], json!(false));
        reg.dispatch(
            &ctx,
            "engine.execute",
            json!({ "command": "format.bold" }),
            true,
        )
        .await
        .expect("bold");
        let after = ctx.format_state().expect("format_state");
        assert_eq!(
            after["bold"],
            json!(true),
            "toggling bold turns the state on"
        );
    }

    #[tokio::test]
    async fn page_keys_are_stable_and_change_only_for_edited_pages() {
        // The canvas keys each page image URL on these fingerprints, so an edit
        // must refetch only the page(s) it changed. Two guarantees matter: the
        // keys don't churn when nothing changes (or every page would refetch on
        // every edit), and an edit confined to one page leaves the others' keys
        // untouched. Neither is visible by inspection.
        let mut text = String::from("A\n"); // a short first line that won't reflow
        for i in 0..120 {
            text.push_str(&format!(
                "Filler paragraph {i} with enough words to fill out the page nicely.\n"
            ));
        }
        let ctx = DocCtx::new(Document::from_text(&text));
        let reg = registry();
        let keys = |ctx: &DocCtx| -> Vec<String> {
            ctx.page_descriptors()
                .expect("page_descriptors")
                .into_iter()
                .map(|(k, _, _)| k)
                .collect()
        };

        let before = keys(&ctx);
        assert!(
            before.len() >= 2,
            "the sample document spans multiple pages (got {})",
            before.len()
        );
        // The layout cache returns the same `Arc<ParaLayout>` for an unchanged
        // paragraph, so the same document yields the same keys every call.
        assert_eq!(before, keys(&ctx), "keys are stable when nothing changed");

        // Insert one character at the document start (page 0) — too little to
        // reflow the short first line or push content onto another page.
        reg.dispatch(
            &ctx,
            "engine.execute",
            json!({ "command": "text.insert", "params": { "text": "X" } }),
            true,
        )
        .await
        .expect("insert");

        let after = keys(&ctx);
        assert_eq!(after.len(), before.len(), "the edit added/removed no page");
        assert_ne!(after[0], before[0], "the edited page's key changed");
        assert_eq!(
            after[after.len() - 1],
            before[before.len() - 1],
            "an unedited page keeps its key, so the canvas won't refetch it"
        );
    }

    #[tokio::test]
    async fn render_png_fingerprint_matches_page_fingerprint() {
        // The page route looks the render cache up by `page_fingerprint`, then
        // inserts under the fingerprint `render_page_png` reports. With no
        // concurrent edit the two must be equal, or every request would miss the
        // entry it had just stored. Out-of-range pages are a clean `None` (→ 404),
        // never a panic.
        let ctx = DocCtx::new(Document::from_text("Hello world.\nSecond paragraph."));
        let fp = ctx.page_fingerprint(0).expect("fp").expect("page 0 exists");
        let (rendered_fp, png) = ctx.render_page_png(0, 2.0).expect("render").expect("page 0");
        assert_eq!(fp, rendered_fp, "lookup and insert fingerprints match");
        assert!(png.starts_with(&[0x89, b'P', b'N', b'G']), "output is a PNG");
        assert!(ctx.page_fingerprint(999).expect("fp").is_none());
        assert!(ctx.render_page_png(999, 2.0).expect("render").is_none());
    }

    #[tokio::test]
    async fn document_fonts_lists_families_as_a_read() {
        // The Font dialog populates its family list from this. It must return a
        // non-empty array of family names, and — dispatched with can_edit=false —
        // prove it's a read (no edit permission, no version bump).
        word0_fonts::register();
        let ctx = DocCtx::new(Document::new());
        let reg = registry();
        let out = reg
            .dispatch(&ctx, "document.fonts", json!({}), false)
            .await
            .expect("document.fonts runs without edit");
        let families = out["families"].as_array().expect("families is an array");
        assert!(
            !families.is_empty(),
            "the engine font db lists at least one family"
        );
        assert!(
            families.iter().all(|f| f.is_string()),
            "every family is a string name"
        );
        // The picker's "renders live" subset: a list of family names, each one also in
        // `families`, each client-renderable, and including the bundled Carlito (so the
        // ordering has something to surface). This drives the font box's top group.
        let renderable = out["renderable"].as_array().expect("renderable is an array");
        let fam_set: std::collections::HashSet<&str> =
            families.iter().filter_map(|f| f.as_str()).collect();
        for r in renderable {
            let name = r.as_str().expect("renderable entry is a string");
            assert!(fam_set.contains(name), "{name} is also an available family");
            assert!(
                word0_fonts::is_client_renderable(name),
                "{name} is one the client bundles"
            );
        }
        assert!(
            renderable.iter().any(|r| r.as_str() == Some("Carlito")),
            "the bundled Carlito is marked renders-live"
        );
    }

    #[tokio::test]
    async fn missing_fonts_reports_the_substitution_set_for_the_parity_gate() {
        // The client-render parity gate compares this with its own bundle-only set. For a
        // plain document whose text uses installed/bundled fonts, nothing is substituted,
        // so the set is empty; whatever it contains is always well-formed
        // (`{font, shownAs:[...]}`), which is what the client's equality check relies on.
        word0_fonts::register();
        let ctx = DocCtx::new(Document::from_text("Hello world."));
        let subst = ctx.missing_fonts().expect("missing_fonts runs");
        let arr = subst.as_array().expect("fontSubst is an array");
        for m in arr {
            assert!(m["font"].is_string(), "each entry names the font");
            assert!(
                m["shownAs"].as_array().is_some_and(|a| a.iter().all(|s| s.is_string())),
                "shownAs is an array of family names"
            );
        }
    }

    #[tokio::test]
    async fn document_styles_lists_named_styles_as_a_read() {
        // The Styles pane and Quick-Styles gallery populate from this. It returns
        // the document's styles — a new document always has the built-in ones —
        // and, dispatched with can_edit=false, proves it's a read.
        let ctx = DocCtx::new(Document::new());
        let reg = registry();
        let out = reg
            .dispatch(&ctx, "document.styles", json!({}), false)
            .await
            .expect("document.styles runs without edit");
        let styles = out["styles"].as_array().expect("styles is an array");
        assert!(!styles.is_empty(), "a new document has built-in styles");
        assert!(
            styles
                .iter()
                .all(|s| s.get("name").and_then(|n| n.as_str()).is_some()),
            "every style carries a name"
        );
        assert!(
            styles.iter().all(|s| s.get("builtin").map(|b| b.is_boolean()).unwrap_or(false)),
            "every style reports whether it is built in (so the pane can gate delete)"
        );
        assert!(
            styles.iter().any(|s| s.get("builtin") == Some(&json!(true))),
            "a new document has at least one built-in style"
        );
    }

    #[tokio::test]
    async fn document_word_count_reports_statistics_as_a_read() {
        // The Word Count dialog reads this. After inserting three words it must
        // report words = 3, and — dispatched with can_edit=false — prove it's a
        // read.
        let ctx = DocCtx::new(Document::new());
        let reg = registry();
        reg.dispatch(
            &ctx,
            "engine.execute",
            json!({ "command": "text.insert", "params": { "text": "one two three" } }),
            true,
        )
        .await
        .expect("insert");
        let out = reg
            .dispatch(&ctx, "document.wordCount", json!({}), false)
            .await
            .expect("document.wordCount runs without edit");
        assert_eq!(out["words"], json!(3), "counts the three words");
        assert!(out["characters"].is_number(), "reports a character count");
        assert!(out["pages"].as_u64().unwrap_or(0) >= 1, "at least one page");
    }

    #[tokio::test]
    async fn document_page_setup_reports_margins_and_size_as_a_read() {
        // The Page Setup dialog pre-fills from this. A new document has real page
        // dimensions and margins; dispatched with can_edit=false it proves a read.
        let ctx = DocCtx::new(Document::new());
        let reg = registry();
        let out = reg
            .dispatch(&ctx, "document.pageSetup", json!({}), false)
            .await
            .expect("document.pageSetup runs without edit");
        assert!(
            out["pageWidth"].as_f64().unwrap_or(0.0) > 0.0,
            "reports a positive page width"
        );
        assert!(out["marginTop"].is_number(), "reports a top margin");
        assert!(out["landscape"].is_boolean(), "reports orientation");
    }

    #[tokio::test]
    async fn document_changes_lists_tracked_edits_as_a_read() {
        // The Reviewing pane reads this. With tracking on, an insert becomes a
        // tracked change; the read reports it and the tracking flag. Dispatched
        // with can_edit=false it proves a read.
        let ctx = DocCtx::new(Document::new());
        let reg = registry();
        reg.dispatch(
            &ctx,
            "engine.execute",
            json!({ "command": "review.trackChanges", "params": { "value": true } }),
            true,
        )
        .await
        .expect("track changes on");
        reg.dispatch(
            &ctx,
            "engine.execute",
            json!({ "command": "text.insert", "params": { "text": "hello" } }),
            true,
        )
        .await
        .expect("insert");
        let out = reg
            .dispatch(&ctx, "document.changes", json!({}), false)
            .await
            .expect("document.changes runs without edit");
        assert_eq!(out["tracking"], json!(true), "reports tracking is on");
        assert!(
            !out["changes"].as_array().expect("changes array").is_empty(),
            "a tracked insert shows as a change"
        );
    }

    #[tokio::test]
    async fn document_accessibility_reports_findings_as_a_read() {
        // The Accessibility pane reads this. It must return the checker's shape
        // ({ ok, issues: [...] }) and run with can_edit=false (a read), even
        // though the underlying engine command is named file.accessibility
        // (which engine.execute refuses).
        let ctx = DocCtx::new(Document::new());
        let reg = registry();
        let out = reg
            .dispatch(&ctx, "document.accessibility", json!({}), false)
            .await
            .expect("document.accessibility runs without edit");
        assert!(out["ok"].is_boolean(), "reports an overall ok flag");
        assert!(out["issues"].is_array(), "returns an issues array");
    }

    #[tokio::test]
    async fn document_proofing_flags_a_misspelling_as_a_read() {
        // The Proofing pane reads this. English spelling is embedded, so a clear
        // misspelling must be flagged (kind "spelling"). Dispatched with
        // can_edit=false it proves a read.
        let ctx = DocCtx::new(Document::new());
        let reg = registry();
        reg.dispatch(
            &ctx,
            "engine.execute",
            json!({ "command": "text.insert", "params": { "text": "a mispeld wrrd here" } }),
            true,
        )
        .await
        .expect("insert");
        let out = reg
            .dispatch(&ctx, "document.proofing", json!({}), false)
            .await
            .expect("document.proofing runs without edit");
        let issues = out["issues"].as_array().expect("issues array");
        assert!(
            issues.iter().any(|i| i["kind"] == json!("spelling")),
            "a misspelling is flagged as a spelling issue"
        );
    }

    #[tokio::test]
    async fn geometry_reports_caret_and_selection() {
        // The canvas overlay is driven entirely by this geometry, so it must
        // report a caret rect for the focus, and highlight rects for a real
        // selection — neither verifiable by reading, since both come out of the
        // layout engine.
        let ctx = DocCtx::new(Document::new());
        let reg = registry();
        reg.dispatch(
            &ctx,
            "engine.execute",
            json!({ "command": "text.insert", "params": { "text": "Hello brave world" } }),
            true,
        )
        .await
        .expect("insert");

        // Collapsed caret at an interior position → a caret rect, no highlight.
        reg.dispatch(
            &ctx,
            "engine.execute",
            json!({ "command": "caret.set", "params": { "pos": { "story": "body", "path": [0], "off": 5 } } }),
            true,
        )
        .await
        .expect("caret.set");
        let g = ctx.geometry().expect("geometry");
        assert_eq!(g["collapsed"], json!(true));
        assert!(
            g["caret"]["height"].as_f64().unwrap_or(0.0) > 0.0,
            "caret has a height"
        );
        assert!(
            g["rects"].as_array().unwrap().is_empty(),
            "collapsed caret has no highlight"
        );

        // A real range → one or more highlight rects.
        reg.dispatch(
            &ctx,
            "engine.execute",
            json!({ "command": "select.range", "params": {
                "anchor": { "story": "body", "path": [0], "off": 0 },
                "focus": { "story": "body", "path": [0], "off": 5 },
            }}),
            true,
        )
        .await
        .expect("select.range");
        let g = ctx.geometry().expect("geometry");
        assert_eq!(g["collapsed"], json!(false));
        let rects = g["rects"].as_array().unwrap();
        assert!(!rects.is_empty(), "a selection produces highlight rects");
        assert!(
            rects[0]["w"].as_f64().unwrap_or(0.0) > 0.0,
            "a highlight rect has width"
        );
    }

    #[tokio::test]
    async fn geometry_shades_whole_cells_for_a_cell_selection() {
        // Selecting table cells (here a whole column) must shade the cells, not the
        // text line-boxes inside them. The cells are empty, so a text-only
        // selection would yield near-zero-width slivers; the cell-aware geometry
        // (cmd::table_mouse::cell_rects) yields full-width cell boxes. Without that
        // the canvas drew thin slivers over a cell selection.
        let ctx = DocCtx::new(Document::new());
        let reg = registry();
        reg.dispatch(
            &ctx,
            "engine.execute",
            json!({ "command": "insert.table", "params": { "rows": 3, "cols": 2 } }),
            true,
        )
        .await
        .expect("insert.table");
        // The caret lands in the first cell after insert; select its whole column,
        // which the engine represents as a CellRange.
        reg.dispatch(
            &ctx,
            "engine.execute",
            json!({ "command": "table.selectColumn", "params": {} }),
            true,
        )
        .await
        .expect("table.selectColumn");

        let g = ctx.geometry().expect("geometry");
        assert_eq!(g["collapsed"], json!(false), "a column selection is a range");
        let rects = g["rects"].as_array().expect("rects array");
        assert!(!rects.is_empty(), "a cell selection produces highlight rects");
        let max_w = rects
            .iter()
            .filter_map(|r| r["w"].as_f64())
            .fold(0.0_f64, f64::max);
        assert!(
            max_w > 50.0,
            "cells are shaded as full-width boxes, not text slivers (widest rect {max_w}pt)"
        );
    }

    #[tokio::test]
    async fn paragraph_state_reports_alignment_and_style() {
        // The Paragraph dialog pre-fills and the ribbon's alignment buttons light
        // up from this, so it must track the engine's resolved paragraph props —
        // not readable by inspection. A fresh paragraph is left-aligned in the
        // "Normal" style; aligning it centre must show through here.
        let ctx = DocCtx::new(Document::new());
        let reg = registry();
        reg.dispatch(
            &ctx,
            "engine.execute",
            json!({ "command": "text.insert", "params": { "text": "A paragraph" } }),
            true,
        )
        .await
        .expect("insert");

        let before = ctx.paragraph_state().expect("paragraph_state");
        assert_eq!(before["align"], json!("left"), "defaults to left");
        assert!(
            before["styleName"].as_str().is_some(),
            "a paragraph always resolves to a style"
        );
        assert_eq!(
            before["lineSpacing"]["rule"],
            json!("multiple"),
            "default line spacing is a multiple"
        );
        assert!(
            before["widowControl"].is_boolean()
                && before["keepNext"].is_boolean()
                && before["pageBreakBefore"].is_boolean(),
            "line-and-page-break flags are present for the Paragraph dialog"
        );
        assert!(
            before["tabs"].is_array(),
            "tab stops are present for the Tabs dialog"
        );

        reg.dispatch(
            &ctx,
            "engine.execute",
            json!({ "command": "para.align", "params": { "value": "center" } }),
            true,
        )
        .await
        .expect("align");
        let after = ctx.paragraph_state().expect("paragraph_state");
        assert_eq!(
            after["align"],
            json!("center"),
            "centring the paragraph shows through the state"
        );
    }

    #[tokio::test]
    async fn caret_persists_when_a_ctx_is_reused() {
        // The live-session store (crate::live) reuses one DocCtx across requests.
        // Two `text.insert`s against one ctx must compound in order, because the
        // caret advances after the first. The stateless path makes a fresh ctx per
        // call (caret at 0), which would put the second insert before the first.
        let ctx = DocCtx::new(Document::new());
        let reg = registry();
        for word in ["Hello ", "world"] {
            reg.dispatch(
                &ctx,
                "engine.execute",
                json!({ "command": "text.insert", "params": { "text": word } }),
                true,
            )
            .await
            .expect("insert");
        }
        let out = reg
            .dispatch(&ctx, "document.get_text", json!({}), false)
            .await
            .expect("get_text");
        let text = out["text"].as_str().unwrap();
        assert!(
            text.contains("Hello world"),
            "inserts should compound in caret order, got {text:?}"
        );
    }

    #[tokio::test]
    async fn append_then_read_round_trips() {
        let ctx = DocCtx::new(Document::new());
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
        assert!(out["words"].as_u64().unwrap() >= 3);
    }

    #[tokio::test]
    async fn a_write_command_needs_write_scope() {
        let ctx = DocCtx::new(Document::new());
        let err = registry()
            .dispatch(
                &ctx,
                "document.append_paragraph",
                json!({ "text": "x" }),
                false,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, CommandError::Denied));
    }

    #[tokio::test]
    async fn engine_catalog_is_non_empty() {
        let ctx = DocCtx::new(Document::new());
        let out = registry()
            .dispatch(&ctx, "engine.commands", json!({}), false)
            .await
            .expect("catalog");
        // The catalog is the engine's command set; it must not be empty.
        let items = out.as_array().expect("catalog is an array");
        assert!(
            items.len() > 10,
            "the engine exposes a substantial command catalog (got {})",
            items.len()
        );
        // Each entry carries the engine's own metadata, including the live
        // enabled-state the ribbon greys out from (not just an id/label).
        let first = &items[0];
        assert!(
            first.get("id").and_then(|v| v.as_str()).is_some(),
            "entry has an id"
        );
        assert!(
            first.get("enabled").and_then(|v| v.as_bool()).is_some(),
            "entry carries the engine's enabled-state"
        );
    }

    #[tokio::test]
    async fn commands_disabled_lists_engine_disabled_ids() {
        // On an empty, fresh document some commands the engine gates on a
        // selection/history (e.g. undo, copy) are disabled — the list reflects
        // the engine's own predicates, so it is a strict subset of the catalog.
        let ctx = DocCtx::new(Document::new());
        let disabled = ctx.commands_disabled().expect("disabled list");
        let total = registry()
            .dispatch(&ctx, "engine.commands", json!({}), false)
            .await
            .expect("catalog")
            .as_array()
            .map(|a| a.len())
            .unwrap_or(0);
        assert!(
            disabled.len() < total,
            "disabled is a subset of the catalog ({} of {})",
            disabled.len(),
            total
        );
    }

    #[test]
    fn author_is_trimmed_and_capped() {
        assert_eq!(normalize_author("  Alice Example  "), "Alice Example");
        assert_eq!(normalize_author(""), "");
        assert_eq!(normalize_author("   "), "");
        let long = "x".repeat(500);
        assert_eq!(normalize_author(&long).chars().count(), 200);
    }

    #[tokio::test]
    async fn set_author_signs_new_comments() {
        // Attribution primitive: a comment made after set_author is signed by
        // that name (the engine reads the session author we set).
        let ctx = DocCtx::new(Document::new());
        ctx.set_author("Alice Example").expect("set author");
        registry()
            .dispatch(
                &ctx,
                "engine.execute",
                json!({ "command": "review.newComment", "params": { "text": "note" } }),
                true,
            )
            .await
            .expect("new comment");
        // engine.execute is uniformly write-gated at the word0 layer (it can run
        // any command), so even this pure read passes can_edit = true.
        let comments = registry()
            .dispatch(
                &ctx,
                "engine.execute",
                json!({ "command": "review.comments", "params": {} }),
                true,
            )
            .await
            .expect("list comments");
        assert!(
            comments.to_string().contains("Alice Example"),
            "the new comment is attributed to the session author, got {comments}"
        );
    }

    #[tokio::test]
    async fn file_and_ui_commands_are_refused() {
        let ctx = DocCtx::new(Document::new());
        let err = registry()
            .dispatch(
                &ctx,
                "engine.execute",
                json!({ "command": "file.save" }),
                true,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, CommandError::BadParams(_)));
    }

    #[tokio::test]
    async fn compare_into_turns_the_document_into_tracked_changes() {
        // The original says one thing; the revised (a real .docx) says another.
        // Comparing must report at least one change and leave the session holding
        // the result as tracked revisions — the engine's own `review.compare`,
        // which the Compare/Combine routes serialize into a new document.
        let revised = wordcraft_docx::write(&Document::from_text("the revised body text"))
            .expect("write revised .docx");
        let ctx = DocCtx::new(Document::from_text("the original body text"));
        let out = ctx
            .compare_into(&revised, false, &CompareOpts { author: Some("Reviewer".into()), ..Default::default() })
            .expect("compare runs");
        assert!(out["changes"].as_u64().unwrap_or(0) >= 1, "at least one change: {out}");
        assert_eq!(out["author"], json!("Reviewer"));
        // The result round-trips to a .docx carrying tracked revisions.
        let bytes = ctx.serialize_docx().expect("serialize result");
        let result = wordcraft_docx::read(&bytes).expect("re-read result");
        assert!(!result.revisions.is_empty(), "result carries tracked revisions");
    }

    #[tokio::test]
    async fn combine_runs_the_engine_combine_variant() {
        let revised = wordcraft_docx::write(&Document::from_text("combined revision"))
            .expect("write revised .docx");
        let ctx = DocCtx::new(Document::from_text("base text"));
        let out = ctx
            .compare_into(&revised, true, &CompareOpts::default())
            .expect("combine runs");
        assert!(out.get("changes").is_some(), "combine returns a result: {out}");
    }

    #[tokio::test]
    async fn document_objects_lists_drawings_and_the_pane_write_path_describes_them() {
        // The Alt-Text pane reads this: a drawing is listed with a `select` range
        // and (here) no description yet. Dispatched can_edit=false it proves a read.
        let ctx = DocCtx::new(Document::new());
        let reg = registry();
        reg.dispatch(
            &ctx,
            "engine.execute",
            json!({ "command": "insert.shape", "params": { "kind": "ellipse" } }),
            true,
        )
        .await
        .expect("insert a shape");

        let out = reg
            .dispatch(&ctx, "document.objects", json!({}), false)
            .await
            .expect("document.objects runs without edit");
        let objs = out["objects"].as_array().expect("objects array");
        assert_eq!(objs.len(), 1, "one drawing listed: {out}");
        assert_eq!(objs[0]["kind"], json!("shape"));
        assert_eq!(objs[0]["description"], json!(""));
        // The embedded-file route addresses objects by this index, and a shape
        // carries no savable file (so the pane offers no Download for it).
        assert_eq!(objs[0]["index"], json!(0));
        assert_eq!(objs[0]["embedded"], json!(null));
        assert!(
            objs[0]["select"]["anchor"].is_object() && objs[0]["select"]["focus"].is_object(),
            "a select range to pass to select.range: {out}"
        );

        // The exact two-step write the pane performs: select the object, describe it.
        let sel = objs[0]["select"].clone();
        reg.dispatch(&ctx, "engine.execute", json!({ "command": "select.range", "params": sel }), true)
            .await
            .expect("select the object");
        reg.dispatch(
            &ctx,
            "engine.execute",
            json!({ "command": "object.altText", "params": { "text": "A blue ellipse" } }),
            true,
        )
        .await
        .expect("set alt text");

        let after = reg
            .dispatch(&ctx, "document.objects", json!({}), false)
            .await
            .expect("re-read");
        assert_eq!(after["objects"][0]["description"], json!("A blue ellipse"));
    }

    #[test]
    fn embedded_file_at_reports_out_of_range_when_there_is_no_such_object() {
        // A document with no drawings: any index is out of range (the route maps
        // this to 404). The happy path (resolving bytes from `passthrough`)
        // mirrors WordCraft's own `embedded_file`, covered in the engine.
        let doc = Document::new();
        assert!(matches!(embedded_file_at(&doc, 0), Err(EmbeddedError::OutOfRange)));
    }

    #[tokio::test]
    async fn document_object_layout_reports_page_geometry_as_a_read() {
        // The in-canvas selection layer reads this: a drawing is reported with a
        // page, a rect, a spin, and a select range to pass to select.range.
        // Dispatched can_edit=false it proves a read.
        let ctx = DocCtx::new(Document::new());
        let reg = registry();
        reg.dispatch(
            &ctx,
            "engine.execute",
            json!({ "command": "insert.shape", "params": { "kind": "ellipse" } }),
            true,
        )
        .await
        .expect("insert a shape");

        let out = reg
            .dispatch(&ctx, "document.objectLayout", json!({}), false)
            .await
            .expect("document.objectLayout runs without edit");
        let objs = out["objects"].as_array().expect("objects array");
        assert_eq!(objs.len(), 1, "one drawing frame: {out}");
        let o = &objs[0];
        assert!(o["page"].as_u64().is_some(), "a page index: {o}");
        for k in ["x", "y", "w", "h"] {
            assert!(o["rect"][k].as_f64().is_some(), "rect.{k}: {o}");
        }
        assert!(o["rect"]["w"].as_f64().unwrap_or(0.0) > 0.0, "a non-empty frame: {o}");
        assert!(o["spin"]["deg"].as_f64().is_some(), "a spin: {o}");
        assert!(
            o["select"]["anchor"].is_object() && o["select"]["focus"].is_object(),
            "a select range: {o}"
        );
    }

    #[test]
    fn commands_disabled_is_throttled() {
        // The disabled set is expensive to compute, so within the throttle window
        // a cached result is served rather than recomputed — that's what keeps it
        // off the per-keystroke path. Verified white-box: a sentinel planted in the
        // cache is returned while fresh, and recomputed (sentinel gone) once its
        // timestamp is older than the throttle.
        let ctx = DocCtx::new(Document::from_text("Hello world."));
        let real = ctx.commands_disabled().expect("computes");
        assert!(
            !real.iter().any(|c| c == "__sentinel__"),
            "the real set has no sentinel"
        );

        // Plant a fresh sentinel; a call within the window must return it verbatim.
        {
            let mut cache = ctx.disabled_cache.lock().unwrap();
            *cache = Some(DisabledCache {
                at: Instant::now(),
                list: vec!["__sentinel__".to_string()],
            });
        }
        assert_eq!(
            ctx.commands_disabled().unwrap(),
            vec!["__sentinel__".to_string()],
            "a fresh cache entry is served, not recomputed"
        );

        // Age the sentinel past the throttle; the next call must recompute.
        {
            let mut cache = ctx.disabled_cache.lock().unwrap();
            if let Some(c) = cache.as_mut() {
                c.at = Instant::now() - DISABLED_THROTTLE - Duration::from_millis(1);
            }
        }
        assert_eq!(
            ctx.commands_disabled().unwrap(),
            real,
            "a stale cache entry is recomputed to the real set"
        );
    }

    // Timing harness (run: cargo test -p word0-server perf_state -- --ignored --nocapture).
    // Measures the per-request server cost of the live-session state response on a
    // plain document of N paragraphs — no DB, no network, just the engine work.
    #[tokio::test]
    #[ignore]
    async fn perf_state_components() {
        use std::time::Instant;
        for paras in [50usize, 500, 2000] {
            let text = (0..paras)
                .map(|i| format!("Paragraph {i} with a few words of body text to lay out."))
                .collect::<Vec<_>>()
                .join("\n");
            let ctx = DocCtx::new(Document::from_text(&text));
            // Warm the layout cache.
            let _ = ctx.geometry();
            let iters = 30u32;
            let bench = |label: &str, f: &dyn Fn()| {
                let t = Instant::now();
                for _ in 0..iters {
                    f();
                }
                let per = t.elapsed().as_secs_f64() * 1000.0 / iters as f64;
                println!("  {label:<22} {per:8.3} ms/call");
            };
            println!("--- {paras} paragraphs ---");
            bench("snapshot", &|| {
                ctx.snapshot().unwrap();
            });
            bench("geometry", &|| {
                ctx.geometry().unwrap();
            });
            bench("format_state", &|| {
                ctx.format_state().unwrap();
            });
            bench("paragraph_state", &|| {
                ctx.paragraph_state().unwrap();
            });
            bench("commands_disabled", &|| {
                ctx.commands_disabled().unwrap();
            });
            bench("object_layout", &|| {
                ctx.object_layout().unwrap();
            });
            // A realistic cycle: a pure caret move, then the full state response.
            bench("caret.right+full_state", &|| {
                {
                    let mut s = ctx.session.lock().unwrap();
                    let _ = s.run("caret.right", &json!({ "extend": false }));
                }
                ctx.snapshot().unwrap();
                ctx.geometry().unwrap();
                ctx.format_state().unwrap();
                ctx.paragraph_state().unwrap();
                ctx.commands_disabled().unwrap();
            });
        }
    }
}
