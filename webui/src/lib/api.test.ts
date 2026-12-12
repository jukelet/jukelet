import { afterEach, describe, expect, it, vi } from "vitest";
import * as api from "./api";

function answering(status: number, body: unknown) {
  const fetch = vi.fn(
    async () => new Response(JSON.stringify(body), { status }),
  );
  vi.stubGlobal("fetch", fetch);
  return fetch;
}

afterEach(() => vi.unstubAllGlobals());

describe("the API as the page calls it", () => {
  it("asks queries with their fields as parameters", async () => {
    const fetch = answering(200, { output: "demo/browser", now: null });
    await expect(api.nowPlaying("demo/browser")).resolves.toEqual({
      output: "demo/browser",
      now: null,
    });
    expect(fetch).toHaveBeenCalledWith(
      "/api/v1/queries/playback.now-playing?output=demo%2Fbrowser",
    );

    await api.screen("deck");
    expect(fetch).toHaveBeenLastCalledWith(
      "/api/v1/queries/surface.screen?surface=deck",
    );
    await api.overview();
    expect(fetch).toHaveBeenLastCalledWith("/api/v1/queries/node.overview");
  });

  it("sends commands as JSON", async () => {
    const fetch = answering(200, null);
    await api.press("deck", 3);
    expect(fetch).toHaveBeenLastCalledWith("/api/v1/commands/surface.press", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ surface: "deck", key: 3 }),
    });
    await api.press("deck", 3, "long-press");
    expect(fetch).toHaveBeenLastCalledWith(
      "/api/v1/commands/surface.press",
      expect.objectContaining({
        body: JSON.stringify({
          surface: "deck",
          key: 3,
          gesture: "long-press",
        }),
      }),
    );
    await api.stop("demo/browser");
    expect(fetch).toHaveBeenLastCalledWith(
      "/api/v1/commands/playback.stop",
      expect.objectContaining({
        body: JSON.stringify({ output: "demo/browser" }),
      }),
    );
  });

  it("turns the node's error into an error with its kind and reason", async () => {
    answering(503, {
      kind: "unavailable",
      message: "there is no surface 'kitchen'",
      reason: "no-such-surface",
    });
    const failure = await api
      .screen("kitchen")
      .catch((error: unknown) => error);
    expect(failure).toBeInstanceOf(api.ApiError);
    expect(failure).toMatchObject({
      kind: "unavailable",
      reason: "no-such-surface",
      message: "there is no surface 'kitchen'",
    });
  });

  it("says something useful when the answer is not the node's", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(
        async () => new Response("<html>Bad Gateway</html>", { status: 502 }),
      ),
    );
    await expect(api.overview()).rejects.toMatchObject({
      kind: "unavailable",
      message: "the node answered 502",
    });
  });

  it("sends the session's anti-forgery token with every command once signed in", async () => {
    const fetch = answering(200, {
      caller: "user",
      user: "ada",
      role: "administrator",
      "anti-forgery": "f00d",
      "setup-needed": false,
    });
    await expect(api.signIn("ada", "made-up password")).resolves.toMatchObject({ user: "ada" });
    expect(fetch).toHaveBeenLastCalledWith("/api/v1/commands/session.sign-in", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ name: "ada", password: "made-up password" }),
    });
    await api.stop("demo/browser");
    expect(fetch).toHaveBeenLastCalledWith(
      "/api/v1/commands/playback.stop",
      expect.objectContaining({
        headers: { "Content-Type": "application/json", "jukelet-anti-forgery": "f00d" },
      }),
    );

    // Signed out, the page has no token to send.
    answering(200, { caller: "nobody", "setup-needed": false });
    await api.signOut();
    const after = answering(200, null);
    await api.stop("demo/browser");
    expect(after).toHaveBeenLastCalledWith(
      "/api/v1/commands/playback.stop",
      expect.objectContaining({ headers: { "Content-Type": "application/json" } }),
    );
  });

  it("tells the page when the node no longer knows its session, and not when a sign-in fails", async () => {
    const signedOut = vi.fn();
    api.onSignedOut(signedOut);
    answering(401, { kind: "authentication", message: "the name or the password is wrong", reason: "sign-in-failed" });
    await expect(api.signIn("ada", "wrong")).rejects.toMatchObject({ reason: "sign-in-failed" });
    expect(signedOut).not.toHaveBeenCalled();

    answering(401, { kind: "authentication", message: "'node.overview' needs a signed-in user", reason: "not-signed-in" });
    await expect(api.overview()).rejects.toMatchObject({ kind: "authentication" });
    expect(signedOut).toHaveBeenCalledOnce();
    api.onSignedOut(undefined);
  });

  it("finishes the setup and answers the new administrator's session", async () => {
    const fetch = vi.fn(async (address: string) =>
      address.endsWith("setup.finish")
        ? new Response(JSON.stringify({ name: "ada", role: "administrator", "own-profiles": [], "permitted-profiles": [] }))
        : new Response(JSON.stringify({ caller: "user", user: "ada", role: "administrator", "anti-forgery": "beef", "setup-needed": false })),
    );
    vi.stubGlobal("fetch", fetch);
    await expect(api.finishSetup("7KQM-2XRB", "ada", "made-up password")).resolves.toMatchObject({
      caller: "user",
      user: "ada",
    });
    expect(fetch.mock.calls.map(([address]) => address)).toEqual([
      "/api/v1/commands/setup.finish",
      "/api/v1/queries/session.status",
    ]);
  });

  it("knows where a tile's image is", () => {
    expect(api.tileUrl("0123abcd")).toBe("/api/v1/tiles/0123abcd");
  });
});
