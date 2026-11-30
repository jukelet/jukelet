// S-11 as a test: the demo in a browser. A virtual control surface shows the tunes, a press plays one in the
// page, another press replaces it, and the end of a tune clears the tile.

import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";

const tunes = ["Twinkle, Twinkle", "Brother John", "Ode to Joy", "Scale"];

/** What the page's audio element is doing. */
function sound(page: Page) {
  return page.locator("audio").evaluate((audio: HTMLAudioElement) => ({
    source: new URL(audio.currentSrc || "http://none/").pathname,
    paused: audio.paused,
    position: audio.currentTime,
    length: audio.duration,
  }));
}

/** Everything the browser complained about while the test ran: errors, and what the page's policy blocked. */
function complaints(page: Page): string[] {
  const seen: string[] = [];
  page.on("console", (message) => {
    if (message.type() === "error") {
      seen.push(message.text());
    }
  });
  page.on("pageerror", (error) => seen.push(error.message));
  return seen;
}

test.beforeEach(async ({ request }) => {
  // Each test starts from silence, whatever the one before left playing.
  await request.post("/api/v1/commands/playback.stop", { data: { output: "demo/browser" } });
});

test("the page shows the control surface of the demo", async ({ page }) => {
  const problems = complaints(page);
  await page.goto("/");

  await expect(page).toHaveTitle("Jukelet");
  const keys = page.getByRole("group", { name: "Control surface" }).getByRole("button");
  await expect(keys).toHaveCount(6);
  const names = () => keys.evaluateAll((buttons) => buttons.map((button) => button.getAttribute("aria-label")));
  // The last key is the template's now-playing widget, which says so also while it shows nothing.
  await expect.poll(names).toEqual([...tunes, "Empty key", "now playing, nothing"]);
  await expect(page.getByText("Nothing is playing. Press a tile.")).toBeVisible();
  await expect(page.getByRole("status")).toContainText("Connected to the node");

  // Every key shows the tile the node rendered: an image of the size the virtual device declared.
  const widths = await page.locator(".key img").evaluateAll((images: HTMLImageElement[]) =>
    images.map((image) => (image.complete ? image.naturalWidth : 0)),
  );
  expect(widths).toEqual([96, 96, 96, 96, 96, 96]);
  expect(problems).toEqual([]);
});

test("a press plays the tune in the page, and the tile says so", async ({ page }) => {
  const problems = complaints(page);
  await page.goto("/");
  await page.getByRole("button", { name: "Twinkle, Twinkle" }).click();

  await expect(page.getByText("Playing Twinkle, Twinkle")).toBeVisible();
  await expect(page.getByRole("button", { name: "Twinkle, Twinkle, playing", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "now playing, Twinkle, Twinkle, playing" })).toBeVisible();

  // The sound is a file from the node's file server, and it is running.
  await expect.poll(async () => (await sound(page)).position).toBeGreaterThan(0.2);
  const playing = await sound(page);
  expect(playing.paused).toBe(false);
  expect(playing.source).toMatch(/^\/media\/[0-9a-f]{32}\.wav$/);
  expect(playing.length).toBeGreaterThan(10);
  expect(problems).toEqual([]);
});

test("another press replaces what plays", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Twinkle, Twinkle" }).click();
  await expect(page.getByRole("button", { name: "Twinkle, Twinkle, playing", exact: true })).toBeVisible();
  const first = (await sound(page)).source;

  await page.getByRole("button", { name: "Scale" }).click();
  await expect(page.getByText("Playing Scale")).toBeVisible();
  await expect(page.getByRole("button", { name: "Scale, playing", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Twinkle, Twinkle", exact: true })).toBeVisible();
  await expect.poll(async () => (await sound(page)).source).not.toBe(first);
  await expect.poll(async () => (await sound(page)).paused).toBe(false);
});

test("the end of a tune clears the tile", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Scale" }).click();
  await expect(page.getByRole("button", { name: "Scale, playing", exact: true })).toBeVisible();
  await expect.poll(async () => (await sound(page)).length).toBeGreaterThan(1);

  // Nobody waits for the whole tune: jump to just before its end.
  await page.locator("audio").evaluate((audio: HTMLAudioElement) => {
    audio.currentTime = audio.duration - 0.25;
  });

  await expect(page.getByText("Nothing is playing. Press a tile.")).toBeVisible();
  await expect(page.getByRole("button", { name: "Scale", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "now playing, nothing" })).toBeVisible();
  expect((await sound(page)).paused).toBe(true);
});

test("a second page sees what the first one did", async ({ page, context }) => {
  await page.goto("/");
  const other = await context.newPage();
  await other.goto("/");

  await page.getByRole("button", { name: "Ode to Joy" }).click();
  await expect(other.getByText("Playing Ode to Joy")).toBeVisible();
  await expect(other.getByRole("button", { name: "Ode to Joy, playing", exact: true })).toBeVisible();
});

test("the page has no accessibility problems that a machine can find", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "Scale" }).click();
  await expect(page.getByRole("button", { name: "Scale, playing", exact: true })).toBeVisible();

  const report = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21aa", "wcag22aa"]).analyze();
  const found = report.violations.map((violation) => `${violation.id}: ${violation.help} (${violation.nodes.length})`);
  expect(found).toEqual([]);
  // The checker really looked: a page it could not read would have no passes either.
  expect(report.passes.length).toBeGreaterThan(10);
});
