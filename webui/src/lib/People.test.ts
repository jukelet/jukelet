import { fireEvent, render, screen, waitFor, within } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import People from "./People.svelte";

type Answer = [number, unknown];

const user = (name: string, role: string) => ({ name, role, "own-profiles": [], "permitted-profiles": [] });

/** A node that answers each operation with what `answers` has for it, the last answer again once the others are used. */
function node(answers: Record<string, Answer[]>) {
  const fetch = vi.fn(async (address: string, _request?: RequestInit) => {
    const name = address.replace(/^\/api\/v1\/(queries|commands)\//, "").replace(/\?.*$/, "");
    const queue = answers[name] ?? [[200, null]];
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

afterEach(() => vi.unstubAllGlobals());

describe("the people who sign in", () => {
  it("adds someone with a role and a password typed twice", async () => {
    const fetch = node({
      "user.list": [
        [200, { users: [user("ada", "administrator")] }],
        [200, { users: [user("ada", "administrator"), user("bob", "guest")] }],
      ],
      "user.create": [[200, user("bob", "guest")]],
    });
    render(People, { me: "ada" });
    expect(await screen.findByText("ada (you)")).toBeTruthy();
    const form = screen.getByRole("form", { name: "Add someone" });
    await fireEvent.input(within(form).getByLabelText(/^Name/), { target: { value: "bob" } });
    await fireEvent.change(within(form).getByLabelText("Role"), { target: { value: "guest" } });
    await fireEvent.input(within(form).getByLabelText("Password"), { target: { value: "made-up password" } });
    await fireEvent.input(within(form).getByLabelText("Password again"), { target: { value: "made-up passwort" } });
    await fireEvent.click(within(form).getByRole("button", { name: "Add" }));
    expect(within(form).getByRole("alert").textContent).toBe("The two passwords differ.");
    expect(sent(fetch, "user.create")).toEqual([]);

    await fireEvent.input(within(form).getByLabelText("Password again"), { target: { value: "made-up password" } });
    await fireEvent.click(within(form).getByRole("button", { name: "Add" }));
    expect(await screen.findByText("bob can sign in now.")).toBeTruthy();
    expect(sent(fetch, "user.create")).toEqual([{ name: "bob", role: "guest", password: "made-up password" }]);
    expect(await screen.findByText("bob")).toBeTruthy();
  });

  it("gives another role, and says when the node keeps its last administrator", async () => {
    const fetch = node({
      "user.list": [[200, { users: [user("ada", "administrator"), user("bob", "member")] }]],
      "user.set-role": [
        [200, null],
        [409, { kind: "conflict", message: "ada is the last administrator", reason: "last-administrator" }],
      ],
    });
    render(People, { me: "ada" });
    await fireEvent.change(await screen.findByLabelText("Role of bob"), { target: { value: "guest" } });
    expect(await screen.findByText("bob is guest now.")).toBeTruthy();
    await fireEvent.change(screen.getByLabelText("Role of ada"), { target: { value: "member" } });
    expect((await screen.findByRole("alert")).textContent).toContain("ada is the last administrator");
    expect(sent(fetch, "user.set-role")).toEqual([
      { name: "bob", role: "guest" },
      { name: "ada", role: "member" },
    ]);
  });

  it("removes someone once it is confirmed", async () => {
    const fetch = node({
      "user.list": [
        [200, { users: [user("ada", "administrator"), user("bob", "member")] }],
        [200, { users: [user("ada", "administrator")] }],
      ],
      "user.remove": [[200, null]],
    });
    render(People, { me: "ada" });
    await fireEvent.click(await screen.findByRole("button", { name: "Remove bob" }));
    expect(sent(fetch, "user.remove")).toEqual([]);
    await fireEvent.click(screen.getByRole("button", { name: "Keep" }));
    await fireEvent.click(screen.getByRole("button", { name: "Remove bob" }));
    await fireEvent.click(screen.getByRole("button", { name: "Remove" }));
    expect(await screen.findByText("bob is removed and signed out everywhere.")).toBeTruthy();
    expect(sent(fetch, "user.remove")).toEqual([{ name: "bob" }]);
    await waitFor(() => expect(screen.queryByText("bob")).toBeNull());
  });

  it("asks for the current password when one sets its own, and for none when it sets another's", async () => {
    const fetch = node({
      "user.list": [[200, { users: [user("ada", "administrator"), user("bob", "member")] }]],
      "user.set-password": [
        [401, { kind: "authentication", message: "wrong", reason: "current-password-wrong" }],
        [200, null],
        [200, null],
      ],
    });
    render(People, { me: "ada" });
    await fireEvent.click(await screen.findByRole("button", { name: "Change your password" }));
    const own = screen.getByRole("form", { name: "Your password" });
    await fireEvent.input(within(own).getByLabelText("Current password"), { target: { value: "not the password" } });
    await fireEvent.input(within(own).getByLabelText("New password"), { target: { value: "a new made-up one" } });
    await fireEvent.input(within(own).getByLabelText("New password again"), { target: { value: "a new made-up one" } });
    await fireEvent.click(within(own).getByRole("button", { name: "Set the password" }));
    expect((await within(own).findByRole("alert")).textContent).toBe("The current password is wrong.");
    await fireEvent.input(within(own).getByLabelText("Current password"), { target: { value: "made-up password" } });
    await fireEvent.click(within(own).getByRole("button", { name: "Set the password" }));
    expect(await within(own).findByText("Your password is changed.")).toBeTruthy();

    await fireEvent.click(screen.getByRole("button", { name: "Set a password" }));
    const bobs = screen.getByRole("form", { name: "Password of bob" });
    expect(within(bobs).queryByLabelText("Current password")).toBeNull();
    await fireEvent.input(within(bobs).getByLabelText("New password"), { target: { value: "bob's made-up one" } });
    await fireEvent.input(within(bobs).getByLabelText("New password again"), { target: { value: "bob's made-up one" } });
    await fireEvent.click(within(bobs).getByRole("button", { name: "Set the password" }));
    expect(await within(bobs).findByText(/The password of bob is changed/)).toBeTruthy();
    expect(sent(fetch, "user.set-password")).toEqual([
      { name: "ada", password: "a new made-up one", "current-password": "not the password" },
      { name: "ada", password: "a new made-up one", "current-password": "made-up password" },
      { name: "bob", password: "bob's made-up one" },
    ]);
  });
});
