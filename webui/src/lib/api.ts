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
export type FailedInstance = Schemas["FailedInstance"];
export type StateReplaced = Schemas["StateReplaced"];
export type SnapshotFailed = Schemas["SnapshotFailed"];
export type Role = Schemas["Role"];
export type Source = Schemas["SourceDetails"];
export type Account = Schemas["AccountDetails"];
export type Notice = Schemas["Notice"];
export type SignInBegun = Schemas["SignInBegun"];
export type SignInCompleted = Schemas["SignInCompleted"];
export type SignInFinished = Schemas["SignInFinished"];
export type CompleteSignIn = Schemas["CompleteSignIn"];
export type Confirmation = Schemas["Confirmation"];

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

// The session this page signed in with lives in a cookie that its scripts cannot read, and that every tab of the
// browser shares; what they keep is the session's user and its anti-forgery token, which every command of the session
// sends, and whom to tell when the browser's session is no longer the one the page knew.
let antiForgery: string | undefined;
let user: string | undefined;
let changed: ((session?: Session) => void) | undefined;

/**
 * Has `listener` told when the browser's session is no longer the one the page knew: with nothing when the node answers
 * that the page is not signed in, as when its session ended, and with the session the browser has now when another tab
 * signed in as someone else.
 */
export function onSessionChanged(
  listener: ((session?: Session) => void) | undefined,
): void {
  changed = listener;
}

/** Keeps what the page needs of a session the node answered with. */
function remember(session: Session): Session {
  antiForgery = session["anti-forgery"] ?? undefined;
  user = session.user ?? undefined;
  return session;
}

/** Forgets the session, and tells the page that it has none. */
function forget(): void {
  antiForgery = undefined;
  user = undefined;
  changed?.();
}

