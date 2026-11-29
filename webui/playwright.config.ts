import { defineConfig, devices } from "@playwright/test";
import { tmpdir } from "node:os";
import { join } from "node:path";

// The end-to-end tests drive the demo as a contributor meets it (S-11): the built program, started with one
// command, and its page in a real browser. `npm run e2e` builds the pages first, because the demo serves what
// is in `dist`.
const PORT = 7911;
const folder = join(tmpdir(), "jukelet-e2e");

export default defineConfig({
  testDir: "e2e",
  // One node, one output: the tests share it and must not press keys at the same time.
  workers: 1,
  fullyParallel: false,
  forbidOnly: Boolean(process.env.CI),
  retries: 0,
  reporter: process.env.CI ? [["list"], ["html", { open: "never" }]] : "list",
  use: {
    baseURL: `http://127.0.0.1:${PORT}`,
    trace: "retain-on-failure",
  },
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"] } }],
  webServer: {
    command: `cargo run --locked --package jukeletd -- demo --port ${PORT} --dir "${folder}"`,
    cwd: "..",
    url: `http://127.0.0.1:${PORT}/api/v1/queries/node.overview`,
    reuseExistingServer: false,
    // The first run compiles the node.
    timeout: 15 * 60 * 1000,
    stdout: "pipe",
  },
});
