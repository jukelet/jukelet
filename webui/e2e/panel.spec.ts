import AxeBuilder from "@axe-core/playwright";
import { expect, test } from "@playwright/test";

test("the panel fits a phone in both languages and themes", async ({ page }) => {
  await page.setViewportSize({width:360,height:740});
  await page.route("**/queries/session.status", async route => {
    const response = await route.fetch();
    const session = await response.json();
    await route.fulfill({response,json:{...session,operations:["config.get","config.change","config.history","node.devices"]}});
  });
  await page.route("**/queries/config.get", route => route.fulfill({json:{
    configuration:{screens:{home:{placements:{radio:{order:1,label:"Radio"}}}}},origins:[],revision:"1"
  }}));
  await page.route("**/queries/config.history", route => route.fulfill({json:{kept:true,steps:[]}}));
  await page.goto("/");
  for (const [language,theme] of [["en","light"],["pl","dark"]] as const) {
    await page.getByLabel("Language / Język").selectOption(language);
    await page.locator("header select").last().selectOption(theme);
    for(const view of ["screens","history","tools"]) {
      await page.locator('a[href="#'+view+'"]').click();
      if(view === "screens") await page.getByRole("button",{name:"Radio"}).click();
      await expect(page.locator("main h2").first()).toBeVisible();
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
      expect((await new AxeBuilder({page}).analyze()).violations).toEqual([]);
    }
  }
});
