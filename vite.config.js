import { defineConfig } from "vite";

// Tauri 期望 dev server 在固定端口，build 产物在 dist/
export default defineConfig({
  root: "src",
  build: {
    outDir: "../dist",
    emptyOutDir: true,
    target: "esnext",
  },
  server: {
    port: 1420,
    strictPort: true,
  },
  clearScreen: false,
});
