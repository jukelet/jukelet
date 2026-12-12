import { fireEvent, render, screen } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import SignIn from "./SignIn.svelte";

afterEach(() => vi.unstubAllGlobals());

/** A node that answers the sign-in with `status` and `body`. */
function node(status: number, body: unknown) {
  const fetch = vi.fn(async () => new Response(JSON.stringify(body), { status }));
  vi.stubGlobal("fetch", fetch);
  return fetch;
}

async function signIn(name: string, password: string): Promise<void> {
  await fireEvent.input(screen.getByLabelText("Name"), { target: { value: name } });
  await fireEvent.input(screen.getByLabelText("Password"), { target: { value: password } });
  await fireEvent.click(screen.getByRole("button", { name: "Sign in" }));
}

describe("signing in", () => {
  it("signs in with the name and the password and hands the session on", async () => {
    const session = { caller: "user", user: "ada", role: "member", "anti-forgery": "f00d", "setup-needed": false };
    const fetch = node(200, session);
    const onsignedin = vi.fn();
    render(SignIn, { onsignedin });
    await signIn(" ada ", "made-up password");
    await vi.waitFor(() => expect(onsignedin).toHaveBeenCalledWith(session));
    expect(fetch).toHaveBeenCalledWith(
      "/api/v1/commands/session.sign-in",
      expect.objectContaining({ body: JSON.stringify({ name: "ada", password: "made-up password" }) }),
    );
  });

  it("says that the name or the password is wrong, without saying which, and empties the password", async () => {
    node(401, { kind: "authentication", message: "the name or the password is wrong", reason: "sign-in-failed" });
    const onsignedin = vi.fn();
    render(SignIn, { onsignedin });
    await signIn("ada", "not the password");
    expect((await screen.findByRole("alert")).textContent).toContain("The name or the password is wrong.");
    expect((screen.getByLabelText("Password") as HTMLInputElement).value).toBe("");
    expect(onsignedin).not.toHaveBeenCalled();
  });

  it("says how long to wait after too many tries", async () => {
    node(429, {
      kind: "throttled",
      message: "too many tries failed; try again in 2 seconds",
      reason: "too-many-attempts",
    });
    render(SignIn, { onsignedin: vi.fn() });
    await signIn("ada", "not the password");
    expect((await screen.findByRole("alert")).textContent).toContain("try again in 2 seconds");
  });
});
