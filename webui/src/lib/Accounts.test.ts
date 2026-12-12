import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import Accounts from "./Accounts.svelte";

type Answer = [number, unknown];

const overview = (signedIn: boolean, keeps = false, redirect = "https://auth.jukelet.org/callback") => ({
  "default-output": "demo/browser",
  outputs: ["demo/browser"],
  surfaces: [],
  stations: [],
  "keeps-changes": keeps,
  sources: [
    {
      source: "music",
      plugin: "spotify",
      redirect,
      refuses: false,
      accounts: [{ account: "family", label: "The family's account", default: true, known: true, "signed-in": signedIn }],
    },
  ],
});

/** An address that the registered app of D357 sends the browser to, where nothing answers. */
const LOOPBACK = "http://127.0.0.1:8721/jukelet";

/** A node that answers each operation with what `answers` has for it, the last answer again once the others are used. */
function node(answers: Record<string, Answer[]>) {
  const fetch = vi.fn(async (address: string, _request?: RequestInit) => {
    const name = address.replace(/^\/api\/v1\/(queries|commands)\//, "").replace(/\?.*$/, "");
    const queue = answers[name] ?? [[404, { kind: "not-found", message: `no ${name}` }]];
    const [status, body] = (queue.length > 1 ? queue.shift() : queue[0])!;
    return new Response(JSON.stringify(body), { status });
  });
  vi.stubGlobal("fetch", fetch);
  return fetch;
}

const sent = (fetch: ReturnType<typeof node>, name: string): unknown[] =>
  fetch.mock.calls
    .filter(([address]) => address === `/api/v1/commands/${name}`)
    .map(([, request]) => JSON.parse(String((request as RequestInit).body)));

afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

describe("the accounts at music services", () => {
  it("lists each account with whether it is signed in, and the steps to register the app", async () => {
    node({
      "node.overview": [[200, overview(false)]],
      "account.notices": [[200, { notices: [] }]],
    });
    render(Accounts);
    expect(await screen.findByText("The family's account")).toBeTruthy();
    expect(screen.getByText("Not signed in")).toBeTruthy();
    expect(screen.getByText("Register the app at Spotify")).toBeTruthy();
    // The address to give as the Redirect URI is the relay page, to copy as it is.
    expect((screen.getByLabelText(/Redirect URI/) as HTMLInputElement).value).toBe("https://auth.jukelet.org/callback");
    // Without a place for changes, the Client ID goes into the configuration.
    expect(screen.queryByRole("textbox", { name: /Client ID/ })).toBeNull();
    expect(screen.getByText(/write it into the configuration/)).toBeTruthy();
  });

  it("begins a sign-in from this page's origin and opens the service's page", async () => {
    const open = "https://accounts.example/authorize?state=made-up";
    const fetch = node({
      "node.overview": [[200, overview(false)]],
      "account.notices": [[200, { notices: [] }]],
      "account.sign-in.begin": [[200, { open, "bring-back": "redirected-address" }]],
    });
    const assign = vi.fn();
    vi.stubGlobal("location", { ...window.location, origin: "http://192.0.2.7:7878", assign });
    render(Accounts);
    await fireEvent.click(await screen.findByRole("button", { name: "Sign in The family's account" }));
    await waitFor(() => expect(assign).toHaveBeenCalledWith(open));
    expect(sent(fetch, "account.sign-in.begin")).toEqual([
      { source: "music", account: "family", origin: "http://192.0.2.7:7878" },
    ]);
  });

  it("gives the app's Client ID as a setting of the source on a node that keeps changes", async () => {
    const fetch = node({
      "node.overview": [[200, overview(false, true)]],
      "account.notices": [[200, { notices: [] }]],
      "config.change": [[200, null]],
    });
    render(Accounts);
    await fireEvent.input(await screen.findByRole("textbox", { name: /Client ID/ }), {
      target: { value: " 0123456789abcdef0123456789abcdef " },
    });
    await fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByText(/Saved/)).toBeTruthy();
    expect(sent(fetch, "config.change")).toEqual([
      {
        edits: [
          { set: { path: ["sources", "music", "settings", "client-id"], value: "0123456789abcdef0123456789abcdef" } },
        ],
      },
    ]);
  });

  it("completes the sign-in the service sent back, asking again while the service is slow", async () => {
    const fetch = node({
      "node.overview": [
        [200, overview(false)],
        [200, overview(true)],
      ],
      "account.notices": [[200, { notices: [] }]],
      "account.sign-in.complete": [
        [200, { source: "music", account: "family", state: "pending" }],
        [200, { source: "music", account: "family", state: "signed-in", who: "Ada (made up)" }],
      ],
    });
    render(Accounts, { answer: { state: "check.aHR0cDovLzE5Mi4wLjIuNw", code: "made-up" } });
    expect(
      await screen.findByText("The account “The family's account” of the source music is signed in as Ada (made up).",
        undefined, { timeout: 3000 }),
    ).toBeTruthy();
    expect(sent(fetch, "account.sign-in.complete")).toEqual([
      { state: "check.aHR0cDovLzE5Mi4wLjIuNw", code: "made-up" },
      { state: "check.aHR0cDovLzE5Mi4wLjIuNw", code: "made-up" },
    ]);
    await waitFor(() => expect(screen.getByText("Signed in")).toBeTruthy());
  });

  it("says in plain words that a person did not agree at the service", async () => {
    node({
      "node.overview": [[200, overview(false)]],
      "account.notices": [[200, { notices: [] }]],
      "account.sign-in.complete": [
        [403, { kind: "permission", message: "the sign-in was refused: access_denied", reason: "refused-by-service" }],
      ],
    });
    render(Accounts, { answer: { state: "check", error: "access_denied" } });
    expect(await screen.findByText("You did not agree at the service, so the account is not signed in.")).toBeTruthy();
  });

  it("says that a sign-in is over when the node no longer waits for it", async () => {
    node({
      "node.overview": [[200, overview(false)]],
      "account.notices": [[200, { notices: [] }]],
      "account.sign-in.complete": [[409, { kind: "conflict", message: "no sign-in waits", reason: "not-begun" }]],
    });
    render(Accounts, { answer: { state: "check", code: "made-up" } });
    expect(await screen.findByText(/This sign-in is over/)).toBeTruthy();
  });

  it("completes nothing with an address that was cut short", async () => {
    const fetch = node({
      "node.overview": [[200, overview(false)]],
      "account.notices": [[200, { notices: [] }]],
    });
    render(Accounts, { answer: "incomplete" });
    expect(await screen.findByText(/is incomplete, so no account was signed in/)).toBeTruthy();
    expect(sent(fetch, "account.sign-in.complete")).toEqual([]);
  });

  it("finishes the sign-in of a source with an address of its own by the address pasted back", async () => {
    const open = "https://accounts.example/authorize?state=made-up";
    const fetch = node({
      "node.overview": [
        [200, overview(false, false, LOOPBACK)],
        [200, overview(true, false, LOOPBACK)],
      ],
      "account.notices": [[200, { notices: [] }]],
      "account.sign-in.begin": [[200, { open, "bring-back": "redirected-address" }]],
      "account.sign-in.finish": [
        [400, { kind: "validation", message: "that is not what the sign-in waits for", reason: "not-the-answer" }],
        [200, { state: "pending" }],
        [200, { state: "signed-in", who: "Ada (made up)" }],
      ],
    });
    const assign = vi.fn();
    vi.stubGlobal("location", { ...window.location, origin: "http://192.0.2.7:7878", assign });
    render(Accounts);
    // The steps name the source's own address as the one to register.
    expect(((await screen.findByLabelText(/Redirect URI/)) as HTMLInputElement).value).toBe(LOOPBACK);
    expect(screen.getByText(/After you agree at Spotify, your browser ends there/)).toBeTruthy();

    // The sign-in is begun without the page's origin, and the service's page opens in a tab of its own.
    await fireEvent.click(screen.getByRole("button", { name: "Sign in The family's account" }));
    const link = await screen.findByRole("link", { name: "Open Spotify's sign-in page" });
    expect(link.getAttribute("href")).toBe(open);
    expect(link.getAttribute("target")).toBe("_blank");
    expect(assign).not.toHaveBeenCalled();
    expect(sent(fetch, "account.sign-in.begin")).toEqual([{ source: "music", account: "family" }]);

    // What is not the answer is said, and the field stays for another try.
    const field = screen.getByLabelText("Paste the address your browser ended at:");
    await fireEvent.input(field, { target: { value: "made-up" } });
    await fireEvent.click(screen.getByRole("button", { name: "Finish" }));
    expect(await screen.findByText(/That is not the address this sign-in waits for/)).toBeTruthy();

    // The whole address goes to the node, which checks its state there.
    const back = `${LOOPBACK}?code=made-up&state=check`;
    await fireEvent.input(field, { target: { value: ` ${back} ` } });
    await fireEvent.click(screen.getByRole("button", { name: "Finish" }));
    expect(
      await screen.findByText("The account “The family's account” of the source music is signed in as Ada (made up).",
        undefined, { timeout: 3000 }),
    ).toBeTruthy();
    expect(sent(fetch, "account.sign-in.finish")).toEqual([
      { source: "music", account: "family", answer: "made-up" },
      { source: "music", account: "family", answer: back },
      { source: "music", account: "family", answer: back },
    ]);
    expect(screen.queryByLabelText("Paste the address your browser ended at:")).toBeNull();
    await waitFor(() => expect(screen.getByText("Signed in")).toBeTruthy());
  });

  it("begins again for the address to be pasted where the relay page would not send the browser back", async () => {
    const open = "https://accounts.example/authorize?state=made-up";
    const fetch = node({
      "node.overview": [[200, overview(false)]],
      "account.notices": [[200, { notices: [] }]],
      "account.sign-in.begin": [
        [400, { kind: "validation", message: "not an origin of a local network", reason: "origin-not-local" }],
        [200, { open, "bring-back": "redirected-address" }],
      ],
    });
    const assign = vi.fn();
    vi.stubGlobal("location", {
      ...window.location,
      origin: "http://jukebox.example:7878",
      host: "jukebox.example:7878",
      assign,
    });
    render(Accounts);
    await fireEvent.click(await screen.findByRole("button", { name: "Sign in The family's account" }));
    expect(await screen.findByText(/this page is open at jukebox.example:7878/)).toBeTruthy();
    expect(screen.getByRole("link", { name: "Open Spotify's sign-in page" }).getAttribute("href")).toBe(open);
    expect(screen.getByText(/relay page then shows the address to copy/)).toBeTruthy();
    expect(screen.getByLabelText("Paste the address your browser ended at:")).toBeTruthy();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(assign).not.toHaveBeenCalled();
    expect(sent(fetch, "account.sign-in.begin")).toEqual([
      { source: "music", account: "family", origin: "http://jukebox.example:7878" },
      { source: "music", account: "family" },
    ]);
  });

  it("names a signed-in account by its label when the sign-in completes before the accounts are read", async () => {
    let read: (value: unknown) => void = () => {};
    const overviewRead = new Promise((done) => (read = done));
    vi.stubGlobal(
      "fetch",
      vi.fn(async (address: string) => {
        const answer = (body: unknown) => new Response(JSON.stringify(body), { status: 200 });
        if (address.includes("node.overview")) {
          await overviewRead;
          return answer(overview(true));
        }
        if (address.includes("account.notices")) {
          return answer({ notices: [] });
        }
        return answer({ source: "music", account: "family", state: "signed-in", who: "Ada (made up)" });
      }),
    );
    render(Accounts, { answer: { state: "check", code: "made-up" } });
    const signedIn = (label: string) => `The account “${label}” of the source music is signed in as Ada (made up).`;
    expect(await screen.findByText(signedIn("family"))).toBeTruthy();
    read(undefined);
    expect(await screen.findByText(signedIn("The family's account"))).toBeTruthy();
  });

  it("says when a sign-in runs out", async () => {
    node({
      "node.overview": [[200, overview(true)]],
      "account.notices": [
        [
          200,
          {
            notices: [
              {
                source: "music",
                account: "family",
                label: "The family's account",
                kind: "sign-in-ends-soon",
                days: 3,
                message: "the sign-in runs out in 3 days",
              },
            ],
          },
        ],
      ],
    });
    render(Accounts);
    expect(await screen.findByText(/The sign-in runs out in 3 days: sign in again before then/)).toBeTruthy();
    expect(screen.getByRole("button", { name: "Sign in The family's account" }).textContent?.trim()).toBe(
      "Sign in again",
    );
  });
});
