// Signing an account in from the page, end to end in a browser, against a made-up service: a demo of its own with
// `--made-up-service`, whose Spotify source speaks to a service that the program answers for itself. What the browser
// asks outside the demo this test answers: the made-up service's sign-in page agrees at once, or refuses, and sends
// the browser to the address the sign-in names to come back to, the project's relay page; a stand-in for the relay
// page sends it on to `/accounts/finish` at the origin the state names, as the relay page does. Nothing leaves this
// machine, and anything else the browser asks outside the demo is refused. The people of the node are managed here
// too, by the administrator the test sets up.

import AxeBuilder from "@axe-core/playwright";
import { type BrowserContext, expect, type Page, test } from "@playwright/test";
import { ownDemo, type OwnDemo } from "./own-demo";

const RELAY = "https://auth.jukelet.org/callback";
const PASSWORD = "made-up password";

let demo: OwnDemo | undefined;
let address = "";
let setUp = false;

test.beforeAll(async () => {
  demo = await ownDemo("jukelet-e2e-accounts", ["--made-up-service"]);
  address = demo.address;
});

test.afterAll(() => {
  demo?.stop();
});

/** Where the made-up service's sign-in page sent the browser, as this test saw it. */
interface Seen {
  authorize?: URL;
  relay?: URL;
}

/**
 * Answers what the browser asks outside the demo: the made-up service's sign-in page, which agrees or refuses, and the
 * relay page. With `follow` false, the sign-in page sends the browser nowhere. Each sends the browser on with a page
 * that opens the next address, as the relay page does, and not with a redirect: a request that a redirect makes is not
 * routed to this test, and would leave the machine.
 */
async function outside(context: BrowserContext, agree: boolean, follow = true): Promise<Seen> {
  const seen: Seen = {};
  await context.route(
    (url) => url.origin !== address,
    async (route) => {
      const url = new URL(route.request().url());
      if (url.origin === "https://accounts.example" && url.pathname === "/authorize") {
        seen.authorize = url;
        if (!follow) {
          return route.fulfill({ contentType: "text/html", body: "<title>Made-up service</title>" });
        }
        const back = new URL(url.searchParams.get("redirect_uri") ?? "about:blank");
        back.searchParams.set(agree ? "code" : "error", agree ? "made-up-code" : "access_denied");
        back.searchParams.set("state", url.searchParams.get("state") ?? "");
        return route.fulfill(onTo(back));
      }
      if (url.origin + url.pathname === RELAY) {
        seen.relay = url;
        return route.fulfill(onTo(relayed(url)));
      }
      return route.abort();
    },
  );
  return seen;
}

/** A page that opens `next` at once. */
function onTo(next: URL) {
  const address = next.href.replaceAll("&", "&amp;").replaceAll('"', "&quot;");
  return { contentType: "text/html", body: `<meta http-equiv="refresh" content="0; url=${address}">` };
}

/** Where the relay page sends a browser: to `/accounts/finish` at the origin after the state's dot, with what came. */
function relayed(callback: URL): URL {
  const state = callback.searchParams.get("state") ?? "";
  const origin = Buffer.from(state.slice(state.indexOf(".") + 1), "base64url").toString();
  const finish = new URL("/accounts/finish", origin);
  for (const field of ["code", "error", "state"]) {
    const value = callback.searchParams.get(field);
    if (value !== null) {
      finish.searchParams.set(field, value);
    }
  }
  return finish;
}

/** Signs in as ada, the node's administrator, setting the node up first if nobody did. */
async function signIn(page: Page): Promise<void> {
  if (!setUp) {
    await page.goto(address);
    await page.getByLabel("Setup code").fill(demo!.code);
    await page.getByLabel("Name").fill("ada");
    await page.getByLabel("Password", { exact: true }).fill(PASSWORD);
    await page.getByLabel("Password again").fill(PASSWORD);
    await page.getByRole("button", { name: "Set up" }).click();
    setUp = true;
  } else {
    await page.goto(address);
    await page.getByLabel("Name").fill("ada");
    await page.getByLabel("Password").fill(PASSWORD);
    await page.getByRole("button", { name: "Sign in" }).click();
  }
  await expect(page.getByText("Signed in as ada")).toBeVisible();
}

async function accessible(page: Page): Promise<void> {
  const report = await new AxeBuilder({ page }).withTags(["wcag2a", "wcag2aa", "wcag21aa", "wcag22aa"]).analyze();
  expect(report.violations.map((violation) => violation.id)).toEqual([]);
}

