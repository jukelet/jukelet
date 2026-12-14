import { render, screen } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import App from "./App.svelte";

afterEach(() => {
  vi.unstubAllGlobals();
  window.history.replaceState(null, "", "/");
});

function node(session: unknown) {
  vi.stubGlobal(
    "fetch",
    vi.fn(async () => new Response(JSON.stringify(session))),
  );
}

/** A node that takes the page for `session` and answers each other operation with `answers`, or with nothing. */
function nodeWith(session: unknown, answers: Record<string, unknown> = {}) {
  const fetch = vi.fn(async (address: string, _request?: RequestInit) => {
    const name = address.replace(/^\/api\/v1\/(queries|commands)\//, "").replace(/\?.*$/, "");
    return new Response(JSON.stringify(name === "session.status" ? session : (answers[name] ?? null)));
  });
  vi.stubGlobal("fetch", fetch);
  return fetch;
}

const administrator = { caller: "user", user: "ada", role: "administrator", "anti-forgery": "f00d", "setup-needed": false };
const member = { caller: "user", user: "bob", role: "member", "anti-forgery": "f00d", "setup-needed": false };
const overview = { "default-output": "demo/browser", outputs: [], surfaces: [], stations: [], sources: [] };

describe("what the page shows to whom", () => {
  it("shows the setup to a node without users", async () => {
    node({ caller: "nobody", "setup-needed": true });
    render(App);
    expect(await screen.findByRole("heading", { name: "Set up Jukelet" })).toBeTruthy();
  });

  it("asks someone the node does not know to sign in", async () => {
    node({ caller: "nobody", "setup-needed": false });
    render(App);
    expect(await screen.findByRole("heading", { name: "Sign in" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Sign out" })).toBeNull();
  });
});

describe("the views of an administrator", () => {
  it("offers the accounts and the people to an administrator, and neither to a member; what to confirm to both", async () => {
    nodeWith(administrator, { "node.overview": overview });
    const { unmount } = render(App);
    const views = await screen.findByRole("navigation", { name: "Views" });
    expect(Array.from(views.querySelectorAll("a")).map((link) => link.textContent?.trim())).toEqual([
      "Jukebox",
      "To confirm",
      "Accounts",
      "People",
    ]);
    unmount();

    nodeWith(member, { "node.overview": overview });
    render(App);
    const theirs = await screen.findByRole("navigation", { name: "Views" });
    expect(Array.from(theirs.querySelectorAll("a")).map((link) => link.textContent?.trim())).toEqual([
      "Jukebox",
      "To confirm",
      "Your password",
    ]);
  });
});

describe("the page a service sends a sign-in back to", () => {
  it("keeps the address and asks someone the node does not know to sign in first", async () => {
    window.history.replaceState(null, "", "/accounts/finish?code=made-up&state=check");
    const fetch = nodeWith({ caller: "nobody", "setup-needed": false });
    render(App);
    expect(await screen.findByText("Sign in as an administrator to finish signing the account in.")).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Sign in" })).toBeTruthy();
    expect(window.location.pathname + window.location.search).toBe("/accounts/finish?code=made-up&state=check");
    expect(fetch.mock.calls.map(([address]) => address)).not.toContain("/api/v1/commands/account.sign-in.complete");
  });

  it("completes the sign-in for an administrator and takes the answer out of the address", async () => {
    window.history.replaceState(null, "", "/accounts/finish?code=made-up&state=check");
    const fetch = nodeWith(administrator, {
      "node.overview": overview,
      "account.notices": { notices: [] },
      "account.sign-in.complete": { source: "music", account: "family", state: "signed-in" },
    });
    render(App);
    expect(await screen.findByText(/of the source music is signed in\./)).toBeTruthy();
    expect(window.location.pathname + window.location.search + window.location.hash).toBe("/#accounts");
    const completing = fetch.mock.calls.find(([address]) => address === "/api/v1/commands/account.sign-in.complete");
    expect(JSON.parse(String((completing?.[1] as RequestInit).body))).toEqual({ state: "check", code: "made-up" });
  });

  it("tells a member that only an administrator finishes it", async () => {
    window.history.replaceState(null, "", "/accounts/finish?code=made-up&state=check");
    nodeWith(member);
    render(App);
    expect((await screen.findByRole("alert")).textContent).toContain("Only an administrator finishes signing");
  });
});
