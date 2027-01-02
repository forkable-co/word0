// word0 web — a minimal, honest editing shell over the word0 API.
//
// Scope (deliberate): this is NOT a WYSIWYG canvas. WordCraft's layout/render
// isn't exposed over HTTP yet, so the document is shown as plain text (via the
// `document.get_text` command) and edited through the command catalog. It proves
// the full loop end to end — session auth, per-tenant document list, upload,
// read, command-driven edits with the optimistic-concurrency guard — which is
// what the React slice set out to establish. A rendered editing surface is a
// later slice, once the engine exposes layout/render endpoints.

import { useCallback, useEffect, useId, useRef, useState } from "react";
import {
  api,
  ApiError,
  type AuthResponse,
  type CaretRect,
  type DocumentInspect,
  type DocumentSummary,
  type EngineCommand,
  type FontSubst,
  type InspectBlock,
  type PageInfo,
  type SelRect,
  type ChangeInfo,
  type ChangesState,
  type A11yIssue,
  type AccessibilityReport,
  type ProofingIssue,
  type DocObject,
  type ObjectBox,
  type SelectionGeom,
  type SessionState,
  type StyleInfo,
} from "./api";
import { Backstage, BackstageDoc, BackstageDocs, BackstageSectionHead, Button, Checkbox, CyclingGreeting, IconButton, Select, Slider, Tabs, Textarea, TextField, ToolbarButton } from "@forkable-co/ui";
import { Ribbon } from "./Ribbon";
import { Icon } from "./Icon";
import { ClientEngine } from "./engine";
import {
  openLocalFile,
  saveAs as saveFileAs,
  writeToHandle,
  supportsFileSystemAccess,
} from "./localFiles";
import {
  FontDialog,
  ParagraphDialog,
  LinkDialog,
  NewStyleDialog,
  ModifyStyleDialog,
  TabsDialog,
  BordersShadingDialog,
  PageSetupDialog,
  ColumnsDialog,
  WordCountDialog,
  GoToDialog,
  LineNumbersDialog,
  HyphenationDialog,
  DefineBulletDialog,
  DefineNumberDialog,
  CompareDialog,
} from "./dialogs";
import { t, tn, LocalePicker } from "./i18n";

// When word0 runs inside the suite shell (the gateway renders it in an iframe), the
// shell already provides the suite brand + account/sign-out; rendering our own
// stacks a second header bar (the "janky double shell"). Detect embedding and hide
// those duplicated bits, keeping word0's own quick-access toolbar. Standalone word0
// (its own login, no shell) shows everything.
const EMBEDDED = (() => {
  try {
    return window.self !== window.top;
  } catch {
    // Cross-origin access to window.top throws — that only happens when embedded.
    return true;
  }
})();

// Read the OS clipboard for a paste, preferring rich `text/html` so the engine's
// full paste path runs (source formatting, hyperlinks, lists, tables, the
// sentence-spacing fixup) instead of the plain-text-only path. Falls back to
// plain text when HTML isn't offered or the async `read()` API is unavailable or
// blocked (e.g. Firefox gates `read()`). Returns null when the clipboard can't be
// read at all; `{ text: "" }` for an empty clipboard. Callers route a result with
// `html` through `edit.paste` and a text-only result through `edit.pasteText`.
async function readClipboardForPaste(): Promise<{ html?: string; text: string } | null> {
  const clip = navigator.clipboard;
  if (clip?.read) {
    try {
      const items = await clip.read();
      let html: string | undefined;
      let text = "";
      for (const item of items) {
        if (html === undefined && item.types.includes("text/html")) {
          html = await (await item.getType("text/html")).text();
        }
        if (!text && item.types.includes("text/plain")) {
          text = await (await item.getType("text/plain")).text();
        }
      }
      if (html !== undefined || text) return { html, text };
    } catch {
      // Permission denied or read() unsupported for these types — try readText().
    }
  }
  if (clip?.readText) {
    try {
      return { text: await clip.readText() };
    } catch {
      return null;
    }
  }
  return null;
}

export function App() {
  const [user, setUser] = useState<AuthResponse | null>(null);
  const [checking, setChecking] = useState(true);

  useEffect(() => {
    api
      .me()
      .then(setUser)
      .catch(() => setUser(null))
      .finally(() => setChecking(false));
  }, []);

  if (checking) return <div className="center muted">{t("Loading…")}</div>;
  if (!user) return <AuthGate onAuthed={setUser} />;
  return <Workspace user={user} onLogout={() => setUser(null)} />;
}

// ---------------------------------------------------------------------------
// Auth
// ---------------------------------------------------------------------------

function AuthGate({ onAuthed }: { onAuthed: (u: AuthResponse) => void }) {
  const [mode, setMode] = useState<"login" | "signup">("login");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [displayName, setDisplayName] = useState("");
  const [orgName, setOrgName] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setError(null);
    setBusy(true);
    try {
      const u =
        mode === "signup"
          ? await api.signup({ email, password, display_name: displayName, org_name: orgName })
          : await api.login({ email, password });
      onAuthed(u);
    } catch (err) {
      setError(err instanceof ApiError ? err.message : t("Something went wrong"));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="center">
      <form className="card auth" onSubmit={submit}>
        <h1 className="auth-wordmark brand-mark">
          {t("word0")}<span className="brand-dot" aria-hidden>.</span>
        </h1>
        <p className="auth-tagline">{t("Your documents, beautifully in order.")}</p>
        <Tabs
          variant="segmented"
          label={t("Log in or sign up")}
          items={[
            { value: "login", label: t("Log in") },
            { value: "signup", label: t("Sign up") },
          ]}
          value={mode}
          onValueChange={(v) => setMode(v as "login" | "signup")}
        />
        {mode === "signup" && (
          <>
            <label>
              {t("Your name")}
              <TextField value={displayName} onChange={(e) => setDisplayName(e.target.value)} required />
            </label>
            <label>
              {t("Organization")}
              <TextField value={orgName} onChange={(e) => setOrgName(e.target.value)} required />
            </label>
          </>
        )}
        <label>
          {t("Email")}
          <TextField type="email" value={email} onChange={(e) => setEmail(e.target.value)} required />
        </label>
        <label>
          {t("Password")}
          <TextField
            type="password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            required
            minLength={8}
          />
        </label>
        {error && <p className="error">{error}</p>}
        <Button variant="primary" type="submit" loading={busy}>
          {mode === "signup" ? t("Create account") : t("Log in")}
        </Button>
      </form>
    </div>
  );
}

// ---------------------------------------------------------------------------
// Workspace
// ---------------------------------------------------------------------------

