// What the node says needs someone's attention, in words for the household: a plugin instance that stopped working
// (F-PLG-4), what the node remembers that it found damaged and replaced as it started, and the copies of it that the
// node could not make. Each says what happened and what to do, without the words of the node's own files.

import { ApiError } from "./api";
import type { Described, FailedInstance, SnapshotFailed, StateReplaced } from "./api";

/** Whether the node says anything that needs someone's attention. */
export function needsAttention(node: Described | undefined): boolean {
  return (
    (node?.failed ?? []).length > 0 ||
    node?.["state-replaced"] != null ||
    (node?.["snapshots-failed"] ?? []).length > 0
  );
}

/** The moment that the node writes into the names of the copies of its state, as `2026-12-01T03-00-00Z`, in UTC. */
export function momentIn(name: string): Date | undefined {
  const found = /(\d{4}-\d{2}-\d{2})T(\d{2})-(\d{2})-(\d{2})Z/.exec(name);
  if (!found) {
    return undefined;
  }
  const moment = new Date(`${found[1]}T${found[2]}:${found[3]}:${found[4]}Z`);
  return Number.isNaN(moment.getTime()) ? undefined : moment;
}

/** A moment as the reader's browser writes a date and a time. */
export function when(moment: Date): string {
  return moment.toLocaleString(undefined, { dateStyle: "long", timeStyle: "short" });
}

const KINDS = {
  source: "Music source",
  output: "Speaker",
  surface: "Button panel",
  integration: "Link to another system",
} as const;

/** How the page names an instance: what it is to the household, and its name in the configuration. */
export function instanceTitle(instance: FailedInstance): string {
  const named = `${KINDS[instance.kind]} “${instance.name}”`;
  return instance.station == null ? named : `${named} of station “${instance.station}”`;
}

/** A wait in words, rounded up to the next minute from a minute on. */
function span(seconds: number): string {
  if (seconds < 60) {
    return seconds === 1 ? "a second" : `${seconds} seconds`;
  }
  const minutes = Math.ceil(seconds / 60);
  return minutes === 1 ? "a minute" : `${minutes} minutes`;
}

/** What happened to an instance, and what Jukelet does about it. */
export function instanceSays(instance: FailedInstance, administers = true): string {
  const again = instance["again-in-s"];
  const times = instance.failures > 1 ? ` ${instance.failures} times within ten minutes` : "";
  if (again == null) {
    const what = administers
      ? "Press “Try again” when it should work again."
      : "Whoever looks after Jukelet can have it try again.";
    return `It stopped working${times}, so Jukelet stopped trying. ${what}`;
  }
  if (instance.failures === 0 || again === 0) {
    return "Jukelet is starting it again.";
  }
  return `It stopped working${times}. Jukelet tries again by itself in about ${span(again)}.`;
}

/** What the node did when it found what it remembers damaged, in words for the household. */
export function replacedSays(replaced: StateReplaced): string {
  const at = momentIn(replaced["kept-as"]);
  const started = at === undefined ? "When it started" : `When it started on ${when(at)}`;
  const lost = "progress in stories and series, favourites and counts";
  if (replaced.snapshot == null) {
    return (
      `${started}, Jukelet found what it remembers damaged and had no whole copy to go back to, so it started ` +
      `afresh: ${lost} are gone.`
    );
  }
  const copied = momentIn(replaced.snapshot);
  const copy = copied === undefined ? "its latest whole copy" : `its copy from ${when(copied)}`;
  return (
    `${started}, Jukelet found what it remembers damaged and went back to ${copy}: ${lost} changed after that ` +
    `copy are lost.`
  );
}

/** Which copy the node could not make, and since when. */
export function copySays(failed: SnapshotFailed): string {
  const since = new Date(failed.since);
  const from = Number.isNaN(since.getTime()) ? "" : ` since ${when(since)}`;
  return failed.kind === "daily"
    ? `The daily copy has failed${from}.`
    : `After something was deleted, a new copy has not replaced the older ones${from}, and they still hold what ` +
        `was deleted.`;
}

/** What the page says of something the household asked that the node did not do. */
export interface Told {
  /** In words for the household: what happened and what to do. */
  says: string;
  /** What the node or the browser said, for whoever set up the jukebox. */
  details?: string;
  /** Whether it is a problem, or only news. */
  alert: boolean;
}

/** What the page says when the node did not try an instance again, or did not remove the notice of a repair. */
export function refusalSays(asked: "restart" | "clear", error: unknown): Told {
  const details = error instanceof Error ? error.message : String(error);
  if (!(error instanceof ApiError)) {
    return {
      says: "Jukelet could not be reached. Check that it is switched on and connected, then try again.",
      details,
      alert: true,
    };
  }
  if (error.reason === "not-failed") {
    return { says: "It works again already: Jukelet started it by itself.", alert: false };
  }
  const not = asked === "restart" ? "Jukelet did not try it again" : "Jukelet did not remove the notice";
  const later = "Try again in a while. If this stays, tell whoever set up the jukebox.";
  if (error.reason === "not-audited") {
    return { says: `${not}, because it could not note down who asked. ${later}`, details, alert: true };
  }
  if (error.kind === "permission") {
    return { says: `${not}: only whoever looks after Jukelet may do this.`, details, alert: true };
  }
  return { says: `${not}. ${later}`, details, alert: true };
}