async function answer<T>(response: Response): Promise<T> {
  const body: unknown = await response.json().catch(() => undefined);
  if (response.ok) {
    return body as T;
  }
  const error = body as
    { kind?: string; message?: string; reason?: string } | undefined;
  if (response.status === 401 && error?.reason === "not-signed-in") {
    forget();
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
  signal?: AbortSignal,
): Promise<T> {
  const search = new URLSearchParams(parameters).toString();
  return fetch(`${BASE}/queries/${name}${search ? `?${search}` : ""}`, ...(signal ? [{signal}] : [])).then(
    (response) => answer<T>(response),
  );
}

function send<T>(name: string, body: unknown): Promise<T> {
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

const staleToken = (error: unknown): boolean =>
  error instanceof ApiError && error.reason === "anti-forgery";

/**
 * Sends a command of the page's session. When another tab of the browser signed in again meanwhile, the browser's
 * cookie is that new session's and the page's token is the old one's, which the node refuses: the page asks for the
 * session the browser has now and, if it is still its user's, sends the command once more with its token. If it is
 * someone else's or nobody's, the command is not sent again and the page is told; if the node refuses it again, the
 * page is told that it has no session, and shows the sign-in.
 */
async function command<T = void>(name: string, body: unknown): Promise<T> {
  try {
    return await send<T>(name, body);
  } catch (error) {
    if (!staleToken(error) || user === undefined) {
      throw error;
    }
    const had = user;
    const now = await query<Session>("session.status").then(remember);
    if (now.user !== had) {
      changed?.(now);
      throw error;
    }
    try {
      return await send<T>(name, body);
    } catch (again) {
      if (staleToken(again)) {
        forget();
      }
      throw again;
    }
  }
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
/** Changes the household's documents: all edits together, applied as a whole or not at all. */
export const change = (edits: Edit[]): Promise<void> =>
  command("config.change", { edits });

/** Makes a plugin instance that failed anew at once, named as `failed` of the overview names it (F-PLG-4). */
export const restartPlugin = (instance: FailedInstance): Promise<void> =>
  command(
    "plugin.restart",
    instance.station == null
      ? { kind: instance.kind, name: instance.name }
      : { kind: instance.kind, name: instance.name, station: instance.station },
  );
/** Clears what the overview says of a damaged state database that the node replaced as it started. */
export const clearStateReplaced = (): Promise<void> =>
  command("node.clear-state-replaced", {});

/** Where the image of a tile is. The hash names the pixels, so the address never changes. */
export const tileUrl = (hash: string): string => `${BASE}/tiles/${hash}`;

/** What the node has to say about the accounts of its sources. */
export const notices = (): Promise<Notice[]> =>
  query<Schemas["Noticed"]>("account.notices").then((answer) => answer.notices);
/**
 * Begins signing an account in at its service, for the service's answer to come back to this page's `origin`, or,
 * without one, for the person to bring back the address the browser ended at: the address to open at the service
 * comes back.
 */
export const beginSignIn = (source: string, account: string, origin?: string): Promise<SignInBegun> =>
  command<SignInBegun>(
    "account.sign-in.begin",
    origin === undefined ? { source, account } : { source, account, origin },
  );
/** Completes a sign-in with what the service sent back to `/accounts/finish`. */
export const completeSignIn = (answer: CompleteSignIn): Promise<SignInCompleted> =>
  command<SignInCompleted>("account.sign-in.complete", answer);
/** Finishes the sign-in begun for an account with the whole address the browser ended at after the service. */
export const finishSignIn = (source: string, account: string, answer: string): Promise<SignInFinished> =>
  command<SignInFinished>("account.sign-in.finish", { source, account, answer });

/** The node's users, for an administrator. */
export const users = (): Promise<User[]> =>
  query<Schemas["UserList"]>("user.list").then((answer) => answer.users);
export const createUser = (name: string, role: Role, password: string): Promise<User> =>
  command<User>("user.create", { name, role, password });
export const removeUser = (name: string): Promise<void> => command("user.remove", { name });
export const setRole = (name: string, role: Role): Promise<void> => command("user.set-role", { name, role });
/** Sets a user's password; a user who sets its own gives the one it has as `current`. */
export const setPassword = (name: string, password: string, current?: string): Promise<void> =>
  command(
    "user.set-password",
    current === undefined ? { name, password } : { name, password, "current-password": current },
  );

/**
 * The calls of programs with a token that wait for a person to confirm them, and what became of those answered or
 * expired: a signed-in user's own tokens', or every user's for one that may administer the node.
 */
export const confirmations = (): Promise<Confirmation[]> =>
  query<Schemas["Confirmations"]>("confirmation.list").then((answer) => answer.confirmations);
/** Approves a call that waits: the node makes it now, exactly as it was asked, and answers what became of it. */
export const approve = (id: string): Promise<Confirmation> => command<Confirmation>("confirmation.approve", { id });
/** Denies a call that waits: the node never makes it. */
export const deny = (id: string): Promise<Confirmation> => command<Confirmation>("confirmation.deny", { id });

export const transport = (action: "previous" | "next" | "pause" | "resume", output: string) =>
  command("playback." + action, { output });
export const volume = (output: string, percent: number) => command("playback.set-volume", { output, percent });
export const current = () => query<Schemas["ConfigCurrent"]>("config.get");
export const steps = (after?:string) => query<Schemas["ConfigSteps"]>("config.history",after ? {after} : {});
export const revert = (step: string) => command("config.revert", { step });
export const editScreen = (edits: Edit[], session: string, description?:string) =>
  command("config.change", { edits, session, description });
export const undo = (session: string) => command("config.undo", { session });
export const search = (source:string, term:string, cursor?:string, signal?:AbortSignal, station?:string, profile?:string) =>
  poll(() => query<Schemas["SearchPage"]>("source.search", {
    source, query:term, ...(cursor ? {cursor} : {}), ...(station ? {station} : {}), ...(profile ? {profile} : {}),
  },signal), page => page.state === "pending",signal);
export const devices = (signal?:AbortSignal) =>
  poll(() => query<Schemas["SeenDevices"]>("node.devices",{},signal), result => result.plugins.some(p => p.searching),signal);
export const tokens = () => query<Schemas["TokenList"]>("token.list");
export const revoke = (token:Schemas["Token"]) => command("token.revoke", {name:token.name,user:token.user});
export const issue = (options:Schemas["MakeToken"]) => command<Schemas["MadeToken"]>("token.make",options);
export const listening = (profile:string, from:string, to:string) =>
  query<Schemas["StatisticsListened"]>("statistics.listening",{profile,from,to});
export const schema = () => query<unknown>("config.schema");

/** Pending reads use the same arguments on every attempt. Never retry a write here. */
async function poll<T>(read:()=>Promise<T>, pending:(value:T)=>boolean, signal?:AbortSignal):Promise<T> {
  const deadline = Date.now()+45000;
  for (;;) {
    signal?.throwIfAborted();
    const value = await read();
    if (!pending(value)) return value;
    if (Date.now() >= deadline) throw new ApiError("unavailable","Search timed out","timeout");
    await new Promise<void>(resolve => setTimeout(resolve,750));
  }
}

export type Preview = Pick<Shown,"screen"|"columns"> & Partial<Pick<Shown,"rows"|"keys"|"page">> &
  {empty?:number;station?:string};
export const profiles = (station:string) => query<Schemas["Profiles"]>("station.profile",{station});

export async function fullListening(profile:string, from:string, to:string, signal:AbortSignal) {
  const result = await listening(profile,from,to);
  let cursor = from;
  while (result["more-from"]) {
    signal.throwIfAborted();
    const next = result["more-from"];
    if (next <= cursor || next > to) throw new ApiError("unavailable","Invalid date cursor");
    const page = await listening(profile,next,to);
    result.days.push(...page.days);
    result.all.plays += page.all.plays;
    result.all["heard-ms"] += page.all["heard-ms"];
    result["more-from"] = page["more-from"];
    cursor = next;
  }
  return result;
}
