import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Override } from "./api";
import Overrides from "./Overrides.svelte";

const label: Override = {
  path: ["screens", "stories", "placements", "sam", "label"],
  effect: "changes",
  before: "Sam",
  after: "Fireman Sam",
  defined: { layer: "files", document: "home.d/library.yaml", line: 11, column: 32 },
};
const brightness: Override = { path: ["stations", "demo", "brightness"], effect: "adds", after: 40 };

/** A node that answers the list of overrides, and takes commands. */
function node(answers: Array<[number, unknown]>) {
  const fetch = vi.fn(async (_address: string, request?: RequestInit) => {
    if (request?.method === "POST") {
      return new Response("null", { status: 200 });
    }
    const [status, body] = (answers.length > 1 ? answers.shift() : answers[0]) ?? [500, null];
    return new Response(JSON.stringify(body), { status });
  });
  vi.stubGlobal("fetch", fetch);
  return fetch;
}

afterEach(() => vi.unstubAllGlobals());

describe("what was changed through the node", () => {
  it("lists each override with what it does and where the value is defined", async () => {
    node([[200, { overrides: [label, brightness] }]]);
    render(Overrides);
    await screen.findByRole("heading", { name: "Changed here" });
    const items = screen.getAllByRole("listitem").map((item) => item.textContent?.replace(/\s+/g, " ").trim());
    expect(items[0]).toContain("screens › stories › placements › sam › label");
    expect(items[0]).toContain("Sam → Fireman Sam");
    // S-25: the panel shows that the value is defined in a file.
    expect(items[0]).toContain("Defined in the file home.d/library.yaml, line 11; that file is not changed.");
    expect(items[1]).toContain("added: 40");
    expect(items[1]).not.toContain("Defined in");
  });

  it("takes an override back with a change that drops it, and reads the list again", async () => {
    const fetch = node([
      [200, { overrides: [label] }],
      [200, { overrides: [] }],
    ]);
    render(Overrides);
    const button = await screen.findByRole("button", { name: "Take back screens stories placements sam label" });
    await fireEvent.click(button);
    expect(fetch).toHaveBeenCalledWith(
      "/api/v1/commands/config.change",
      expect.objectContaining({ body: JSON.stringify({ edits: [{ drop: { path: label.path } }] }) }),
    );
    await waitFor(() => expect(screen.queryByRole("heading", { name: "Changed here" })).toBeNull());
  });

  it("shows nothing on a node without the household's documents", async () => {
    const fetch = node([[503, { kind: "unavailable", message: "no documents", reason: "no-configuration-files" }]]);
    const { container } = render(Overrides);
    await waitFor(() => expect(fetch).toHaveBeenCalled());
    expect(container.textContent?.trim()).toBe("");
  });

  it("says what the node says when the list cannot be read", async () => {
    node([[503, { kind: "unavailable", message: "home.yaml: the file cannot be read", reason: "unreadable" }]]);
    render(Overrides);
    expect((await screen.findByRole("alert")).textContent).toBe("home.yaml: the file cannot be read");
  });

  it("forgets a problem once the list can be read again", async () => {
    node([
      [503, { kind: "unavailable", message: "home.yaml:3:1: unclosed bracket", reason: "unreadable-configuration" }],
      [200, { overrides: [brightness] }],
    ]);
    const { rerender } = render(Overrides, { version: 0 });
    await screen.findByRole("alert");
    await rerender({ version: 1 });
    await screen.findByText("added: 40");
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("lists two overrides of one path, as a map that is removed and added again has", async () => {
    const path = ["screens", "music"];
    node([[200, { overrides: [{ path, effect: "removes", before: { name: "Music" } }, { path, effect: "adds", after: {} }] }]]);
    render(Overrides);
    await screen.findByRole("heading", { name: "Changed here" });
    expect(screen.getAllByRole("listitem")).toHaveLength(2);
  });

  it("reads the list again when the node may have changed", async () => {
    const fetch = node([
      [200, { overrides: [] }],
      [200, { overrides: [brightness] }],
    ]);
    const { rerender } = render(Overrides, { version: 0 });
    await waitFor(() => expect(fetch).toHaveBeenCalledTimes(1));
    await rerender({ version: 1 });
    await screen.findByText("added: 40");
  });
});
