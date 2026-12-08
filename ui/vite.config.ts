import { fileURLToPath, URL } from "node:url";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig } from "vite";

// Tauri loads the page from the dev server, so the port is fixed.
// Relative base (`./`) lets the same `dist/` bundle work both in Tauri and under `/demo/`.
export default defineConfig({
  base: "./",
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) },
  },
  clearScreen: false,
  server: {
    port: 5173,
    strictPort: true,
    // IPv4: "localhost" alone may listen on ::1 only, and Tauri waits on 127.0.0.1.
    host: "127.0.0.1",
  },
  build: {
    outDir: "dist",
  },
});