function Workspace({ user, onLogout }: { user: AuthResponse; onLogout: () => void }) {
  const [docs, setDocs] = useState<DocumentSummary[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [listError, setListError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      setDocs(await api.listDocuments());
    } catch (err) {
      setListError(err instanceof ApiError ? err.message : t("Failed to load documents"));
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  // Deep-link from the suite shell: `/app/?open=<file0-doc-id>` (clicking a .docx in
  // file0 routes here). Import that file0 document into word0 and open it — the same
  // path File0Library uses — then strip the param so a reload doesn't re-import.
  useEffect(() => {
    const fileId = new URLSearchParams(window.location.search).get("open");
    if (!fileId) return;
    window.history.replaceState(null, "", window.location.pathname);
    void (async () => {
      try {
        const r = await fetch(`/v1/file0/documents/${encodeURIComponent(fileId)}/open`, {
          method: "POST",
          credentials: "include",
        });
        if (!r.ok) {
          setListError(t("Couldn't open that document from the suite library."));
          return;
        }
        const created = (await r.json()) as { id: string };
        await refresh();
        setSelected(created.id);
      } catch {
        setListError(t("Couldn't open that document from the suite library."));
      }
    })();
  }, [refresh]);

  async function logout() {
    await api.logout().catch(() => {});
    onLogout();
  }

  return (
    <Editor
      user={user}
      docs={docs}
      selectedId={selected}
      onSelect={setSelected}
      onUpload={async (id) => {
        await refresh();
        setSelected(id);
      }}
      onLogout={logout}
      refresh={refresh}
      listError={listError}
    />
  );
}

function Uploader({
  onCreated,
  onError,
  label,
}: {
  onCreated: (id: string) => void;
  onError: (msg: string) => void;
  /** Button text (defaults to "+ Upload document"). */
  label?: string;
}) {
  const [busy, setBusy] = useState(false);
  return (
    <label className={`upload ${busy ? "busy" : ""}`}>
      {busy ? t("Uploading…") : (label ?? t("+ Upload document"))}
      <input
        type="file"
        accept=".docx,.md,.markdown,.txt,.text,.rtf,.odt,.tex,.latex,.html,.htm"
        hidden
        disabled={busy}
        onChange={async (e) => {
          const file = e.target.files?.[0];
          if (!file) return;
          setBusy(true);
          try {
            const created = await api.createDocument(
              file,
              file.name.replace(/\.[^.]+$/, ""),
            );
            onCreated(created.id);
          } catch (err) {
            onError(err instanceof ApiError ? err.message : t("Upload failed"));
          } finally {
            setBusy(false);
            e.target.value = "";
          }
        }}
      />
    </label>
  );
}

// WordCraft's File ▸ New templates (crates/ui-egui/src/backstage.rs: TEMPLATES).
// Each creates a new document from the engine's `file.new {template}`, via the
// server's template-create path (api.createFromTemplate). Home shows the first
// HOME_TEMPLATES; the New page shows them all.
const TEMPLATES: { id: string; label: string }[] = [
  { id: "blank", label: "Blank document" },
  { id: "sample", label: "Studio handbook" },
  { id: "letter", label: "Letter" },
  { id: "resume", label: "Résumé" },
  { id: "report", label: "Report" },
];
const HOME_TEMPLATES = 4;

// The File backstage pages reachable with no document open (WordCraft's
// Home / New / Open; Info needs a document).
type BackstagePane = "home" | "new" | "open" | "info";

// Time-of-day greeting, matching WordCraft's start screen (backstage/home.rs).
function greeting(): string {
  const h = new Date().getHours();
  return h < 12 ? t("Good morning") : h < 18 ? t("Good afternoon") : t("Good evening");
}

// A gallery of template cards; clicking one creates that document and opens it.
function TemplateGallery({
  limit,
  onCreated,
  onError,
}: {
  limit?: number;
  onCreated: (id: string) => void;
  onError: (msg: string) => void;
}) {
  const [busy, setBusy] = useState(false);
  const list = limit ? TEMPLATES.slice(0, limit) : TEMPLATES;
  const make = async (template: string, label: string) => {
    setBusy(true);
    try {
      const created = await api.createFromTemplate(template, label === "Blank document" ? "Untitled" : label);
      onCreated(created.id);
    } catch (err) {
      onError(err instanceof ApiError ? err.message : t("Could not create the document"));
    } finally {
      setBusy(false);
    }
  };
  return (
    <div className="template-gallery">
      {list.map((tpl) => (
        <button
          key={tpl.id}
          type="button"
          className="template-card"
          disabled={busy}
          onClick={() => make(tpl.id, tpl.label)}
        >
          <span className={`template-thumb template-thumb-${tpl.id}`} aria-hidden />
          <span className="template-name">{t(tpl.label)}</span>
        </button>
      ))}
    </div>
  );
}

// The start screen shown when no document is open — WordCraft's File ▸ Home:
// a greeting, the template row (with a link to the full New gallery), and a
// pointer to recent documents (which live in word0's always-present sidebar).
function StartScreen({
  onCreated,
  onError,
  onMoreTemplates,
}: {
  onCreated: (id: string) => void;
  onError: (msg: string) => void;
  onMoreTemplates: () => void;
}) {
  return (
    <div className="start-screen">
      <h1 className="start-greeting">{greeting()}</h1>
      <div className="start-section-head">
        <h2>{t("New")}</h2>
        <Button variant="link" className="linklike" onClick={onMoreTemplates}>
          {t("More templates →")}
        </Button>
      </div>
      <TemplateGallery limit={HOME_TEMPLATES} onCreated={onCreated} onError={onError} />
      <p className="muted start-recent-hint">
        {t("Your recent documents are in the sidebar, and under")} <strong>{t("File ▸ Open")}</strong>.
      </p>
    </div>
  );
}

// ---------------------------------------------------------------------------
// Document view — live editing session driven by the ribbon
// ---------------------------------------------------------------------------
//
// Opens a persistent server-side session for the document, so the caret,
// selection and multi-step edits survive across requests. The ribbon runs
// engine commands against that session; the text/counts/version shown here are
// whatever the session returns after each run.
//
// The default view is the laid-out WYSIWYG canvas: WordCraft's own layout +
// renderer, served one PNG page at a time (`/documents/{id}/pages`). Each ribbon
// edit bumps the version, which re-fetches the page images, so formatting shows
// on the page. Text and PDF views remain as alternates.

// The whole editor window, laid out like WordCraft: a title bar (quick-access
// undo/redo, the document title, the account), the ribbon (tabs + groups), the
// body split into a left navigation pane (the tenant's documents) and the
// document area, and a status bar. Styled with the forkable design tokens.
function Editor({
  user,
  docs,
  selectedId,
  onSelect,
  onUpload,
  onLogout,
  refresh,
  listError,
}: {
  user: AuthResponse;
  docs: DocumentSummary[];
  selectedId: string | null;
  onSelect: (id: string) => void;
  onUpload: (id: string) => void;
  onLogout: () => void;
  refresh: () => void;
  listError: string | null;
}) {
  const id = selectedId;
  // The client-side engine: edits apply to it locally (from both the ribbon and
  // the canvas) so the active page renders instantly, with no server round-trip.
  // One instance for the App's lifetime; it is (re)seeded per document.
  const engineRef = useRef<ClientEngine | null>(null);
  if (engineRef.current === null) engineRef.current = new ClientEngine();
  const [doc, setDoc] = useState<SessionState | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [insert, setInsert] = useState("");
  const [busy, setBusy] = useState(false);
  const [view, setView] = useState<"pages" | "text" | "pdf">("pages");
  const [findMode, setFindMode] = useState<"find" | "replace" | null>(null);
  // Remembered across the find bar's open/close so reopening Find pre-fills and
  // selects the last query (the bar itself unmounts when findMode is null).
  const [lastFindQuery, setLastFindQuery] = useState("");
  const [zoom, setZoom] = useState(1);
  const [pageCount, setPageCount] = useState(0);
  const [backstage, setBackstage] = useState(false);
  // Which backstage page to open on (File button → Home; "More templates" → New).
  const [backstagePane, setBackstagePane] = useState<BackstagePane>("home");
  const openBackstage = (p: BackstagePane = "home") => {
    setBackstagePane(p);
    setBackstage(true);
  };

  // Local files opened from disk (File System Access, ADR 0001): remember the
  // handle per document so "Save to file" can write back in place. Editing still
  // goes through the server for now; the saved bytes are the server's authority
  // copy. A doc not opened from disk falls back to a Save-As picker.
  const localHandles = useRef<Map<string, FileSystemFileHandle>>(new Map());
  const openLocal = useCallback(async () => {
    const picked = await openLocalFile();
    if (!picked) return;
    try {
      const created = await api.createDocument(
        picked.file,
        picked.file.name.replace(/\.[^.]+$/, ""),
      );
      localHandles.current.set(created.id, picked.handle);
      onUpload(created.id);
    } catch (err) {
      setError(err instanceof ApiError ? err.message : t("Couldn't open that file."));
    }
  }, [onUpload]);
  const saveLocal = useCallback(async () => {
    if (!id) return;
    const summary = docs.find((d) => d.id === id);
    const res = await fetch(api.downloadUrl(id));
    if (!res.ok) {
      setError(t("Couldn't read the document to save."));
      return;
    }
    const bytes = await res.blob();
    const name = `${summary?.title || "Document"}.${summary?.format || "docx"}`;
    const existing = localHandles.current.get(id);
    if (existing) {
      if (await writeToHandle(existing, bytes)) setNotice(t("Saved to file."));
      else setError(t("Couldn't save to the file."));
    } else {
      const handle = await saveFileAs(name, bytes);
      if (handle) {
        localHandles.current.set(id, handle);
        setNotice(t("Saved to file."));
      }
    }
  }, [id, docs]);
  // Write the open document's current bytes back onto the file0 document it was
  // opened from (edit in place over the content plane). Only offered when the
  // document has a `file0_id`; file0 enforces `edit` on the target.
  const saveToSuite = useCallback(async () => {
    if (!id) return;
    setNotice(null);
    setError(null);
    try {
      await api.saveToSuite(id);
      setNotice(t("Saved to the suite library."));
    } catch (err) {
      setError(
        err instanceof ApiError
          ? err.status === 403
            ? t("You don't have permission to edit that document in the suite library.")
            : err.message
          : t("Couldn't save to the suite library."),
      );
    }
  }, [id]);

  // While a file0-linked document is open, edit it in place: hold file0's edit lock
  // for the session (so a second editor is turned away), autosave the current bytes
  // back to the suite library periodically — not only on demand — and heartbeat the
  // lease. Closing the document (or unmount) flushes a final save and releases.
  const activeFile0Id = id ? docs.find((d) => d.id === id)?.file0_id : undefined;
  useEffect(() => {
    if (!id || !activeFile0Id) return;
    let alive = true;
    void api.lockSuite(id).catch((err) => {
      if (alive && err instanceof ApiError && err.status === 409) {
        setError(
          t(
            "Someone else is editing this document in the suite library; your changes won't be saved back until they finish.",
          ),
        );
      }
    });
    const heartbeat = window.setInterval(() => void api.lockSuite(id).catch(() => {}), 30000);
    const autosave = window.setInterval(() => void api.saveToSuite(id).catch(() => {}), 15000);
    return () => {
      alive = false;
      window.clearInterval(heartbeat);
      window.clearInterval(autosave);
      void api.saveToSuite(id).catch(() => {});
      void api.unlockSuite(id).catch(() => {});
    };
  }, [id, activeFile0Id]);
  const [dialog, setDialog] = useState<
    | "font"
    | "paragraph"
    | "link"
    | "newStyle"
    | "tabs"
    | "bordersShading"
    | "pageSetup"
    | "columns"
    | "wordCount"
    | "goto"
    | "lineNumbers"
    | "hyphenation"
    | "defineBullet"
    | "defineNumber"
    | "compare"
    | null
  >(null);
  const [commentsOpen, setCommentsOpen] = useState(false);
  const [stylesOpen, setStylesOpen] = useState(false);
  const [reviewOpen, setReviewOpen] = useState(false);
  const [restrictOpen, setRestrictOpen] = useState(false);
  const [a11yOpen, setA11yOpen] = useState(false);
  const [a11y, setA11y] = useState<AccessibilityReport>({ ok: true, issues: [] });
  const [proofingOpen, setProofingOpen] = useState(false);
  const [proofing, setProofing] = useState<ProofingIssue[]>([]);
  const [altTextOpen, setAltTextOpen] = useState(false);
  const [objects, setObjects] = useState<DocObject[]>([]);
  const [changes, setChanges] = useState<ChangesState>({ changes: [], tracking: false, showMarkup: true });
  const [styles, setStyles] = useState<StyleInfo[]>([]);
  const [modifyStyle, setModifyStyle] = useState<StyleInfo | null>(null);
  // The engine's command catalog (labels, shortcuts), keyed by id, read once per
  // document. Static metadata only — live enablement comes from each state's
  // `commandsDisabled`. Lets the ribbon show real shortcuts without hardcoding them.
  const [cmdMeta, setCmdMeta] = useState<Map<string, EngineCommand>>(new Map());
  const [fonts, setFonts] = useState<string[]>([]);
  // The subset of `fonts` that render identically in the client engine, so the font
  // picker can surface them first (the server decides this — see api.fontCatalog).
  const [renderableFonts, setRenderableFonts] = useState<string[]>([]);

  // Open a live session for the selected document (and release the previous one).
  useEffect(() => {
    if (!id) {
      setDoc(null);
      return;
    }
    let cancelled = false;
    setError(null);
    setNotice(null);
    setFindMode(null);
    setDoc(null);
    setCmdMeta(new Map());
    setFonts([]);
    setRenderableFonts([]);
    setStyles([]);
    setModifyStyle(null);
    engineRef.current?.reset();
    (async () => {
      try {
        const state = await api.openSession(id);
        if (cancelled) return;
        setDoc(state);
        // Seed the client engine from the stored bytes so the active page renders
        // locally (non-fatal: falls back to server-rendered pages if wasm or the
        // fetch fails).
        void (async () => {
          try {
            const bytes = await api.rawDoc(id);
            if (!cancelled) await engineRef.current?.load(bytes);
          } catch {
            /* server-render fallback */
          }
        })();
        // Load the registry's labels/shortcuts for the ribbon (non-fatal: the
        // curated labels stand in if this fails).
        try {
          const cmds = await api.engineCommands(id);
          if (!cancelled) setCmdMeta(new Map(cmds.map((c) => [c.id, c])));
        } catch {
          /* keep curated labels; no shortcuts */
        }
        // Load the font catalog for the Font dialog (non-fatal: the dialog falls
        // back to a small built-in list).
        try {
          const cat = await api.fontCatalog(id);
          if (!cancelled) {
            setFonts(cat.families);
            setRenderableFonts(cat.renderable);
          }
        } catch {
          /* keep the built-in fallback list */
        }
        // Load the style catalog for the Styles pane and Quick-Styles gallery
        // (non-fatal: the gallery falls back to a small built-in set).
        try {
          const list = await api.styles(id);
          if (!cancelled) setStyles(list);
        } catch {
          /* keep the built-in fallback set */
        }
      } catch (err) {
        if (!cancelled) setError(err instanceof ApiError ? err.message : t("Failed to open document"));
      }
    })();
    return () => {
      cancelled = true;
      void api.closeSession(id).catch(() => {});
    };
  }, [id]);

  // Keep the latest known version in a ref so the live-events handler can compare
  // against it without re-subscribing on every edit.
  const versionRef = useRef(0);
  useEffect(() => {
    versionRef.current = doc?.version ?? 0;
  }, [doc?.version]);

  // Live patch stream (SSE): when another client's write moves this document, the
  // server publishes the new version here. We re-open the session — refreshing the
  // text, counts and version (which re-fetches the page images) — and re-seed the
  // client engine from the peer's new bytes. Debounced so a burst of peer edits
  // collapses into one re-open; the writer's own edits echo back as a version-equal
  // patch and are ignored by the `> versionRef.current` guard. Non-fatal: if the
  // stream is unavailable the editor still works, it just won't auto-refresh.
  useEffect(() => {
    if (!id) return;
    const es = new EventSource(`/v1/documents/${id}/session/events`, {
      withCredentials: true,
    });
    let cancelled = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const resync = () => {
      if (timer !== undefined) return; // one re-open per debounce window
      timer = setTimeout(async () => {
        timer = undefined;
        try {
          const state = await api.openSession(id);
          if (cancelled || state.version <= versionRef.current) return;
          setDoc(state);
          void api
            .rawDoc(id)
            .then((b) => engineRef.current?.load(b))
            .catch(() => {});
        } catch {
          /* transient; the next event retries */
        }
      }, 300);
    };
    es.addEventListener("version", (e) => {
      const v = Number((e as MessageEvent).data);
      if (Number.isFinite(v) && v > versionRef.current) resync();
    });
    es.addEventListener("resync", () => resync());
    // The browser auto-reconnects on transient errors; nothing to do here.
    return () => {
      cancelled = true;
      if (timer !== undefined) clearTimeout(timer);
      es.close();
    };
  }, [id]);

  // Commands the engine reports disabled right now (from the latest state), so
  // the ribbon greys out the matching buttons.
  const disabledCommands = new Set(doc?.commandsDisabled ?? []);

  // Run one engine command against the live session, folding the returned state
  // back in. A lost optimistic-concurrency race (409) reopens the session. Used
  // by the ribbon, title-bar actions and composer; the canvas has its own
  // serialized queue for rapid keystrokes (see CanvasEditor).
  const run = useCallback(
    async (command: string, params: unknown, label?: string): Promise<SessionState | null> => {
      if (!id || !doc) return null;
      setBusy(true);
      setNotice(null);
      setError(null);
      // Apply to the client engine first so the active page updates instantly,
      // then persist on the server (same command stream → no divergence).
      engineRef.current?.apply(command, params);
      try {
        const state = await api.runEngine(id, command, params, doc.version);
        setDoc(state);
        if (label) setNotice(`${label} — v${state.version}.`);
        refresh();
        return state;
      } catch (err) {
        // Conflict or unknown outcome (timeout / network failure): resync to the
        // server's state rather than replaying — the write may already have
        // applied, and its version guard would reject a replay anyway.
        if (err instanceof ApiError && (err.isConflict || err.isUnknownOutcome)) {
          setError(
            err.isConflict
              ? t("Another edit landed first. Reopening at the latest version — try again.")
              : t("Couldn't confirm your last change — reopened at the saved version."),
          );
          try {
            setDoc(await api.openSession(id));
            // The client engine applied a command the server may have dropped;
            // re-seed it from the server's truth so they match again.
            void api.rawDoc(id).then((b) => engineRef.current?.load(b)).catch(() => {});
          } catch {
            /* surfaced below on next action */
          }
        } else {
          setError(err instanceof ApiError ? err.message : t("Command failed"));
        }
        return null;
      } finally {
        setBusy(false);
      }
    },
    [doc, id, refresh],
  );

  // Run several commands in order for a dialog's "OK". Threads the version from
  // each response into the next request, so the sequence doesn't race itself on a
  // stale version (which calling `run` repeatedly would, since it reads the
  // version from its own closure). A conflict or unknown outcome resyncs.
  const runSeq = useCallback(
    async (cmds: { command: string; params: unknown }[]): Promise<SessionState | null> => {
      if (!id || !doc || cmds.length === 0) return null;
      setBusy(true);
      setNotice(null);
      setError(null);
      let version = doc.version;
      let last: SessionState | null = null;
      try {
        for (const c of cmds) {
          // Apply locally first for an instant active-page update, then persist.
          engineRef.current?.apply(c.command, c.params);
          const state = await api.runEngine(id, c.command, c.params, version);
          version = state.version;
          last = state;
          setDoc(state);
        }
        refresh();
      } catch (err) {
        last = null;
        if (err instanceof ApiError && (err.isConflict || err.isUnknownOutcome)) {
          setError(t("Reopened at the latest version — try again."));
          try {
            setDoc(await api.openSession(id));
            void api.rawDoc(id).then((b) => engineRef.current?.load(b)).catch(() => {});
          } catch {
            /* surfaced on next action */
          }
        } else {
          setError(err instanceof ApiError ? err.message : t("Command failed"));
        }
      } finally {
        setBusy(false);
      }
      return last;
    },
    [doc, id, refresh],
  );

  // The canvas edits rapidly; it updates doc directly and surfaces its own errors.
  const onCanvasState = useCallback((s: SessionState) => setDoc(s), []);

  // The ribbon's Paste button must behave like Ctrl+V. The engine's `edit.paste`
  // reads the *internal* clipboard, which is empty unless the user copied within
  // this session; instead we read the OS clipboard (the button click is the user
  // gesture that permits it) and hand the engine the HTML via `edit.paste` so the
  // full paste path runs — source formatting, links, lists, tables. Plain text
  // falls back to `edit.pasteText`. Mirrors the canvas's clipboardPaste.
  const pasteOsClipboard = useCallback(() => {
    if (!navigator.clipboard?.read && !navigator.clipboard?.readText) {
      setError(t("Pasting from the clipboard isn't available in this browser."));
      return;
    }
    void readClipboardForPaste().then((clip) => {
      if (!clip) {
        setError(t("Clipboard access was blocked — allow it to paste."));
        return;
      }
      if (clip.html) void run("edit.paste", { html: clip.html, text: clip.text });
      else if (clip.text) void run("edit.pasteText", { text: clip.text });
    });
  }, [run]);

  // Insert ▸ Pictures. With no params the engine's insert.picture emits a
  // ui_request asking the host to open a picture dialog (the desktop app reads
  // the file and re-runs the command with the bytes); word0 has no such host, so
  // the click did nothing. Open a browser file picker, read the chosen image as
  // base64, and run insert.picture with the data so it is inserted inline.
  const insertPicture = useCallback(() => {
    const input = document.createElement("input");
    input.type = "file";
    input.accept = "image/png,image/jpeg,image/gif,image/webp,image/bmp,image/tiff";
    input.addEventListener("change", () => {
      const file = input.files?.[0];
      if (!file) return;
      const reader = new FileReader();
      reader.onload = () => {
        const result = reader.result;
        if (typeof result !== "string") {
          setError(t("Couldn't read the image."));
          return;
        }
        // readAsDataURL gives "data:<type>;base64,<payload>"; the engine wants
        // just the base64 payload.
        const comma = result.indexOf(",");
        const data = comma >= 0 ? result.slice(comma + 1) : result;
        void run("insert.picture", { data, alt: file.name.replace(/\.[^.]+$/, "") });
      };
      reader.onerror = () => setError(t("Couldn't read the image."));
      reader.readAsDataURL(file);
    });
    input.click();
  }, [run]);

  // Re-read the style catalog after a create/delete (apply doesn't change it).
  const reloadStyles = useCallback(() => {
    if (!id) return;
    api.styles(id).then(setStyles).catch(() => {});
  }, [id]);

  // Keep the Reviewing pane's change list fresh while it's open: re-read on each
  // version bump (any edit under tracking adds or resolves a change).
  const docVersion = doc?.version;
  useEffect(() => {
    if (!reviewOpen || !id) return;
    let cancelled = false;
    api
      .changes(id)
      .then((c) => !cancelled && setChanges(c))
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [reviewOpen, id, docVersion]);

  // Re-run the accessibility checker while its pane is open (on each version bump).
  useEffect(() => {
    if (!a11yOpen || !id) return;
    let cancelled = false;
    api
      .accessibility(id)
      .then((r) => !cancelled && setA11y(r))
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [a11yOpen, id, docVersion]);

  // Re-read proofing issues while the Proofing pane is open (on each version bump).
  useEffect(() => {
    if (!proofingOpen || !id) return;
    let cancelled = false;
    api
      .proofing(id)
      .then((p) => !cancelled && setProofing(p))
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [proofingOpen, id, docVersion]);

  // Re-read the document's drawings while the Alt-Text pane is open (on each
  // version bump, so a new/changed alt text shows immediately).
  useEffect(() => {
    if (!altTextOpen || !id) return;
    let cancelled = false;
    api
      .documentObjects(id)
      .then((o) => !cancelled && setObjects(o))
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [altTextOpen, id, docVersion]);

  async function insertText(e: React.FormEvent) {
    e.preventDefault();
    if (!insert.trim()) return;
    const text = insert;
    setInsert("");
    // "Insert at the cursor" targets the caret the user sees, which lives in the
    // client engine. The warm server session carries its own caret — another
    // client's edit, or edits made before this view opened, can have moved it — so
    // a bare `text.insert` can land at a different offset on the server than in the
    // local view, leaving the two out of sync. When the local caret is collapsed,
    // pin the server caret to its document position first: the two engines still
    // hold the same structure here, so the position is valid on both, and the text
    // then lands where the user sees it. Fall back to a bare insert when the caret
    // can't be read or a selection is active (the server caret governs, as before).
    const geom = engineRef.current?.geometry();
    const pos = geom && geom.collapsed ? geom.focus : null;
    if (pos) {
      const st = await runSeq([
        { command: "caret.set", params: { pos } },
        { command: "text.insert", params: { text } },
      ]);
      if (st) setNotice(`Inserted at cursor — v${st.version}.`);
    } else {
      await run("text.insert", { text }, "Inserted at cursor");
    }
  }

  const title = docs.find((d) => d.id === id)?.title || (id ? t("Untitled") : t("No document open"));

  // Match grid0/pdf0: with no document open (or the File menu requested) the whole
  // view is the shared Backstage — not the editor chrome with a bespoke start screen.
  const showMenu = backstage || !id;
  return (
    <div className="win">
      {!showMenu && (
        <>
      {/* Title bar: quick-access actions · document title · account */}
      <div className="titlebar">
        <div className="qat">
          {!EMBEDDED && (
            <>
              <span className="brand-mark" aria-label={t("word0")}>
                {t("word0")}<span className="brand-dot" aria-hidden>.</span>
              </span>
              <span className="qat-sep" aria-hidden />
            </>
          )}
          <span
            className="autosave on"
            role="img"
            aria-label={t("AutoSave is on — every change is saved automatically")}
            title={t("AutoSave — word0 saves every change automatically")}
          >
            <span className="autosave-track" aria-hidden>
              <span className="autosave-knob" />
            </span>
            <span className="autosave-label">{t("AutoSave")}</span>
          </span>
          <span className="qat-sep" aria-hidden />
          <IconButton
            className="qat-btn"
            icon={<Icon name="undo" />}
            title={t("Undo (Ctrl/Cmd+Z)")}
            label={t("Undo")}
            disabled={!doc || busy}
            onClick={() => run("edit.undo", {})}
          />
          <IconButton
            className="qat-btn"
            icon={<Icon name="redo" />}
            title={t("Redo (Ctrl/Cmd+Shift+Z)")}
            label={t("Redo")}
            disabled={!doc || busy}
            onClick={() => run("edit.redo", {})}
          />
        </div>
        <div className="doc-title">
          <span className="doc-title-name">{title}</span>
          {doc && <span className="doc-title-state">— {busy ? t("Saving…") : t("Saved")}</span>}
        </div>
        <div className="account">
          {/* Standalone only: the suite shell owns the account chrome + language setting. */}
          {!EMBEDDED && <LocalePicker className="locale-picker" />}
          <ThemeToggle />
          <Button
            variant="ghost"
            className="pill"
            title={t("Find and replace (Ctrl/Cmd+F)")}
            disabled={!doc}
            onClick={() => setFindMode((m) => (m ? null : "find"))}
          >
            {t("Find")}
          </Button>
          {!EMBEDDED && (
            <>
              <span className="tenant-chip" title={t("tenant {id}", { id: user.tenant_id })}>
                {user.tenant_id.slice(0, 2).toUpperCase()}
              </span>
              <Button variant="link" className="link" onClick={onLogout}>
                {t("Log out")}
              </Button>
            </>
          )}
        </div>
      </div>

      {/* Ribbon: tabs + groups (or a placeholder before a document is open) */}
      {id ? (
        <Ribbon
          busy={busy}
          format={doc?.format}
          paragraph={doc?.paragraph}
          styles={styles}
          fonts={fonts}
          renderableFonts={renderableFonts}
          cmdMeta={cmdMeta}
          disabledCommands={disabledCommands}
          onCommand={(cmdId, params) => {
            // A freshly inserted table must show visible gridlines even when the
            // document's TableGrid style defines faint (e.g. light-grey) borders:
            // chain an explicit all-black 0.5pt border on the new table. Routed
            // through runSeq so the client and server engines replay the identical
            // two-command stream and never diverge (the caret sits inside the new
            // table after insert, so table.borders targets it).
            if (cmdId === "insert.table") {
              void runSeq([
                { command: "insert.table", params: params ?? {} },
                { command: "table.borders", params: { kind: "all", color: "000000", width: 0.5 } },
              ]);
            } else if (cmdId === "edit.paste") {
              pasteOsClipboard();
            } else if (cmdId === "insert.picture") {
              insertPicture();
            } else {
              void run(cmdId, params ?? {});
            }
          }}
          onOpenBackstage={() => openBackstage("home")}
          onOpenFind={setFindMode}
          onOpenDialog={setDialog}
          onTogglePane={(name) => {
            if (name === "comments") setCommentsOpen((o) => !o);
            else if (name === "styles") setStylesOpen((o) => !o);
            else if (name === "review") setReviewOpen((o) => !o);
            else if (name === "restrict") setRestrictOpen((o) => !o);
            else if (name === "a11y") setA11yOpen((o) => !o);
            else if (name === "proofing") setProofingOpen((o) => !o);
            else if (name === "altText") setAltTextOpen((o) => !o);
          }}
        />
      ) : (
        // No document open: the full ribbon needs a live session, but the File
        // menu (Home / New / Open) must stay reachable. Show just the File tab;
        // the start screen below carries the greeting + templates.
        <div className="ribbon">
          <nav className="ribbon-tabs" role="tablist" aria-label={t("Ribbon tabs")}>
            <button className="ribbon-file" onClick={() => openBackstage("home")} title={t("File")}>
              {t("File")}
            </button>
          </nav>
        </div>
      )}

      {findMode && doc && (
        <FindReplace
          mode={findMode}
          setMode={setFindMode}
          run={run}
          docVersion={doc.version}
          initialQuery={lastFindQuery}
          onQueryChange={setLastFindQuery}
          onClose={() => setFindMode(null)}
        />
      )}

      {/* Body: navigation pane | document area */}
      <div className="win-body">
        <NavPane
          docs={docs}
          selectedId={id}
          onSelect={onSelect}
          onUpload={onUpload}
          onError={setError}
          listError={listError}
          version={doc?.version ?? 0}
          pageCount={pageCount}
          run={run}
        />

        <main className="doc-area">
          {!id ? (
            <StartScreen
              onCreated={onUpload}
              onError={setError}
              onMoreTemplates={() => openBackstage("new")}
            />
          ) : error && !doc ? (
            <div className="center error">{error}</div>
          ) : !doc ? (
            <div className="center muted">{t("Opening…")}</div>
          ) : (
            <>
              {view === "pages" ? (
                <CanvasEditor
                  id={id}
                  version={doc.version}
                  selection={doc.selection}
                  fontSubst={doc.fontSubst}
                  zoom={zoom}
                  onZoom={setZoom}
                  engine={engineRef.current}
                  disabledCommands={disabledCommands}
                  onState={onCanvasState}
                  onError={setError}
                  onOpenFind={setFindMode}
                  onPageCount={setPageCount}
                />
              ) : view === "text" ? (
                <pre className="doc-text">{doc.text || "(empty document)"}</pre>
              ) : (
                <iframe className="doc-pdf" title={t("Rendered document")} src={api.pdfUrl(id, doc.version)} />
              )}
              <form className="composer" onSubmit={insertText}>
                <TextField
                  placeholder={t("Type to insert at the cursor…")}
                  value={insert}
                  onChange={(e) => setInsert(e.target.value)}
                />
                <Button variant="primary" type="submit" className="primary" disabled={busy || !insert.trim()}>
                  {busy ? "…" : t("Insert")}
                </Button>
              </form>
              {notice && <p className="notice">{notice}</p>}
              {error && <p className="error">{error}</p>}
            </>
          )}
        </main>

        {commentsOpen && id && doc && (
          <CommentsPane
            id={id}
            version={doc.version}
            onState={onCanvasState}
            onError={setError}
            onClose={() => setCommentsOpen(false)}
          />
        )}

        {stylesOpen && id && doc && (
          <StylesPane
            styles={styles}
            activeStyle={doc.paragraph?.styleName ?? (typeof doc.format?.styleName === "string" ? doc.format.styleName : null)}
            busy={busy}
            onApply={(name) => void run("styles.apply", { style: name })}
            onNew={() => setDialog("newStyle")}
            onModify={(s) => setModifyStyle(s)}
            onDelete={async (s) => {
              await run("styles.delete", { style: s.id });
              reloadStyles();
            }}
            onClose={() => setStylesOpen(false)}
          />
        )}

        {reviewOpen && id && doc && (
          <ReviewPane
            state={changes}
            busy={busy}
            onToggleTracking={() => void run("review.trackChanges", { value: !changes.tracking })}
            onToggleMarkup={() => void run("review.showMarkup", { value: !changes.showMarkup })}
            onAcceptAll={() => void run("review.acceptAll", {})}
            onRejectAll={() => void run("review.rejectAll", {})}
            onSelect={(c) => void run("select.range", { anchor: c.start, focus: c.end })}
            onAccept={(c) => void runSeq([
              { command: "select.range", params: { anchor: c.start, focus: c.end } },
              { command: "review.accept", params: {} },
            ])}
            onReject={(c) => void runSeq([
              { command: "select.range", params: { anchor: c.start, focus: c.end } },
              { command: "review.reject", params: {} },
            ])}
            onClose={() => setReviewOpen(false)}
          />
        )}

        {restrictOpen && id && doc && (
          <RestrictPane
            busy={busy}
            onEnforce={(params) => void run("review.restrict", params)}
            onStop={(password) =>
              void run("review.restrict", password ? { stop: true, password } : { stop: true })
            }
            onClose={() => setRestrictOpen(false)}
          />
        )}

        {a11yOpen && id && doc && (
          <A11yPane
            report={a11y}
            busy={busy}
            onSelect={(c) => c.select && void run("select.range", c.select)}
            onFix={(c) => c.action && void run(c.action.command, c.action.params ?? {})}
            onClose={() => setA11yOpen(false)}
          />
        )}

        {proofingOpen && id && doc && (
          <ProofingPane
            issues={proofing}
            busy={busy}
            onSelect={(it) => void run("select.range", { anchor: it.start, focus: it.end })}
            onApply={(it, suggestion) =>
              void runSeq([
                { command: "select.range", params: { anchor: it.start, focus: it.end } },
                { command: "review.applySuggestion", params: { text: suggestion } },
              ])
            }
            onIgnore={(it) => void run("review.ignoreAll", { word: it.text })}
            onAdd={(it) => void run("review.addToDictionary", { word: it.text })}
            onClose={() => setProofingOpen(false)}
          />
        )}

        {altTextOpen && id && doc && (
          <AltTextPane
            docId={id}
            objects={objects}
            busy={busy}
            onSelect={(o) => void run("select.range", o.select)}
            onApply={(o, text, decorative) =>
              void runSeq([
                { command: "select.range", params: o.select },
                { command: "object.altText", params: { text, decorative } },
              ])
            }
            onClose={() => setAltTextOpen(false)}
          />
        )}
      </div>

      {/* Status bar */}
      <div className="statusbar">
        <div className="status-left">
          {doc ? (
            <>
              {pageCount > 0 && (
                <span>
                  {t("Page {n} of {total}", {
                    n: (doc.selection?.caret?.page ?? 0) + 1,
                    total: pageCount,
                  })}
                </span>
              )}
              <span>
                {tn("{n} word", "{n} words", doc.words, { n: doc.words })}
              </span>
              <span className="faint-sep">·</span>
              <span>{t("v{version}", { version: doc.version })}</span>
            </>
          ) : (
            t("Ready")
          )}
        </div>
        <div className="status-right">
          <div className="view-toggle">
            <Tabs
              variant="segmented"
              label={t("Document view")}
              items={[
                { value: "pages", label: t("Pages") },
                { value: "text", label: t("Text") },
                { value: "pdf", label: "PDF" },
              ]}
              value={view}
              onValueChange={(v) => setView(v as "pages" | "text" | "pdf")}
            />
          </div>
          {view === "pages" && (
            <div className="zoom" title={t("Zoom")}>
              <IconButton
                className="zoom-btn"
                icon={<span>−</span>}
                label={t("Zoom out")}
                disabled={zoom <= 0.5}
                onClick={() => setZoom((z) => Math.max(0.5, Math.round((z - 0.1) * 10) / 10))}
              />
              <Slider
                className="zoom-slider"
                min={50}
                max={200}
                step={10}
                value={Math.round(zoom * 100)}
                ariaLabel={t("Zoom")}
                onValueChange={(v) => setZoom(Math.round(v) / 100)}
              />
              <IconButton
                className="zoom-btn"
                icon={<span>+</span>}
                label={t("Zoom in")}
                disabled={zoom >= 2}
                onClick={() => setZoom((z) => Math.min(2, Math.round((z + 0.1) * 10) / 10))}
              />
              <span className="zoom-val">{Math.round(zoom * 100)}%</span>
            </div>
          )}
        </div>
      </div>
        </>
      )}

      {showMenu && (
        <FileMenu
          id={id}
          doc={doc}
          title={title}
          user={user}
          docs={docs}
          initialPane={backstagePane}
          onSelect={(d) => {
            onSelect(d);
            setBackstage(false);
          }}
          onUpload={(d) => {
            onUpload(d);
            setBackstage(false);
          }}
          onOpenLocal={async () => {
            await openLocal();
            setBackstage(false);
          }}
          onSaveLocal={saveLocal}
          onSaveToSuite={saveToSuite}
          canLocalFiles={supportsFileSystemAccess()}
          onError={setError}
          onClose={() => setBackstage(false)}
        />
      )}

      {dialog === "font" && doc && (
        <FontDialog format={doc.format} fonts={fonts} runSeq={runSeq} onClose={() => setDialog(null)} />
      )}
      {dialog === "paragraph" && doc && (
        <ParagraphDialog paragraph={doc.paragraph} runSeq={runSeq} onClose={() => setDialog(null)} />
      )}
      {dialog === "link" && doc && (
        <LinkDialog
          onInsert={(url, text) => run("insert.link", text ? { url, text } : { url })}
          onClose={() => setDialog(null)}
        />
      )}
      {dialog === "newStyle" && doc && (
        <NewStyleDialog
          styles={styles}
          runSeq={runSeq}
          onCreated={reloadStyles}
          onClose={() => setDialog(null)}
        />
      )}
      {modifyStyle && doc && (
        <ModifyStyleDialog
          style={modifyStyle}
          styles={styles}
          runSeq={runSeq}
          onDone={reloadStyles}
          onClose={() => setModifyStyle(null)}
        />
      )}
      {dialog === "tabs" && doc && (
        <TabsDialog paragraph={doc.paragraph} runSeq={runSeq} onClose={() => setDialog(null)} />
      )}
      {dialog === "bordersShading" && doc && (
        <BordersShadingDialog runSeq={runSeq} onClose={() => setDialog(null)} />
      )}
      {dialog === "pageSetup" && id && doc && (
        <PageSetupDialog id={id} runSeq={runSeq} onClose={() => setDialog(null)} />
      )}
      {dialog === "columns" && doc && (
        <ColumnsDialog runSeq={runSeq} onClose={() => setDialog(null)} />
      )}
      {dialog === "wordCount" && id && doc && (
        <WordCountDialog id={id} onClose={() => setDialog(null)} />
      )}
      {dialog === "goto" && doc && (
        <GoToDialog runSeq={runSeq} onClose={() => setDialog(null)} />
      )}
      {dialog === "lineNumbers" && doc && (
        <LineNumbersDialog runSeq={runSeq} onClose={() => setDialog(null)} />
      )}
      {dialog === "hyphenation" && doc && (
        <HyphenationDialog runSeq={runSeq} onClose={() => setDialog(null)} />
      )}
      {dialog === "defineBullet" && doc && (
        <DefineBulletDialog fonts={fonts} runSeq={runSeq} onClose={() => setDialog(null)} />
      )}
      {dialog === "defineNumber" && doc && (
        <DefineNumberDialog runSeq={runSeq} onClose={() => setDialog(null)} />
      )}
      {dialog === "compare" && id && (
        <CompareDialog
          id={id}
          onClose={() => setDialog(null)}
          onOpen={(nid) => {
            setDialog(null);
            refresh();
            onSelect(nid);
          }}
        />
      )}
    </div>
  );
}

// The Styles pane (Home › Styles launcher): lists the document's paragraph and
// character styles, highlights the one active at the caret, applies on click,
// and opens the New Style dialog. Deleting/modifying styles is a follow-up (it
// needs a built-in vs. custom flag the list doesn't carry yet).
function StylesPane({
  styles,
  activeStyle,
  busy,
  onApply,
  onNew,
  onModify,
  onDelete,
  onClose,
}: {
  styles: StyleInfo[];
  activeStyle: string | null;
  busy: boolean;
  onApply: (name: string) => void;
  onNew: () => void;
  onModify: (style: StyleInfo) => void;
  onDelete: (style: StyleInfo) => void;
  onClose: () => void;
}) {
  const shown = styles.filter((s) => s.kind === "paragraph" || s.kind === "character");
  return (
    <aside className="styles-pane" aria-label={t("Styles")}>
      <div className="styles-head">
        <span>{t("Styles")}</span>
        <IconButton className="modal-x" icon={<span>×</span>} onClick={onClose} label={t("Close styles")} />
      </div>
      <div className="styles-new">
        <Button variant="primary" disabled={busy} onClick={onNew}>
          {t("New style…")}
        </Button>
      </div>
      <ul className="styles-list">
        {shown.length === 0 ? (
          <li className="muted">{t("No styles.")}</li>
        ) : (
          shown.map((s) => (
            <li key={s.id} className={activeStyle !== null && s.name === activeStyle ? "on" : ""}>
              <button
                className="styles-apply"
                disabled={busy}
                onClick={() => onApply(s.name)}
                title={t("Apply {name}", { name: s.name })}
              >
                <span className="styles-name">{s.name}</span>
                <span className="styles-kind" aria-hidden>
                  {s.kind === "character" ? "a" : "¶"}
                </span>
              </button>
              <IconButton
                size="sm"
                className="styles-action"
                icon={<span>✎</span>}
                disabled={busy}
                onClick={() => onModify(s)}
                label={t("Modify {name}", { name: s.name })}
                title={t("Modify style")}
              />
              {!s.builtin && (
                <IconButton
                  size="sm"
                  className="styles-action styles-del"
                  icon={<span>×</span>}
                  disabled={busy}
                  onClick={() => onDelete(s)}
                  label={t("Delete {name}", { name: s.name })}
                  title={t("Delete style")}
                />
              )}
            </li>
          ))
        )}
      </ul>
    </aside>
  );
}

// Human-readable label for a tracked change's kind.
function changeKindLabel(kind: string): string {
  switch (kind) {
    case "insert":
      return "Inserted";
    case "delete":
      return "Deleted";
    case "format":
      return "Formatted";
    case "moveFrom":
      return "Moved from";
    case "moveTo":
      return "Moved to";
    case "cellMerge":
      return "Merged cells";
    case "cellSplit":
      return "Split cells";
    default:
      return kind;
  }
}

// The Reviewing pane (Review › Tracking › Reviewing Pane): toggles tracking and
// markup display, lists the document's tracked changes, and accepts/rejects them
// — individually (click selects the change on the canvas) or all at once.
function ReviewPane({
  state,
  busy,
  onToggleTracking,
  onToggleMarkup,
  onAcceptAll,
  onRejectAll,
  onSelect,
  onAccept,
  onReject,
  onClose,
}: {
  state: ChangesState;
  busy: boolean;
  onToggleTracking: () => void;
  onToggleMarkup: () => void;
  onAcceptAll: () => void;
  onRejectAll: () => void;
  onSelect: (c: ChangeInfo) => void;
  onAccept: (c: ChangeInfo) => void;
  onReject: (c: ChangeInfo) => void;
  onClose: () => void;
}) {
  const { changes, tracking, showMarkup } = state;
  return (
    <aside className="review-pane" aria-label={t("Reviewing")}>
      <div className="review-head">
        <span>{t("Reviewing")}</span>
        <IconButton className="modal-x" icon={<span>×</span>} onClick={onClose} label={t("Close reviewing")} />
      </div>
      <div className="review-toolbar">
        <Checkbox label={t("Track changes")} checked={tracking} disabled={busy} onCheckedChange={onToggleTracking} />
        <Checkbox label={t("Show markup")} checked={showMarkup} disabled={busy} onCheckedChange={onToggleMarkup} />
      </div>
      <div className="review-actions">
        <Button variant="ghost" disabled={busy || changes.length === 0} onClick={onAcceptAll}>
          {t("Accept all")}
        </Button>
        <Button variant="ghost" disabled={busy || changes.length === 0} onClick={onRejectAll}>
          {t("Reject all")}
        </Button>
      </div>
      <ul className="review-list">
        {changes.length === 0 ? (
          <li className="muted">{t("No tracked changes.")}</li>
        ) : (
          changes.map((c, i) => (
            <li key={i} className="review-item">
              <button className="review-select" disabled={busy} onClick={() => onSelect(c)} title={t("Show in document")}>
                <span className="review-kind">
                  {c.description ?? changeKindLabel(c.kind)}
                  {c.author ? ` · ${c.author}` : ""}
                </span>
                {c.text && <span className="review-text">{c.text}</span>}
              </button>
              <div className="review-item-actions">
                <IconButton size="sm" className="styles-action" icon={<span>✓</span>} disabled={busy} onClick={() => onAccept(c)} label={t("Accept change")} title={t("Accept")} />
                <IconButton size="sm" className="styles-action" icon={<span>✗</span>} disabled={busy} onClick={() => onReject(c)} label={t("Reject change")} title={t("Reject")} />
              </div>
            </li>
          ))
        )}
      </ul>
    </aside>
  );
}

const RESTRICT_MODES = [
  { label: "No changes (read only)", value: "readOnly" },
  { label: "Tracked changes", value: "trackedChanges" },
  { label: "Comments", value: "comments" },
  { label: "Filling in forms", value: "forms" },
  { label: "No editing restriction", value: "none" },
];

// The Restrict Editing pane (Review › Protect › Restrict Editing): choose an
// editing restriction and optional formatting limit, then enforce it (with an
// optional password) or stop protection. Apply-oriented — it sets protection
// rather than reflecting current state, which word0 doesn't read back yet.
function RestrictPane({
  busy,
  onEnforce,
  onStop,
  onClose,
}: {
  busy: boolean;
  onEnforce: (params: Record<string, unknown>) => void;
  onStop: (password: string) => void;
  onClose: () => void;
}) {
  const [mode, setMode] = useState("readOnly");
  const [formatting, setFormatting] = useState(false);
  const [password, setPassword] = useState("");

  const enforce = () => {
    const params: Record<string, unknown> = { mode, formatting };
    if (password.trim() !== "") params.password = password;
    onEnforce(params);
  };

  return (
    <aside className="restrict-pane" aria-label={t("Restrict editing")}>
      <div className="review-head">
        <span>{t("Restrict Editing")}</span>
        <IconButton className="modal-x" icon={<span>×</span>} onClick={onClose} label={t("Close restrict editing")} />
      </div>
      <div className="restrict-body">
        <fieldset className="dlg-effects">
          <legend>{t("Editing restrictions")}</legend>
          <label className="dlg-field dlg-field-wide">
            <span>{t("Allow only this kind of editing")}</span>
            <Select
              ariaLabel={t("Allow only this kind of editing")}
              value={mode}
              onChange={setMode}
              options={RESTRICT_MODES.map((o) => ({ ...o, label: t(o.label) }))}
            />
          </label>
        </fieldset>
        <Checkbox label={t("Limit formatting to a selection of styles")} checked={formatting} onCheckedChange={setFormatting} />
        <label className="dlg-field dlg-field-wide">
          <span>{t("Password (optional)")}</span>
          <TextField type="password" value={password} onChange={(e) => setPassword(e.target.value)} autoComplete="off" />
        </label>
        <div className="restrict-actions">
          <Button variant="primary" disabled={busy} onClick={enforce}>
            {t("Start enforcing")}
          </Button>
          <Button variant="ghost" disabled={busy} onClick={() => onStop(password)}>
            {t("Stop protection")}
          </Button>
        </div>
      </div>
    </aside>
  );
}

// The Accessibility pane (Review › Proofing › Check Accessibility): lists the
// checker's findings ranked by severity, jumps to one that has a location, and
// offers a one-click fix where the checker provides an action.
function A11yPane({
  report,
  busy,
  onSelect,
  onFix,
  onClose,
}: {
  report: AccessibilityReport;
  busy: boolean;
  onSelect: (issue: A11yIssue) => void;
  onFix: (issue: A11yIssue) => void;
  onClose: () => void;
}) {
  const { ok, issues } = report;
  return (
    <aside className="a11y-pane" aria-label={t("Accessibility")}>
      <div className="review-head">
        <span>{t("Accessibility")}</span>
        <IconButton className="modal-x" icon={<span>×</span>} onClick={onClose} label={t("Close accessibility")} />
      </div>
      <ul className="a11y-list">
        {ok && issues.length === 0 ? (
          <li className="muted">{t("No accessibility issues found.")}</li>
        ) : (
          issues.map((issue, i) => (
            <li key={i} className={`a11y-item a11y-${issue.kind}`}>
              <div className="a11y-main">
                <span className={`a11y-badge a11y-badge-${issue.kind}`}>{issue.kind}</span>
                <span className="a11y-issue">{issue.issue}</span>
              </div>
              {issue.fix && <p className="a11y-fix">{issue.fix}</p>}
              <div className="a11y-item-actions">
                {issue.select && (
                  <Button variant="link" className="link" disabled={busy} onClick={() => onSelect(issue)}>
                    {t("Show")}
                  </Button>
                )}
                {issue.action && (
                  <Button variant="link" className="link" disabled={busy} onClick={() => onFix(issue)}>
                    {issue.action.label}
                  </Button>
                )}
              </div>
            </li>
          ))
        )}
      </ul>
    </aside>
  );
}

// The Alt-Text pane (Review › Accessibility › Alt Text): lists the document's
// drawings with their current alt text, so each can be described for screen
// readers or marked decorative — without in-canvas object selection. Writing
// selects the object's range (`select.range`) then runs `object.altText`.
function AltTextPane({
  docId,
  objects,
  busy,
  onSelect,
  onApply,
  onClose,
}: {
  docId: string;
  objects: DocObject[];
  busy: boolean;
  onSelect: (o: DocObject) => void;
  onApply: (o: DocObject, text: string, decorative: boolean) => void;
  onClose: () => void;
}) {
  return (
    <aside className="alt-text-pane" aria-label={t("Alt Text")}>
      <div className="review-head">
        <span>{t("Alt Text")}</span>
        <IconButton className="modal-x" icon={<span>×</span>} onClick={onClose} label={t("Close alt text")} />
      </div>
      <ul className="alt-text-list">
        {objects.length === 0 ? (
          <li className="muted">{t("No pictures or shapes in this document.")}</li>
        ) : (
          objects.map((o, i) => (
            <AltTextRow
              key={i}
              object={o}
              busy={busy}
              embeddedHref={o.embedded ? api.embeddedUrl(docId, o.index) : null}
              onSelect={() => onSelect(o)}
              onApply={(text, decorative) => onApply(o, text, decorative)}
            />
          ))
        )}
      </ul>
    </aside>
  );
}

// One drawing's row in the Alt-Text pane. Holds a local draft so typing is
// smooth; the draft resyncs when the list refreshes after a write.
function AltTextRow({
  object,
  busy,
  embeddedHref,
  onSelect,
  onApply,
}: {
  object: DocObject;
  busy: boolean;
  embeddedHref: string | null;
  onSelect: () => void;
  onApply: (text: string, decorative: boolean) => void;
}) {
  const [text, setText] = useState(object.description);
  const [decorative, setDecorative] = useState(object.decorative);
  const fieldId = useId();
  useEffect(() => {
    setText(object.description);
    setDecorative(object.decorative);
  }, [object.description, object.decorative]);
  const dirty = text !== object.description || decorative !== object.decorative;
  return (
    <li className="alt-text-item">
      <div className="alt-text-main">
        <span className="alt-text-kind">
          {object.kind}
          {object.floating ? " · floating" : ""}
        </span>
        <Button variant="link" className="link" disabled={busy} onClick={onSelect}>
          {t("Show")}
        </Button>
        {embeddedHref && object.embedded && (
          <a className="link alt-text-embedded" href={embeddedHref} download={object.embedded}>
            {t("Download file")}
          </a>
        )}
      </div>
      <Checkbox
        className="alt-text-decorative"
        label={t("Mark as decorative (no description needed)")}
        checked={decorative}
        disabled={busy}
        onCheckedChange={setDecorative}
      />
      <label htmlFor={fieldId} className="alt-text-label">
        {t("Description")}
      </label>
      <Textarea
        id={fieldId}
        rows={2}
        value={decorative ? "" : text}
        disabled={busy || decorative}
        placeholder={decorative ? t("Decorative — not read by screen readers") : t("Describe this for screen readers…")}
        onChange={(e) => setText(e.target.value)}
      />
      <div className="alt-text-actions">
        <Button
          variant="primary"
          disabled={busy || !dirty}
          onClick={() => onApply(decorative ? "" : text, decorative)}
        >
          {t("Apply")}
        </Button>
      </div>
    </li>
  );
}

// The Proofing pane (Review › Proofing › Spelling & Grammar): lists spelling and
// grammar issues with suggestions. Applying a suggestion selects the issue's
// range and replaces it; Ignore all and Add to dictionary act on the word.
function ProofingPane({
  issues,
  busy,
  onSelect,
  onApply,
  onIgnore,
  onAdd,
  onClose,
}: {
  issues: ProofingIssue[];
  busy: boolean;
  onSelect: (issue: ProofingIssue) => void;
  onApply: (issue: ProofingIssue, suggestion: string) => void;
  onIgnore: (issue: ProofingIssue) => void;
  onAdd: (issue: ProofingIssue) => void;
  onClose: () => void;
}) {
  return (
    <aside className="proofing-pane" aria-label={t("Spelling and grammar")}>
      <div className="review-head">
        <span>{t("Spelling &amp; Grammar")}</span>
        <IconButton className="modal-x" icon={<span>×</span>} onClick={onClose} label={t("Close proofing")} />
      </div>
      <ul className="proofing-list">
        {issues.length === 0 ? (
          <li className="muted">{t("No spelling or grammar issues.")}</li>
        ) : (
          issues.map((it, i) => (
            <li key={i} className="proofing-item">
              <button className="proofing-head" disabled={busy} onClick={() => onSelect(it)} title={t("Show in document")}>
                <span className={`a11y-badge a11y-badge-${it.kind === "spelling" ? "error" : "warning"}`}>
                  {it.kind}
                </span>
                <span className="proofing-word">{it.text}</span>
              </button>
              <p className="a11y-fix">{it.message}</p>
              {it.suggestions.length > 0 && (
                <div className="proofing-suggestions">
                  {it.suggestions.map((sg) => (
                    <Button key={sg} variant="ghost" disabled={busy} onClick={() => onApply(it, sg)}>
                      {sg}
                    </Button>
                  ))}
                </div>
              )}
              <div className="a11y-item-actions">
                <Button variant="link" className="link" disabled={busy} onClick={() => onIgnore(it)}>
                  {t("Ignore all")}
                </Button>
                {it.kind === "spelling" && (
                  <Button variant="link" className="link" disabled={busy} onClick={() => onAdd(it)}>
                    {t("Add to dictionary")}
                  </Button>
                )}
              </div>
            </li>
          ))
        )}
      </ul>
    </aside>
  );
}

// Light/dark theme toggle. The forkable tokens define a full dark palette under
// [data-theme="dark"]; we set it on <html> and remember the choice.
function ThemeToggle() {
  const [dark, setDark] = useState(() => document.documentElement.dataset.theme === "dark");
  useEffect(() => {
    document.documentElement.dataset.theme = dark ? "dark" : "light";
    try {
      localStorage.setItem("word0-theme", dark ? "dark" : "light");
    } catch {
      /* ignore */
    }
  }, [dark]);
  return (
    <IconButton
      className="qat-btn"
      icon={<span>{dark ? "☀" : "☾"}</span>}
      title={dark ? t("Switch to light theme") : t("Switch to dark theme")}
      label={t("Toggle theme")}
      onClick={() => setDark((d) => !d)}
    />
  );
}

// ---------------------------------------------------------------------------
// Backstage — the File menu (Info / New / Export / Print / Open)
// ---------------------------------------------------------------------------

// Formats a document can be downloaded / saved as (PDF is handled separately via
// the render endpoint). Order matches the "Save a copy as" list.
const DOWNLOAD_FORMATS: { ext: string; label: string }[] = [
  { ext: "docx", label: "Word (.docx)" },
  { ext: "md", label: "Markdown (.md)" },
  { ext: "txt", label: "Plain text (.txt)" },
  { ext: "rtf", label: "Rich text (.rtf)" },
  { ext: "odt", label: "OpenDocument (.odt)" },
  { ext: "tex", label: "LaTeX (.tex)" },
  { ext: "flatopc", label: "Word XML Document (.xml)" },
  { ext: "word2003", label: "Word 2003 XML (.xml)" },
];

/** A human label for a stored file-format token. */
function formatLabel(fmt: string): string {
  const f = fmt.toLowerCase();
  return (
    DOWNLOAD_FORMATS.find((d) => d.ext === f)?.label ??
    ({ html: "HTML (.html)", htm: "HTML (.html)" } as Record<string, string>)[f] ??
    fmt.toUpperCase()
  );
}

// One comment (or reply) from the engine's `review.comments`.
type DocComment = {
  id: number;
  author: string;
  date: string;
  resolved: boolean;
  parent: number | null;
  text: string;
};

// The Comments pane (Review › Show Comments): lists the document's comments, and
// lets the user add, resolve/reopen and delete them via the review.* commands.
// A side panel beside the document — the Review-tab surface word0 was missing.
function CommentsPane({
  id,
  version,
  onState,
  onError,
  onClose,
}: {
  id: string;
  version: number;
  onState: (s: SessionState) => void;
  onError: (msg: string) => void;
  onClose: () => void;
}) {
  const [comments, setComments] = useState<DocComment[] | null>(null);
  const [draft, setDraft] = useState("");
  const [pending, setPending] = useState(false);
  // The pane runs its own commands and threads the version itself (via
  // api.runEngine), because reading comments goes through engine.execute, which
  // bumps the version — chaining the shared `run` would race on a stale version,
  // and watching the version would loop. It keeps the editor in sync via onState.
  const ver = useRef(version);
  useEffect(() => {
    ver.current = version;
  }, [version]);

  const call = useCallback(
    async (command: string, params: unknown): Promise<SessionState | null> => {
      setPending(true);
      try {
        const st = await api.runEngine(id, command, params, ver.current);
        ver.current = st.version;
        onState(st);
        return st;
      } catch (err) {
        onError(err instanceof ApiError ? err.message : "Comment action failed");
        return null;
      } finally {
        setPending(false);
      }
    },
    [id, onState, onError],
  );

  const refresh = useCallback(async () => {
    const st = await call("review.comments", {});
    if (st) setComments(Array.isArray(st.result) ? (st.result as DocComment[]) : []);
  }, [call]);

  // Fetch once when the pane opens. Not on version change: each read bumps the
  // version, so that would loop. `call` reads the live version from a ref.
  const refreshRef = useRef(refresh);
  refreshRef.current = refresh;
  useEffect(() => {
    void refreshRef.current();
  }, []);

  const add = async () => {
    const text = draft.trim();
    if (!text) return;
    setDraft("");
    if (await call("review.newComment", { text })) await refresh();
  };
  const toggleResolved = async (c: DocComment) => {
    if (await call("review.resolveComment", { id: c.id, value: !c.resolved })) await refresh();
  };
  const remove = async (c: DocComment) => {
    if (await call("review.deleteComment", { id: c.id })) await refresh();
  };

  const busy = pending;
  const roots = (comments ?? []).filter((c) => c.parent === null || c.parent === undefined);

  return (
    <aside className="comments-pane" aria-label={t("Comments")}>
      <div className="comments-head">
        <span>{t("Comments")}</span>
        <IconButton className="modal-x" icon={<span>×</span>} onClick={onClose} label={t("Close comments")} />
      </div>
      <div className="comments-new">
        <Textarea
          placeholder={t("New comment…")}
          value={draft}
          rows={2}
          onChange={(e) => setDraft(e.target.value)}
        />
        <Button variant="primary" disabled={busy || !draft.trim()} onClick={add}>
          {t("Comment")}
        </Button>
      </div>
      <div className="comments-list">
        {comments === null ? (
          <p className="muted">{t("Loading…")}</p>
        ) : roots.length === 0 ? (
          <p className="muted">{t("No comments yet.")}</p>
        ) : (
          roots.map((c) => (
            <div key={c.id} className={`comment${c.resolved ? " resolved" : ""}`}>
              <div className="comment-meta">
                <strong>{c.author || "Unknown"}</strong>
                {c.resolved && <span className="comment-badge">{t("Resolved")}</span>}
              </div>
              <div className="comment-text">{c.text}</div>
              <div className="comment-actions">
                <Button variant="link" className="link" disabled={busy} onClick={() => toggleResolved(c)}>
                  {c.resolved ? "Reopen" : "Resolve"}
                </Button>
                <Button variant="link" className="link" disabled={busy} onClick={() => remove(c)}>
                  {t("Delete")}
                </Button>
              </div>
            </div>
          ))
        )}
      </div>
    </aside>
  );
}

// A document in the shared suite library (file0), as word0 lists it.
type File0Doc = { id: string; title: string; created_at: string };

// The suite library (file0), surfaced in word0's File ▸ Open so you can open a
// document that lives in the content plane — not just word0's own. Opening imports
// a copy into word0 (the server reads file0's `original` rendition and stores it as
// a new word0 document), then word0 opens it. Hidden when file0 is unreachable or
// the session carries no suite token (the fetch returns an empty list).
function File0Library({
  onOpen,
  onError,
}: {
  onOpen: (word0DocId: string) => void;
  onError: (msg: string) => void;
}) {
  const [items, setItems] = useState<File0Doc[] | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    fetch("/v1/file0/documents", { credentials: "include" })
      .then((r) => (r.ok ? (r.json() as Promise<File0Doc[]>) : []))
      .then((d) => live && setItems(d))
      .catch(() => live && setItems([]));
    return () => {
      live = false;
    };
  }, []);

  const open = async (docId: string) => {
    setBusy(docId);
    try {
      const r = await fetch(`/v1/file0/documents/${docId}/open`, {
        method: "POST",
        credentials: "include",
      });
      if (!r.ok) {
        onError(t("Couldn't open that document in word0 — it may not be a Word file."));
        return;
      }
      const created = (await r.json()) as { id: string };
      onOpen(created.id);
    } catch {
      onError(t("Couldn't open that document in word0."));
    } finally {
      setBusy(null);
    }
  };

  if (!items || items.length === 0) return null;
  return (
    <>
      <h2>{t("Suite library (file0)")}</h2>
      <ul className="backstage-docs">
        {items.map((d) => (
          <li key={d.id} onClick={() => void open(d.id)}>
            <span className="title">{d.title || t("Untitled")}</span>
            <span className="meta">
              {busy === d.id ? t("Opening…") : t("Open a copy in word0")}
            </span>
          </li>
        ))}
      </ul>
    </>
  );
}

function FileMenu({
  id,
  doc,
  title,
  user,
  docs,
  initialPane,
  onSelect,
  onUpload,
  onOpenLocal,
  onSaveLocal,
  onSaveToSuite,
  canLocalFiles,
  onError,
  onClose,
}: {
  id: string | null;
  doc: SessionState | null;
  title: string;
  user: AuthResponse;
  docs: DocumentSummary[];
  initialPane: BackstagePane;
  onSelect: (id: string) => void;
  onUpload: (id: string) => void;
  /** Open a file from the local disk (File System Access), remembering it. */
  onOpenLocal: () => void;
  /** Save the open document back to its disk file, or Save As if none. */
  onSaveLocal: () => void;
  /** Write the open document back to its originating file0 document (edit in
   *  place over the content plane). Shown only when it has a `file0_id`. */
  onSaveToSuite: () => void;
  /** Whether the File System Access pickers are available in this browser. */
  canLocalFiles: boolean;
  onError: (msg: string) => void;
  onClose: () => void;
}) {
  const [pane, setPane] = useState<BackstagePane>(initialPane);

  // Close on Escape.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const pdfHref = id && doc ? api.pdfUrl(id, doc.version) : null;
  // The open document's stored file format + lossiness, from its list entry.
  const current = id ? docs.find((d) => d.id === id) : undefined;
  const storedFormat = current?.format ?? "docx";
  const storedLossy = current?.lossy ?? false;

  const recents = (
    <BackstageDocs>
      {docs.map((d) => (
        <BackstageDoc
          key={d.id}
          title={d.title || t("Untitled")}
          meta={t("{n} words · v{version}", { n: d.word_count, version: d.version })}
          active={d.id === id}
          onClick={() => onSelect(d.id)}
        />
      ))}
      {docs.length === 0 && <li className="muted empty">{t("No documents yet.")}</li>}
    </BackstageDocs>
  );

  return (
    <Backstage
      product={t("word0")}
      accent="#2563eb"
      sections={[
        { key: "home", label: t("Home") },
        { key: "new", label: t("New") },
        { key: "open", label: t("Open") },
        ...(id ? [{ key: "info", label: t("Info") }] : []),
      ]}
      active={pane}
      onSelect={(v) => setPane(v as BackstagePane)}
      onBack={id ? onClose : undefined}
      backLabel={t("Back to document")}
      railFooter={
        <>
          {id && canLocalFiles && (
            <button type="button" onClick={onSaveLocal}>{t("Save to file")}</button>
          )}
          {id && current?.file0_id && (
            <button type="button" onClick={onSaveToSuite}>{t("Save to suite")}</button>
          )}
          {id && (
            <a href={api.downloadUrl(id)} download={`${title}.${storedFormat}`}>{t("Download")}</a>
          )}
          {pdfHref && (
            <a href={pdfHref} download={`${title}.pdf`}>{t("Export PDF")}</a>
          )}
          {pdfHref && (
            <a href={pdfHref} target="_blank" rel="noreferrer">{t("Print / Open PDF")}</a>
          )}
        </>
      }
    >
      {pane === "home" && (
        <>
          <h1 className="ui-backstage-greeting"><CyclingGreeting/></h1>
          <BackstageSectionHead
            title={t("New")}
            action={
              <Button variant="link" className="linklike" onClick={() => setPane("new")}>
                {t("More templates →")}
              </Button>
            }
          />
          <TemplateGallery limit={HOME_TEMPLATES} onCreated={onUpload} onError={onError} />
          <BackstageSectionHead title={t("Recent")} />
          {recents}
        </>
      )}
      {pane === "info" && (
        <>
          <h1 className="ui-backstage-greeting">{title}</h1>
          {doc ? (
            <>
              <dl className="info-grid">
                <dt>{t("Format")}</dt>
                <dd>{formatLabel(storedFormat)}</dd>
                <dt>{t("Words")}</dt>
                <dd>{doc.words}</dd>
                <dt>{t("Paragraphs")}</dt>
                <dd>{doc.paragraphs}</dd>
                <dt>{t("Version")}</dt>
                <dd>{doc.version}</dd>
                <dt>{t("Tenant")}</dt>
                <dd className="mono">{user.tenant_id}</dd>
              </dl>
              {storedLossy && (
                <p className="muted" role="note">
                  {t(
                    "This is a {format} file: saving keeps text and basic structure only — rich formatting (fonts, colours, page layout) isn't stored in this format. Download a copy as Word (.docx) to keep everything.",
                    { format: formatLabel(storedFormat) },
                  )}
                </p>
              )}
              {id && (
                <div className="backstage-downloads">
                  <h2>{t("Save a copy as")}</h2>
                  <div className="download-formats">
                    {DOWNLOAD_FORMATS.map((f) => (
                      <a
                        key={f.ext}
                        className="backstage-link"
                        href={api.downloadUrl(id, f.ext)}
                        download={`${title}.${f.ext}`}
                      >
                        {t(f.label)}
                      </a>
                    ))}
                    {pdfHref && (
                      <a className="backstage-link" href={pdfHref} download={`${title}.pdf`}>
                        {t("PDF (.pdf)")}
                      </a>
                    )}
                  </div>
                </div>
              )}
            </>
          ) : (
            <p className="muted">{t("No document open.")}</p>
          )}
        </>
      )}
      {pane === "new" && (
        <>
          <h1 className="ui-backstage-greeting">{t("New document")}</h1>
          <TemplateGallery onCreated={onUpload} onError={onError} />
          <p className="muted">
            {t("To open an existing file from your computer, use")} <strong>{t("File ▸ Open ▸ Browse")}</strong>.
          </p>
        </>
      )}
      {pane === "open" && (
        <>
          <h1 className="ui-backstage-greeting">{t("Open")}</h1>
          <div className="ui-backstage-actions">
            {canLocalFiles ? (
              <Button variant="ghost" className="upload" onClick={onOpenLocal}>
                {t("Browse your computer…")}
              </Button>
            ) : (
              <Uploader onCreated={onUpload} onError={onError} label={t("Browse your computer…")} />
            )}
          </div>
          <p className="muted">
            {canLocalFiles
              ? t(
                  "Open a file from your computer — edits save straight back to it, or pick a recent document.",
                )
              : t("Open a file from your computer, or pick a recent document.")}
          </p>
          <BackstageSectionHead title={t("Recent")} />
          {recents}
          <File0Library onOpen={onUpload} onError={onError} />
        </>
      )}
    </Backstage>
  );
}

// ---------------------------------------------------------------------------
// Navigation pane — Documents / Headings / Pages (like WordCraft's nav pane)
// ---------------------------------------------------------------------------

// The engine's paragraph-style ids for the outline. It reports them without a
// space ("Heading1".."Heading6", "Title"); accept the spaced display form too so
// documents authored either way still populate the Headings pane. Returns the
// indent level (Title = 0, Heading N = N), or null when the style isn't a heading.
function headingLevel(style: string): number | null {
  const s = style.replace(/\s+/g, "");
  if (s === "Title") return 0;
  const m = /^Heading([1-6])$/.exec(s);
  return m ? Number(m[1]) : null;
}

type Heading = { index: number; level: number; text: string };

function NavPane({
  docs,
  selectedId,
  onSelect,
  onUpload,
  onError,
  listError,
  version,
  pageCount,
  run,
}: {
  docs: DocumentSummary[];
  selectedId: string | null;
  onSelect: (id: string) => void;
  onUpload: (id: string) => void;
  onError: (msg: string) => void;
  listError: string | null;
  version: number;
  pageCount: number;
  run: (command: string, params: unknown, label?: string) => Promise<SessionState | null>;
}) {
  const [tab, setTab] = useState<"docs" | "headings" | "pages">("docs");
  const [headings, setHeadings] = useState<Heading[] | null>(null);
  // Let the user collapse the navigation pane to a thin rail, remembered across
  // sessions. Reading/writing localStorage is guarded so a blocked store (private
  // mode, etc.) just falls back to expanded.
  const [collapsed, setCollapsed] = useState<boolean>(() => {
    try {
      return localStorage.getItem("word0.navCollapsed") === "1";
    } catch {
      return false;
    }
  });
  useEffect(() => {
    try {
      localStorage.setItem("word0.navCollapsed", collapsed ? "1" : "0");
    } catch {
      /* ignore a blocked store */
    }
  }, [collapsed]);

  // Build the heading outline when the Headings tab is open. Reads the dedicated
  // GET /inspect endpoint (a pure read on a throwaway session) rather than the
  // shared `run` — running document.inspect through engine.execute bumps the live
  // version, and this effect watches `version`, so that combination loops the
  // session (hundreds of requests on a single click). The pure read does not bump
  // the version, so depending on `version` here refreshes the outline after an
  // edit without feeding back into itself.
  useEffect(() => {
    if (tab !== "headings" || !selectedId) return;
    let cancelled = false;
    setHeadings(null);
    api
      .inspect(selectedId)
      .then((data) => {
        if (cancelled) return;
        const outline: Heading[] = [];
        for (const b of data.blocks) {
          if (b.type !== "paragraph" || !b.style) continue;
          const level = headingLevel(b.style);
          if (level === null) continue;
          outline.push({
            index: b.index,
            level,
            text: (b.text ?? "").trim() || "(untitled)",
          });
        }
        setHeadings(outline);
      })
      .catch(() => setHeadings([]));
    return () => {
      cancelled = true;
    };
  }, [tab, selectedId, version]);

  function scrollToPage(i: number) {
    document.querySelector(`.paper[data-page="${i}"]`)?.scrollIntoView({ block: "start", behavior: "smooth" });
  }

  if (collapsed) {
    return (
      <aside className="navpane collapsed">
        <IconButton
          className="navpane-collapse"
          icon={<span>»</span>}
          onClick={() => setCollapsed(false)}
          title={t("Expand navigation")}
          label={t("Expand navigation pane")}
          aria-expanded={false}
        />
      </aside>
    );
  }

  return (
    <aside className="navpane">
      <IconButton
        className="navpane-collapse"
        icon={<span>«</span>}
        onClick={() => setCollapsed(true)}
        title={t("Collapse navigation")}
        label={t("Collapse navigation pane")}
        aria-expanded={true}
      />
      <Tabs
        variant="line"
        label={t("Navigation pane")}
        className="navpane-tabs"
        items={[
          { value: "docs", label: "Documents" },
          { value: "headings", label: "Headings" },
          { value: "pages", label: "Pages" },
        ]}
        value={tab}
        onValueChange={(v) => setTab(v as "docs" | "headings" | "pages")}
      />

      {tab === "docs" && (
        <>
          <div className="navpane-head">
            <Uploader onCreated={onUpload} onError={onError} />
          </div>
          {listError && <p className="error">{listError}</p>}
          <ul className="doc-list">
            {docs.map((d) => (
              <li
                key={d.id}
                className={d.id === selectedId ? "on" : ""}
                onClick={() => onSelect(d.id)}
              >
                <span className="title">{d.title || t("Untitled")}</span>
                <span className="meta">
                  {t("{n} words · v{version}", { n: d.word_count, version: d.version })}
                </span>
              </li>
            ))}
            {docs.length === 0 && (
              <li className="muted empty">{t("No documents yet — upload a .docx.")}</li>
            )}
          </ul>
        </>
      )}

      {tab === "headings" && (
        <div className="nav-section">
          {!selectedId ? (
            <p className="muted empty">{t("Open a document.")}</p>
          ) : headings === null ? (
            <p className="muted empty">{t("Loading…")}</p>
          ) : headings.length === 0 ? (
            <p className="muted empty">{t("No headings in this document.")}</p>
          ) : (
            <ul className="nav-headings">
              {headings.map((h) => (
                <li
                  key={h.index}
                  style={{ paddingLeft: `${0.5 + h.level * 0.8}rem` }}
                  className={h.level === 0 ? "h-title" : ""}
                  onClick={() =>
                    run("caret.set", { pos: { story: "body", path: [h.index], off: 0 } })
                  }
                >
                  {h.text}
                </li>
              ))}
            </ul>
          )}
        </div>
      )}

      {tab === "pages" && (
        <div className="nav-section nav-pages">
          {!selectedId ? (
            <p className="muted empty">{t("Open a document.")}</p>
          ) : (
            Array.from({ length: pageCount }, (_, i) => (
              <button key={i} className="nav-thumb" onClick={() => scrollToPage(i)} title={t("Page {n}", { n: i + 1 })}>
                <img src={api.pageUrl(selectedId, i, version, 0.28)} alt={t("Page {n}", { n: i + 1 })} />
                <span className="nav-thumb-n">{i + 1}</span>
              </button>
            ))
          )}
        </div>
      )}
    </aside>
  );
}

// ---------------------------------------------------------------------------
// Find & replace bar
// ---------------------------------------------------------------------------
//
// Runs the engine's find/replace commands against the live session through the
// shared `run`, so a match it selects shows as a highlight on the rendered canvas
// (same selection overlay as everything else). Searching is debounced as you
// type; Enter / the arrows step matches; Replace / Replace All act on them.

type FindOpts = { matchCase: boolean; wholeWord: boolean; regex: boolean };

function FindReplace({
  mode,
  setMode,
  run,
  docVersion,
  initialQuery = "",
  onQueryChange,
  onClose,
}: {
  mode: "find" | "replace";
  setMode: (m: "find" | "replace") => void;
  run: (command: string, params: unknown, label?: string) => Promise<SessionState | null>;
  // The live document version: the match count is re-counted when it changes, so
  // results don't go stale after an edit or a replace (cf. WordCraft #4891).
  docVersion?: number;
  // Seed + report the query so it survives the bar's open/close (see App).
  initialQuery?: string;
  onQueryChange?: (q: string) => void;
  onClose: () => void;
}) {
  const [query, setQuery] = useState(initialQuery);
  const [replaceWith, setReplaceWith] = useState("");
  const [opts, setOpts] = useState<FindOpts>({ matchCase: false, wholeWord: false, regex: false });
  const [status, setStatus] = useState<string>("");
  const findInputRef = useRef<HTMLInputElement>(null);
  const debounce = useRef<number | undefined>(undefined);

  // The options object the engine commands take.
  const params = (extra?: Record<string, unknown>) => ({
    text: query,
    matchCase: opts.matchCase,
    wholeWord: opts.wholeWord,
    regex: opts.regex,
    ...extra,
  });

  // Focus the search box when the bar opens.
  useEffect(() => {
    findInputRef.current?.focus();
    findInputRef.current?.select();
  }, []);

  // Debounced live search as the query or options change.
  useEffect(() => {
    window.clearTimeout(debounce.current);
    if (!query) {
      setStatus("");
      return;
    }
    debounce.current = window.setTimeout(async () => {
      const st = await run("edit.find", params());
      const r = st?.result as { count?: number } | undefined;
      const count = r?.count ?? 0;
      setStatus(count === 0 ? "No matches" : `${count} match${count === 1 ? "" : "es"}`);
    }, 250);
    return () => window.clearTimeout(debounce.current);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [query, opts.matchCase, opts.wholeWord, opts.regex, docVersion]);

  async function step(dir: 1 | -1) {
    if (!query) return;
    const st = await run(dir > 0 ? "edit.findNext" : "edit.findPrevious", params());
    const r = st?.result as { index?: number; count?: number } | undefined;
    if (r?.count) setStatus(`${(r.index ?? 0) + 1} of ${r.count}`);
    else setStatus("No matches");
  }

  async function replaceOne() {
    if (!query) return;
    const st = await run("edit.replace", params({ with: replaceWith }));
    const r = st?.result as { replaced?: number; remaining?: number } | undefined;
    setStatus(
      r ? `Replaced ${r.replaced ?? 0}; ${r.remaining ?? 0} left` : "No matches",
    );
  }

  async function replaceAll() {
    if (!query) return;
    const st = await run("edit.replaceAll", params({ with: replaceWith }));
    const r = st?.result as { replaced?: number } | undefined;
    setStatus(`Replaced ${r?.replaced ?? 0}`);
  }

  function onFindKeyDown(e: React.KeyboardEvent) {
    if (e.key === "Enter") {
      e.preventDefault();
      void step(e.shiftKey ? -1 : 1);
    } else if (e.key === "Escape") {
      e.preventDefault();
      onClose();
    }
  }

  return (
    <div className="findbar" role="search">
      <div className="findbar-row">
        <TextField
          ref={findInputRef}
          className="findbar-input"
          placeholder={t("Find")}
          value={query}
          onChange={(e) => {
            setQuery(e.target.value);
            onQueryChange?.(e.target.value);
          }}
          onKeyDown={onFindKeyDown}
          aria-label={t("Find")}
        />
        <span className="findbar-status muted">{status}</span>
        <IconButton size="sm" className="tool-btn" icon={<span>↑</span>} title={t("Previous (Shift+Enter)")} label={t("Previous (Shift+Enter)")} onClick={() => step(-1)} />
        <IconButton size="sm" className="tool-btn" icon={<span>↓</span>} title={t("Next (Enter)")} label={t("Next (Enter)")} onClick={() => step(1)} />
        <ToolbarButton
          size="sm"
          className="findbar-opt"
          title={t("Match case")}
          pressed={opts.matchCase}
          onClick={() => setOpts({ ...opts, matchCase: !opts.matchCase })}
        >
          {t("Aa")}
        </ToolbarButton>
        <ToolbarButton
          size="sm"
          className="findbar-opt"
          title={t("Whole word")}
          pressed={opts.wholeWord}
          onClick={() => setOpts({ ...opts, wholeWord: !opts.wholeWord })}
        >
          {t("W")}
        </ToolbarButton>
        <ToolbarButton
          size="sm"
          className="findbar-opt"
          title={t("Regular expression")}
          pressed={opts.regex}
          onClick={() => setOpts({ ...opts, regex: !opts.regex })}
        >
          .*
        </ToolbarButton>
        <ToolbarButton
          size="sm"
          className="tool-btn"
          icon={<span>{mode === "replace" ? "▾" : "▸"}</span>}
          title={mode === "replace" ? "Hide replace" : "Show replace"}
          onClick={() => setMode(mode === "replace" ? "find" : "replace")}
        >
          {t("Replace")}
        </ToolbarButton>
        <IconButton size="sm" className="tool-btn" icon={<span>✕</span>} title={t("Close (Esc)")} label={t("Close (Esc)")} onClick={onClose} />
      </div>
      {mode === "replace" && (
        <div className="findbar-row">
          <TextField
            className="findbar-input"
            placeholder={t("Replace with")}
            value={replaceWith}
            onChange={(e) => setReplaceWith(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                e.preventDefault();
                onClose();
              }
            }}
            aria-label={t("Replace with")}
          />
          <Button variant="ghost" size="sm" className="tool-btn" onClick={replaceOne}>
            {t("Replace")}
          </Button>
          <Button variant="ghost" size="sm" className="tool-btn" onClick={replaceAll}>
            {t("Replace all")}
          </Button>
        </div>
      )}
    </div>
  );
}

// ---------------------------------------------------------------------------
// Canvas editor — WordCraft's rendered pages, editable in place
// ---------------------------------------------------------------------------
//
// Each page is a PNG from `/documents/{id}/pages/{n}` (WordCraft's own layout +
// renderer), shown at 1 layout point = 1 CSS px (rendered at 2× for HiDPI, then
// displayed at half), so the caret/selection geometry the session returns — in
// layout points — overlays directly.
//
// Editing is server-authoritative: a click sends `caret.set {page,x,y}` (the
// engine hit-tests), a keystroke sends `text.insert` / a caret command, and the
// returned state (new version + caret/selection geometry) re-renders the page
// and moves the overlay. A laid-out page does not reflow, so page width is fixed
// (the canvas scrolls), as in a word processor.
//
// Commands run through one serialized queue (`queue`/`pump`) so they stay ordered
// and each uses the latest version. The queue also *coalesces* to cut round-trips
// on the per-keystroke, server-authoritative path: consecutive typed characters
// merge into one pending `text.insert`, and a drag's stream of extend points
// collapses to the latest — so fast typing or a quick drag becomes a couple of
// requests, not dozens, while order is always preserved (merges touch only the
// pending tail; everything else is appended).

// Device-pixel-matched page render scale. Each page is rasterised at exactly the
// resolution it's shown at — CSS size (`widthPt * zoom`) × the display's
// devicePixelRatio — so the browser does NO resampling when it paints the bitmap.
// The old fixed 2× bitmap shown at ~0.5× CSS was a 2:1 downscale, and a browser's
// downsampler (Firefox's especially) drops 1-device-pixel hairlines like table cell
// rules — the table's space was reserved but its borders/cells vanished. Matching
// device pixels keeps every hairline crisp, in every browser, at every zoom.
function pageScale(zoom: number): number {
  const dpr = typeof window !== "undefined" ? window.devicePixelRatio || 1 : 1;
  // Never below 1×, so zooming out can't reintroduce sub-pixel hairlines.
  return Math.max(1, zoom * dpr);
}

// A stable identity for an object box across layout refetches (index is not
// stable as the document changes): its anchor position.
function objectKey(o: ObjectBox): string {
  return JSON.stringify(o.select.anchor);
}

// The topmost object whose (possibly rotated) frame contains the layout point
// (px, py) on `page`, or null. Mirrors the engine's `object_at`: the point is
// taken into the object's unrotated frame before the contains test. Iterates
// back-to-front so the object drawn on top wins.
function hitObject(objects: ObjectBox[], page: number, px: number, py: number): ObjectBox | null {
  const EDGE = 2; // small tolerance for thin shapes/lines
  for (let i = objects.length - 1; i >= 0; i--) {
    const o = objects[i];
    if (o.page !== page) continue;
    const { x, y, w, h } = o.rect;
    const cx = x + w / 2;
    const cy = y + h / 2;
    const r = (-o.spin.deg * Math.PI) / 180;
    const dx = px - cx;
    const dy = py - cy;
    const ux = cx + dx * Math.cos(r) - dy * Math.sin(r);
    const uy = cy + dx * Math.sin(r) + dy * Math.cos(r);
    if (ux >= x - EDGE && ux <= x + w + EDGE && uy >= y - EDGE && uy <= y + h + EDGE) {
      return o;
    }
  }
  return null;
}

// Smallest object dimension a resize drag may produce (layout points).
const MIN_OBJ_PT = 8;

type XY = { x: number; y: number };
type RectPt = { x: number; y: number; w: number; h: number };
// One of the eight resize handles, by compass direction.
type ResizeHandle = "nw" | "n" | "ne" | "e" | "se" | "s" | "sw" | "w";

// Local axis unit vectors (in page coords, y-down) of a box turned `deg`
// clockwise: `u` along the box's own x, `v` along its own y.
function boxAxes(deg: number): { u: XY; v: XY } {
  const r = (deg * Math.PI) / 180;
  return { u: { x: Math.cos(r), y: Math.sin(r) }, v: { x: -Math.sin(r), y: Math.cos(r) } };
}

function rectCenter(rc: RectPt): XY {
  return { x: rc.x + rc.w / 2, y: rc.y + rc.h / 2 };
}

// The new unrotated frame when `handle` is dragged by the page-space vector
// `delta`, keeping the opposite edge/corner fixed. Works at any rotation: the
// delta is projected onto the box's own axes, so width/height change along the
// box and the centre shifts by half of each change.
function resizeRect(start: RectPt, deg: number, handle: ResizeHandle, delta: XY): RectPt {
  const { u, v } = boxAxes(deg);
  const du = delta.x * u.x + delta.y * u.y;
  const dv = delta.x * v.x + delta.y * v.y;
  let w = start.w;
  let h = start.h;
  const c = rectCenter(start);
  let cx = c.x;
  let cy = c.y;
  if (handle.includes("e")) {
    w = start.w + du;
    cx += (du / 2) * u.x;
    cy += (du / 2) * u.y;
  }
  if (handle.includes("w")) {
    w = start.w - du;
    cx += (du / 2) * u.x;
    cy += (du / 2) * u.y;
  }
  if (handle.includes("s")) {
    h = start.h + dv;
    cx += (dv / 2) * v.x;
    cy += (dv / 2) * v.y;
  }
  if (handle.includes("n")) {
    h = start.h - dv;
    cx += (dv / 2) * v.x;
    cy += (dv / 2) * v.y;
  }
  w = Math.max(w, MIN_OBJ_PT);
  h = Math.max(h, MIN_OBJ_PT);
  return { x: cx - w / 2, y: cy - h / 2, w, h };
}

// The clockwise angle (degrees, 0–360) the object should take when the rotate
// handle is dragged from `from` to `to` about the box centre, starting at
// `startDeg`. `snap` rounds to 15° (Shift).
function rotationDeg(center: XY, from: XY, to: XY, startDeg: number, snap: boolean): number {
  const a0 = Math.atan2(from.y - center.y, from.x - center.x);
  const a1 = Math.atan2(to.y - center.y, to.x - center.x);
  let deg = startDeg + ((a1 - a0) * 180) / Math.PI;
  if (snap) deg = Math.round(deg / 15) * 15;
  deg = ((deg % 360) + 360) % 360;
  return Math.round(deg * 10) / 10;
}

// A live object drag's starting state (see CanvasEditor's `objDrag`).
type ObjDrag = {
  mode: "move" | "resize" | "rotate";
  handle: ResizeHandle | null;
  start: XY;
  startRect: RectPt;
  startDeg: number;
  page: number;
};

// The box geometry a drag produces at pointer position `pt` (same formula for
// the live preview and the committed result).
function dragGeom(d: ObjDrag, pt: XY, snap: boolean): { rect: RectPt; deg: number } {
  const delta = { x: pt.x - d.start.x, y: pt.y - d.start.y };
  if (d.mode === "move") {
    return { rect: { ...d.startRect, x: d.startRect.x + delta.x, y: d.startRect.y + delta.y }, deg: d.startDeg };
  }
  if (d.mode === "resize" && d.handle) {
    return { rect: resizeRect(d.startRect, d.startDeg, d.handle, delta), deg: d.startDeg };
  }
  return { rect: d.startRect, deg: rotationDeg(rectCenter(d.startRect), d.start, pt, d.startDeg, snap) };
}

type QueuedCmd = {
  command: string;
  params: Record<string, unknown>;
  /** Called with the response after it is applied (used to bridge a copy/cut's
   *  returned text to the OS clipboard). */
  after?: (s: SessionState) => void;
};

function CanvasEditor({
  id,
  version,
  selection,
  fontSubst,
  zoom,
  onZoom,
  engine,
  disabledCommands,
  onState,
  onError,
  onOpenFind,
  onPageCount,
}: {
  id: string;
  version: number;
  selection?: SelectionGeom;
  fontSubst?: FontSubst[];
  zoom: number;
  onZoom: (update: (z: number) => number) => void;
  engine: ClientEngine | null;
  disabledCommands: Set<string>;
  onState: (s: SessionState) => void;
  onError: (msg: string) => void;
  onOpenFind: (mode: "find" | "replace") => void;
  onPageCount: (n: number) => void;
}) {
  const [info, setInfo] = useState<PageInfo | null>(null);
  const [inspect, setInspect] = useState<DocumentInspect | null>(null);
  const [pageWidthPt, setPageWidthPt] = useState<number | null>(null);
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  // Laid-out drawing frames (for click-to-select hit-testing) and the key of the
  // currently-selected object, whose frame draws a selection box.
  const [objects, setObjects] = useState<ObjectBox[]>([]);
  const [selectedKey, setSelectedKey] = useState<string | null>(null);
  // A live object move/resize/rotate drag: its mode and the geometry it started
  // from. `preview` is the box the user sees mid-drag (committed on pointer-up as
  // one arrange.* command); null means show the object's own geometry.
  const objDrag = useRef<{
    mode: "move" | "resize" | "rotate";
    handle: ResizeHandle | null;
    start: XY;
    startRect: RectPt;
    startDeg: number;
    page: number;
  } | null>(null);
  const [preview, setPreview] = useState<{ rect: RectPt; deg: number } | null>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  // The freshest version, updated from every response so queued commands don't
  // lose the optimistic-concurrency race against each other.
  const versionRef = useRef(version);
  const queue = useRef<QueuedCmd[]>([]);
  const running = useRef(false);
  const dragging = useRef(false);
  // A `pointerdown` carries no reliable click count (PointerEvent.detail is 0 in
  // Chrome), so double-click-to-select-word / triple-click-to-select-paragraph is
  // tracked by hand: a repeat primary click near the same spot, soon after.
  const lastClick = useRef<{ t: number; x: number; y: number; page: number; n: number } | null>(null);
  // Set on teardown (document/view change): a queued command must not run later,
  // and an in-flight response must not apply to a session that's gone.
  const cancelled = useRef(false);

  useEffect(() => {
    versionRef.current = version;
  }, [version]);

  useEffect(() => {
    cancelled.current = false;
    return () => {
      cancelled.current = true;
      queue.current = [];
    };
  }, [id]);

  useEffect(() => {
    let cancelled = false;
    api
      .pageInfo(id)
      .then((i) => {
        if (!cancelled) {
          setInfo(i);
          onPageCount(i.count);
        }
      })
      .catch((e) => {
        if (!cancelled) onError(e instanceof ApiError ? e.message : "Failed to render pages");
      });
    return () => {
      cancelled = true;
    };
  }, [id, version, onError, onPageCount]);

  // Page images are keyed on a per-page content fingerprint (PageInfo.keys), so
  // an edit refetches only the page(s) it actually reflowed — every other page
  // keeps an identical URL and stays cached, the way WordCraft re-rasters only
  // the pages that changed.
  //
  // But an edit that changes content shifts everything below it: deleting a
  // selection reflows every following page, so *all* their keys change at once.
  // Rendering that whole burst at the live key would make the caret's own page
  // compete with ~dozens of off-screen re-renders for CPU, and the page the user
  // is looking at would lag. So we prioritize: the caret's page always uses the
  // live key (renders immediately), while every other page uses a key snapshot
  // that settles 300ms after the last change — off-screen reflow coalesces into
  // one burst once editing pauses, and never delays the visible page. (This is
  // the web stand-in for WordCraft rastering the caret page synchronously and
  // the rest on worker threads.) The same debounce drives the heavier,
  // off-screen document.inspect a11y read.
  const [renderVersion, setRenderVersion] = useState(version);
  useEffect(() => {
    const t = setTimeout(() => setRenderVersion(version), 300);
    return () => clearTimeout(t);
  }, [version]);
  // Client-side (WASM) rendering + caret/selection overlay. When the in-browser
  // engine is loaded AND reports the document font-covered (`engine.covered`, the
  // parity gate), the client engine is the single interactive authority: every
  // on-screen page is drawn from it into a <canvas>, and the caret/selection
  // overlay is driven by its own geometry — both updating the instant an edit
  // applies, with no server round-trip and no image swap. When it isn't
  // ready/covered (engine never loaded, or a font the client can't match — a
  // CJK/complex-script face, say), every page falls back to the server PNG and the
  // server's selection state, so nothing ever renders or overlays misaligned.
  const [localReady, setLocalReady] = useState((engine?.ready && engine?.covered) ?? false);
  // The engine's own caret/selection geometry, refreshed on every local edit. The
  // overlay prefers it over the server's `selection` prop: same engine + command
  // stream, so they agree, but this one has no network latency — the caret moves
  // with the keystroke. Null before the first local edit (or when the engine isn't
  // the authority), and then the server's geometry drives, exactly as before.
  const [localSel, setLocalSel] = useState<SelectionGeom | null>(null);
  const effSel = localReady && localSel ? localSel : selection;

  const caretPage = effSel?.caret?.page ?? -1;
  // Off-caret pages follow this debounced snapshot of the per-page keys.
  const [deferredKeys, setDeferredKeys] = useState<string[]>(info?.keys ?? []);
  useEffect(() => {
    const t = setTimeout(() => setDeferredKeys(info?.keys ?? []), 300);
    return () => clearTimeout(t);
  }, [info?.keys]);

  // Each on-screen page's client-render <canvas>, keyed by page index. A redraw
  // re-runs the engine's (incremental) layout + rasteriser for that page; only
  // pages in view hold a canvas, so a keystroke repaints ~a windowful of pages,
  // never the whole document.
  const localCanvases = useRef<Map<number, HTMLCanvasElement>>(new Map());
  const redrawLocalPage = useCallback(
    (p: number) => {
      const cv = localCanvases.current.get(p);
      if (engine && cv) engine.renderInto(cv, p, pageScale(zoom));
    },
    [engine, zoom],
  );
  const redrawAllLocal = useCallback(() => {
    if (!engine) return;
    const scale = pageScale(zoom);
    for (const [p, cv] of localCanvases.current) engine.renderInto(cv, p, scale);
  }, [engine, zoom]);
  // Repaint the on-screen pages other than the caret's on a short debounce, so an
  // edit that reflows following pages coalesces into one burst once typing pauses
  // and never makes every visible page re-rasterise on each keystroke (which would
  // compete with the caret page). This is the client-side twin of the server's
  // deferred off-caret page keys. The caret's own page always paints immediately.
  const deferredRedraw = useRef<ReturnType<typeof setTimeout> | null>(null);
  const scheduleDeferredRedraw = useCallback(() => {
    if (deferredRedraw.current != null) clearTimeout(deferredRedraw.current);
    deferredRedraw.current = setTimeout(() => {
      deferredRedraw.current = null;
      redrawAllLocal();
    }, 150);
  }, [redrawAllLocal]);

  // The engine calls `onApplied` after loading and after every applied edit (from
  // the canvas or the ribbon): refresh readiness, pull the fresh local geometry for
  // the overlay, repaint the caret's page at once and schedule the rest.
  useEffect(() => {
    if (!engine) return;
    const sync = () => {
      const ok = engine.ready && engine.covered;
      setLocalReady(ok);
      const g = ok ? engine.geometry() : null;
      setLocalSel(g);
      const cp = g?.caret?.page ?? -1;
      if (ok && cp >= 0) redrawLocalPage(cp);
      scheduleDeferredRedraw();
    };
    engine.onApplied = sync;
    sync();
    return () => {
      engine.onApplied = null;
      if (deferredRedraw.current != null) clearTimeout(deferredRedraw.current);
    };
  }, [engine, redrawLocalPage, scheduleDeferredRedraw]);

  // New document: drop the previous document's predicted geometry, so the server's
  // opened-session caret drives until the first local edit re-seeds it.
  useEffect(() => {
    setLocalSel(null);
  }, [id]);

  // The parity gate. Feed the engine the server's font-substitution set from each state
  // and re-read coverage: the client may render locally only when its own substitutions
  // match the server's exactly (every font resolves to the same face on both sides).
  // A font the server has but the client lacks (a system face) makes them differ, so the
  // document falls back to the correct server-rendered pages.
  useEffect(() => {
    if (!engine) return;
    engine.setServerSubst(fontSubst);
    setLocalReady(engine.ready && engine.covered);
  }, [engine, fontSubst]);

  // Repaint on readiness change (engine finished loading); the set of mounted page
  // canvases may also have shifted as pages scrolled in and out.
  useEffect(() => {
    if (localReady) redrawAllLocal();
  }, [localReady, redrawAllLocal]);

  // Register (or drop) a page's client-render canvas, painting into it on mount so
  // a page scrolling into view shows at once, not only on the next edit.
  const setLocalCanvas = useCallback(
    (p: number, el: HTMLCanvasElement | null) => {
      if (el) {
        localCanvases.current.set(p, el);
        redrawLocalPage(p);
      } else {
        localCanvases.current.delete(p);
      }
    },
    [redrawLocalPage],
  );

  // Viewport virtualization: only pages in (or near) the scroll viewport mount a
  // page image; the rest are correctly-sized blank placeholders (sized from the
  // server's per-page dimensions). So opening or editing a 200-page document
  // renders ~a windowful of pages, not 200 — server render load is bounded by
  // what's on screen, not by document length. Every page keeps a lightweight
  // placeholder div so scroll height and hit-testing stay correct; off-screen
  // images are let go (their URL is immutable + fingerprinted, so re-entering a
  // page serves it from the browser/CDN cache, not a fresh server render).
  const pageEls = useRef<Map<number, HTMLElement>>(new Map());
  const observer = useRef<IntersectionObserver | null>(null);
  const [activePages, setActivePages] = useState<Set<number>>(() => new Set([0, 1]));
  const registerPageEl = useCallback((page: number, el: HTMLElement | null) => {
    const prev = pageEls.current.get(page);
    if (prev && prev !== el) observer.current?.unobserve(prev);
    if (el) {
      pageEls.current.set(page, el);
      observer.current?.observe(el);
    } else {
      pageEls.current.delete(page);
    }
  }, []);
  // Set up the observer once the canvas element actually exists. CanvasEditor
  // early-returns a loader before `info` arrives, so on the first mount the
  // `.canvas` scroll root isn't in the DOM yet; keying this on `info` being
  // present re-runs it once the canvas (and the page placeholders) have rendered.
  const canvasReady = info != null;
  useEffect(() => {
    const root = rootRef.current;
    if (!root) return;
    // ~1000px of pre-render margin above and below, so a page is ready by the
    // time it scrolls in and doesn't flash blank.
    const io = new IntersectionObserver(
      (entries) => {
        setActivePages((prev) => {
          const next = new Set(prev);
          let changed = false;
          for (const e of entries) {
            const idx = Number((e.target as HTMLElement).dataset.page);
            if (Number.isNaN(idx)) continue;
            if (e.isIntersecting) {
              if (!next.has(idx)) {
                next.add(idx);
                changed = true;
              }
            } else if (next.has(idx)) {
              next.delete(idx);
              changed = true;
            }
          }
          return changed ? next : prev;
        });
      },
      { root, rootMargin: "1000px 0px" },
    );
    observer.current = io;
    for (const el of pageEls.current.values()) io.observe(el);
    return () => {
      io.disconnect();
      observer.current = null;
    };
  }, [canvasReady]);

  // Ctrl/⌘ + mouse wheel over the canvas zooms the document view, not the whole
  // browser page. The listener must be non-passive (addEventListener, not React's
  // onWheel) so preventDefault actually suppresses the browser's page zoom; a
  // trackpad pinch also arrives here as ctrlKey wheel events. Zoom is clamped to
  // the same 50–200% range as the zoom control, stepped proportionally so a pinch
  // feels smooth.
  useEffect(() => {
    const root = rootRef.current;
    if (!root) return;
    const onWheel = (e: WheelEvent) => {
      if (!e.ctrlKey && !e.metaKey) return;
      e.preventDefault();
      onZoom((z) => {
        const next = z * Math.exp(-e.deltaY * 0.002);
        return Math.min(2, Math.max(0.5, Math.round(next * 100) / 100));
      });
    };
    root.addEventListener("wheel", onWheel, { passive: false });
    return () => root.removeEventListener("wheel", onWheel);
  }, [canvasReady, onZoom]);

  // The structured read-model (document.inspect), for the accessible-text layer
  // behind the rendered pages. Debounced (renderVersion): best-effort, not visual.
  useEffect(() => {
    let cancelled = false;
    api
      .inspect(id)
      .then((m) => {
        if (!cancelled) setInspect(m);
      })
      .catch(() => {
        /* a11y layer is best-effort */
      });
    return () => {
      cancelled = true;
    };
  }, [id, renderVersion]);

  // The laid-out drawing frames, refreshed with the version, for click-to-select
  // hit-testing and the selection box. Best-effort: the pages still render if it
  // fails; only in-canvas object selection is then unavailable.
  useEffect(() => {
    let cancelled = false;
    api
      .objectLayout(id)
      .then((o) => {
        if (!cancelled) {
          setObjects(o);
          // Fresh geometry has arrived (e.g. after a move/resize/rotate commit):
          // drop any drag preview so the box shows the committed result, not the
          // pre-drag geometry.
          setPreview(null);
        }
      })
      .catch(() => {
        /* object layer is best-effort */
      });
    return () => {
      cancelled = true;
    };
  }, [id, version]);

  // Focus the canvas once its pages first render, so typing works immediately
  // without a click. Only once (a ref guard), so a later re-render — e.g. a
  // version bump refetching the page count — never steals focus back.
  const focusedOnce = useRef(false);
  useEffect(() => {
    if (info && !focusedOnce.current) {
      focusedOnce.current = true;
      rootRef.current?.focus();
    }
  }, [info]);

  // Keep the caret in view as it moves (typing to the bottom of a page, arrowing
  // off-screen, paging). Scrolls only the canvas container — never the window —
  // and only when the caret is actually outside the viewport (plus a margin), so
  // ordinary editing within view doesn't jump.
  const caretKey = effSel?.caret
    ? `${effSel.caret.page}:${effSel.caret.x}:${effSel.caret.top}`
    : null;
  useEffect(() => {
    const canvas = rootRef.current;
    const el = canvas?.querySelector<HTMLElement>(".caret");
    if (!canvas || !el) return;
    const c = canvas.getBoundingClientRect();
    const e = el.getBoundingClientRect();
    const margin = 24;
    if (e.top < c.top + margin) {
      canvas.scrollTop -= c.top + margin - e.top;
    } else if (e.bottom > c.bottom - margin) {
      canvas.scrollTop += e.bottom - (c.bottom - margin);
    }
    if (e.left < c.left + margin) {
      canvas.scrollLeft -= c.left + margin - e.left;
    } else if (e.right > c.right - margin) {
      canvas.scrollLeft += e.right - (c.right - margin);
    }
  }, [caretKey]);

  // Drain the queue one command at a time; the running command is shifted off, so
  // everything left in `queue` is pending and safe to coalesce into.
  const pump = useCallback(() => {
    if (running.current || cancelled.current) return;
    const next = queue.current.shift();
    if (!next) return;
    running.current = true;
    api
      .runEngine(id, next.command, next.params, versionRef.current)
      .then((state) => {
        if (cancelled.current) return; // session torn down while in flight
        versionRef.current = state.version;
        onState(state);
        next.after?.(state);
      })
      .catch(async (err) => {
        if (cancelled.current) return; // session torn down; nothing to resync
        // A conflict (stale version) or an unknown outcome (timeout / network
        // failure before a response) both mean the queued commands can no longer
        // trust versionRef. Drop them and resync to the server's truth — never
        // replay, or an already-applied write would apply twice. The version
        // guard on each write makes this safe: if the lost command did land, the
        // reopened state shows it; if not, nothing was applied.
        if (err instanceof ApiError && (err.isConflict || err.isUnknownOutcome)) {
          queue.current = []; // queued commands assumed a version that's gone
          try {
            const s = await api.openSession(id);
            versionRef.current = s.version;
            onState(s);
          } catch {
            /* surfaced below */
          }
          onError(
            err.isConflict
              ? "Reloaded after a concurrent edit — try again."
              : "Couldn't confirm your last change — reloaded to the saved version.",
          );
        } else {
          onError(err instanceof ApiError ? err.message : "Edit failed");
        }
      })
      .finally(() => {
        running.current = false;
        pump();
      });
  }, [id, onState, onError]);

  const enqueue = useCallback(
    (command: string, params: Record<string, unknown> = {}, after?: (s: SessionState) => void) => {
      // Apply to the client engine first so the active page redraws this keystroke
      // instantly (engine.onApplied repaints the caret page); the server runs the same
      // command for persistence. No-op if the engine isn't loaded (server render).
      engine?.apply(command, params);
      queue.current.push({ command, params, after });
      pump();
    },
    [engine, pump],
  );

  // Copy/cut: the engine returns the selection as text and (when it can be
  // exported) as HTML. Bridge both to the OS clipboard so lists, links, tables
  // and equations survive a paste into other programs — text/plain alone drops
  // them. Falls back to writeText when the rich write is unavailable or blocked.
  // Guarded on a real selection (edit.copy/cut are disabled without one). Cut
  // also deletes the selection server-side (bumps the version).
  const clipboardCopy = useCallback(
    (cut: boolean) => {
      if (!effSel || effSel.collapsed) return;
      enqueue(cut ? "edit.cut" : "edit.copy", {}, (state) => {
        const r = state.result as { text?: string; html?: string } | undefined;
        const text = r?.text;
        if (!text) return;
        const clip = navigator.clipboard;
        const plainFallback = () =>
          clip?.writeText?.(text).catch(() => onError("Couldn't write to the system clipboard."));
        if (r?.html && clip?.write && typeof ClipboardItem !== "undefined") {
          clip
            .write([
              new ClipboardItem({
                "text/html": new Blob([r.html], { type: "text/html" }),
                "text/plain": new Blob([text], { type: "text/plain" }),
              }),
            ])
            .catch(plainFallback);
        } else {
          plainFallback();
        }
      });
    },
    [effSel, enqueue, onError],
  );

  // Paste: read the OS clipboard (the keydown is the user gesture), preferring
  // rich HTML so the engine's full paste path runs (source formatting, links,
  // lists, tables); plain text falls back to edit.pasteText, letting the engine
  // turn newlines into paragraphs.
  const clipboardPaste = useCallback(() => {
    if (!navigator.clipboard?.read && !navigator.clipboard?.readText) {
      onError("Pasting from the clipboard isn't available in this browser.");
      return;
    }
    void readClipboardForPaste().then((clip) => {
      if (!clip) {
        onError("Clipboard access was blocked — allow it to paste.");
        return;
      }
      if (clip.html) enqueue("edit.paste", { html: clip.html, text: clip.text });
      else if (clip.text) enqueue("edit.pasteText", { text: clip.text });
    });
  }, [enqueue, onError]);

  // Typed text: merge into a pending `text.insert` at the tail if there is one.
  // This path pushes straight to the queue (bypassing `enqueue`) to coalesce fast
  // typing into one server request — so apply to the client engine here too, per
  // character, for an instant local redraw (the server gets the coalesced insert).
  const typeText = useCallback(
    (ch: string) => {
      engine?.apply("text.insert", { text: ch });
      const q = queue.current;
      const tail = q[q.length - 1];
      if (tail && tail.command === "text.insert") {
        tail.params = { text: String(tail.params.text ?? "") + ch };
      } else {
        q.push({ command: "text.insert", params: { text: ch } });
      }
      pump();
    },
    [engine, pump],
  );

  // Drag extend: replace a pending extend's target with the latest point.
  const extendTo = useCallback(
    (page: number, x: number, y: number) => {
      // Like typeText, this bypasses `enqueue` to coalesce the drag — so apply the
      // extend to the client engine here too, or its selection stays at the anchor
      // and a later delete only removes one character locally.
      engine?.apply("caret.set", { page, x, y, extend: true });
      const q = queue.current;
      const tail = q[q.length - 1];
      if (tail && tail.command === "caret.set" && tail.params.extend === true) {
        tail.params = { page, x, y, extend: true };
      } else {
        q.push({ command: "caret.set", params: { page, x, y, extend: true } });
      }
      pump();
    },
    [engine, pump],
  );

  // Find the page under a client point and the point within it, in layout points.
  // The page box is displayed at `zoom` CSS px per point, so divide back out.
  // `elementFromPoint` keeps this correct during a captured drag, even when the
  // cursor leaves the page.
  function pointFromClient(clientX: number, clientY: number) {
    const el = document.elementFromPoint(clientX, clientY) as HTMLElement | null;
    const paper = el?.closest<HTMLElement>(".paper");
    if (!paper || paper.dataset.page === undefined) return null;
    const rect = paper.getBoundingClientRect();
    return {
      page: Number(paper.dataset.page),
      x: Math.min(Math.max(clientX - rect.left, 0), rect.width) / zoom,
      y: Math.min(Math.max(clientY - rect.top, 0), rect.height) / zoom,
    };
  }

  function onPointerDown(e: React.PointerEvent) {
    const pt = pointFromClient(e.clientX, e.clientY);
    if (!pt) return;
    rootRef.current?.focus();
    // In-canvas object selection: a primary click on a drawing selects it (and
    // draws its box) instead of placing the text caret. Clicking off any object
    // clears the object selection and falls through to normal text editing.
    if (e.button === 0) {
      const obj = hitObject(objects, pt.page, pt.x, pt.y);
      if (obj) {
        enqueue("select.range", obj.select as unknown as Record<string, unknown>);
        setSelectedKey(objectKey(obj));
        dragging.current = false;
        lastClick.current = null;
        return;
      }
      setSelectedKey(null);
    }
    // Multi-click: a second/third primary click near the same spot, within the
    // double-click window, selects the word / paragraph. `e.detail` can't be used
    // here (0 on pointerdown), so count clicks ourselves.
    const now = Date.now();
    const prev = lastClick.current;
    const near =
      e.button === 0 &&
      prev != null &&
      prev.page === pt.page &&
      now - prev.t < 450 &&
      Math.abs(prev.x - pt.x) < 4 &&
      Math.abs(prev.y - pt.y) < 4;
    const clicks = near && prev ? Math.min(prev.n + 1, 3) : 1;
    lastClick.current = { t: now, x: pt.x, y: pt.y, page: pt.page, n: clicks };
    if (clicks >= 3) {
      enqueue("caret.set", { page: pt.page, x: pt.x, y: pt.y });
      enqueue("select.paragraph", {});
      return;
    }
    if (clicks === 2) {
      enqueue("caret.set", { page: pt.page, x: pt.x, y: pt.y });
      enqueue("select.word", {});
      return;
    }
    enqueue("caret.set", { page: pt.page, x: pt.x, y: pt.y, extend: e.shiftKey });
    dragging.current = true;
    try {
      rootRef.current?.setPointerCapture(e.pointerId);
    } catch {
      /* capture is best-effort */
    }
  }

  // Start moving/resizing/rotating the selected object. Called from the
  // selection box (move) and its handles (resize/rotate); it takes over the
  // pointer so the canvas's text-drag and re-selection don't also fire.
  function startObjectDrag(e: React.PointerEvent, mode: "move" | "resize" | "rotate", handle: ResizeHandle | null) {
    const obj = objects.find((o) => objectKey(o) === selectedKey);
    const pt = pointFromClient(e.clientX, e.clientY);
    if (!obj || !pt) return;
    e.stopPropagation();
    e.preventDefault();
    objDrag.current = {
      mode,
      handle,
      start: { x: pt.x, y: pt.y },
      startRect: { ...obj.rect },
      startDeg: obj.spin.deg,
      page: obj.page,
    };
    setPreview({ rect: { ...obj.rect }, deg: obj.spin.deg });
    dragging.current = false;
    try {
      rootRef.current?.setPointerCapture(e.pointerId);
    } catch {
      /* capture is best-effort */
    }
  }

  function onPointerMove(e: React.PointerEvent) {
    const d = objDrag.current;
    if (d) {
      const pt = pointFromClient(e.clientX, e.clientY);
      if (pt) setPreview(dragGeom(d, { x: pt.x, y: pt.y }, e.shiftKey));
      return;
    }
    if (!dragging.current) return;
    const pt = pointFromClient(e.clientX, e.clientY);
    if (pt) extendTo(pt.page, pt.x, pt.y);
  }

  function onPointerUp(e: React.PointerEvent) {
    const d = objDrag.current;
    if (d) {
      objDrag.current = null;
      try {
        rootRef.current?.releasePointerCapture(e.pointerId);
      } catch {
        /* ignore */
      }
      const pt = pointFromClient(e.clientX, e.clientY);
      const g = pt ? dragGeom(d, { x: pt.x, y: pt.y }, e.shiftKey) : preview;
      // Keep showing `g` (the result) until the committed write bumps the version
      // and the object layout refetches with the new geometry — then the effect
      // clears the preview. Clearing it here would snap the box back to the old
      // geometry for the round-trip, which looked like a glitch.
      let committed = false;
      if (g) {
        if (d.mode === "rotate") {
          if (Math.abs(g.deg - d.startDeg) > 0.05) {
            enqueue("arrange.rotation", { degrees: g.deg });
            committed = true;
          }
        } else if (d.mode === "resize") {
          if (Math.abs(g.rect.w - d.startRect.w) > 0.01 || Math.abs(g.rect.h - d.startRect.h) > 0.01) {
            enqueue("arrange.bounds", { x: g.rect.x, y: g.rect.y, width: g.rect.w, height: g.rect.h, page: d.page });
            committed = true;
          }
        } else if (Math.abs(g.rect.x - d.startRect.x) > 0.01 || Math.abs(g.rect.y - d.startRect.y) > 0.01) {
          enqueue("arrange.bounds", { x: g.rect.x, y: g.rect.y, page: d.page });
          committed = true;
        }
      }
      // No real change (or geometry unknown): drop the preview now.
      if (!committed) setPreview(null);
      return;
    }
    if (!dragging.current) return;
    dragging.current = false;
    try {
      rootRef.current?.releasePointerCapture(e.pointerId);
    } catch {
      /* ignore */
    }
  }

  function onContextMenu(e: React.MouseEvent) {
    const pt = pointFromClient(e.clientX, e.clientY);
    if (!pt) return; // let the browser menu show off-page
    e.preventDefault();
    // Keep an existing selection (so Cut/Copy act on it); otherwise place the
    // caret where the user right-clicked (so Paste lands there).
    if (effSel?.collapsed !== false)
      enqueue("caret.set", { page: pt.page, x: pt.x, y: pt.y });
    setMenu({ x: e.clientX, y: e.clientY });
    rootRef.current?.focus();
  }

  function onKeyDown(e: React.KeyboardEvent) {
    const mod = e.ctrlKey || e.metaKey;
    const extend = e.shiftKey;

    // Escape clears an in-canvas object selection (its box), leaving the caret.
    if (e.key === "Escape" && selectedKey) {
      e.preventDefault();
      setSelectedKey(null);
      return;
    }

    // With an object selected, the arrow keys nudge it (Shift = coarser) rather
    // than move the caret. The object stays selected; its box follows on refresh.
    if (selectedKey && !mod) {
      const step = e.shiftKey ? 10 : 2;
      const nudge: Record<string, { dx: number; dy: number }> = {
        ArrowLeft: { dx: -step, dy: 0 },
        ArrowRight: { dx: step, dy: 0 },
        ArrowUp: { dx: 0, dy: -step },
        ArrowDown: { dx: 0, dy: step },
      };
      if (nudge[e.key]) {
        e.preventDefault();
        enqueue("arrange.nudge", nudge[e.key]);
        return;
      }
    }
    const nav: Record<string, string> = {
      ArrowLeft: "caret.left",
      ArrowRight: "caret.right",
      ArrowUp: "caret.up",
      ArrowDown: "caret.down",
      Home: "caret.home",
      End: "caret.end",
    };

    if (!mod && nav[e.key]) {
      e.preventDefault();
      enqueue(nav[e.key], { extend });
      return;
    }
    if (mod && (e.key === "Home" || e.key === "End")) {
      e.preventDefault();
      enqueue(e.key === "Home" ? "caret.docStart" : "caret.docEnd", { extend });
      return;
    }
    if (e.key === "Backspace") {
      e.preventDefault();
      enqueue("text.backspace");
      return;
    }
    if (e.key === "Delete") {
      e.preventDefault();
      enqueue("text.delete");
      return;
    }
    if (e.key === "Enter") {
      e.preventDefault();
      enqueue("text.newParagraph");
      return;
    }
    if (e.key === "Tab") {
      e.preventDefault();
      enqueue("text.insertTab");
      return;
    }
    if (mod && !e.altKey) {
      const key = e.key.toLowerCase();
      // Clipboard, undo/redo, formatting, select-all. Clipboard bridges to the
      // OS clipboard (our selection is an overlay, not a DOM selection, so the
      // browser's native copy/paste would act on nothing).
      const fmt: Record<string, string> = {
        b: "format.bold",
        i: "format.italic",
        u: "format.underline",
      };
      if (key === "c") {
        e.preventDefault();
        clipboardCopy(false);
      } else if (key === "x") {
        e.preventDefault();
        clipboardCopy(true);
      } else if (key === "v") {
        e.preventDefault();
        clipboardPaste();
      } else if (key === "z") {
        e.preventDefault();
        enqueue(e.shiftKey ? "edit.redo" : "edit.undo");
      } else if (key === "y") {
        e.preventDefault();
        enqueue("edit.redo");
      } else if (key === "f") {
        e.preventDefault();
        onOpenFind("find");
      } else if (key === "h") {
        e.preventDefault();
        onOpenFind("replace");
      } else if (fmt[key]) {
        e.preventDefault();
        enqueue(fmt[key]);
      } else if (key === "a") {
        e.preventDefault();
        enqueue("select.all");
      }
      // Any other mod combo (devtools, reload…) passes through to the browser.
      return;
    }
    // A printable character — coalesced into a pending insert when typing fast.
    if (e.key.length === 1 && !mod) {
      e.preventDefault();
      typeText(e.key);
    }
  }

  if (!info) return <div className="center muted">{t("Rendering…")}</div>;

  const caret = effSel?.caret ?? null;
  const rects = effSel?.rects ?? [];
  const selectedObject = objects.find((o) => objectKey(o) === selectedKey) ?? null;
  // What the selection box draws: the object's geometry, overridden live by an
  // in-progress drag's preview.
  const displayBox = selectedObject
    ? {
        page: selectedObject.page,
        rect: preview?.rect ?? selectedObject.rect,
        deg: preview?.deg ?? selectedObject.spin.deg,
        dragging: preview != null,
      }
    : null;

  return (
    <div
      className="canvas"
      ref={rootRef}
      tabIndex={0}
      role="textbox"
      aria-multiline="true"
      aria-label={t("Document canvas")}
      onKeyDown={onKeyDown}
      onPointerDown={onPointerDown}
      onPointerMove={onPointerMove}
      onPointerUp={onPointerUp}
      onContextMenu={onContextMenu}
    >
      {inspect && <DocA11yText blocks={inspect.blocks} />}
      {pageWidthPt && <Ruler widthPt={pageWidthPt} zoom={zoom} />}
      {Array.from({ length: info.count }, (_, i) => (
        <PagePaper
          key={i}
          id={id}
          page={i}
          count={info.count}
          imageKey={
            (i === caretPage ? info.keys[i] : deferredKeys[i] ?? info.keys[i]) ?? version
          }
          zoom={zoom}
          widthPt={info.sizes[i]?.w ?? 612}
          heightPt={info.sizes[i]?.h ?? 792}
          active={activePages.has(i) || i === caretPage}
          registerEl={registerPageEl}
          caret={caret && caret.page === i ? caret : null}
          rects={rects.filter((r) => r.page === i)}
          objectBox={displayBox && displayBox.page === i ? displayBox : null}
          onObjectPointerDown={startObjectDrag}
          onMeasure={i === 0 ? setPageWidthPt : undefined}
          localRender={localReady && (activePages.has(i) || i === caretPage)}
          localCanvasRef={setLocalCanvas}
        />
      ))}
      {menu && (
        <ContextMenu
          x={menu.x}
          y={menu.y}
          hasSelection={effSel?.collapsed === false}
          inTable={(effSel?.focus?.path?.length ?? 0) >= 4}
          disabledCommands={disabledCommands}
          onClose={() => setMenu(null)}
          onCut={() => clipboardCopy(true)}
          onCopy={() => clipboardCopy(false)}
          onPaste={() => clipboardPaste()}
          onCommand={(cmd) => enqueue(cmd)}
        />
      )}
    </div>
  );
}

// Right-click menu over the canvas: clipboard and the common formatting toggles.
function ContextMenu({
  x,
  y,
  hasSelection,
  inTable,
  disabledCommands,
  onClose,
  onCut,
  onCopy,
  onPaste,
  onCommand,
}: {
  x: number;
  y: number;
  hasSelection: boolean;
  /** The caret/selection is inside a table cell (a cell path is ≥ 4 deep), so
   *  the table operations apply. */
  inTable: boolean;
  /** Commands the engine reports disabled for the current state, to grey the
   *  ones that need a particular selection (e.g. Merge needs several cells). */
  disabledCommands: Set<string>;
  onClose: () => void;
  onCut: () => void;
  onCopy: () => void;
  onPaste: () => void;
  onCommand: (cmd: string) => void;
}) {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);

  const run = (fn: () => void) => () => {
    fn();
    onClose();
  };

  const item = (label: string, icon: string, fn: () => void, disabled = false) => (
    <ToolbarButton className="ctx-item" icon={<Icon name={icon} />} disabled={disabled} onClick={run(fn)}>
      {label}
    </ToolbarButton>
  );

  return (
    <>
      <div className="ctx-overlay" onPointerDown={onClose} onContextMenu={(e) => { e.preventDefault(); onClose(); }} />
      <div className="ctx-menu" style={{ left: x, top: y }} role="menu">
        {item("Cut", "cut", onCut, !hasSelection)}
        {item("Copy", "copy", onCopy, !hasSelection)}
        {item("Paste", "paste", onPaste)}
        <div className="ctx-sep" />
        {item("Bold", "bold", () => onCommand("format.bold"))}
        {item("Italic", "italic", () => onCommand("format.italic"))}
        {item("Underline", "underline", () => onCommand("format.underline"))}
        {inTable && (
          <>
            <div className="ctx-sep" />
            <div className="ctx-head">{t("Table")}</div>
            {item("Insert Row Above", "insertAbove", () => onCommand("table.insertRowAbove"))}
            {item("Insert Row Below", "insertBelow", () => onCommand("table.insertRowBelow"))}
            {item("Insert Column Left", "insertLeft", () => onCommand("table.insertColumnLeft"))}
            {item("Insert Column Right", "insertRight", () => onCommand("table.insertColumnRight"))}
            <div className="ctx-sep" />
            {item(
              "Merge Cells",
              "merge",
              () => onCommand("table.merge"),
              disabledCommands.has("table.merge"),
            )}
            {item(
              "Split Cell",
              "splitCells",
              () => onCommand("table.split"),
              disabledCommands.has("table.split"),
            )}
            <div className="ctx-sep" />
            {item("Delete Row", "deleteRows", () => onCommand("table.deleteRow"))}
            {item("Delete Column", "deleteColumns", () => onCommand("table.deleteColumn"))}
            {item("Delete Table", "deleteTable", () => onCommand("table.deleteTable"))}
          </>
        )}
        <div className="ctx-sep" />
        {item("Select all", "selectAll", () => onCommand("select.all"))}
      </div>
    </>
  );
}

// A horizontal ruler above the page, like WordCraft's. Inch marks across the
// page width, with the (assumed 1-inch) margins shaded. Decorative for now —
// dragging margins/indents is a later step; the engine's page.body rect would
// give the exact margins.
const RULER_MARGIN_PT = 72; // 1 inch
// The accessible-text layer: a visually-hidden but screen-reader-/agent-/
// find-visible mirror of the document's content, from `document.inspect`. The
// rendered PNG pages are the visual; this gives real, structured text so the
// document isn't an opaque image (the same decoupling WordCraft uses: an opaque
// canvas plus a separate structured tree). Headings map to heading levels by
// style; other paragraphs and list items to <p>; tables to <table>.
function a11yHeadingLevel(style?: string): 1 | 2 | 3 | 4 | null {
  switch (style) {
    case "Title":
      return 1;
    case "Heading 1":
      return 2;
    case "Heading 2":
      return 3;
    case "Heading 3":
      return 4;
    default:
      return null;
  }
}

function DocA11yText({ blocks }: { blocks: InspectBlock[] }) {
  return (
    <div className="doc-a11y" role="document" aria-label={t("Document text")}>
      {blocks.map((b, i) => {
        if (b.type === "table") {
          return (
            <table key={i}>
              <tbody>
                {(b.cells ?? []).map((row, r) => (
                  <tr key={r}>
                    {row.map((cell, c) => (
                      <td key={c}>{cell}</td>
                    ))}
                  </tr>
                ))}
              </tbody>
            </table>
          );
        }
        const text = b.text ?? "";
        const level = a11yHeadingLevel(b.style);
        if (level) {
          const H = `h${level}` as "h1" | "h2" | "h3" | "h4";
          return <H key={i}>{text}</H>;
        }
        return <p key={i}>{text}</p>;
      })}
    </div>
  );
}

function Ruler({ widthPt, zoom }: { widthPt: number; zoom: number }) {
  const inches = Math.ceil(widthPt / 72);
  const marks = [];
  for (let i = 0; i <= inches; i++) {
    const leftPt = RULER_MARGIN_PT + i * 72; // number origin at the left margin
    if (leftPt > widthPt) break;
    marks.push(
      <span key={i} className="ruler-num" style={{ left: leftPt * zoom }}>
        {i === 0 ? "" : i}
      </span>,
    );
  }
  return (
    <div className="ruler" style={{ width: widthPt * zoom }} aria-hidden>
      <div className="ruler-margin" style={{ left: 0, width: RULER_MARGIN_PT * zoom }} />
      <div
        className="ruler-margin"
        style={{ left: (widthPt - RULER_MARGIN_PT) * zoom, width: RULER_MARGIN_PT * zoom }}
      />
      {marks}
    </div>
  );
}

// One rendered page plus its caret/selection overlay. The page box is sized to
// the image's natural size ÷ render scale, so it measures in layout points and
// the overlay (also in points) lines up without further conversion. Pointer
// handling lives on the parent canvas; `data-page` lets it map a cursor to this
// page via `elementFromPoint`.
function PagePaper({
  id,
  page,
  count,
  imageKey,
  zoom,
  widthPt,
  heightPt,
  active,
  registerEl,
  caret,
  rects,
  objectBox,
  onObjectPointerDown,
  onMeasure,
  localRender,
  localCanvasRef,
}: {
  id: string;
  page: number;
  count: number;
  imageKey: string | number;
  zoom: number;
  widthPt: number;
  heightPt: number;
  active: boolean;
  registerEl: (page: number, el: HTMLElement | null) => void;
  caret: CaretRect | null;
  rects: SelRect[];
  objectBox: { rect: RectPt; deg: number; dragging: boolean } | null;
  onObjectPointerDown: (e: React.PointerEvent, mode: "move" | "resize" | "rotate", handle: ResizeHandle | null) => void;
  onMeasure?: (widthPt: number) => void;
  /** When true, this page is drawn from the client engine into a <canvas> instead
   *  of fetching the server image (every on-screen page under client-side
   *  rendering). */
  localRender?: boolean;
  /** Receives this page's <canvas> element (with its page index) so the parent can
   *  register it and draw into it. */
  localCanvasRef?: (page: number, el: HTMLCanvasElement | null) => void;
}) {
  // Double-buffer the page raster: `shownSrc` is the last fully-decoded image,
  // kept on screen while the new image loads underneath it, so an edit never
  // blanks or flashes the page (the server renders each page to PNG in ~170ms;
  // without this the page goes white for that long on every change). The URL is
  // keyed on the page's content fingerprint (`imageKey`), so it changes — and the
  // page refetches — only when this page's content actually changed.
  const scale = pageScale(zoom);
  const src = api.pageUrl(id, page, imageKey, scale);
  const [shownSrc, setShownSrc] = useState(src);

  // Size from the server's layout dimensions, so an off-screen page is a
  // correctly-sized blank before (or without) its image ever loading — this is
  // what lets us render only the pages in view.
  const ref = useCallback(
    (el: HTMLElement | null) => registerEl(page, el),
    [registerEl, page],
  );

  // Canvas path: hand the element to the parent to draw into, and report this
  // page's width once (the ruler needs it; the image path gets it from onLoad).
  const canvasRef = useCallback(
    (el: HTMLCanvasElement | null) => {
      localCanvasRef?.(page, el);
      if (el) onMeasure?.(widthPt);
    },
    [localCanvasRef, onMeasure, widthPt, page],
  );

  return (
    <div
      className="paper"
      data-page={page}
      ref={ref}
      style={{ width: widthPt * zoom, height: heightPt * zoom }}
    >
      {!active ? null : localRender ? (
        <canvas className="paper-img" ref={canvasRef} aria-hidden />
      ) : (
        <>
          {shownSrc !== src && (
            <img className="paper-img" src={shownSrc} alt="" aria-hidden draggable={false} />
          )}
          <img
            className="paper-img"
            src={src}
            alt={`Page ${page + 1} of ${count}`}
            draggable={false}
            style={shownSrc !== src ? { position: "absolute", inset: 0 } : undefined}
            onLoad={(e) => {
              onMeasure?.(e.currentTarget.naturalWidth / scale);
              setShownSrc(src);
            }}
          />
        </>
      )}
      {active &&
        rects.map((r, k) => (
        <div
          key={k}
          className="sel-rect"
          style={{ left: r.x * zoom, top: r.y * zoom, width: r.w * zoom, height: r.h * zoom }}
        />
      ))}
      {active && caret && (
        <div
          className="caret"
          style={{
            left: caret.x * zoom,
            top: caret.top * zoom,
            width: Math.max(caret.width * zoom, 1.5),
            height: caret.height * zoom,
          }}
        />
      )}
      {active && objectBox && (
        <div
          className={`object-box${objectBox.dragging ? " dragging" : ""}`}
          style={{
            left: objectBox.rect.x * zoom,
            top: objectBox.rect.y * zoom,
            width: objectBox.rect.w * zoom,
            height: objectBox.rect.h * zoom,
            transform: objectBox.deg ? `rotate(${objectBox.deg}deg)` : undefined,
          }}
          aria-hidden
          onPointerDown={(e) => onObjectPointerDown(e, "move", null)}
        >
          {(["nw", "n", "ne", "e", "se", "s", "sw", "w"] as ResizeHandle[]).map((h) => (
            <div
              key={h}
              className={`obj-handle obj-handle-${h}`}
              onPointerDown={(e) => onObjectPointerDown(e, "resize", h)}
            />
          ))}
          <div
            className="obj-rotate"
            onPointerDown={(e) => onObjectPointerDown(e, "rotate", null)}
          />
        </div>
      )}
    </div>
  );
}
