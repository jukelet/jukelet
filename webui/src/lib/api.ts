// The application API of the node (ADR 0007), as this page uses it.
//
// These types follow `crates/jukelet-api` by hand. They will be generated from the published OpenAPI document
// once the node writes one; until then a change there is a change here.

export type Live = "idle" | "starting" | "playing" | "paused" | "refused";

export interface Key {
  /** The hash of the tile's image; see `tileUrl`. */
  tile: string;
  label: string;
  live: Live;
  /** The tile in words, for assistive technology; empty for an empty key. */
  text: string;
}

export interface Shown {
  rows: number;
  columns: number;
  page: number;
  pages: number;
  keys: Key[];
}

export interface Now {
  item: string;
  title: string;
  state: "starting" | "playing" | "paused";
  /** The address the output was handed, if it was handed a stream. */
  stream?: string;
}

export interface Playing {
  output: string;
  now: Now | null;
}

export interface Described {
  surfaces: string[];
  outputs: string[];
  "default-output": string;
}

export type StreamEvent =
  | { event: "surface-changed"; surface: string; screen: Shown }
  | { event: "playback-changed"; playing: Playing };

export interface Message {
  position: number;
  event: StreamEvent;
}

export type Topic = { topic: "surface"; surface: string } | { topic: "playback"; output: string };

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
  const error = body as { kind?: string; message?: string; reason?: string } | undefined;
  throw new ApiError(
    error?.kind ?? "unavailable",
    error?.message ?? `the node answered ${response.status}`,
    error?.reason,
  );
}

function query<T>(name: string, parameters: Record<string, string> = {}): Promise<T> {
  const search = new URLSearchParams(parameters).toString();
  return fetch(`${BASE}/queries/${name}${search ? `?${search}` : ""}`).then((response) => answer<T>(response));
}

function command(name: string, body: unknown): Promise<void> {
  return fetch(`${BASE}/commands/${name}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  }).then((response) => answer<void>(response));
}

export const overview = (): Promise<Described> => query("node.overview");
export const screen = (surface: string): Promise<Shown> => query("surface.screen", { surface });
export const nowPlaying = (output: string): Promise<Playing> => query("playback.now-playing", { output });
export const press = (surface: string, key: number): Promise<void> => command("surface.press", { surface, key });
export const stop = (output: string): Promise<void> => command("playback.stop", { output });

/** Where the image of a tile is. The hash names the pixels, so the address never changes. */
export const tileUrl = (hash: string): string => `${BASE}/tiles/${hash}`;
