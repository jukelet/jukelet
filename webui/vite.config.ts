import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vite";

// The WebUI is built into static files that the node serves (ADR 0002, NF-OFF-7): nothing is fetched from
// anywhere else at run time, so the page works without the internet.
export default defineConfig({
  plugins: [svelte()],
  build: {
    outDir: "dist",
    emptyOutDir: true,
    // Small files stay files: an inlined asset cannot be cached on its own.
    assetsInlineLimit: 0,
  },
});
