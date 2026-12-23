//! Document-format gateway: read/write a WordCraft [`Document`] in any of word0's
//! supported file formats, so the server is the single place that knows how each
//! format maps to the engine's format-neutral model.
//!
//! `.docx` keeps its own dedicated path (`wordcraft-docx`); every other format goes
//! through `wordcraft-formats` (txt, md, rtf, odt, latex, html…). The rest of the
//! server works only in terms of the model + a format string: upload imports once,
//! the live session edits the model, write-behind serialises back to the stored
//! format, and downloads/exports serialise to whatever the caller asks for.
//!
//! The docx branch is byte-for-byte the previous behaviour, so existing documents
//! are unaffected; the other formats are purely additive.

use wordcraft_doc::Document;

/// The canonical storage/identity format when none is given — word0's historical
/// (and still default) format.
pub const DEFAULT_FORMAT: &str = "docx";

/// Flat OPC — Word's "Word XML Document (*.xml)": a whole WordprocessingML package
/// serialised as a single XML file. A lossless Word format; served as `.xml`.
pub const FLAT_OPC: &str = "flatopc";
/// Word 2003 XML — WordprocessingML 2003 (`w:wordDocument`). A lossless Word format;
/// served as `.xml`. Export writes it; import reads it (both via `wordcraft-docx`).
pub const WORD_2003: &str = "word2003";

/// Normalise a format/extension token: no leading dot, lower-case, and the common
/// aliases collapsed to the canonical token the engine and this module use.
pub fn normalize(ext: &str) -> String {
    let e = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    match e.as_str() {
        "text" => "txt".to_string(),
        "markdown" => "md".to_string(),
        "htm" | "xhtml" => "html".to_string(),
        "latex" | "ltx" => "tex".to_string(),
        "fopc" | "flat" => FLAT_OPC.to_string(),
        "wordml2003" | "word2003xml" => WORD_2003.to_string(),
        _ => e,
    }
}

/// The Word-family XML formats: a package-in-one-file (`flatopc`) or the 2003
/// schema (`word2003`). Both are read/written by `wordcraft-docx` (not the
/// `wordcraft-formats` path) and both carry the full Word model (not lossy).
fn is_word_xml(format: &str) -> bool {
    matches!(format, FLAT_OPC | WORD_2003)
}

/// Whether word0 can import/edit/export a document in this format.
pub fn is_supported(ext: &str) -> bool {
    let e = normalize(ext);
    e == DEFAULT_FORMAT || is_word_xml(&e) || wordcraft_formats::EXTENSIONS.contains(&e.as_str())
}

/// The file-name extension to serve a format's bytes as. Usually the format token
/// itself, but the Word-family XML formats both serialise to `.xml`.
pub fn file_extension(format: &str) -> String {
    let f = normalize(format);
    if is_word_xml(&f) { "xml".to_string() } else { f }
}

/// Sniff a bare `.xml` upload to tell a Flat OPC package from a Word 2003 document,
/// since the file name can't. Returns `None` when it is neither (the caller then
/// treats it as an unsupported upload). Scans only a bounded prefix.
pub fn sniff_word_xml(bytes: &[u8]) -> Option<&'static str> {
    let head = &bytes[..bytes.len().min(4096)];
    let has = |needle: &[u8]| head.windows(needle.len()).any(|w| w == needle);
    // Word 2003's root is `w:wordDocument`; Flat OPC's is `pkg:package` in the
    // `…/office/2006/xmlPackage` namespace. The two are mutually exclusive.
    if has(b"wordDocument") {
        Some(WORD_2003)
    } else if has(b"xmlPackage") || has(b"pkg:package") {
        Some(FLAT_OPC)
    } else {
        None
    }
}

/// The format a file name implies, normalised; `None` if it has no (supported)
/// extension.
pub fn detect_from_filename(name: &str) -> Option<String> {
    let ext = name.rsplit_once('.').map(|(_, e)| e)?;
    let e = normalize(ext);
    (e == DEFAULT_FORMAT || wordcraft_formats::EXTENSIONS.contains(&e.as_str())).then_some(e)
}

/// Parse `bytes` in `format` into the engine model. `Err` carries a short reason.
pub fn read(format: &str, bytes: &[u8]) -> Result<Document, String> {
    let f = normalize(format);
    if f == DEFAULT_FORMAT {
        return wordcraft_docx::read(bytes).map_err(|e| format!("could not parse .docx: {e:?}"));
    }
    if is_word_xml(&f) {
        // Both Flat OPC and Word 2003 XML are read by the one `read_xml`, which
        // detects which of the two it is given.
        return wordcraft_docx::read_xml(bytes).map_err(|e| format!("could not parse Word XML: {e:?}"));
    }
    match wordcraft_formats::import(&f, bytes) {
        Some(r) => r,
        None => Err(format!("unsupported document format: {f}")),
    }
}

