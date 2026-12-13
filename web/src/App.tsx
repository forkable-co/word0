// word0 web — a minimal, honest editing shell over the word0 API.
//
// Scope (deliberate): this is NOT a WYSIWYG canvas. WordCraft's layout/render
// isn't exposed over HTTP yet, so the document is shown as plain text (via the
// `document.get_text` command) and edited through the command catalog. It proves
// the full loop end to end — session auth, per-tenant document list, upload,
// read, command-driven edits with the optimistic-concurrency guard — which is
// what the React slice set out to establish. A rendered editing surface is a
// later slice, once the engine exposes layout/render endpoints.

import { useCallback, useEffect, useState } from "react";
import {
  api,
  ApiError,
  type AuthResponse,
  type CommandMeta,
  type DocumentSummary,
} from "./api";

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
// Document view — plain-text read + command-driven edits
// ---------------------------------------------------------------------------

type DocState = { text: string; paragraphs: number; words: number; version: number };

function DocumentView({ id, onChanged }: { id: string; onChanged: () => void }) {
  const [doc, setDoc] = useState<DocState | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [append, setAppend] = useState("");
  const [busy, setBusy] = useState(false);
  const [view, setView] = useState<"text" | "pdf">("text");

  const load = useCallback(async () => {
    setError(null);
    try {
      const res = await api.runCommand(id, "document.get_text");
      const r = res.result as unknown as { text: string; paragraphs: number; words: number };
      setDoc({ text: r.text, paragraphs: r.paragraphs, words: r.words, version: res.version });
    } catch (err) {
      setError(err instanceof ApiError ? err.message : "Failed to open document");
    }
  }, [id]);

  useEffect(() => {
    void load();
  }, [load]);

  async function appendParagraph(e: React.FormEvent) {
    e.preventDefault();
    if (!doc || !append.trim()) return;
    setBusy(true);
    setNotice(null);
    setError(null);
    try {
      const res = await api.runCommand(
        id,
        "document.append_paragraph",
        { text: append },
        doc.version, // optimistic-concurrency guard
      );
      setAppend("");
      setNotice(`Saved — now at v${res.version}.`);
      await load();
      onChanged();
    } catch (err) {
      if (err instanceof ApiError && err.isConflict) {
        setError("Someone else edited this document. Reloaded to the latest version — try again.");
        await load();
      } else {
        setError(err instanceof ApiError ? err.message : "Edit failed");
      }
    } finally {
      setBusy(false);
    }
  }

  if (error && !doc) return <div className="center error">{error}</div>;
  if (!doc) return <div className="center muted">Opening…</div>;

  return (
    <div className="doc">
      <header className="doc-head">
        <div className="counts muted">
          {doc.paragraphs} paragraphs · {doc.words} words · <strong>v{doc.version}</strong>
        </div>
        <div className="view-toggle">
          <button className={view === "text" ? "on" : ""} onClick={() => setView("text")}>
            Text
          </button>
          <button className={view === "pdf" ? "on" : ""} onClick={() => setView("pdf")}>
            Rendered
          </button>
        </div>
      </header>
      {view === "text" ? (
        <pre className="doc-text">{doc.text || "(empty document)"}</pre>
      ) : (
        <iframe
          className="doc-pdf"
          title="Rendered document"
          src={api.pdfUrl(id, doc.version)}
        />
      )}
      <form className="composer" onSubmit={appendParagraph}>
        <input
          placeholder="Append a paragraph…"
          value={append}
          onChange={(e) => setAppend(e.target.value)}
        />
        <button type="submit" className="primary" disabled={busy || !append.trim()}>
          {busy ? "…" : "Append"}
        </button>
      </form>
      {notice && <p className="notice">{notice}</p>}
      {error && <p className="error">{error}</p>}
      <CommandCatalog />
    </div>
  );
}

function CommandCatalog() {
  const [open, setOpen] = useState(false);
  const [cmds, setCmds] = useState<CommandMeta[] | null>(null);

  useEffect(() => {
    if (open && !cmds) api.listCommands().then(setCmds).catch(() => setCmds([]));
  }, [open, cmds]);

  return (
    <details className="catalog" onToggle={(e) => setOpen((e.target as HTMLDetailsElement).open)}>
      <summary>Command catalog{cmds ? ` (${cmds.length})` : ""}</summary>
      <ul>
        {cmds?.map((c) => (
          <li key={c.id}>
            <code>{c.id}</code>
            {c.writes && <span className="badge">writes</span>}
            <span className="muted"> — {c.summary}</span>
          </li>
        ))}
        {cmds === null && <li className="muted">Loading…</li>}
      </ul>
    </details>
  );
}
