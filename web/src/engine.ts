//! Client-side engine: WordCraft's layout + rasteriser running in the browser via
//! WASM, so the active page re-lays-out and renders locally on each keystroke with
//! no server round-trip. The server stays the source of truth (it runs the same
//! commands for persistence, export and accessibility); this is an instant mirror.
//!
//! Loaded lazily and once: `initEngine()` is safe to call repeatedly. If the wasm
//! fails to load, callers fall back to server-rendered page images.

import init, { Editor, type PageImage } from "./wasm/word0_wasm.js";
import wasmUrl from "./wasm/word0_wasm_bg.wasm?url";
import type { SelectionGeom, FontSubst } from "./api";

let ready: Promise<void> | null = null;

/** Download + instantiate the engine once (streaming compile). Resolves when the
 *  `Editor` API is usable; rejects if the wasm can't load. */
export function initEngine(): Promise<void> {
  if (!ready) {
    ready = init({ module_or_path: wasmUrl }).then(() => undefined);
  }
  return ready;
}

export { Editor };
export type { PageImage };

/** Draw a rendered page (straight RGBA from the engine) into a canvas, sizing it
 *  to the page. Straight (un-premultiplied) alpha is exactly what `ImageData`
 *  expects, so no conversion is needed. */
export function drawPage(canvas: HTMLCanvasElement, img: PageImage): void {
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  // Read the dimensions BEFORE `pixels`, which consumes (frees) the PageImage —
  // reading width/height afterwards would hit a freed pointer.
  const w = img.width;
  const h = img.height;
  const px = img.pixels;
  canvas.width = w;
  canvas.height = h;
  ctx.putImageData(new ImageData(new Uint8ClampedArray(px), w, h), 0, 0);
}

/** How many device pixels per layout point the active page renders at (matches the
 *  server page images' scale so switching between them is seamless). */
export const ACTIVE_SCALE = 2;

/**
 * The client-side engine for one document: applies every edit command locally (so
 * the active page updates with no server round-trip) and renders a page to a
 * canvas. It is the single interactive authority; the server runs the same command
 * stream for persistence/export/a11y, so the two never diverge. Edits reach it from
 * both the canvas (typing) and the ribbon (formatting) — they all call `apply`.
 *
 * If the wasm never loads, `ready` stays false and callers fall back to
 * server-rendered page images; nothing here throws into the edit path.
 */
export class ClientEngine {
  private editor: Editor | null = null;
  /** Bumped on every id load so a late async load can't clobber a newer one. */
  private token = 0;
  ready = false;
  /** Whether the loaded document is safe to render client-side: every font it uses
   *  resolves to the same face the server would pick (font-parity gate). When false,
   *  callers keep the server-rendered page images so nothing ever looks misaligned.
   *
   *  This is NOT decided by the client alone — it can't be: only the server knows which
   *  faces its host actually has. It is set by [`setServerSubst`] (and refreshed on each
   *  edit) by comparing the client's own bundle-only substitutions with the server's.
   *  False until the first server substitution set arrives, so a document server-renders
   *  until parity is confirmed. */
  covered = false;
  /** The server's last-known font-substitution set, normalised for comparison. Null
   *  until the first session state carries one. */
  private serverSubst: string | null = null;
  /** Set by the canvas: called after each applied edit so it can redraw. */
  onApplied: (() => void) | null = null;

  /** Load (or reload) the document from its raw .docx bytes. Safe to call again
   *  to re-seed after a server resync. Returns false if the engine is unavailable. */
  async load(bytes: Uint8Array): Promise<boolean> {
    const mine = ++this.token;
    try {
      await initEngine();
    } catch {
      return false;
    }
    if (mine !== this.token) return false; // a newer load started
    this.editor?.free();
    try {
      this.editor = Editor.fromDocx(bytes);
    } catch {
      this.editor = null;
      this.ready = false;
      this.covered = false;
      return false;
    }
    this.ready = true;
    this.recomputeCovered();
    this.onApplied?.();
    return true;
  }

