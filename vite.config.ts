import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Tauri expects a fixed dev port; see src-tauri/tauri.conf.json.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
  },
  build: {
    // WebView2 is evergreen Chromium, so no legacy transpilation is needed.
    target: "chrome120",
    outDir: "dist",
    emptyOutDir: true,
  },
});
