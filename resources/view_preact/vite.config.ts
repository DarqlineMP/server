import { defineConfig, type Plugin } from "vite";

// In `npm run dev` the page runs in an ordinary browser, where nothing provides `darqlinemp`: the stand-in goes in
// before the page's own script, as the client's bridge does. A build never includes it.
const mockBridge = (): Plugin => ({
  name: "darqlinemp-mock-bridge",
  apply: "serve",
  transformIndexHtml: () => [{ tag: "script", attrs: { src: "/dev/mock-bridge.js" }, injectTo: "head-prepend" }],
});

export default defineConfig({
  // Relative URLs: the page is served from ui/ of the resource's own origin.
  base: "./",
  plugins: [mockBridge()],
  build: {
    outDir: "ui",
    emptyOutDir: true,
    // A view loads files only from its own origin: a font inlined as a data: URL would be blocked.
    assetsInlineLimit: 0,
    modulePreload: false,
    rollupOptions: {
      output: {
        // Stable names: the client caches files by content, so a hash in the name would only rename unchanged files.
        entryFileNames: "assets/[name].js",
        chunkFileNames: "assets/[name].js",
        assetFileNames: "assets/[name][extname]",
      },
    },
  },
});
