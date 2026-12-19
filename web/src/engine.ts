//! Client-side engine: WordCraft's layout + rasteriser running in the browser via
//! WASM, so the active page re-lays-out and renders locally on each keystroke with
//! no server round-trip. The server stays the source of truth (it runs the same
//! commands for persistence, export and accessibility); this is an instant mirror.
//!
//! Loaded lazily and once: `initEngine()` is safe to call repeatedly. If the wasm
//! fails to load, callers fall back to server-rendered page images.

import init, { Editor, type PageImage } from "./wasm/word0_wasm.js";
import wasmUrl from "./wasm/word0_wasm_bg.wasm?url";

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
  canvas.width = img.width;
  canvas.height = img.height;
  const data = new ImageData(new Uint8ClampedArray(img.pixels), img.width, img.height);
  ctx.putImageData(data, 0, 0);
}
