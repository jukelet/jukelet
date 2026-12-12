import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "./api";
import type { Described, FailedInstance } from "./api";
import Health from "./Health.svelte";
import { copySays, instanceSays, instanceTitle, momentIn, refusalSays, replacedSays, when } from "./health";

/** What a node with nothing wrong says of itself. */
const quiet: Described = {
  surfaces: ["deck"],
  outputs: ["demo/browser"],
  "default-output": "demo/browser",
  stations: ["demo"],
  "station-details": [{ station: "demo", output: "demo/browser", surfaces: ["deck"] }],
  sources: [],
  requests: [],
  failed: [],
  "keeps-changes": false,
};

const givenUp: FailedInstance = {
  kind: "output",
  name: "kitchen",
  plugin: "made-up-speakers",
  failure: "panicked in output.play: the made-up speaker hung up",
  failures: 5,
};

const waiting: FailedInstance = {
  kind: "surface",
  name: "virtual-surface/0",
  station: "hall",
  plugin: "virtual-surface",
  failure: "panicked in surface.set-key-image: made to panic",
  failures: 2,
  "again-in-s": 4,
};

const troubled: Described = {
  ...quiet,
  failed: [givenUp, waiting],
  "state-replaced": {
    damage: "Tree 2 page 21: btreeInitPage() returns error code 11",
    "kept-as": "state-damaged-000003-2026-12-04T03-00-00Z.db",
    snapshot: "state-000002-2026-12-03T03-00-00Z.db",
  },
  "snapshots-failed": [{ kind: "daily", reason: "the disk is full", since: "2026-12-05T03:00:00Z" }],
};

