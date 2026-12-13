import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// In dev, proxy the API to the Rust word0-server (run it on :8099). Because the
// proxy keeps the API same-origin, the session cookie flows without CORS. The
// built app in dist/ is a static bundle; serving it from word0-server is a
// follow-up (see README).
const target = "http://localhost:8099";
export default defineConfig({
  // word0-server serves the built app under /app, so built asset URLs are
  // /app/assets/… . In dev, open http://localhost:5173/app/ .
  base: "/app/",
  plugins: [react()],
  server: {
    proxy: {
      "/v1": target,
      "/health": target,
    },
  },
});
