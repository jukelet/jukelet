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

async function answer<T>(response: Response): Promise<T> {
  const body: unknown = await response.json().catch(() => undefined);
  if (response.ok) {
    return body as T;
  }
  const error = body as
    { kind?: string; message?: string; reason?: string } | undefined;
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

function command(name: string, body: unknown): Promise<void> {
  return fetch(`${BASE}/commands/${name}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  }).then((response) => answer<void>(response));
}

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
