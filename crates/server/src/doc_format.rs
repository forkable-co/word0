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

/// Normalise a format/extension token: no leading dot, lower-case, and the common
/// aliases collapsed to the canonical token the engine and this module use.
pub fn normalize(ext: &str) -> String {
    let e = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    match e.as_str() {
        "text" => "txt".to_string(),
        "markdown" => "md".to_string(),
        "htm" | "xhtml" => "html".to_string(),
        "latex" | "ltx" => "tex".to_string(),
        _ => e,
    }
}

/// Whether word0 can import/edit/export a document in this format.
pub fn is_supported(ext: &str) -> bool {
    let e = normalize(ext);
    e == DEFAULT_FORMAT || wordcraft_formats::EXTENSIONS.contains(&e.as_str())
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
}
