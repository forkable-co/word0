// Thin typed fetch wrapper over the word0 API. Types come from the generated
// OpenAPI client (`src/api/schema.ts`, produced by `pnpm gen-api` from the
// backend's `openapi.json`), so the contract is machine-checked against the Rust
// handlers rather than hand-restated here.
//
// Auth is session-cookie based; every call sends `credentials: "include"` so the
// cookie set by signup/login flows back. In dev the Vite proxy keeps `/v1`
// same-origin (see vite.config.ts), so this works without CORS.

import type { components } from "./api/schema";

export type AuthResponse = components["schemas"]["AuthResponse"];
export type SignupReq = components["schemas"]["SignupReq"];
export type LoginReq = components["schemas"]["LoginReq"];
export type DocumentSummary = components["schemas"]["DocumentSummary"];
export type CreatedDocument = components["schemas"]["CreatedDocument"];
export type CommandMeta = components["schemas"]["CommandMetaDoc"];
export type CommandResult = components["schemas"]["CommandResult"];
export type PageInfo = components["schemas"]["PageInfo"];
export type CompareReq = components["schemas"]["CompareReq"];
export type CompareResult = components["schemas"]["CompareResult"];
export type CompareMode = components["schemas"]["CompareMode"];

/** Compare/Combine options shared by the pick-a-document and upload paths. */
export type CompareOptions = {
  mode?: CompareMode;
  title?: string;
  author?: string;
  caseChanges?: boolean;
  whiteSpace?: boolean;
  formatting?: boolean;
  level?: "word" | "character";
};

/** A document position: story, paragraph path, and character offset. Opaque to
 *  the client — read from the server and passed straight back. */
export type Pos = { story: unknown; path: number[]; off: number };

/** The caret rectangle in layout points (the same space as the `/pages`
 *  rasters, before the client's render scale is applied). */
export type CaretRect = { page: number; x: number; top: number; height: number; width: number };

/** One selection-highlight rectangle, tagged with its page, in layout points. */
export type SelRect = { page: number; x: number; y: number; w: number; h: number };

/** Caret/selection geometry for the live session, driving the canvas overlay. */
export type SelectionGeom = {
  anchor: Pos;
  focus: Pos;
  collapsed: boolean;
  caret: CaretRect | null;
  rects: SelRect[];
};

/** State of a live editing session, as returned by `session/open` and
 *  `session/run`. These endpoints return an untyped JSON body on the server
 *  (`Json<Value>`), so the shape is declared here rather than generated. */
/** Active character formatting at the caret/selection (the engine's
 *  `format.state`), for the formatting toolbar. A boolean is `true` only when the
 *  whole selection has that mark; `font`/`size`/`color` are the common value or
 *  null when mixed. Other engine fields are passed through untyped. */
export type FormatState = {
  bold?: boolean;
  italic?: boolean;
  underline?: boolean;
  strike?: boolean;
  superscript?: boolean;
  subscript?: boolean;
  font?: string | null;
  size?: number | null;
  color?: string | null;
  styleName?: string | null;
  /** The family the text is actually drawn in when `font` isn't installed (the
   *  engine's substitute); null/absent when the requested font is available. */
  fontShownAs?: string | null;
  [k: string]: unknown;
};

/** One tab stop: position in points from the text column's left edge, with an
 *  alignment and an optional leader. Matches the engine's `para.tabs` vocabulary. */
export type TabStop = {
  pos: number;
  align: "left" | "center" | "right" | "decimal" | "bar";
  leader: "none" | "dot" | "hyphen" | "underscore" | "middleDot";
};

/** Paragraph-level formatting at the caret, resolved through the style chain
 *  (the engine's effective props, not just directly-set ones): what the Paragraph
 *  dialog pre-fills from and the ribbon's alignment/list buttons reflect. `null`
 *  when the focus has no paragraph. `lineSpacing` carries the rule so the UI can
 *  tell a multiple (1.0, 1.5, 2.0…) from an at-least/exact point value. */
