import { render, screen } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import App from "./App.svelte";

afterEach(() => vi.unstubAllGlobals());

function node(session: unknown) {
  vi.stubGlobal(
    "fetch",
    vi.fn(async () => new Response(JSON.stringify(session))),
  );
}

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
