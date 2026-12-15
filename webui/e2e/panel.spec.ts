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

test("the two halves of an XL keep the physical key numbers", async ({page}) => {
  const keys = Array.from({length:32}, (_,i) => ({
    tile:"sample", text:"Key "+(i+1), label:"Key "+(i+1), live:"idle", "double-press":false,
  }));
  await page.routeWebSocket("**/api/v1/stream", socket => {
    socket.onMessage(message => {
      const surface = JSON.parse(String(message)).topics.find((topic:{surface?:string}) => topic.surface).surface;
      socket.send(JSON.stringify({position:1,event:{event:"surface-changed",surface,screen:{
        name:"Music",screen:"music",rows:4,columns:8,keys,page:0,pages:1,
        "long-press-ms":1000,"double-press-ms":250,
      }}}));
    });
  });
  await page.route("**/tiles/sample", route => route.fulfill({contentType:"image/svg+xml",
    body:'<svg xmlns="http://www.w3.org/2000/svg" width="96" height="96"><circle cx="48" cy="48" r="30" fill="orange"/></svg>'}));
  const pressed:number[] = [];
  await page.route("**/commands/surface.press", route => {
    pressed.push(route.request().postDataJSON().key);
    return route.fulfill({json:{}});
  });
  await page.setViewportSize({width:1440,height:900});
  await page.goto("/");
  const buttons = page.getByRole("group",{name:"Control surface"}).getByRole("button");
  await expect(buttons).toHaveCount(32);
  await page.setViewportSize({width:360,height:800});
  await expect(buttons).toHaveCount(16);
  await buttons.last().click();
  await page.getByRole("button",{name:"Right · 5–8"}).click();
  await buttons.last().click();
  await expect.poll(() => pressed).toEqual([27,31]);
  await expect(buttons.first()).toHaveAccessibleName("Key 5");
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth)).toBe(true);
});

test("the remote and management share a frame and an empty key opens its own editor", async ({page}) => {
  await page.setViewportSize({width:1440,height:850});
  await page.route("**/queries/session.status",async route => {
    const response = await route.fetch();
    const session = await response.json();
    await route.fulfill({response,json:{...session,operations:["config.get","config.change","node.devices"]}});
  });
  await page.route("**/queries/node.overview",async route => {
    const response = await route.fetch();
    await route.fulfill({response,json:{...await response.json(),"keeps-changes":true}});
  });
  await page.route("**/queries/config.get",route => route.fulfill({json:{
    configuration:{sources:{files:{plugin:"local-files"}},screens:{tunes:{placements:{}}}},origins:[],revision:"1",
  }}));
  await page.goto("/");
  const main = page.locator("main");
  const width = await main.evaluate(el => el.clientWidth);
  await page.locator('a[href="#tools"]').click();
  await expect(page.getByRole("heading",{name:"Manage"})).toBeVisible();
  expect(await main.evaluate(el => el.clientWidth)).toBe(width);
  await page.locator('a[href="#"]').click();
  await page.getByRole("button",{name:"Empty key"}).first().click();
  await expect(page.getByRole("heading",{name:"Add music to button 5"})).toBeVisible();
  await expect(page.getByLabel("File path or item identifier")).toBeVisible();
});

test("a direct editor visit keeps the XL grid across screens with fewer tracks", async ({page}) => {
  await page.route("**/queries/session.status",async route => {
    const response = await route.fetch();
    await route.fulfill({response,json:{...await response.json(),operations:[
      "config.get","config.change","node.overview","surface.screen",
    ]}});
  });
  await page.route("**/queries/surface.screen?*",route => route.fulfill({json:{columns:8,rows:4}}));
  await page.route("**/queries/config.get",route => route.fulfill({json:{
    configuration:{screens:{
      home:{name:"Start",placements:{songs:{screen:"songs"}}},
      songs:{name:"Songs",placements:Object.fromEntries(Array.from({length:15},(_,i)=>["song-"+i,{order:i}]))},
    }},origins:[],revision:"1",
  }}));
  await page.goto("/#screens");
  const cells = page.locator(".deck > *");
  await expect(cells).toHaveCount(32);
  await page.getByRole("button",{name:"Songs",exact:true}).click();
  await expect(page.locator(".trail strong")).toHaveText("Songs");
  await expect(cells).toHaveCount(32);
  await page.getByLabel("Preview columns").selectOption("5");
  await expect(cells).toHaveCount(15);
  await page.getByLabel("Preview columns").selectOption("0");
  await expect(cells).toHaveCount(32);
});
