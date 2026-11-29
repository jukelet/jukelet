// The event stream of the node (ADR 0007): one WebSocket, a subscription, and every change after it.

import type { Message, StreamEvent, Topic } from "./api";

export type Status = "connecting" | "open" | "closed";

export interface Handlers {
  /** A change, or the current state right after subscribing. It carries the new state in full. */
  onEvent(event: StreamEvent): void;
  onStatus?(status: Status): void;
}

/** What `follow` needs from its surroundings; replaced in tests. */
export interface Surroundings {
  open(url: string): WebSocket;
  later(run: () => void, milliseconds: number): unknown;
  url: string;
}

const FIRST_WAIT = 500;
const LONGEST_WAIT = 5000;

function browser(): Surroundings {
  const scheme = window.location.protocol === "https:" ? "wss" : "ws";
  return {
    open: (url) => new WebSocket(url),
    later: (run, milliseconds) => window.setTimeout(run, milliseconds),
    url: `${scheme}://${window.location.host}/api/v1/stream`,
  };
}

/**
 * Follows topics until the returned function is called. A lost connection is opened again, a little later
 * each time, and the subscription is sent anew; the node then sends the current state, so nothing that
 * happened in between is missed for long.
 */
export function follow(topics: Topic[], handlers: Handlers, surroundings: Surroundings = browser()): () => void {
  let socket: WebSocket | undefined;
  let stopped = false;
  let wait = FIRST_WAIT;

  const connect = (): void => {
    if (stopped) {
      return;
    }
    handlers.onStatus?.("connecting");
    const opened = surroundings.open(surroundings.url);
    socket = opened;
    opened.onopen = () => {
      wait = FIRST_WAIT;
      handlers.onStatus?.("open");
      opened.send(JSON.stringify({ topics }));
    };
    opened.onmessage = (frame: MessageEvent) => {
      let message: Partial<Message>;
      try {
        message = JSON.parse(String(frame.data)) as Partial<Message>;
      } catch {
        return;
      }
      // Anything that is not a change, such as an error about a subscription, is not for the handlers.
      if (message.event) {
        handlers.onEvent(message.event);
      }
    };
    opened.onclose = () => {
      if (stopped) {
        return;
      }
      handlers.onStatus?.("closed");
      surroundings.later(connect, wait);
      wait = Math.min(wait * 2, LONGEST_WAIT);
    };
  };

  connect();
  return () => {
    stopped = true;
    socket?.close();
  };
}