export type ParagraphState = {
  style: string;
  styleName: string;
  align: "left" | "center" | "right" | "justify" | "distribute";
  lineSpacing: { rule: "multiple" | "atLeast" | "exactly"; value: number };
  indentLeft: number;
  indentRight: number;
  indentFirst: number;
  spaceBefore: number;
  spaceAfter: number;
  contextualSpacing: boolean;
  outlineLevel: number | null;
  /** List membership when the paragraph is a list item, else null. */
  list: { num: number; level: number } | null;
  /** Line-and-page-break flags (resolved), for the Paragraph dialog. */
  keepNext: boolean;
  keepLines: boolean;
  pageBreakBefore: boolean;
  widowControl: boolean;
  /** The paragraph's direct tab stops (resolved), for the Tabs dialog. */
  tabs: TabStop[];
};

/** One of the document's styles (`document.styles`). `kind` separates paragraph
 *  from character/table/numbering styles; `quick` marks the Quick-Styles gallery
 *  members; `basedOn` is the parent style id, if any. */
export type StyleInfo = {
  id: string;
  name: string;
  kind: "paragraph" | "character" | "table" | "numbering";
  quick: boolean;
  basedOn: string | null;
  /** Built-in styles cannot be deleted. */
  builtin: boolean;
  /** The style applied to the next paragraph (Enter at the end), if set. */
  next: string | null;
};

/** One spelling/grammar issue (`document.proofing`), with its range, the flagged
 *  text, the engine's message, and up to a few suggested replacements. */
export type ProofingIssue = {
  start: Pos;
  end: Pos;
  text: string;
  kind: "spelling" | "grammar";
  message: string;
  suggestions: string[];
  lang: string;
};

/** One accessibility finding (`document.accessibility`). `select` is a range to
 *  jump to the issue; `action` is a one-click fix (an engine command). */
export type A11yIssue = {
  kind: "error" | "warning" | "tip";
  rule: string;
  issue: string;
  fix?: string;
  pos?: Pos;
  select?: { anchor: Pos; focus: Pos };
  action?: { label: string; command: string; params?: unknown };
};

/** The accessibility checker's report (`document.accessibility`). */
export type AccessibilityReport = { ok: boolean; issues: A11yIssue[] };

/** A laid-out drawing frame with page geometry (`document.objectLayout`), for
 *  in-canvas selection. `rect` is the unrotated frame in layout points (the same
 *  space as `SelectionGeom`); `spin.deg` turns it clockwise about the centre.
 *  `select` is the range to pass to `select.range` to select the object. */
export type ObjectBox = {
  page: number;
  rect: { x: number; y: number; w: number; h: number };
  spin: { deg: number; flipH: boolean; flipV: boolean };
  story: unknown;
  textBox: number | null;
  wrap: string;
  select: { anchor: Pos; focus: Pos };
};

/** One drawing (picture/shape/chart/text box/group) and its alt text
 *  (`document.objects`), for the Alt-Text pane. `select` is the range to pass to
 *  `select.range` before writing alt text with `object.altText`. */
export type DocObject = {
  /** Position in the list; the embedded-file endpoint addresses an object by it. */
  index: number;
  kind: string;
  description: string;
  title: string;
  decorative: boolean;
  floating: boolean;
  /** Save-name of the file this object carries, or null if it holds none. */
  embedded: string | null;
  select: { anchor: Pos; focus: Pos };
};

/** One tracked change (`document.changes`). `start`/`end` are opaque positions
 *  read from the server and passed back (e.g. to select the change). */
export type ChangeInfo = {
  kind: string;
  start: Pos;
  end: Pos;
  text: string;
  author: string | null;
  date: string | null;
  description?: string;
  move?: string;
};

/** The Reviewing pane's state: the tracked changes and the tracking/markup flags. */
export type ChangesState = {
  changes: ChangeInfo[];
  tracking: boolean;
  showMarkup: boolean;
};

/** Current section page setup (`document.pageSetup`), in points, for the Page
 *  Setup dialog pre-fill. */
export type PageSetupInfo = {
  marginTop: number;
  marginBottom: number;
  marginLeft: number;
  marginRight: number;
  gutter: number;
  pageWidth: number;
  pageHeight: number;
  landscape: boolean;
};

/** Document statistics (`document.wordCount`). */
export type WordCount = {
  pages: number;
  words: number;
  characters: number;
  charactersWithSpaces: number;
  paragraphs: number;
  lines: number;
};

