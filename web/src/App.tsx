// word0 web — a minimal, honest editing shell over the word0 API.
//
// Scope (deliberate): this is NOT a WYSIWYG canvas. WordCraft's layout/render
// isn't exposed over HTTP yet, so the document is shown as plain text (via the
// `document.get_text` command) and edited through the command catalog. It proves
// the full loop end to end — session auth, per-tenant document list, upload,
// read, command-driven edits with the optimistic-concurrency guard — which is
// what the React slice set out to establish. A rendered editing surface is a
// later slice, once the engine exposes layout/render endpoints.

import { useCallback, useEffect, useRef, useState } from "react";
import {
  api,
  ApiError,
  type AuthResponse,
  type DocumentSummary,
  type EngineCommand,
  type PageInfo,
  type SessionState,
} from "./api";
import { Ribbon } from "./Ribbon";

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

  if (checking) return <div className="center muted">Loading…</div>;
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
      setError(err instanceof ApiError ? err.message : "Something went wrong");
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="center">
      <form className="card auth" onSubmit={submit}>
        <h1>word0</h1>
        <div className="tabs">
          <button type="button" className={mode === "login" ? "on" : ""} onClick={() => setMode("login")}>
            Log in
          </button>
          <button type="button" className={mode === "signup" ? "on" : ""} onClick={() => setMode("signup")}>
            Sign up
          </button>
        </div>
        {mode === "signup" && (
          <>
            <label>
              Your name
              <input value={displayName} onChange={(e) => setDisplayName(e.target.value)} required />
            </label>
            <label>
              Organization
              <input value={orgName} onChange={(e) => setOrgName(e.target.value)} required />
            </label>
          </>
        )}
        <label>
          Email
          <input type="email" value={email} onChange={(e) => setEmail(e.target.value)} required />
        </label>
        <label>
          Password
          <input
            type="password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            required
            minLength={8}
          />
        </label>
        {error && <p className="error">{error}</p>}
        <button type="submit" className="primary" disabled={busy}>
          {busy ? "…" : mode === "signup" ? "Create account" : "Log in"}
        </button>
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
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      setDocs(await api.listDocuments());
    } catch (err) {
      setError(err instanceof ApiError ? err.message : "Failed to load documents");
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  async function logout() {
    await api.logout().catch(() => {});
    onLogout();
  }

  return (
    <div className="shell">
      <aside className="sidebar">
        <header className="side-head">
          <strong>Documents</strong>
          <button className="link" onClick={logout}>
            Log out
          </button>
        </header>
        <Uploader
          onCreated={async (id) => {
            await refresh();
            setSelected(id);
          }}
          onError={setError}
        />
        {error && <p className="error">{error}</p>}
        <ul className="doc-list">
          {docs.map((d) => (
            <li
              key={d.id}
              className={d.id === selected ? "on" : ""}
              onClick={() => setSelected(d.id)}
            >
              <span className="title">{d.title || "Untitled"}</span>
              <span className="meta">
                {d.word_count} words · v{d.version}
              </span>
            </li>
          ))}
          {docs.length === 0 && <li className="muted empty">No documents yet — upload a .docx.</li>}
        </ul>
        <footer className="tenant muted">tenant {user.tenant_id.slice(0, 8)}…</footer>
      </aside>
      <main className="main">
        {selected ? (
          <DocumentView key={selected} id={selected} onChanged={refresh} />
        ) : (
          <div className="center muted">Select or upload a document.</div>
        )}
      </main>
    </div>
  );
}

