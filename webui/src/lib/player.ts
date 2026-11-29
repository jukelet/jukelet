// What the page's audio element should do when the node says what plays.
//
// The page is the demo's output device: the node hands the simulated output an address, and the page plays that
// address. The node's "starting" is the moment a request was made, so it is also the moment to start from the
// beginning; everything else only keeps the sound in step.

import type { Now } from "./api";

export type Action = "start" | "resume" | "pause" | "silence" | "none";

export function decide(before: Now | null, now: Now | null): Action {
  if (!now?.stream) {
    return before?.stream ? "silence" : "none";
  }
  const another = before?.item !== now.item || before.stream !== now.stream;
  if (another || (now.state === "starting" && before?.state !== "starting")) {
    return "start";
  }
  if (now.state === before?.state) {
    return "none";
  }
  return now.state === "paused" ? "pause" : "resume";
}