export type SessionState = {
  version: number;
  text: string;
  paragraphs: number;
  words: number;
  /** Caret/selection geometry for the canvas overlay. */
  selection?: SelectionGeom;
  /** Active character formatting at the caret, for the toolbar. */
  format?: FormatState;
  /** Paragraph formatting at the caret (alignment, spacing, indents, list, style),
   *  for the Paragraph dialog pre-fill and the ribbon's active-state. */
  paragraph?: ParagraphState | null;
  /** Ids of commands the engine reports disabled in the current state (the
   *  disabled subset), so the ribbon can grey them out live. */
  commandsDisabled?: string[];
  /** The fonts the server draws in a substitute (its `missing_fonts`), each with the
   *  family shown. The client compares this with its own bundle-only substitutions to
   *  decide the parity gate: client-side rendering is safe only when the two match. */
  fontSubst?: FontSubst[];
  /** The command's own return value, present on `run`. */
  result?: unknown;
};

/** One font the engine draws in a substitute: the requested name and the families it
 *  is shown in (the primary substitute first, then fallback faces for missing chars). */
export type FontSubst = { font: string; shownAs: string[] };

/** One entry of the WordCraft engine's command catalog (`engine.commands`).
 *  `location` is a `Tab › Group › …` path (e.g. `"Home › Font"`) that the
 *  ribbon groups by; `mutates` marks a writing command. */
export type EngineCommand = {
  id: string;
  label: string;
  location: string;
  shortcut: string;
  params: string;
  mutates: boolean;
  /** Whether the command is runnable in the catalog's snapshot state. For live
   *  enablement the ribbon uses SessionState.commandsDisabled (tracks the
   *  current selection/caret); this reflects the state when the catalog was read. */
  enabled: boolean;
};

/** One block of the document's structured read-model (`document.inspect`). A
 *  paragraph carries its style and text (runs/props omitted here — the a11y layer
 *  needs reading order and headings, not formatting); a table carries its cells.
 *  The engine returns more fields; we type only what the read-model layer uses. */
export type InspectBlock = {
  index: number;
  type: "paragraph" | "table";
  /** Paragraph style name, e.g. "Title", "Heading 1", "Normal". */
  style?: string;
  /** Paragraph text (present when inspected with text). */
  text?: string;
  /** List membership, when the paragraph is a list item. */
  list?: { num: number; level: number };
  /** Table cells as rows of plain-text strings. */
  cells?: string[][];
};

/** The document's structured read-model: the engine's `document.inspect`, used
 *  for the accessible-text layer, agents and search (the PNG pages stay the
 *  visual). Only the fields the client reads are typed. */
export type DocumentInspect = {
  blocks: InspectBlock[];
  pages: number;
  words: number;
};

/** An API call that failed with a known HTTP status and the server's message. */
export class ApiError extends Error {
  constructor(
    readonly status: number,
    message: string,
  ) {
    super(message);
    this.name = "ApiError";
  }
  /** True when a write lost the optimistic-concurrency race (stale version). */
  get isConflict() {
    return this.status === 409;
  }
  /** True when the request's outcome is unknown: it timed out or the network
   *  failed before a response arrived. A write may or may not have been applied,
   *  so the caller must resync (reopen) — never replay the command, or it could
   *  apply twice. (Modelled as status 0.) */
  get isUnknownOutcome() {
    return this.status === 0;
  }
}

/** How long an API request waits before its outcome is treated as unknown. A
 *  hung request must not block the edit queue forever; when this fires the write
 *  may or may not have landed, so callers resync rather than replay. */
export const REQUEST_TIMEOUT_MS = 15000;

/** fetch with a timeout. A timeout or a pre-response network failure becomes an
 *  ApiError with `isUnknownOutcome` (status 0): the request was sent, so whether
 *  it took effect is unknown and it must not be blindly replayed. */
async function fetchWithTimeout(path: string, init: RequestInit): Promise<Response> {
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), REQUEST_TIMEOUT_MS);
  try {
    return await fetch(path, { ...init, signal: ctrl.signal });
  } catch (e) {
    if (e instanceof DOMException && e.name === "AbortError") {
      throw new ApiError(0, "The server didn't respond in time — your last change may or may not have been saved.");
    }
    // A network failure before any response: also an unknown outcome.
    throw new ApiError(0, e instanceof Error ? e.message : "Network error");
  } finally {
    clearTimeout(timer);
  }
}

async function parse<T>(r: Response): Promise<T> {
  const text = await r.text();
  const body = text ? JSON.parse(text) : null;
  if (!r.ok) {
    const msg =
      (body && typeof body === "object" && "error" in body && String(body.error)) ||
      `request failed (${r.status})`;
    throw new ApiError(r.status, msg);
  }
  return body as T;
}

