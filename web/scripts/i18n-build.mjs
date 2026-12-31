#!/usr/bin/env node
// Embed the shared 0-i18n catalogs into the SPA at build time.
//
// Catalog DATA lives in the 0-i18n repo (not here). This reads $ZERO_I18N_DIR
// (a 0-i18n checkout) and emits one code-split chunk per locale — the raw
// common + word0 TSV — plus a locales.json index. The @0/i18n runtime parses
// and looks them up. Validation is 0-i18n's CI; this only embeds.
//
//   ZERO_I18N_DIR=../0-i18n node scripts/i18n-build.mjs
//
// Unset (or no locales/): English-only build — emits an empty index and no
// chunks, and the app shows the English keys. A locale is embedded only if it
// has word0's own catalog (locales/<locale>/word0.tsv), so we never offer a
// language that has only shared strings. Region locales also embed their base.

import { readFileSync, writeFileSync, mkdirSync, readdirSync, existsSync, rmSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const WEB = join(dirname(fileURLToPath(import.meta.url)), "..");
const OUT_DIR = join(WEB, "src", "i18n", "generated");
const APP = "word0";
const CHECK = process.argv.includes("--check");

// $ZERO_I18N_DIR, else a sibling ../0-i18n checkout for convenience, else none.
function resolveDir() {
  if (process.env.ZERO_I18N_DIR) return process.env.ZERO_I18N_DIR;
  const sibling = join(WEB, "..", "..", "0-i18n");
  return existsSync(join(sibling, "locales")) ? sibling : null;
}

function read(path) {
  return existsSync(path) ? readFileSync(path, "utf8") : "";
}

/** The `@id\tlanguage.name\t<name>` value from either catalog, or the code. */
function languageName(common, app, locale) {
  for (const tsv of [app, common]) {
    for (const line of tsv.split("\n")) {
      const c = line.split("\t");
      if (c[0] === "@id" && c[1] === "language.name" && c[2]) return c[2];
    }
  }
  return locale;
}

/** (locale, commonTsv, appTsv) tuples for a locale, plus its base when regional. */
function embeddedFor(localesDir, locale) {
  const tuples = [];
  const add = (loc) => {
    const common = read(join(localesDir, loc, "common.tsv"));
    const app = read(join(localesDir, loc, `${APP}.tsv`));
    tuples.push([loc, common, app]);
  };
  add(locale);
  const dash = locale.lastIndexOf("-");
  if (dash > 0) {
    const last = locale.slice(dash + 1);
    const isRegion = /^[a-z]{2}$/.test(last) || /^[0-9]{3}$/.test(last);
    const base = locale.slice(0, dash);
    if (isRegion && existsSync(join(localesDir, base))) add(base);
  }
  return tuples;
}

function build() {
  const dir = resolveDir();
  const localesDir = dir && join(dir, "locales");
  if (process.env.I18N_STRICT === "1" && !(localesDir && existsSync(localesDir))) {
    console.error(
      "i18n-build: I18N_STRICT=1 but no 0-i18n source found. Point ZERO_I18N_DIR at a 0-i18n " +
        "checkout (release images clone it at .0-i18n-ref). A release build must embed catalogs, " +
        "not ship English-only.",
    );
    process.exit(1);
  }
  const index = [];
  const chunks = {}; // locale -> { embedded }

  if (localesDir && existsSync(localesDir)) {
    for (const entry of readdirSync(localesDir, { withFileTypes: true })) {
      if (!entry.isDirectory() || entry.name.startsWith(".")) continue;
      const locale = entry.name;
      // Offer a locale only if it has word0's own catalog.
      if (!existsSync(join(localesDir, locale, `${APP}.tsv`))) continue;
      const embedded = embeddedFor(localesDir, locale);
      const [, common, app] = embedded[0];
      index.push({ locale, name: languageName(common, app, locale) });
      chunks[locale] = { embedded };
    }
  }

  if (CHECK) {
    console.log(`i18n: ${index.length} locale(s) from ${dir ?? "(no ZERO_I18N_DIR — English-only)"}.`);
    return;
  }

  rmSync(OUT_DIR, { recursive: true, force: true });
  mkdirSync(join(OUT_DIR, "catalogs"), { recursive: true });
  for (const { locale } of index) {
    writeFileSync(join(OUT_DIR, "catalogs", `${locale}.json`), JSON.stringify(chunks[locale]) + "\n");
  }
  writeFileSync(join(OUT_DIR, "locales.json"), JSON.stringify(index, null, 2) + "\n");

  const where = dir ? `from ${dir}` : "English-only (set ZERO_I18N_DIR to embed translations)";
  console.log(`i18n: wrote ${index.length} locale(s) ${where}: ${index.map((i) => i.locale).join(", ") || "(none)"}`);
}

build();
