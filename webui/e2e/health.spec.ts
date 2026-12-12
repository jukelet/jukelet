// What needs attention on the node, in the demo's page in a real browser. The demo has nothing wrong: its page shows
// no notice. For the notice itself, the page's view of node.overview is given a plugin instance that failed, a
// repaired state and a copy that could not be made; the commands it sends go to the demo, which answers them.
//
// `JUKELET_UPDATE_SCREENS=1 npm run e2e` writes the picture of the notice that the household's page of the
// documentation shows.

import AxeBuilder from "@axe-core/playwright";
import { expect, test, type Page } from "@playwright/test";
import { fileURLToPath } from "node:url";

// The picture is the same wherever it is made: in English, in UTC and in the light theme.
test.use({ locale: "en-GB", timezoneId: "UTC", colorScheme: "light" });

const PICTURE = fileURLToPath(new URL("../../docs/use/needs-attention.png", import.meta.url));

/** What the page is told the node says, beside what the demo says. */
const TROUBLE = {
  failed: [
    {
      kind: "output",
      name: "demo",
      plugin: "simulated-output",
      failure: "panicked in output.play: the made-up speaker hung up",
      failures: 5,
    },
  ],
  "state-replaced": {
    damage: "Tree 2 page 21: btreeInitPage() returns error code 11",
    "kept-as": "state-damaged-000003-2026-12-04T03-00-00Z.db",
    snapshot: "state-000002-2026-12-03T03-00-00Z.db",
  },
  "snapshots-failed": [{ kind: "daily", reason: "the disk is full", since: "2026-12-05T03:00:00Z" }],
};

/** Gives the page the demo's overview with `added` in it, as long as `adding` says so. */
async function overviewWith(page: Page, adding: () => Record<string, unknown>): Promise<void> {
  await page.route("**/api/v1/queries/node.overview", async (route) => {
    const response = await route.fetch();
    const overview = { ...(await response.json()), ...adding() };
    await route.fulfill({ response, json: overview });
  });
}

test("the page shows no notice while nothing needs attention", async ({ page }) => {
  const asked = page.waitForResponse("**/api/v1/queries/node.overview");
  await page.goto("/");
  await asked;
  await expect(page.getByRole("status")).toContainText("Connected to the node");
  await expect(page.getByRole("heading", { name: "Needs attention" })).toHaveCount(0);
});

test("the notice says what needs attention and sends what the household asks for", async ({ page }) => {
  let cleared = false;
  await overviewWith(page, () => (cleared ? { ...TROUBLE, "state-replaced": undefined } : TROUBLE));
  await page.goto("/");

  const notice = page.getByRole("region", { name: "Needs attention" });
  await expect(notice).toBeVisible();
  await expect(notice.getByRole("heading", { level: 3 })).toHaveText([
    "Speaker “demo”",
    "Jukelet repaired what it remembers",
    "Jukelet cannot make copies of what it remembers",
  ]);
  await expect(notice).toContainText("its copy from 3 December 2026 at 03:00");

  const report = await new AxeBuilder({ page })
    .include("section.health")
    .withTags(["wcag2a", "wcag2aa", "wcag21aa", "wcag22aa"])
    .analyze();
  expect(report.violations.map((violation) => `${violation.id}: ${violation.help}`)).toEqual([]);
  if (process.env.JUKELET_UPDATE_SCREENS) {
    await notice.screenshot({ path: PICTURE, animations: "disabled" });
  }

  // The demo's output runs: the node answers that it does not fail now, which the page says as news, not a problem.
  const restarted = page.waitForResponse("**/api/v1/commands/plugin.restart");
  await notice.getByRole("button", { name: "Try again: Speaker “demo”" }).click();
  const restart = await restarted;
  expect(restart.status()).toBe(409);
  expect(restart.request().postDataJSON()).toEqual({ kind: "output", name: "demo" });
  expect((await restart.json()).reason).toBe("not-failed");
  await expect(notice.getByRole("alert")).toHaveCount(0);
  await expect(notice.getByRole("status")).toHaveText("It works again already: Jukelet started it by itself.");

  // The demo replaced no state: clearing changes nothing there, and is done.
  const clearing = page.waitForResponse("**/api/v1/commands/node.clear-state-replaced");
  cleared = true;
  await notice.getByRole("button", { name: "Remove notice" }).click();
  expect((await clearing).status()).toBe(200);
  await expect(notice.getByRole("heading", { name: "Jukelet repaired what it remembers" })).toHaveCount(0);
  await expect(notice.getByRole("heading", { name: "Speaker “demo”" })).toBeVisible();
  // The focus, on the button of the notice that is gone, goes on to the next notice.
  await expect(notice.getByRole("heading", { name: "Jukelet cannot make copies of what it remembers" })).toBeFocused();
});