async function json<T>(method: string, path: string, body?: unknown): Promise<T> {
  const r = await fetchWithTimeout(path, {
    method,
    credentials: "include",
    headers: body === undefined ? {} : { "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  return parse<T>(r);
}

export const api = {
  signup: (req: SignupReq) => json<AuthResponse>("POST", "/v1/auth/signup", req),
  login: (req: LoginReq) => json<AuthResponse>("POST", "/v1/auth/login", req),
  logout: () => json<{ ok: boolean }>("POST", "/v1/auth/logout"),
  me: () => json<AuthResponse>("GET", "/v1/auth/me"),

  listDocuments: () => json<DocumentSummary[]>("GET", "/v1/documents"),
  getDocument: (id: string) => json<DocumentSummary>("GET", `/v1/documents/${id}`),

  /** Write the document's current bytes back onto the file0 document it was
   *  opened from (edit in place over the content plane). Only valid for a
   *  document with a `file0_id`; file0 enforces `edit` on the target. */
  saveToSuite: (id: string) =>
    json<{ file0_id: string; format: string; bytes: number }>(
      "POST",
      `/v1/documents/${id}/save-to-suite`,
    ),

  /** Acquire/refresh the edit lock on the file0 document this one was opened from,
   *  so a second editor is turned away (409) while this session edits it in place.
   *  Heartbeated while the editor is open; released by `unlockSuite`. */
  lockSuite: (id: string) => json<void>("POST", `/v1/documents/${id}/lock`),
  /** Release the edit lock (idempotent). */
  unlockSuite: (id: string) => json<void>("DELETE", `/v1/documents/${id}/lock`),

  /** The stored document's raw .docx bytes — used to seed the client-side engine
   *  (and the open-format export). */
  async rawDoc(id: string): Promise<Uint8Array> {
    const r = await fetch(`/v1/documents/${id}/raw`, { credentials: "include" });
    if (!r.ok) throw new ApiError(r.status, `failed to load document bytes (${r.status})`);
    return new Uint8Array(await r.arrayBuffer());
  },

  /** Upload a document; the caller becomes its owner. The file's name is sent so
   *  the server can detect its format (docx, md, txt, rtf, odt, latex, html). */
  async createDocument(file: File, title?: string): Promise<CreatedDocument> {
    const r = await fetch("/v1/documents", {
      method: "POST",
      credentials: "include",
      headers: {
        "content-type": "application/octet-stream",
        "x-filename": file.name,
        ...(title ? { "x-title": title } : {}),
      },
      body: await file.arrayBuffer(),
    });
    return parse<CreatedDocument>(r);
  },

  /** Create a new document from a built-in template (WordCraft's File ▸ New —
   *  `file.new {template}`): "blank", "sample", "letter", "resume" or "report".
   *  The server generates it and stores it as docx; the caller becomes its owner. */
  async createFromTemplate(template: string, title?: string): Promise<CreatedDocument> {
    const r = await fetch("/v1/documents", {
      method: "POST",
      credentials: "include",
      headers: {
        "content-type": "application/octet-stream",
        "x-template": template,
        ...(title ? { "x-title": title } : {}),
      },
      body: new Uint8Array(),
    });
    return parse<CreatedDocument>(r);
  },

  /** Download the document in a given format (or its stored format when omitted).
   *  Returns the URL to navigate/anchor to; the browser handles the download. */
  downloadUrl(id: string, format?: string): string {
    return format
      ? `/v1/documents/${id}/download?format=${encodeURIComponent(format)}`
      : `/v1/documents/${id}/download`;
  },

  /** URL for the file an embedded object carries (`index` as listed by
   *  `documentObjects`). Navigate/anchor to it; the browser downloads the file. */
  embeddedUrl(id: string, index: number): string {
    return `/v1/documents/${id}/objects/${index}/embedded`;
  },

  /** Compare/Combine the document `id` (the original) against another stored
   *  document (`revisedId`), storing the tracked-changes result as a new
   *  document the caller owns. Word's "new third document". */
  compare: (id: string, revisedId: string, opts: CompareOptions = {}) =>
    json<CompareResult>("POST", `/v1/documents/${id}/compare`, {
      revised_id: revisedId,
      mode: opts.mode,
      title: opts.title,
      author: opts.author,
      case_changes: opts.caseChanges,
      white_space: opts.whiteSpace,
      formatting: opts.formatting,
      level: opts.level,
    }),

  /** Like `compare`, but the revised side is an uploaded `.docx` file (Word's
   *  "browse to a file"); options ride in the query string. */
  async compareUpload(
    id: string,
    file: File,
    opts: CompareOptions = {},
  ): Promise<CompareResult> {
    const q = new URLSearchParams();
    if (opts.mode) q.set("mode", opts.mode);
    if (opts.title) q.set("title", opts.title);
    if (opts.author) q.set("author", opts.author);
    if (opts.caseChanges !== undefined) q.set("case_changes", String(opts.caseChanges));
    if (opts.whiteSpace !== undefined) q.set("white_space", String(opts.whiteSpace));
    if (opts.formatting !== undefined) q.set("formatting", String(opts.formatting));
    if (opts.level) q.set("level", opts.level);
    const r = await fetch(`/v1/documents/${id}/compare/upload?${q}`, {
      method: "POST",
      credentials: "include",
      headers: { "content-type": "application/octet-stream" },
      body: await file.arrayBuffer(),
    });
    return parse<CompareResult>(r);
  },

  /** URL of the document rendered to PDF (same-origin; the cookie flows). The
   *  `v` param busts the browser cache when the document changes. */
  pdfUrl: (id: string, version: number) => `/v1/documents/${id}/pdf?v=${version}`,

  /** How many pages the document lays out to, plus the version they reflect. */
  pageInfo: (id: string) => json<PageInfo>("GET", `/v1/documents/${id}/pages`),

  /** The document's structured read-model (`document.inspect`): logical blocks,
   *  for the accessible-text layer, agents and search. View-gated. */
  inspect: (id: string) => json<DocumentInspect>("GET", `/v1/documents/${id}/inspect`),

  /** URL of one laid-out page rendered to PNG (0-based). `bust` cache-busts the
   *  browser cache: pass the page's content fingerprint (`PageInfo.keys[page]`)
   *  so the URL — and thus the fetch and server render — changes only when that
   *  page's content changes. `scale` is device pixels per layout point. */
  pageUrl: (id: string, page: number, bust: string | number, scale = 1.5) =>
    `/v1/documents/${id}/pages/${page}?v=${bust}&scale=${scale}`,

  listCommands: () => json<CommandMeta[]>("GET", "/v1/commands"),

  /**
   * Run one command against a document. For a writing command, pass
   * `expectedVersion` (the version last read) so a concurrent edit is rejected
   * with 409 rather than silently clobbered.
   */
  runCommand: (
    id: string,
    command: string,
    params: unknown = {},
    expectedVersion?: number,
  ) =>
    json<CommandResult>("POST", `/v1/documents/${id}/commands`, {
      command,
      params,
      ...(expectedVersion === undefined ? {} : { expected_version: expectedVersion }),
    }),

  // --- Live editing session ---------------------------------------------
  // A persistent per-document session: caret, selection and multi-step edits
  // compound across requests (unlike the stateless `runCommand` above). The
  // ribbon runs every edit through here so formatting applies to the live
  // selection. See `routes/live.rs`.

  /** Start (or rejoin) the live session; returns the current document state. */
  openSession: (id: string) =>
    json<SessionState>("POST", `/v1/documents/${id}/session/open`),

  /** Run a registered DocCtx command against the live session. Pass
   *  `expectedVersion` on a writing command for the optimistic-concurrency
   *  guard (a lost race rejects with 409 rather than clobbering). */
  runSession: (
    id: string,
    command: string,
    params: unknown = {},
    expectedVersion?: number,
  ) =>
    json<SessionState>("POST", `/v1/documents/${id}/session/run`, {
      command,
      params,
      ...(expectedVersion === undefined ? {} : { expected_version: expectedVersion }),
    }),

  /** Run one WordCraft engine command by id (the catalog behind the ribbon),
   *  bridged through the session's `engine.execute`. Treated as a write. */
  runEngine: (
    id: string,
    command: string,
    params: unknown = {},
    expectedVersion?: number,
  ) =>
    api.runSession(id, "engine.execute", { command, params }, expectedVersion),

  /** The WordCraft engine's full command catalog, read through the live
   *  session (`engine.commands` is non-writing, so no version bump). */
  async engineCommands(id: string): Promise<EngineCommand[]> {
    const res = await api.runSession(id, "engine.commands");
    return Array.isArray(res.result) ? (res.result as EngineCommand[]) : [];
  },

  /** The document's styles, for the Styles pane and Quick-Styles gallery. A
   *  non-writing read (`document.styles`); applying one is a separate write. */
  async styles(id: string): Promise<StyleInfo[]> {
    const res = await api.runSession(id, "document.styles");
    const list = (res.result as { styles?: unknown } | undefined)?.styles;
    return Array.isArray(list) ? (list as StyleInfo[]) : [];
  },

  /** Document statistics for the Word Count dialog. A non-writing read. */
  async wordCount(id: string): Promise<WordCount> {
    const res = await api.runSession(id, "document.wordCount");
    return (res.result ?? {}) as WordCount;
  },

  /** Current section margins/size/orientation, for the Page Setup dialog
   *  pre-fill. A non-writing read. */
  async pageSetup(id: string): Promise<PageSetupInfo> {
    const res = await api.runSession(id, "document.pageSetup");
    return (res.result ?? {}) as PageSetupInfo;
  },

  /** Spelling/grammar issues with suggestions, for the Proofing pane. A
   *  non-writing read; applying/ignoring is a separate write. */
  async proofing(id: string): Promise<ProofingIssue[]> {
    const res = await api.runSession(id, "document.proofing");
    const list = (res.result as { issues?: unknown } | undefined)?.issues;
    return Array.isArray(list) ? (list as ProofingIssue[]) : [];
  },

  /** Accessibility checker findings, for the Accessibility pane. A non-writing
   *  read (over the engine's `file.accessibility` analysis). */
  async accessibility(id: string): Promise<AccessibilityReport> {
    const res = await api.runSession(id, "document.accessibility");
    const r = (res.result ?? {}) as { ok?: unknown; issues?: unknown };
    return { ok: r.ok === true, issues: Array.isArray(r.issues) ? (r.issues as A11yIssue[]) : [] };
  },

  /** The document's drawings and their alt text, for the Alt-Text pane. A
   *  non-writing read; describing one is a separate write (`select.range` then
   *  `object.altText`). */
  async documentObjects(id: string): Promise<DocObject[]> {
    const res = await api.runSession(id, "document.objects");
    const list = (res.result as { objects?: unknown } | undefined)?.objects;
    return Array.isArray(list) ? (list as DocObject[]) : [];
  },

  /** Laid-out drawing frames with page geometry, for in-canvas selection. A
   *  non-writing read; selecting/moving is a separate write (`select.range`). */
  async objectLayout(id: string): Promise<ObjectBox[]> {
    const res = await api.runSession(id, "document.objectLayout");
    const list = (res.result as { objects?: unknown } | undefined)?.objects;
    return Array.isArray(list) ? (list as ObjectBox[]) : [];
  },

  /** Tracked changes plus the tracking/markup flags, for the Reviewing pane. A
   *  non-writing read; accepting/rejecting is a separate write. */
  async changes(id: string): Promise<ChangesState> {
    const res = await api.runSession(id, "document.changes");
    const r = (res.result ?? {}) as { changes?: unknown; tracking?: unknown; showMarkup?: unknown };
    return {
      changes: Array.isArray(r.changes) ? (r.changes as ChangeInfo[]) : [],
      tracking: r.tracking === true,
      showMarkup: r.showMarkup === true,
    };
  },

  /** The available font families for the Font dialog and font picker, plus the subset
   *  that render identically in the client's bundle-only engine (`renderable`), so the
   *  picker can surface those first. A non-writing read (`document.fonts`), so it needs
   *  no edit and bumps no version — unlike routing `font.list` through the write-gated
   *  engine bridge. */
  async fontCatalog(id: string): Promise<{ families: string[]; renderable: string[] }> {
    const res = await api.runSession(id, "document.fonts");
    const result = res.result as { families?: unknown; renderable?: unknown } | undefined;
    const strs = (v: unknown): string[] =>
      Array.isArray(v) ? (v.filter((f) => typeof f === "string") as string[]) : [];
    return { families: strs(result?.families), renderable: strs(result?.renderable) };
  },

  /** Drop the live session (its last write is already persisted). Idempotent. */
  closeSession: (id: string) =>
    json<{ ok: boolean }>("POST", `/v1/documents/${id}/session/close`),
};
