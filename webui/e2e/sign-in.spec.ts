// Setting up a node without users, signing in and out, in a browser: a demo of its own that has every caller sign in,
// as one of the local network must on a node that runs. It prints its setup code where it was started, which is where
// this test reads it.

import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";
import { type ChildProcess, spawn } from "node:child_process";
import { rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";

const folder = join(tmpdir(), "jukelet-e2e-sign-in");
let demo: ChildProcess | undefined;
let address = "";
let code = "";

test.beforeAll(async () => {
  rmSync(folder, { recursive: true, force: true });
  // The other tests' demo has built the program already.
  demo = spawn(
    "cargo",
    ["run", "--locked", "--quiet", "--package", "jukeletd", "--", "demo", "--port", "0", "--require-sign-in", "--dir", folder],
    { cwd: "..", stdio: ["ignore", "pipe", "inherit"] },
  );
  const lines = createInterface({ input: demo.stdout! });
  await new Promise<void>((started, failed) => {
    demo!.once("exit", (status) => failed(new Error(`the demo ended with ${status}`)));
    lines.on("line", (line) => {
      address ||= line.match(/^Jukelet demo is running at (http:\/\/\S+)$/)?.[1] ?? "";
      code ||= line.match(/the setup code ([0-9A-Z]{4}-[0-9A-Z]{4})\.$/)?.[1] ?? "";
      if (address && code) {
        started();
      }
    });
  });
});

test.afterAll(() => {
  demo?.kill();
});

test("the first user is set up, signs out and signs in again", async ({ page }) => {
  await page.goto(address);
  await expect(page.getByRole("heading", { name: "Set up Jukelet" })).toBeVisible();
  // Nothing of the jukebox is shown, nor served, to someone not signed in.
  await expect(page.getByRole("group", { name: "Control surface" })).toHaveCount(0);
  const report = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21aa", "wcag22aa"]).analyze();
  expect(report.violations.map((violation) => violation.id)).toEqual([]);

  await page.getByRole("button", { name: "Show the code on the device" }).click();
  await expect(page.getByText("The code is on the device's keys now.")).toBeVisible();

  await page.getByLabel("Setup code").fill(code.toLowerCase());
  await page.getByLabel("Name").fill("ada");
  await page.getByLabel("Password", { exact: true }).fill("made-up password");
  await page.getByLabel("Password again").fill("made-up password");
  await page.getByRole("button", { name: "Set up" }).click();

  await expect(page.getByText("Signed in as ada")).toBeVisible();
  const keys = page.getByRole("group", { name: "Control surface" }).getByRole("button");
  await expect(keys).toHaveCount(6);
  await expect(page.getByRole("status")).toContainText("Connected to the node");

  // The session outlives the page: a reload is still signed in.
  await page.reload();
  await expect(page.getByText("Signed in as ada")).toBeVisible();
  await page.getByRole("button", { name: "Twinkle, Twinkle" }).click();
  await expect(page.getByText("Playing Twinkle, Twinkle")).toBeVisible();

  await page.getByRole("button", { name: "Sign out" }).click();
  await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();
  await page.reload();
  await expect(page.getByRole("heading", { name: "Sign in" })).toBeVisible();

  await page.getByLabel("Name").fill("ada");
  await page.getByLabel("Password").fill("not the password");
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("alert")).toHaveText("The name or the password is wrong.");

  await page.getByLabel("Password").fill("made-up password");
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByText("Signed in as ada")).toBeVisible();
  await expect(keys).toHaveCount(6);
});