function Uploader({
  onCreated,
  onError,
}: {
  onCreated: (id: string) => void;
  onError: (msg: string) => void;
}) {
  const [busy, setBusy] = useState(false);
  return (
    <label className={`upload ${busy ? "busy" : ""}`}>
      {busy ? "Uploading…" : "+ Upload .docx"}
      <input
        type="file"
        accept=".docx"
        hidden
        disabled={busy}
        onChange={async (e) => {
          const file = e.target.files?.[0];
          if (!file) return;
          setBusy(true);
          try {
            const created = await api.createDocument(file, file.name.replace(/\.docx$/i, ""));
            onCreated(created.id);
          } catch (err) {
            onError(err instanceof ApiError ? err.message : "Upload failed");
          } finally {
            setBusy(false);
            e.target.value = "";
          }
        }}
      />
    </label>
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

function DocumentView({ id, onChanged }: { id: string; onChanged: () => void }) {
  const [doc, setDoc] = useState<SessionState | null>(null);
  const [commands, setCommands] = useState<EngineCommand[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [insert, setInsert] = useState("");
  const [busy, setBusy] = useState(false);
  const [view, setView] = useState<"pages" | "text" | "pdf">("pages");
  // Guards against a stale async open landing after the user switched docs.
  const liveId = useRef(id);

  useEffect(() => {
    liveId.current = id;
    let cancelled = false;
    setError(null);
    setDoc(null);
    (async () => {
      try {
        const state = await api.openSession(id);
        if (cancelled) return;
        setDoc(state);
        const cmds = await api.engineCommands(id);
        if (!cancelled) setCommands(cmds);
      } catch (err) {
        if (!cancelled) {
          setError(err instanceof ApiError ? err.message : "Failed to open document");
        }
      }
    })();
    return () => {
      cancelled = true;
      // Best-effort: release the server-side session (last write already saved).
      void api.closeSession(id).catch(() => {});
    };
  }, [id]);

  // Run one engine command against the live session, folding the returned state
  // back in. A lost optimistic-concurrency race (409) reopens the session.
  const run = useCallback(
    async (command: string, params: unknown, label: string) => {
      if (!doc) return;
      setBusy(true);
      setNotice(null);
      setError(null);
      try {
        const state = await api.runEngine(id, command, params, doc.version);
        setDoc(state);
        setNotice(`${label} — v${state.version}.`);
        onChanged();
      } catch (err) {
        if (err instanceof ApiError && err.isConflict) {
          setError("Another edit landed first. Reopening at the latest version — try again.");
          try {
            setDoc(await api.openSession(id));
          } catch {
            /* surfaced below on next action */
          }
        } else {
          setError(err instanceof ApiError ? err.message : "Command failed");
        }
      } finally {
        setBusy(false);
      }
    },
    [doc, id, onChanged],
  );

  async function insertText(e: React.FormEvent) {
    e.preventDefault();
    if (!insert.trim()) return;
    const text = insert;
    setInsert("");
    await run("text.insert", { text }, "Inserted at cursor");
  }

  if (error && !doc) return <div className="center error">{error}</div>;
  if (!doc) return <div className="center muted">Opening…</div>;

  return (
    <div className="doc">
      <Ribbon
        commands={commands}
        busy={busy}
        onRun={(cmd, params) => run(cmd.id, params, cmd.label)}
      />
      <header className="doc-head">
        <div className="counts muted">
          {doc.paragraphs} paragraphs · {doc.words} words · <strong>v{doc.version}</strong>
        </div>
        <div className="view-toggle">
          <button className={view === "pages" ? "on" : ""} onClick={() => setView("pages")}>
            Pages
          </button>
          <button className={view === "text" ? "on" : ""} onClick={() => setView("text")}>
            Text
          </button>
          <button className={view === "pdf" ? "on" : ""} onClick={() => setView("pdf")}>
            PDF
          </button>
        </div>
      </header>
      {view === "pages" ? (
        <PageCanvas id={id} version={doc.version} />
      ) : view === "text" ? (
        <pre className="doc-text">{doc.text || "(empty document)"}</pre>
      ) : (
        <iframe
          className="doc-pdf"
          title="Rendered document"
          src={api.pdfUrl(id, doc.version)}
        />
      )}
      <form className="composer" onSubmit={insertText}>
        <input
          placeholder="Type to insert at the cursor…"
          value={insert}
          onChange={(e) => setInsert(e.target.value)}
        />
        <button type="submit" className="primary" disabled={busy || !insert.trim()}>
          {busy ? "…" : "Insert"}
        </button>
      </form>
      {notice && <p className="notice">{notice}</p>}
      {error && <p className="error">{error}</p>}
    </div>
  );
}

// ---------------------------------------------------------------------------
// Rendered page canvas — WordCraft's layout + renderer, one PNG per page
// ---------------------------------------------------------------------------
//
// Re-fetches the page count whenever the version changes (an edit may add or
// remove pages), and renders each page as an image cache-busted by the version
// so a format shows up immediately. Rendered at 2× for crisp text on HiDPI
// displays; CSS scales each page down to the column width.

function PageCanvas({ id, version }: { id: string; version: number }) {
  const [info, setInfo] = useState<PageInfo | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    setError(null);
    api
      .pageInfo(id)
      .then((i) => {
        if (!cancelled) setInfo(i);
      })
      .catch((e) => {
        if (!cancelled) setError(e instanceof ApiError ? e.message : "Failed to render pages");
      });
    return () => {
      cancelled = true;
    };
  }, [id, version]);

  if (error) return <div className="center error">{error}</div>;
  if (!info) return <div className="center muted">Rendering…</div>;

  return (
    <div className="pages">
      {Array.from({ length: info.count }, (_, i) => (
        <img
          key={i}
          className="page-img"
          src={api.pageUrl(id, i, version, 2)}
          alt={`Page ${i + 1} of ${info.count}`}
          loading="lazy"
        />
      ))}
    </div>
  );
}