/// Serialise `doc` to `format`. `Err` carries a short reason. Lossy formats (md,
/// txt, …) keep only what the format can represent — that is the format's nature,
/// not an error.
pub fn write(format: &str, doc: &Document) -> Result<Vec<u8>, String> {
    let f = normalize(format);
    if f == DEFAULT_FORMAT {
        return wordcraft_docx::write(doc).map_err(|e| format!("docx write failed: {e:?}"));
    }
    if f == FLAT_OPC {
        return wordcraft_docx::write_flat(doc).map_err(|e| format!("flat OPC write failed: {e:?}"));
    }
    if f == WORD_2003 {
        return wordcraft_docx::write_wordml2003(doc).map_err(|e| format!("Word 2003 XML write failed: {e:?}"));
    }
    match wordcraft_formats::export(&f, doc) {
        Some(r) => r,
        None => Err(format!("cannot export to format: {f}")),
    }
}

/// The MIME type to serve a given format's bytes as.
pub fn content_type(format: &str) -> &'static str {
    match normalize(format).as_str() {
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "txt" => "text/plain; charset=utf-8",
        "md" => "text/markdown; charset=utf-8",
        "html" => "text/html; charset=utf-8",
        "rtf" => "application/rtf",
        "odt" => "application/vnd.oasis.opendocument.text",
        "tex" => "application/x-tex",
        "flatopc" | "word2003" => "application/xml; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// Whether a format preserves the full model on round-trip. The lossy ones (plain
/// text, Markdown, HTML, LaTeX) keep only text + basic structure, so the UI can
/// warn before a save/download discards formatting.
pub fn is_lossy(format: &str) -> bool {
    matches!(normalize(format).as_str(), "txt" | "md" | "html" | "tex")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docx_is_default_and_supported() {
        assert!(is_supported("docx"));
        assert!(is_supported(".DOCX"));
        assert_eq!(normalize(".Markdown"), "md");
    }

    #[test]
    fn detect_from_filename_reads_extension() {
        assert_eq!(detect_from_filename("notes.md").as_deref(), Some("md"));
        assert_eq!(detect_from_filename("report.DOCX").as_deref(), Some("docx"));
        assert_eq!(detect_from_filename("no-extension"), None);
        assert_eq!(detect_from_filename("archive.zip"), None);
    }

    #[test]
    fn txt_round_trips_through_the_model() {
        let doc = Document::from_text("hello world\nsecond line");
        let bytes = write("txt", &doc).expect("export txt");
        let back = read("txt", &bytes).expect("import txt");
        assert!(back.plain_text(wordcraft_doc::StoryRef::Body).contains("hello world"));
    }

    #[test]
    fn markdown_is_lossy_txt_too() {
        assert!(is_lossy("md"));
        assert!(is_lossy("txt"));
        assert!(!is_lossy("docx"));
        assert!(!is_lossy("rtf"));
        assert!(!is_lossy("odt"));
    }

    #[test]
    fn word_xml_formats_are_supported_lossless_and_serve_as_xml() {
        for f in [FLAT_OPC, WORD_2003] {
            assert!(is_supported(f), "{f} supported");
            assert!(!is_lossy(f), "{f} is lossless");
            assert_eq!(file_extension(f), "xml", "{f} serves as .xml");
            assert!(content_type(f).starts_with("application/xml"), "{f} mime");
        }
        // Aliases normalise to the canonical tokens.
        assert_eq!(normalize("fopc"), FLAT_OPC);
        assert_eq!(normalize("WordML2003"), WORD_2003);
        // A bare `.xml` is not itself a (writable) target — it is ambiguous.
        assert!(!is_supported("xml"));
    }

    #[test]
    fn flat_opc_round_trips_through_the_model() {
        let doc = Document::from_text("Flat OPC heading\nand a body line");
        let bytes = write(FLAT_OPC, &doc).expect("export flat opc");
        assert_eq!(sniff_word_xml(&bytes), Some(FLAT_OPC), "written bytes sniff as flat opc");
        let back = read(FLAT_OPC, &bytes).expect("import flat opc");
        assert!(back.plain_text(wordcraft_doc::StoryRef::Body).contains("Flat OPC heading"));
    }

    #[test]
    fn word_2003_round_trips_through_the_model() {
        let doc = Document::from_text("Word 2003 heading\nsecond line");
        let bytes = write(WORD_2003, &doc).expect("export word 2003");
        assert_eq!(sniff_word_xml(&bytes), Some(WORD_2003), "written bytes sniff as word 2003");
        let back = read(WORD_2003, &bytes).expect("import word 2003");
        assert!(back.plain_text(wordcraft_doc::StoryRef::Body).contains("Word 2003 heading"));
    }

    #[test]
    fn sniff_ignores_other_xml() {
        assert_eq!(sniff_word_xml(b"<?xml version=\"1.0\"?><note><to>x</to></note>"), None);
        assert_eq!(sniff_word_xml(b""), None);
    }
}