test("an administrator signs an account in at the service and comes back to the node", async ({ page, context }) => {
  const seen = await outside(context, true);
  await signIn(page);
  await page.getByRole("link", { name: "Accounts" }).click();
  await expect(page.getByRole("heading", { name: "Accounts" })).toBeVisible();
  const account = page.getByRole("listitem").filter({ hasText: "The family's account" });
  await expect(account).toContainText("Not signed in");
  // The steps of registering the app name the relay page as its Redirect URI.
  await expect(page.getByText("Register the app at Spotify")).toBeVisible();
  await expect(page.getByLabel(/Redirect URI/)).toHaveValue(RELAY);
  await accessible(page);

  await page.getByRole("button", { name: "Sign in The family's account" }).click();
  const signedIn = "The account “The family's account” of the source music is signed in as Ada (made up).";
  await expect(page.getByText(signedIn)).toBeVisible();
  await expect(account).toContainText("Signed in");
  await expect(account.getByRole("button")).toHaveText("Sign in again");
  // The service's answer is out of the address once the sign-in is complete.
  expect(new URL(page.url()).pathname + new URL(page.url()).search + new URL(page.url()).hash).toBe("/#accounts");

  // The sign-in went the way the relay page takes: the app's address, the page's origin in the state, and back.
  expect(seen.authorize?.searchParams.get("redirect_uri")).toBe(RELAY);
  expect(seen.authorize?.searchParams.get("client_id")).toBe("0123456789abcdef0123456789abcdef");
  expect(seen.authorize?.searchParams.get("code_challenge_method")).toBe("S256");
  const state = seen.authorize?.searchParams.get("state") ?? "";
  expect(state).toMatch(/^[\w-]{22}\.[\w-]+$/);
  expect(Buffer.from(state.slice(state.indexOf(".") + 1), "base64url").toString()).toBe(address);
  expect(seen.relay?.searchParams.get("state")).toBe(state);
});

test("a person who does not agree at the service is told so", async ({ page, context }) => {
  await outside(context, false);
  await signIn(page);
  await page.goto(`${address}/#accounts`);
  await page.getByRole("button", { name: "Sign in The family's account" }).click();
  await expect(page.getByText("You did not agree at the service, so the account is not signed in.")).toBeVisible();
});

test("a sign-in that comes back to a browser not signed in completes once an administrator signs in", async ({
  page,
  context,
  browser,
}) => {
  const seen = await outside(context, true, false);
  await signIn(page);
  await page.goto(`${address}/#accounts`);
  await page.getByRole("button", { name: "Sign in The family's account" }).click();
  await expect(page).toHaveTitle("Made-up service");

  // The service's answer arrives in another browser, which is signed in to nothing.
  const callback = new URL(RELAY);
  callback.searchParams.set("code", "made-up-code");
  callback.searchParams.set("state", seen.authorize?.searchParams.get("state") ?? "");
  const elsewhere = await browser.newContext();
  try {
    const other = await elsewhere.newPage();
    await other.goto(relayed(callback).href);
    await expect(other.getByText("Sign in as an administrator to finish signing the account in.")).toBeVisible();
    await accessible(other);
    await other.getByLabel("Name").fill("ada");
    await other.getByLabel("Password").fill(PASSWORD);
    await other.getByRole("button", { name: "Sign in" }).click();
    await expect(other.getByText(/of the source music is signed in as Ada \(made up\)\./)).toBeVisible();

    // The same answer brought again signs nothing in anew: the node says that the account is signed in.
    await other.goto(relayed(callback).href);
    await expect(other.getByText(/of the source music is signed in as Ada \(made up\)\./)).toBeVisible();
  } finally {
    await elsewhere.close();
  }
});

test("an administrator adds someone, gives another role and removes them", async ({ page, context }) => {
  await outside(context, true);
  await signIn(page);
  await page.getByRole("link", { name: "People" }).click();
  await expect(page.getByText("ada (you)")).toBeVisible();

  const form = page.getByRole("form", { name: "Add someone" });
  await form.getByLabel("Name").fill("bob");
  await form.getByLabel("Role").selectOption("member");
  await form.getByLabel("Password", { exact: true }).fill("bob's made-up password");
  await form.getByLabel("Password again").fill("bob's made-up password");
  await form.getByRole("button", { name: "Add" }).click();
  await expect(page.getByText("bob can sign in now.")).toBeVisible();
  await accessible(page);

  await page.getByLabel("Role of bob").selectOption("guest");
  await expect(page.getByText("bob is guest now.")).toBeVisible();
  await page.reload();
  await expect(page.getByLabel("Role of bob")).toHaveValue("guest");

  // The node keeps its last administrator.
  await page.getByLabel("Role of ada").selectOption("member");
  await expect(page.getByRole("alert")).toContainText("administrator");
  await expect(page.getByLabel("Role of ada")).toHaveValue("administrator");

  await page.getByRole("button", { name: "Remove bob" }).click();
  await page.getByRole("button", { name: "Remove", exact: true }).click();
  await expect(page.getByText("bob is removed and signed out everywhere.")).toBeVisible();
  await expect(page.getByLabel("Role of bob")).toHaveCount(0);
});
