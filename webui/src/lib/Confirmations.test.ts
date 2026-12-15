import { fireEvent, render, screen, within } from "@testing-library/svelte";
import { afterEach, describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import Confirmations from "./Confirmations.svelte";

type Answer = [number, unknown];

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

const confirmation = (id: string, operation: string, args: unknown, state = "pending", more = {}) => ({
  id,
  operation,
  arguments: args,
  user: "ada",
  token: "assistant",
  asked: "2026-12-14T18:00:00Z",
  expires: "2026-12-14T18:15:00Z",
  state,
  ...more,
});

const mode = confirmation("0a1b2c3d4e5f6071", "station.start-mode", { station: "kitchen", mode: "evening" });
const reset = confirmation("8091a2b3c4d5e6f7", "counters.reset", { profile: "mia", counter: "stories" });

afterEach(() => vi.unstubAllGlobals());

describe("what waits for a person to confirm it", () => {
  it("says what each call would do, and approves one exactly by its identifier", async () => {
    const fetch = node({
      "confirmation.list": [
        [200, { confirmations: [mode, reset] }],
        [200, { confirmations: [{ ...mode, state: "done", "decided-by": "ada" }, reset] }],
      ],
      "confirmation.approve": [[200, { ...mode, state: "done", "decided-by": "ada" }]],
    });
    render(Confirmations);
    const waiting = await screen.findByRole("list", { name: "Waiting" });
    expect(within(waiting).getByText("Start the mode “evening” on kitchen")).toBeTruthy();
    expect(
      within(waiting).getByText("Reset today's count of “stories” for mia, so the limit allows more"),
    ).toBeTruthy();
    expect(within(waiting).getAllByText(/Asked by ada's program “assistant”/)).toHaveLength(2);

    await fireEvent.click(screen.getByRole("button", { name: "Approve: Start the mode “evening” on kitchen" }));
    expect((await screen.findByRole("status")).textContent).toBe(
      "Start the mode “evening” on kitchen: approved by ada, and done.",
    );
    expect(sent(fetch, "confirmation.approve")).toEqual([{ id: "0a1b2c3d4e5f6071" }]);
    expect(sent(fetch, "confirmation.deny")).toEqual([]);
    const lately = await screen.findByRole("list", { name: "Lately" });
    expect(within(lately).getByText(/Approved by ada, and done/)).toBeTruthy();
  });

  it("denies one, and says why the node refused an answer", async () => {
    const fetch = node({
      "confirmation.list": [[200, { confirmations: [reset] }]],
      "confirmation.deny": [
        [409, { kind: "conflict", message: "the confirmation no longer waits", reason: "not-pending" }],
      ],
    });
    render(Confirmations);
    await fireEvent.click(
      await screen.findByRole("button", {
        name: "Deny: Reset today's count of “stories” for mia, so the limit allows more",
      }),
    );
    expect((await screen.findByRole("alert")).textContent).toContain("the confirmation no longer waits");
    expect(sent(fetch, "confirmation.deny")).toEqual([{ id: "8091a2b3c4d5e6f7" }]);
    expect(sent(fetch, "confirmation.approve")).toEqual([]);
  });

  it("says what a new token may do, as which profiles and until when, and what period a deletion takes", async () => {
    node({
      "confirmation.list": [
        [
          200,
          {
            confirmations: [
              confirmation("3333333333333333", "token.make", {
                name: "helper",
                scopes: ["read", "administration"],
                profiles: ["mia"],
                days: 7,
              }),
              confirmation("4444444444444444", "token.make", { name: "plain", scopes: ["control"] }),
              confirmation(
                "4545454545454545",
                "token.make",
                { name: "ending", scopes: ["read"] },
                "pending",
                { "token-ends": "2027-01-13T18:00:00Z" },
              ),
              confirmation("5555555555555555", "history.delete", {
                profile: "mia",
                from: "2026-12-01",
                to: "2026-12-07",
              }),
              confirmation("6666666666666666", "history.delete", { profile: "leo" }),
            ],
          },
        ],
      ],
    });
    render(Confirmations);
    const waiting = await screen.findByRole("list", { name: "Waiting" });
    expect(
      within(waiting).getByText(
        "Make a new token “helper” for ada, which may see what was played, change screens, cards and the " +
          "jukebox's setup, only as mia, for 7 days",
      ),
    ).toBeTruthy();
    expect(
      within(waiting).getByText(
        "Make a new token “plain” for ada, which may control playback, as every profile ada may, for 90 days",
      ),
    ).toBeTruthy();
    const ends = new Date("2027-01-13T18:00:00Z").toLocaleDateString([], {
      year: "numeric",
      month: "long",
      day: "numeric",
    });
    expect(
      within(waiting).getByText(
        `Make a new token “ending” for ada, which may see what was played, as every profile ada may, until ${ends}`,
      ),
    ).toBeTruthy();
    expect(within(waiting).getByText("Delete what mia listened to from 2026-12-01 to 2026-12-07")).toBeTruthy();
    expect(within(waiting).getByText("Delete what leo listened to, all of it")).toBeTruthy();
  });

  it("names whose token, which plugin and station, which gesture and which change a call acts on", async () => {
    node({
      "confirmation.list": [
        [
          200,
          {
            confirmations: [
              confirmation("7777777777777777", "token.revoke", { user: "bob", name: "kitchen" }),
              confirmation("8888888888888888", "token.revoke", { name: "helper" }),
              confirmation("9999999999999999", "plugin.restart", { kind: "output", name: "speaker", station: "hall" }),
              confirmation("aaaaaaaaaaaaaaaa", "surface.press", { surface: "deck", key: 3, gesture: "long-press" }),
              confirmation("bbbbbbbbbbbbbbbb", "config.revert", { step: "chg_made-up" }),
            ],
          },
        ],
      ],
    });
    render(Confirmations);
    const waiting = await screen.findByRole("list", { name: "Waiting" });
    expect(within(waiting).getByText("Revoke bob's token “kitchen”")).toBeTruthy();
    expect(within(waiting).getByText("Revoke ada's token “helper”")).toBeTruthy();
    expect(within(waiting).getByText("Start the speaker “speaker” of hall anew")).toBeTruthy();
    expect(within(waiting).getByText("Long-press key 3 of deck, which starts or ends a mode")).toBeTruthy();
    expect(
      within(waiting).getByText("Take back the change “chg_made-up” of the household's settings"),
    ).toBeTruthy();
  });

  it("says which screen, tile, key and behaviour a change of the screens acts on", async () => {
    const switchTo = { do: "profile.switch", with: { profile: "leo" } };
    node({
      "confirmation.list": [
        [
          200,
          {
            confirmations: [
              confirmation("c000000000000001", "screen.remove", { screen: "bedtime" }),
              confirmation("c000000000000002", "tile.remove", { screen: "stories", tile: "rain" }),
              confirmation("c000000000000003", "tile.bind", {
                screen: "stories",
                tile: "calm",
                gesture: "long-press",
                action: [{ do: "say.time" }, switchTo],
              }),
              confirmation("c000000000000004", "tile.add", {
                screen: "stories",
                label: "Lights",
                content: { action: { do: "http.request", with: { request: "lights-off" } } },
              }),
              confirmation("c000000000000005", "tile.update", {
                screen: "stories",
                tile: "calm",
                content: { action: { do: "mode.start", with: { mode: "evening" } } },
              }),
              confirmation("c000000000000006", "tile.hide-for", { screen: "stories", tile: "calm", profile: "leo" }),
              confirmation("c000000000000007", "tile.show-for", { screen: "stories", tile: "calm", profile: "leo" }),
              confirmation("c000000000000008", "behaviour.set", {
                behaviour: "core.next",
                value: "group",
                profile: "leo",
                "item-type": "album",
              }),
              confirmation("c000000000000009", "behaviour.clear", { behaviour: "core.next", profile: "leo" }),
            ],
          },
        ],
      ],
    });
    render(Confirmations);
    const waiting = await screen.findByRole("list", { name: "Waiting" });
    for (const said of [
      "Remove the screen “bedtime” and its tiles",
      "Remove the tile “rain” from the screen “stories”",
      "Long-press the tile “calm” of the screen “stories” to do this: do “say.time”, then switch to the profile leo",
      "Add a tile “Lights” to the screen “stories”, which will do this: send the request “lights-off”",
      "Change the tile “calm” of the screen “stories”, which will do this: start the mode “evening”",
      "Hide the tile “calm” of the screen “stories” from leo",
      "Show the tile “calm” of the screen “stories” to leo again",
      "Set “core.next” to \"group\" on every album, for leo",
      "Take the value of “core.next” away for leo",
    ]) {
      expect(within(waiting).getByText(said)).toBeTruthy();
    }
  });

  it("says which profile, collection and rule a change of them acts on", async () => {
    node({
      "confirmation.list": [
        [
          200,
          {
            confirmations: [
              confirmation("c000000000000011", "profile.create", { name: "Ola", home: "stories" }),
              confirmation("c000000000000012", "profile.update", { profile: "leo", "volume-max": 40 }),
              confirmation("c000000000000013", "profile.remove", { profile: "leo" }),
              confirmation("c000000000000014", "profile.attach-screen", { profile: "leo", screen: "calm" }),
              confirmation("c000000000000015", "profile.detach-screen", { profile: "leo", screen: "calm" }),
              confirmation("c000000000000016", "profile.set-home", { profile: "leo", screen: "calm" }),
              confirmation("c000000000000017", "collection.remove", { collection: "tales" }),
              confirmation("c000000000000018", "rule.add", {
                template: "daily-count-limit",
                scope: { profile: "leo" },
                with: { limit: 3 },
              }),
              confirmation("c000000000000019", "rule.update", { rule: "bedtime", mode: "quiet", scope: "household" }),
              confirmation("c00000000000001a", "rule.remove", { rule: "bedtime" }),
              confirmation("c00000000000001b", "item.update", { item: "itm_1", profile: "leo", label: "Rain" }),
            ],
          },
        ],
      ],
    });
    render(Confirmations);
    const waiting = await screen.findByRole("list", { name: "Waiting" });
    for (const said of [
      "Make a new profile “Ola”, whose home screen is “stories”",
      "Change the profile leo: loudest volume: 40%",
      "Remove the profile leo and its own settings; what it listened to is kept",
      "Let leo see the screen “calm”",
      "Take the screen “calm” away from leo",
      "Make “calm” the home screen of leo",
      "Remove the collection “tales”",
      "Add a rule “so many items a day” for the profile leo: limit: 3",
      "Change the rule “bedtime” of the mode “quiet”, so it binds for the whole household",
      "Remove the rule “bedtime”",
      "Change the item itm_1, for leo: label: “Rain”",
    ]) {
      expect(within(waiting).getByText(said)).toBeTruthy();
    }
  });

  it("says every field a change of a profile or a rule sets, and every one it takes away", async () => {
    node({
      "confirmation.list": [
        [
          200,
          {
            confirmations: [
              confirmation("c000000000000021", "profile.update", {
                profile: "leo",
                name: "Leo B",
                icon: { emoji: "🦁" },
                language: "pl",
                history: false,
                statistics: true,
                return: { "after-inactivity": "30m", "stay-while-own-session-plays": true },
                unset: ["voice", "volume-max"],
              }),
              confirmation("c000000000000022", "rule.add", {
                template: "daily-time-limit",
                scope: { profile: "leo" },
                with: { minutes: 45, types: ["podcast"] },
              }),
              confirmation("c000000000000023", "rule.update", {
                rule: "bedtime",
                with: { after: "30m" },
                unset: ["fade"],
              }),
            ],
          },
        ],
      ],
    });
    render(Confirmations);
    const waiting = await screen.findByRole("list", { name: "Waiting" });
    for (const said of [
      "Change the profile leo: name: “Leo B”; icon: (emoji: “🦁”); language: “pl”; keeps its history: no; " +
        "keeps statistics: yes; goes back to the station's profile: (after no one pressed a key for: “30m”, " +
        "waits while its own music plays: yes); takes away: voice, loudest volume",
      "Add a rule “so many minutes a day” for the profile leo: minutes: 45; types: “podcast”",
      "Change the rule “bedtime”: after: “30m”; takes away: fade",
    ]) {
      expect(within(waiting).getByText(said)).toBeTruthy();
    }
  });

  it("shows every field of each command of profiles, items, collections and rules", async () => {
    // The fields come from the API's published document, so that a field a command is given later fails here until
    // its description shows it.
    const document = JSON.parse(readFileSync(join(import.meta.dirname, "../../../schemas/openapi.json"), "utf8"));
    const commands = Object.keys(document.paths)
      .map((path) => path.replace(/^\/api\/v1\/commands\//, ""))
      .filter((name) => /^(profile|item|collection|rule)\./.test(name) && name !== "profile.favourites");
    expect(commands).toHaveLength(15);
    const asked = commands.map((operation, at) => {
      const reference: string = document.paths[`/api/v1/commands/${operation}`].post.requestBody.content[
        "application/json"
      ].schema.$ref;
      const schema = document.components.schemas[reference.replace("#/components/schemas/", "")];
      const fields = Object.keys(schema.properties).filter(
        (name) => !["dry-run", "session", "description"].includes(name),
      );
      // Each value names its call and its field, so that each call's own description is checked.
      const mark = (name: string) => `v${at}x-${name}`;
      const args: Record<string, unknown> = {};
      for (const name of fields) {
        args[name] =
          name === "unset"
            ? [mark(name)]
            : name === "with"
              ? { [mark(name)]: 1 }
              : name === "scope"
                ? { profile: mark(name) }
                : mark(name);
      }
      const id = `d${String(at).padStart(15, "0")}`;
      return { operation, fields, mark, call: confirmation(id, operation, args) };
    });
    node({ "confirmation.list": [[200, { confirmations: asked.map(({ call }) => call) }]] });
    render(Confirmations);
    const waiting = await screen.findByRole("list", { name: "Waiting" });
    const said = within(waiting)
      .getAllByRole("listitem")
      .map((item) => item.textContent ?? "");
    for (const { operation, fields, mark } of asked) {
      const own = said.find((text) => text.includes(mark(fields[0] ?? "")));
      expect(own, operation).toBeTruthy();
      for (const name of fields) {
        expect(own, `${operation}: ${name}`).toContain(mark(name));
      }
    }
  });

  it("says when nothing waits, and what became of those that ended", async () => {
    node({
      "confirmation.list": [
        [
          200,
          {
            confirmations: [
              confirmation("1111111111111111", "station.stop-mode", { station: "kitchen" }, "expired"),
              confirmation("2222222222222222", "token.make", { name: "more", scopes: ["read"] }, "failed", {
                "decided-by": "ada",
                error: { kind: "permission", message: "the token was revoked", reason: "token-not-valid" },
              }),
            ],
          },
        ],
      ],
    });
    render(Confirmations);
    expect(await screen.findByText("Nothing waits for you.")).toBeTruthy();
    const lately = screen.getByRole("list", { name: "Lately" });
    expect(within(lately).getByText("End the mode on kitchen")).toBeTruthy();
    expect(within(lately).getByText(/Nobody answered in time, so it was not done/)).toBeTruthy();
    expect(within(lately).getByText(/Approved by ada, but not done: the token was revoked/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^Approve/ })).toBeNull();
  });
});
