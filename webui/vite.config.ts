import { svelte } from "@sveltejs/vite-plugin-svelte";
import { svelteTesting } from "@testing-library/svelte/vite";
import type { ProxyOptions } from "vite";
import { defineConfig } from "vitest/config";

// Where `npm run dev` finds a node: the demo, started with `cargo demo`, unless JUKELET_NODE names another.
const NODE = process.env.JUKELET_NODE ?? "http://127.0.0.1:7878";

// The node answers requests made to and from itself only (NF-SEC-3). The development server is another origin,
// so its proxy speaks to the node as the node's own page would: under the node's name, and naming the node as
// the page that asks.
const toNode: ProxyOptions = {
  target: NODE,
  changeOrigin: true,
  ws: true,
  headers: { origin: NODE },
};

// The WebUI is built into static files that the node serves (ADR 0002, NF-OFF-7): nothing is fetched from
// anywhere else at run time, so the page works without the internet.
export default defineConfig({
  plugins: [svelte(), svelteTesting()],
  build: {
    outDir: "dist",
    emptyOutDir: true,
    // Small files stay files: an inlined asset cannot be cached on its own.
    assetsInlineLimit: 0,
  },
  server: {
    proxy: { "/api": toNode, "/media": toNode },
  },
  test: {
    environment: "jsdom",
    // The styles of the components are applied, so that a test can ask what a key looks like.
    css: true,
    include: ["src/**/*.test.ts"],
  },
});