  /** Apply one engine command (same id/params sent to the server). Returns true if
   *  it was applied locally; notifies the canvas to redraw. A failure here is
   *  non-fatal — the server render still arrives. */
  apply(command: string, params: unknown): boolean {
    if (!this.editor) return false;
    try {
      this.editor.execute(command, JSON.stringify(params ?? {}));
    } catch {
      return false;
    }
    // An edit can change which fonts are substituted (e.g. the user picks a new font).
    // Re-decide parity against the last-known server set: a font the client now
    // substitutes that the server didn't flips the doc to server-render at once, before
    // the server's own response arrives.
    this.recomputeCovered();
    this.onApplied?.();
    return true;
  }

  /** Render `page` into `canvas` locally. Returns false if unavailable/out of range. */
  renderInto(canvas: HTMLCanvasElement, page: number, scale = ACTIVE_SCALE): boolean {
    if (!this.editor) return false;
    // Never let a render error crash the app — fall back to the server image.
    try {
      const img = this.editor.renderPage(page, scale);
      if (!img) return false;
      drawPage(canvas, img);
      return true;
    } catch {
      return false;
    }
  }

  pageCount(): number {
    return this.editor?.pageCount() ?? 0;
  }

  /** The fonts this document asks for that the CLIENT (bundle-only) draws in a
   *  substitute, each with the family shown — the same shape the server reports in
   *  `fontSubst`. Empty if the engine is unavailable. */
  missingFonts(): FontSubst[] {
    if (!this.editor) return [];
    try {
      return JSON.parse(this.editor.missingFonts()) as FontSubst[];
    } catch {
      return [];
    }
  }

  /** Record the server's font-substitution set (session state `fontSubst`) and
   *  re-decide the parity gate against it. Call whenever a fresh session state
   *  arrives; pass undefined if the server didn't report one (keeps server-render). */
  setServerSubst(subst: FontSubst[] | undefined): void {
    this.serverSubst = subst === undefined ? null : normalizeSubst(subst);
    this.recomputeCovered();
  }

  /** `covered` = the engine is ready AND the client's substitutions exactly match the
   *  server's. Equal lists mean every font resolves to the same face on both sides;
   *  any difference (a system face the server has and the client lacks) means the two
   *  would diverge, so the document stays server-rendered. */
  private recomputeCovered(): void {
    this.covered =
      this.ready && this.serverSubst !== null && normalizeSubst(this.missingFonts()) === this.serverSubst;
  }

  /** The caret + selection geometry from the local engine, in layout points — the
   *  same shape and space as the server's `geometry()`. Lets the canvas draw the
   *  caret/selection overlay the instant an edit applies, with no server round-trip
   *  (the client engine is the single interactive authority; the server reconciles
   *  via persistence). Returns null if the engine is unavailable or the geometry
   *  can't be read, so callers fall back to the server's selection state. */
  geometry(): SelectionGeom | null {
    if (!this.editor) return null;
    try {
      return JSON.parse(this.editor.geometry()) as SelectionGeom;
    } catch {
      return null;
    }
  }

  /** Invalidate without freeing wasm (e.g. on id change before the next load). */
  reset(): void {
    this.token++;
    this.editor?.free();
    this.editor = null;
    this.ready = false;
    this.covered = false;
    this.serverSubst = null;
  }
}

/** Canonical string form of a substitution set, for order- and case-independent
 *  equality: each font keyed by its name and primary substitute face, lower-cased,
 *  sorted. The primary face (`shownAs[0]`) is what decides the visible letterforms;
 *  fallback faces for the odd missing glyph are ignored so a rare symbol doesn't force
 *  the whole document to server-render. */
function normalizeSubst(subst: FontSubst[]): string {
  const pairs = subst.map(
    (s) => [s.font.trim().toLowerCase(), (s.shownAs[0] ?? "").trim().toLowerCase()] as const,
  );
  pairs.sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : a[1] < b[1] ? -1 : a[1] > b[1] ? 1 : 0));
  return JSON.stringify(pairs);
}
