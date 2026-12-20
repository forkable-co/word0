import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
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
import "./tokens.css";
import "./brand.css";
import "./app.css";

// Restore the saved theme before first paint (tokens.css reads [data-theme]).
try {
  const t = localStorage.getItem("word0-theme");
  if (t === "dark" || t === "light") document.documentElement.dataset.theme = t;
} catch {
  /* ignore */
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
