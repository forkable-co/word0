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
  const r = await fetch(path, {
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

  /** Upload raw .docx bytes; the caller becomes the document's owner. */
  async createDocument(file: File, title?: string): Promise<CreatedDocument> {
    const r = await fetch("/v1/documents", {
      method: "POST",
      credentials: "include",
      headers: {
        "content-type": "application/octet-stream",
        ...(title ? { "x-title": title } : {}),
      },
      body: await file.arrayBuffer(),
    });
    return parse<CreatedDocument>(r);
  },

  /** URL of the document rendered to PDF (same-origin; the cookie flows). The
   *  `v` param busts the browser cache when the document changes. */
  pdfUrl: (id: string, version: number) => `/v1/documents/${id}/pdf?v=${version}`,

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
};
