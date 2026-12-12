import { fireEvent, render, screen } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import Setup from "./Setup.svelte";

afterEach(() => vi.unstubAllGlobals());

const session = { caller: "user", user: "ada", role: "administrator", "anti-forgery": "f00d", "setup-needed": false };
const ada = { name: "ada", role: "administrator", "own-profiles": [], "permitted-profiles": [] };

/** A node without users: `finished` is what it answers the setup with. */
function node(finished: [number, unknown] = [200, ada]) {
  const fetch = vi.fn(async (address: string) => {
    if (address.endsWith("setup.finish")) {
      return new Response(JSON.stringify(finished[1]), { status: finished[0] });
    }
    if (address.endsWith("setup.show-code")) {
      return new Response("null");
    }
    return new Response(JSON.stringify(session));
  });
  vi.stubGlobal("fetch", fetch);
  return fetch;
}

async function fill(code: string, name: string, password: string, again: string): Promise<void> {
  await fireEvent.input(screen.getByLabelText("Setup code"), { target: { value: code } });
  await fireEvent.input(screen.getByLabelText("Name"), { target: { value: name } });
  await fireEvent.input(screen.getByLabelText("Password"), { target: { value: password } });
  await fireEvent.input(screen.getByLabelText("Password again"), { target: { value: again } });
  await fireEvent.click(screen.getByRole("button", { name: "Set up" }));
}

describe("setting up a node without users", () => {
  it("makes the first administrator with the setup code and hands its session on", async () => {
    const fetch = node();
    const onsetup = vi.fn();
    render(Setup, { onsetup });
    await fill(" 7kqm-2xrb ", "ada", "made-up password", "made-up password");
    await vi.waitFor(() => expect(onsetup).toHaveBeenCalledWith(session));
    expect(fetch).toHaveBeenCalledWith(
      "/api/v1/commands/setup.finish",
      expect.objectContaining({
        body: JSON.stringify({ code: "7KQM-2XRB", name: "ada", password: "made-up password" }),
      }),
    );
  });

  it("asks nothing when the two passwords differ", async () => {
    const fetch = node();
    render(Setup, { onsetup: vi.fn() });
    await fill("7KQM-2XRB", "ada", "made-up password", "made-up passwort");
    expect((await screen.findByRole("alert")).textContent).toContain("The two passwords differ.");
    expect(fetch).not.toHaveBeenCalled();
  });

  it("says when the code is not the setup code", async () => {
    node([403, { kind: "permission", message: "the setup code is wrong", reason: "setup-code-wrong" }]);
    const onsetup = vi.fn();
    render(Setup, { onsetup });
    await fill("0000-0000", "ada", "made-up password", "made-up password");
    expect((await screen.findByRole("alert")).textContent).toContain("That is not the setup code.");
    expect(onsetup).not.toHaveBeenCalled();
  });

  it("has the node show its code on the device", async () => {
    const fetch = node();
    render(Setup, { onsetup: vi.fn() });
    await fireEvent.click(screen.getByRole("button", { name: "Show the code on the device" }));
    expect((await screen.findByRole("status")).textContent).toContain("The code is on the device's keys now.");
    expect(fetch).toHaveBeenCalledWith("/api/v1/commands/setup.show-code", expect.objectContaining({ body: "{}" }));
  });
});
