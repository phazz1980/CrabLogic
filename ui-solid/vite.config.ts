import { fileURLToPath, URL } from "node:url";
import solid from "@solidjs/vite-plugin";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig } from "vite";

// Tauri loads the page from the dev server, so the port is fixed.
export default defineConfig({
  plugins: [solid(), tailwindcss()],
  resolve: {
    alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) },
  },
  clearScreen: false,
  server: {
    port: 5174,
    strictPort: true,
    // IPv4: "localhost" alone may listen on ::1 only, and Tauri waits on 127.0.0.1.
    host: "127.0.0.1",
  },
  build: {
    outDir: "dist",
  },
});
