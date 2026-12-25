import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// While developing, the hub runs beside this server and answers everything below /api.
const hub = process.env.HUB ?? "http://127.0.0.1:8484";

export default defineConfig({
  plugins: [react()],
  worker: { format: "es" },
  build: { target: "es2023", sourcemap: false, assetsInlineLimit: 0 },
  server: { port: 5173, strictPort: true, fs: { allow: [".."] }, proxy: { "/api": { target: hub, ws: true } } },
});