/** A node that answers the overview with each of `answers` in turn, the last again and again, and takes commands. */
function node(answers: Described[], commands: Array<[number, unknown]> = []) {
  const fetch = vi.fn(async (_address: string, request?: RequestInit) => {
    if (request?.method === "POST") {
      const [status, body] = commands.shift() ?? [200, null];
      return new Response(JSON.stringify(body), { status });
    }
    const body = answers.length > 1 ? answers.shift() : answers[0];
    return new Response(JSON.stringify(body), { status: 200 });
  });
  vi.stubGlobal("fetch", fetch);
  return fetch;
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

describe("what needs attention, in words for the household", () => {
  it("names an instance by what it is to the household, and a surface with its station", () => {
    expect(instanceTitle(givenUp)).toBe("Speaker “kitchen”");
    expect(instanceTitle(waiting)).toBe("Button panel “virtual-surface/0” of station “hall”");
    expect(instanceTitle({ ...givenUp, kind: "source", name: "radio" })).toBe("Music source “radio”");
    expect(instanceTitle({ ...givenUp, kind: "integration", name: "house" })).toBe(
      "Link to another system “house”",
    );
  });

  it("says what happened to an instance and what Jukelet does about it", () => {
    expect(instanceSays(givenUp)).toBe(
      "It stopped working 5 times within ten minutes, so Jukelet stopped trying. " +
        "Press “Try again” when it should work again.",
    );
    expect(instanceSays(waiting)).toBe(
      "It stopped working 2 times within ten minutes. Jukelet tries again by itself in about 4 seconds.",
    );
    expect(instanceSays({ ...waiting, failures: 1, "again-in-s": 1 })).toBe(
      "It stopped working. Jukelet tries again by itself in about a second.",
    );
    expect(instanceSays({ ...waiting, failures: 4, "again-in-s": 130 })).toContain("in about 3 minutes");
    // Asked to try again, it is made anew at the node's next step.
    expect(instanceSays({ ...waiting, failures: 0, "again-in-s": 0 })).toBe("Jukelet is starting it again.");
    expect(instanceSays(givenUp, false)).toBe(
      "It stopped working 5 times within ten minutes, so Jukelet stopped trying. Whoever looks after Jukelet can " +
        "have it try again.",
    );
  });

  it("reads the moment in the name of a copy, and none from a name without one", () => {
    expect(momentIn("state-000002-2026-12-03T03-00-00Z.db")).toEqual(new Date(Date.UTC(2026, 11, 3, 3)));
    const second = "state-damaged-000003-2026-12-04T03-00-00Z-2.db";
    expect(momentIn(second)).toEqual(new Date(Date.UTC(2026, 11, 4, 3)));
    expect(momentIn("state-000002-2026-13-45T03-00-00Z.db")).toBeUndefined();
    expect(momentIn("made-up.db")).toBeUndefined();
  });

  it("says what was lost when what Jukelet remembers was repaired, from a copy or from nothing", () => {
    const replaced = troubled["state-replaced"]!;
    const started = when(new Date(Date.UTC(2026, 11, 4, 3)));
    const copied = when(new Date(Date.UTC(2026, 11, 3, 3)));
    expect(replacedSays(replaced)).toBe(
      `When it started on ${started}, Jukelet found what it remembers damaged and went back to its copy from ` +
        `${copied}: progress in stories and series, favourites and counts changed after that copy are lost.`,
    );
    expect(replacedSays({ ...replaced, snapshot: undefined })).toBe(
      `When it started on ${started}, Jukelet found what it remembers damaged and had no whole copy to go back ` +
        "to, so it started afresh: progress in stories and series, favourites and counts are gone.",
    );
    expect(replacedSays({ ...replaced, "kept-as": "made-up.db" })).toMatch(/^When it started, Jukelet found/);
  });

  it("says which copy could not be made, and since when", () => {
    const since = "2026-12-05T03:00:00Z";
    expect(copySays({ kind: "daily", reason: "full", since })).toBe(
      `The daily copy has failed since ${when(new Date(since))}.`,
    );
    expect(copySays({ kind: "after-deletion", reason: "full", since: "not a moment" })).toBe(
      "After something was deleted, a new copy has not replaced the older ones, and they still hold what was " +
        "deleted.",
    );
  });
});

describe("what the page says when the node did not do what was asked", () => {
  it("says what happened in words for the household, and keeps the node's words for details", () => {
    const notAudited = new ApiError("unavailable", "the output 'kitchen' is not made anew: …", "not-audited");
    expect(refusalSays("restart", notAudited)).toEqual({
      says:
        "Jukelet did not try it again, because it could not note down who asked. Try again in a while. If this " +
        "stays, tell whoever set up the jukebox.",
      details: "the output 'kitchen' is not made anew: …",
      alert: true,
    });
    const notCleared = new ApiError("unavailable", "… cannot be cleared: the disk is full", "not-cleared");
    expect(refusalSays("clear", notCleared)).toEqual({
      says: "Jukelet did not remove the notice. Try again in a while. If this stays, tell whoever set up the jukebox.",
      details: "… cannot be cleared: the disk is full",
      alert: true,
    });
    expect(refusalSays("clear", new ApiError("permission", "not for a member", "not-allowed")).says).toBe(
      "Jukelet did not remove the notice: only whoever looks after Jukelet may do this.",
    );
  });

  it("says that the node could not be reached when the browser got no answer", () => {
    expect(refusalSays("restart", new TypeError("Failed to fetch"))).toEqual({
      says: "Jukelet could not be reached. Check that it is switched on and connected, then try again.",
      details: "Failed to fetch",
      alert: true,
    });
  });

  it("says an instance that works again as news, not as a problem", () => {
    const back = new ApiError("conflict", "the output 'kitchen' does not fail now", "not-failed");
    expect(refusalSays("restart", back)).toEqual({
      says: "It works again already: Jukelet started it by itself.",
      alert: false,
    });
  });
});

describe("the notice of what needs attention", () => {
  it("shows nothing while the node says nothing is wrong", async () => {
    const fetch = node([quiet]);
    const { container } = render(Health);
    await waitFor(() => expect(fetch).toHaveBeenCalledWith("/api/v1/queries/node.overview"));
    expect(container.textContent?.trim()).toBe("");
  });

  it("shows each thing that needs attention, with what to do", async () => {
    node([troubled]);
    render(Health, { administers: true });
    await screen.findByRole("heading", { name: "Needs attention" });
    const headings = screen.getAllByRole("heading", { level: 3 }).map((heading) => heading.textContent);
    expect(headings).toEqual([
      "Speaker “kitchen”",
      "Button panel “virtual-surface/0” of station “hall”",
      "Jukelet repaired what it remembers",
      "Jukelet cannot make copies of what it remembers",
    ]);
    expect(screen.getByRole("button", { name: "Try again: Speaker “kitchen”" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Remove notice" })).toBeTruthy();
    expect(screen.getByText(/PINs, passwords and sign-ins to services are not affected/)).toBeTruthy();
    expect(screen.getByText(/the disk may be full/)).toBeTruthy();
    // What the node said in its own words is there for whoever helps, behind "Details".
    const plugin = "Plugin “made-up-speakers”: panicked in output.play: the made-up speaker hung up";
    expect(screen.getByText(plugin)).toBeTruthy();
    const check = "What the check found: Tree 2 page 21: btreeInitPage() returns error code 11";
    expect(screen.getByText(check)).toBeTruthy();
    expect(screen.getByText("the disk is full")).toBeTruthy();
  });

  it("asks the node to try an instance again, and reads it again then", async () => {
    const fetch = node([troubled, { ...quiet, failed: [waiting] }]);
    render(Health, { administers: true });
    await fireEvent.click(await screen.findByRole("button", { name: "Try again: Speaker “kitchen”" }));
    expect(fetch).toHaveBeenCalledWith(
      "/api/v1/commands/plugin.restart",
      expect.objectContaining({ body: JSON.stringify({ kind: "output", name: "kitchen" }) }),
    );
    await waitFor(() => expect(screen.queryByRole("heading", { name: "Speaker “kitchen”" })).toBeNull());
    await fireEvent.click(
      screen.getByRole("button", { name: "Try again: Button panel “virtual-surface/0” of station “hall”" }),
    );
    expect(fetch).toHaveBeenCalledWith(
      "/api/v1/commands/plugin.restart",
      expect.objectContaining({
        body: JSON.stringify({ kind: "surface", name: "virtual-surface/0", station: "hall" }),
      }),
    );
  });

  it("removes the notice of a repair once the node cleared it", async () => {
    const fetch = node([troubled, { ...troubled, "state-replaced": undefined }]);
    render(Health, { administers: true });
    await fireEvent.click(await screen.findByRole("button", { name: "Remove notice" }));
    expect(fetch).toHaveBeenCalledWith(
      "/api/v1/commands/node.clear-state-replaced",
      expect.objectContaining({ method: "POST", body: "{}" }),
    );
    await waitFor(() =>
      expect(screen.queryByRole("heading", { name: "Jukelet repaired what it remembers" })).toBeNull(),
    );
  });

  const NOT_AUDITED = "nothing was cleared: the audit trail could not record it";

  it("says an instance that came back by itself as news, and another refusal in words for the household", async () => {
    node(
      [troubled],
      [
        [409, { kind: "conflict", message: "the output 'kitchen' does not fail now", reason: "not-failed" }],
        [503, { kind: "unavailable", message: NOT_AUDITED, reason: "not-audited" }],
      ],
    );
    render(Health, { administers: true });
    await fireEvent.click(await screen.findByRole("button", { name: "Try again: Speaker “kitchen”" }));
    expect((await screen.findByRole("status")).textContent?.trim()).toBe(
      "It works again already: Jukelet started it by itself.",
    );
    expect(screen.queryByRole("alert")).toBeNull();
    await fireEvent.click(screen.getByRole("button", { name: "Remove notice" }));
    const alert = await screen.findByRole("alert");
    expect(alert.querySelector("p")?.textContent).toBe(
      "Jukelet did not remove the notice, because it could not note down who asked. Try again in a while. If " +
        "this stays, tell whoever set up the jukebox.",
    );
    // The node's own words are behind "Details".
    expect(alert.querySelector("details .said")?.textContent).toBe(NOT_AUDITED);
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("does nothing more on a second press while the first runs", async () => {
    let answer: (response: Response) => void = () => {};
    const fetch = vi.fn(async (_address: string, request?: RequestInit) => {
      if (request?.method === "POST") {
        return new Promise<Response>((resolve) => (answer = resolve));
      }
      return new Response(JSON.stringify(troubled), { status: 200 });
    });
    vi.stubGlobal("fetch", fetch);
    render(Health, { administers: true });
    const button = await screen.findByRole("button", { name: "Try again: Speaker “kitchen”" });
    await fireEvent.click(button);
    expect(button.getAttribute("aria-disabled")).toBe("true");
    await fireEvent.click(button);
    const restarts = () => fetch.mock.calls.filter(([address]) => address.endsWith("/plugin.restart"));
    expect(restarts()).toHaveLength(1);
    // The other buttons still work meanwhile.
    expect(screen.getByRole("button", { name: "Remove notice" }).getAttribute("aria-disabled")).toBe("false");
    answer(new Response(JSON.stringify(null), { status: 200 }));
    await waitFor(() => expect(button.getAttribute("aria-disabled")).toBe("false"));
    await fireEvent.click(button);
    expect(restarts()).toHaveLength(2);
  });

  it("moves the focus to the next notice, or to the box, once the notice of a repair is removed", async () => {
    node([troubled, { ...troubled, "state-replaced": undefined }]);
    render(Health, { administers: true });
    (await screen.findByRole("button", { name: "Remove notice" })).focus();
    await fireEvent.click(screen.getByRole("button", { name: "Remove notice" }));
    const copies = screen.getByRole("heading", { name: "Jukelet cannot make copies of what it remembers" });
    await waitFor(() => expect(document.activeElement).toBe(copies));
    cleanup();

    node([troubled, { ...troubled, "state-replaced": undefined, "snapshots-failed": [] }]);
    render(Health, { administers: true });
    await fireEvent.click(await screen.findByRole("button", { name: "Remove notice" }));
    const box = screen.getByRole("heading", { name: "Needs attention" });
    await waitFor(() => expect(document.activeElement).toBe(box));
  });

  it("offers no button to a caller who does not administer the node, and says who can", async () => {
    const fetch = node([troubled]);
    render(Health);
    await screen.findByRole("heading", { name: "Needs attention" });
    expect(screen.queryAllByRole("button")).toEqual([]);
    expect(screen.getByText(/Whoever looks after Jukelet can have it try again\./)).toBeTruthy();
    expect(screen.getByText(/Whoever looks after Jukelet can remove this notice\./)).toBeTruthy();
    expect(fetch.mock.calls.every(([, request]) => request?.method !== "POST")).toBe(true);
  });

  it("asks the node again as time passes, and shows what changed", async () => {
    vi.useFakeTimers();
    const fetch = node([quiet, { ...quiet, failed: [waiting] }]);
    render(Health, { every: 1000 });
    await vi.advanceTimersByTimeAsync(0);
    expect(screen.queryByRole("heading", { name: "Needs attention" })).toBeNull();
    await vi.advanceTimersByTimeAsync(1000);
    expect(fetch).toHaveBeenCalledTimes(2);
    expect(screen.getByRole("heading", { name: "Needs attention" })).toBeTruthy();
  });
});
