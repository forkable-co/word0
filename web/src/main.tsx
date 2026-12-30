import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { autoMountSupportWidget } from "@forkable-co/ui";
import { App } from "./App";
import { LocaleProvider } from "./i18n";
// Brand type system, bundled (self-hosted, no external request): IBM Plex Sans
// for UI text, IBM Plex Mono for labels/metadata, Archivo for the wordmark and
// display headings — the care0-family typography reflected into word0.
import "@fontsource/ibm-plex-sans/400.css";
import "@fontsource/ibm-plex-sans/500.css";
import "@fontsource/ibm-plex-sans/600.css";
import "@fontsource/ibm-plex-sans/700.css";
import "@fontsource/ibm-plex-mono/400.css";
import "@fontsource/ibm-plex-mono/500.css";
import "@fontsource/ibm-plex-mono/600.css";
import "@fontsource/archivo/700.css";
import "@fontsource/archivo/800.css";
import "@fontsource/archivo/900.css";
// Design-token contract + component styles from the shared kit (published to
// npmjs, no longer vendored). Order matters: tokens define the variables, the
// per-app brand layer overrides the BRAND group, then the kit's component CSS
// and the app CSS consume them.
import "@forkable-co/tokens/tokens.css";
import "./brand.css";
import "@forkable-co/ui/ui.css";
import "./app.css";

// Restore the saved theme before first paint (tokens.css reads [data-theme]).
try {
  const t = localStorage.getItem("word0-theme");
  if (t === "dark" || t === "light") document.documentElement.dataset.theme = t;
} catch {
  /* ignore */
}

// Suite monitor widget: no-op unless configured (window.__TYPE0_WIDGET__).
autoMountSupportWidget();

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <LocaleProvider>
      <App />
    </LocaleProvider>
  </StrictMode>,
);
