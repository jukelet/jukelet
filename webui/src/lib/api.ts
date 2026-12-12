// The application API of the node (ADR 0007), as this page uses it.
//
// The types come from `api-types.ts`, which is generated from the node's published OpenAPI document
// (`schemas/openapi.json`) with `npm run api`. A change to the API therefore fails this page's type check
// instead of failing in a browser.

import type { components } from "./api-types";

type Schemas = components["schemas"];

export type Live = Schemas["Live"];
export type Key = Schemas["Key"];
export type Gesture = Schemas["Gesture"];
export type Shown = Schemas["Shown"];
export type Now = Schemas["Now"];
export type Playing = Schemas["Playing"];
export type Described = Schemas["Described"];
export type StreamEvent = Schemas["Event"];
export type Message = Schemas["Message"];
export type Topic = Schemas["Topic"];
export type Override = Schemas["Override"];
export type Edit = Schemas["Edit"];
export type Session = Schemas["Session"];
export type User = Schemas["User"];

/** An error the node answered with: its kind decides what to do, the message is for a person. */
export class ApiError extends Error {
  constructor(
    readonly kind: string,
    message: string,
    readonly reason?: string,
  ) {
    super(message);
    this.name = "ApiError";
  }
}

const BASE = "/api/v1";

// The session this page signed in with lives in a cookie that its scripts cannot read; what they keep is the session's
// anti-forgery token, which every command of the session sends, and whom to tell when the node no longer knows the
// session.
let antiForgery: string | undefined;
let signedOut: (() => void) | undefined;

/** Has `listener` told when the node answers that the page is not signed in, as when its session ended. */
export function onSignedOut(listener: (() => void) | undefined): void {
  signedOut = listener;
}

/** Keeps what the page needs of a session the node answered with. */
function remember(session: Session): Session {
  antiForgery = session["anti-forgery"] ?? undefined;
  return session;
}

async function answer<T>(response: Response): Promise<T> {
  const body: unknown = await response.json().catch(() => undefined);
  if (response.ok) {
    return body as T;
  }
  const error = body as
    { kind?: string; message?: string; reason?: string } | undefined;
  if (response.status === 401 && error?.reason === "not-signed-in") {
    antiForgery = undefined;
    signedOut?.();
  }
  throw new ApiError(
    error?.kind ?? "unavailable",
    error?.message ?? `the node answered ${response.status}`,
    error?.reason,
  );
}

function query<T>(
  name: string,
  parameters: Record<string, string> = {},
): Promise<T> {
  const search = new URLSearchParams(parameters).toString();
  return fetch(`${BASE}/queries/${name}${search ? `?${search}` : ""}`).then(
    (response) => answer<T>(response),
  );
}

function command<T = void>(name: string, body: unknown): Promise<T> {
  const headers: Record<string, string> = { "Content-Type": "application/json" };
  if (antiForgery) {
    headers["jukelet-anti-forgery"] = antiForgery;
  }
  return fetch(`${BASE}/commands/${name}`, {
    method: "POST",
    headers,
    body: JSON.stringify(body),
  }).then((response) => answer<T>(response));
}

/** Whom the node takes this page for, and whether it waits for its first administrator. */
export const sessionStatus = (): Promise<Session> =>
  query<Session>("session.status").then(remember);
/** Signs a user in; the node sets the session's cookie. */
export const signIn = (name: string, password: string): Promise<Session> =>
  command<Session>("session.sign-in", { name, password }).then(remember);
/** Ends the page's session. */
export const signOut = (): Promise<Session> =>
  command<Session>("session.sign-out", {}).then(remember);
/** Has the node show its setup code on its devices. */
export const showSetupCode = (): Promise<void> =>
  command("setup.show-code", {});
/** Makes the node's first user, an administrator, who is signed in with it; answers the session. */
export const finishSetup = (
  code: string,
  name: string,
  password: string,
): Promise<Session> =>
  command<User>("setup.finish", { code, name, password }).then(() =>
    sessionStatus(),
  );

export const overview = (): Promise<Described> => query("node.overview");
export const screen = (surface: string): Promise<Shown> =>
  query("surface.screen", { surface });
export const nowPlaying = (output: string): Promise<Playing> =>
  query("playback.now-playing", { output });
/** A press of a key, as a press, a long press or a double press (F-ACT-7); a press is sent without its gesture. */
export const press = (
  surface: string,
  key: number,
  gesture: Gesture = "press",
): Promise<void> =>
  command(
    "surface.press",
    gesture === "press" ? { surface, key } : { surface, key, gesture },
  );
export const stop = (output: string): Promise<void> =>
  command("playback.stop", { output });

/** What was changed through the node and overrides the household's own documents (ADR 0005). */
export const overrides = (): Promise<Override[]> =>
  query<Schemas["Overridden"]>("config.overrides").then(
    (answer) => answer.overrides,
  );
/** Changes the managed layer: all edits together, applied as a whole or not at all. */
export const change = (edits: Edit[]): Promise<void> =>
  command("config.change", { edits });

/** Where the image of a tile is. The hash names the pixels, so the address never changes. */
export const tileUrl = (hash: string): string => `${BASE}/tiles/${hash}`;
