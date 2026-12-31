// word0 i18n runtime — a thin shell over the shared @0/i18n runtime (0-ui).
//
// Catalog DATA lives in the 0-i18n repo and is embedded at build time by
// scripts/i18n-build.mjs, which reads $ZERO_I18N_DIR and emits one code-split
// chunk per locale (raw common + app TSV). English is the default: keys ARE
// the English source, so English needs no catalog and a missing translation
// shows English. Call sites use the same t/tc/tn/loadLocale API.

import { I18n } from "@0/i18n";
import localesIndex from "./generated/locales.json";

export type LocaleInfo = { locale: string; name: string };
const ALL_LOCALES = localesIndex as LocaleInfo[];
// Install-time locale selection: a turnkey deployment can restrict which languages
// it offers. The server injects `window.__SUITE_LOCALES__` (from the SUITE_LOCALES
// env) with the locale codes this install enables; unset => every embedded locale is
// offered. English is always available (it is the key, not a catalog).
const INJECTED_INDEX = (globalThis as { __SUITE_LOCALES_INDEX__?: LocaleInfo[] }).__SUITE_LOCALES_INDEX__;
// Central serving injects the served index (already the enabled set); else the bundled one.
const INDEX: LocaleInfo[] = Array.isArray(INJECTED_INDEX) ? INJECTED_INDEX : ALL_LOCALES;
const ENABLED = (globalThis as { __SUITE_LOCALES__?: string[] }).__SUITE_LOCALES__;
export const LOCALES: LocaleInfo[] = Array.isArray(ENABLED)
  ? INDEX.filter((l) => ENABLED.includes(l.locale))
  : INDEX;

/** A generated chunk: the embedded (locale, commonTsv, appTsv) tuples for one locale (+ its base). */
type Chunk = { embedded: [string, string, string][] };

// Vite code-splits each generated locale into its own chunk, fetched on demand.
const loaders = import.meta.glob("./generated/catalogs/*.json") as Record<
  string,
  () => Promise<{ default: Chunk }>
>;

let active = "en";
let i18n = new I18n([], "en"); // English: empty catalogs → keys pass through, CLDR plurals still apply

export function activeLocale(): string {
  return active;
}

/** Load a locale's catalog chunk and make it active. Unknown locale → English. */
export async function loadLocale(locale: string): Promise<void> {
  if (locale === "en" || !LOCALES.some((l) => l.locale === locale)) {
    active = "en";
    i18n = new I18n([], "en");
    return;
  }
  // Embedded build: the chunk is a code-split bundle import. Central-serving
  // build: no bundled chunk — fetch it from the server's <base>/i18n volume
  // (BASE_URL is the SPA base). Either failure -> fall back to English.
  try {
    const loader = loaders[`./generated/catalogs/${locale}.json`];
    let chunk: Chunk;
    if (loader) {
      chunk = (await loader()).default;
    } else {
      const res = await fetch(`${import.meta.env.BASE_URL}i18n/${locale}.json`);
      if (!res.ok) throw new Error(`i18n fetch ${locale}: ${res.status}`);
      chunk = (await res.json()) as Chunk;
    }
    i18n = new I18n(chunk.embedded, locale);
    active = locale;
  } catch {
    active = "en";
    i18n = new I18n([], "en");
  }
}

type Vars = Record<string, string | number>;

/** Translate a plain string. The English source is the key. */
export function t(source: string, vars?: Vars): string {
  return i18n.t(source, vars);
}

/** Translate a string whose meaning is disambiguated by `context`. */
export function tc(context: string, source: string, vars?: Vars): string {
  return i18n.tc(context, source, vars);
}

/** Translate a count-selected string. `one`/`other` are the English forms. */
export function tn(one: string, other: string, n: number, vars?: Vars): string {
  return i18n.tn(`${one}|${other}`, n, vars);
}
