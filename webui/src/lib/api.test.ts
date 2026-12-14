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
    api.onSessionChanged(signedOut);
    answering(401, { kind: "authentication", message: "the name or the password is wrong", reason: "sign-in-failed" });
    await expect(api.signIn("ada", "wrong")).rejects.toMatchObject({ reason: "sign-in-failed" });
    expect(signedOut).not.toHaveBeenCalled();

    answering(401, { kind: "authentication", message: "'node.overview' needs a signed-in user", reason: "not-signed-in" });
    await expect(api.overview()).rejects.toMatchObject({ kind: "authentication" });
    expect(signedOut).toHaveBeenCalledOnce();
    expect(signedOut).toHaveBeenCalledWith();
    api.onSessionChanged(undefined);
  });

  /** A node whose answers to each address are given in turn, and the anti-forgery token each command sent. */
  function answeringInTurn(answers: Record<string, [number, unknown][]>) {
    const sent: (string | undefined)[] = [];
    const fetch = vi.fn(async (address: string, init?: RequestInit) => {
      const name = address.split("/").pop()!.split("?")[0]!;
      if (init?.method === "POST") {
        sent.push((init.headers as Record<string, string>)["jukelet-anti-forgery"]);
      }
      const [status, body] = answers[name]!.shift()!;
      return new Response(JSON.stringify(body), { status });
    });
    vi.stubGlobal("fetch", fetch);
    return sent;
  }

  const session = (user: string, token: string) => ({
    caller: "user",
    user,
    role: "administrator",
    "anti-forgery": token,
    "setup-needed": false,
  });
  const staleToken: [number, unknown] = [
    403,
    { kind: "permission", message: "a command of a session comes from the node's page", reason: "anti-forgery" },
  ];

  it("sends a command again with the token of the session the browser has now, after another tab signed in again", async () => {
    const told = vi.fn();
    api.onSessionChanged(told);
    answeringInTurn({ "session.sign-in": [[200, session("ada", "f00d")]] });
    await api.signIn("ada", "made-up password");
    const sent = answeringInTurn({
      "playback.stop": [staleToken, [200, null]],
      "session.status": [[200, session("ada", "beef")]],
    });
    await expect(api.stop("demo/browser")).resolves.toBeNull();
    expect(sent).toEqual(["f00d", "beef"]);
    expect(told).not.toHaveBeenCalled();

    // Refused again, the page has no session it can send commands of: it shows the sign-in.
    const again = answeringInTurn({
      "playback.stop": [staleToken, staleToken],
      "session.status": [[200, session("ada", "cafe")]],
    });
    await expect(api.stop("demo/browser")).rejects.toMatchObject({ reason: "anti-forgery" });
    expect(again).toEqual(["beef", "cafe"]);
    expect(told).toHaveBeenCalledWith();
    api.onSessionChanged(undefined);
  });

  it("does not send a command of one user again as another who signed in on another tab", async () => {
    const told = vi.fn();
    api.onSessionChanged(told);
    answeringInTurn({ "session.sign-in": [[200, session("ada", "f00d")]] });
    await api.signIn("ada", "made-up password");
    const sent = answeringInTurn({
      "playback.stop": [staleToken],
      "session.status": [[200, session("bob", "beef")]],
    });
    await expect(api.stop("demo/browser")).rejects.toMatchObject({ reason: "anti-forgery" });
    expect(sent).toEqual(["f00d"]);
    expect(told).toHaveBeenCalledWith(expect.objectContaining({ user: "bob" }));
    api.onSessionChanged(undefined);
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

describe("asynchronous node reads", () => {
  afterEach(() => vi.useRealTimers());
  it("keeps the query and cursor until the service returns results", async () => {
    vi.useFakeTimers();
    const fetch = answering(200,{state:"found",items:[{title:"Jazz"}]});
    fetch.mockResolvedValueOnce(Response.json({state:"pending",items:[]}));
    const request = api.search("music","jazz","second");
    await vi.advanceTimersByTimeAsync(800);
    expect((await request).items[0]?.title).toBe("Jazz");
    expect(fetch.mock.calls[0]).toEqual(fetch.mock.calls[1]);
  });
  it("waits for all device plugins",async () => {
    vi.useFakeTimers();
    const fetch = answering(200,{plugins:[{searching:false}]});
    fetch.mockResolvedValueOnce(Response.json({plugins:[{searching:false},{searching:true}]}));
    const request = api.devices();
    await vi.advanceTimersByTimeAsync(800);
    expect((await request).plugins).toHaveLength(1);
    expect(fetch).toHaveBeenCalledTimes(2);
  });
});
