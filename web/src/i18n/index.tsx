// React wiring for the i18n runtime: a provider that resolves the initial locale,
// lazy-loads its catalog chunk, and remounts the tree on change so every `t()`
// call re-evaluates. Components import `t`/`tc`/`tn` directly from here;
// `useLocale()` drives the language picker.
//
// Initial locale priority (first that resolves to an offered locale wins):
//   1. a local override the user picked on THIS device (localStorage), used
//      only when standalone — in the suite shell the preference below wins;
//   2. the suite-wide preference on the user's token (GET /v1/suite .locale) —
//      set once in the suite shell, honoured by every app;
//   3. the browser's language;
//   4. English.
//
// The picker is the shared `@0/i18n/react` LanguagePicker (one styled control
// across the suite); it writes only the local override. In the suite shell the
// gateway owns the account chrome and the language setting, so apps render their
// own picker only when standalone (not embedded).

import { createContext, useContext, useEffect, useState, type ReactNode } from "react";
import { LanguagePicker } from "@0/i18n/react";
import { LOCALES, activeLocale, loadLocale, t, type LocaleInfo } from "./runtime";

export { t, tc, tn, LOCALES, activeLocale } from "./runtime";
export type { LocaleInfo } from "./runtime";

const STORAGE_KEY = "word0.locale";

type Ctx = {
  locale: string;
  setLocale: (l: string) => void;
  locales: LocaleInfo[];
};
const LocaleCtx = createContext<Ctx>({
  locale: "en",
  setLocale: () => {},
  locales: [],
});

export function useLocale(): Ctx {
  return useContext(LocaleCtx);
}

/** Resolve a candidate code to an offered locale (exact, then base for a region), or null. */
function resolve(code: string | null | undefined): string | null {
  if (!code) return null;
  const c = code.toLowerCase();
  if (c === "en") return "en";
  const exact = LOCALES.find((l) => l.locale === c);
  if (exact) return exact.locale;
  const base = LOCALES.find((l) => c.startsWith(l.locale + "-") || c === l.locale);
  return base?.locale ?? null;
}

/** The user's suite-wide language preference from their token, or null. Best-effort. */
async function suitePreference(): Promise<string | null> {
  try {
    const res = await fetch("/v1/suite", { headers: { accept: "application/json" } });
    if (!res.ok) return null;
    const ctx = (await res.json()) as { locale?: string | null };
    return ctx.locale ?? null;
  } catch {
    return null;
  }
}

// True when running inside the suite shell's iframe. Cross-origin access to
// window.top throws, which itself means we're embedded.
const EMBEDDED = (() => {
  try {
    return window.self !== window.top;
  } catch {
    return true;
  }
})();

/** The initial locale, by the priority documented above. */
async function pickInitial(): Promise<string> {
  // A device-local override applies only when the app runs standalone. In the
  // suite shell (embedded) the suite-wide preference is authoritative, so a stale
  // standalone choice can't override what the user set in the shell.
  if (!EMBEDDED) {
    const override = resolve(localStorage.getItem(STORAGE_KEY));
    if (override) return override;
  }
  const pref = resolve(await suitePreference());
  if (pref) return pref;
  return resolve(navigator.language) ?? "en";
}

/** Language picker (shared, styled). Renders nothing when no non-English locale is offered. */
export function LocalePicker({ className }: { className?: string }) {
  const { locale, setLocale, locales } = useLocale();
  return (
    <LanguagePicker
      value={locale}
      onChange={setLocale}
      locales={locales}
      label={t("Language")}
      className={className}
    />
  );
}

export function LocaleProvider({ children }: { children: ReactNode }) {
  const [locale, setLocaleState] = useState(activeLocale());
  const [ready, setReady] = useState(false);

  function apply(next: string, persist: boolean) {
    void loadLocale(next).then(() => {
      if (persist) localStorage.setItem(STORAGE_KEY, next);
      setLocaleState(activeLocale());
      setReady(true);
    });
  }

  useEffect(() => {
    void pickInitial().then((l) => apply(l, false));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  if (!ready) return null; // brief: avoids a flash of English before the chunk loads

  return (
    <LocaleCtx.Provider value={{ locale, setLocale: (l) => apply(l, true), locales: LOCALES }}>
      {/* key remounts the tree on language change so all t() calls re-run */}
      <div key={locale} style={{ display: "contents" }}>
        {children}
      </div>
    </LocaleCtx.Provider>
  );
}
