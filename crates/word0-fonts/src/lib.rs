//! Deterministic metric-compatible font bundle for word0.
//!
//! WordCraft's font resolver ([`wordcraft_fonts::word::resolve`]) maps a requested family to the
//! first *available* metric-compatible substitute: Calibri → Carlito → … → Liberation Sans, Arial
//! → Liberation Sans, Times New Roman → Liberation Serif, Courier New → Liberation Mono, and so
//! on. "Available" means a face is loaded in the process-global [`FontDb`], or (native only) found
//! by the lazy system-font scan.
//!
//! That scan is what breaks the hybrid renderer. The server (native) resolves Calibri to whatever
//! substitute its host happens to have — Liberation Sans here — while the wasm client has only
//! WordCraft's compiled-in fonts, so it falls through to Source Sans 3. Two different faces, two
//! different sets of advance widths: the client rasterises the page with one, the server computes
//! the caret/selection geometry with the other, and the overlays sit off the glyphs.
//!
//! This crate removes the divergence by compiling the same open substitute faces into *both*
//! builds and [registering][register] them into the global `FontDb` at start-up. Loaded faces win
//! over the system catalog in lookup, so the server draws with these exact bytes too — identical
//! metrics on both sides, overlays aligned. The faces are the metric twins the resolver already
//! prefers, so registering them changes *which* substitute is chosen, not the resolution rules.
//!
//! The fonts are Red Hat's Liberation family (SIL OFL 1.1; see `fonts/LICENSE`): Liberation Sans /
//! Serif / Mono are the de-facto open metric twins of Arial / Times New Roman / Courier New, and
//! serve as the consistent — if not metric-identical — substitute for Calibri / Cambria until the
//! closer twins (Carlito / Caladea) are added to the bundle.

#![forbid(unsafe_code)]

use std::sync::Once;

use wordcraft_fonts::FontDb;

/// The bundled faces, in (family-grouping) order. Each is a complete TTF; `FontDb::add_font`
/// enumerates its faces and skips any family+style already present, so repeated calls are cheap.
const BUNDLED: &[&[u8]] = &[
    include_bytes!("../fonts/LiberationSans-Regular.ttf"),
    include_bytes!("../fonts/LiberationSans-Bold.ttf"),
    include_bytes!("../fonts/LiberationSans-Italic.ttf"),
    include_bytes!("../fonts/LiberationSans-BoldItalic.ttf"),
    include_bytes!("../fonts/LiberationSerif-Regular.ttf"),
    include_bytes!("../fonts/LiberationSerif-Bold.ttf"),
    include_bytes!("../fonts/LiberationSerif-Italic.ttf"),
    include_bytes!("../fonts/LiberationSerif-BoldItalic.ttf"),
    include_bytes!("../fonts/LiberationMono-Regular.ttf"),
    include_bytes!("../fonts/LiberationMono-Bold.ttf"),
    include_bytes!("../fonts/LiberationMono-Italic.ttf"),
    include_bytes!("../fonts/LiberationMono-BoldItalic.ttf"),
];

/// The typographic families this crate guarantees on both the server and the client. A document
/// whose every run resolves to one of these (or to a face WordCraft bundles itself) renders
/// identically on both sides; the client gate uses this to decide when local rendering is safe.
pub const PARITY_FAMILIES: &[&str] = &["Liberation Sans", "Liberation Serif", "Liberation Mono"];

static REGISTERED: Once = Once::new();

/// Register the bundled faces into the process-global [`FontDb`]. Idempotent and safe to call from
/// any number of start-up paths; the first call loads the faces, later calls are no-ops.
///
/// Call this once at start-up on every target: the server before it serves a render, the wasm
/// client before its first layout. Must run before any font lookup that should see these faces.
pub fn register() {
    REGISTERED.call_once(|| {
        let db = FontDb::global();
        for bytes in BUNDLED {
            db.add_font(bytes.to_vec());
        }
    });
}

/// Whether [`register`] has run in this process (the faces are loaded).
pub fn is_registered() -> bool {
    REGISTERED.is_completed()
}
