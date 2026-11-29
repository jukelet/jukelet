import { describe, expect, it, vi } from "vitest";
import type { StreamEvent, Topic } from "./api";
import { follow, type Status, type Surroundings } from "./stream";

/** A socket that the test opens, feeds and closes by hand. */
class FakeSocket {
  sent: string[] = [];
  closed = false;
  onopen: (() => void) | null = null;
  onmessage: ((frame: { data: string }) => void) | null = null;
  onclose: (() => void) | null = null;

  send(text: string): void {
    this.sent.push(text);
  }

  close(): void {
    this.closed = true;
    this.onclose?.();
  }
}

function world() {
  const sockets: FakeSocket[] = [];
  const waits: { run: () => void; milliseconds: number }[] = [];
  const surroundings: Surroundings = {
    url: "ws://node/api/v1/stream",
    open: () => {
      const socket = new FakeSocket();
      sockets.push(socket);
      return socket as unknown as WebSocket;
    },
    later: (run, milliseconds) => waits.push({ run, milliseconds }),
  };
  return { sockets, waits, surroundings };
}

const topics: Topic[] = [
  { topic: "surface", surface: "deck" },
  { topic: "playback", output: "demo/browser" },
];

const silent: StreamEvent = { event: "playback-changed", playing: { output: "demo/browser", now: null } };

describe("following the event stream", () => {
  it("subscribes when the connection opens and hands on every change", () => {
    const { sockets, surroundings } = world();
    const events: StreamEvent[] = [];
    const statuses: Status[] = [];
    follow(topics, { onEvent: (event) => events.push(event), onStatus: (status) => statuses.push(status) }, surroundings);

    expect(statuses).toEqual(["connecting"]);
    expect(sockets[0]?.sent).toEqual([]);
    sockets[0]?.onopen?.();
    expect(statuses).toEqual(["connecting", "open"]);
    expect(sockets[0]?.sent.map((text) => JSON.parse(text))).toEqual([{ topics }]);

    sockets[0]?.onmessage?.({ data: JSON.stringify({ position: 3, event: silent }) });
    expect(events).toEqual([silent]);
  });

  it("ignores what is not a change", () => {
    const { sockets, surroundings } = world();
    const onEvent = vi.fn();
    follow(topics, { onEvent }, surroundings);
    sockets[0]?.onopen?.();
    sockets[0]?.onmessage?.({ data: JSON.stringify({ kind: "validation", message: "not a subscription" }) });
    sockets[0]?.onmessage?.({ data: "not json" });
    expect(onEvent).not.toHaveBeenCalled();
  });

  it("connects again after a lost connection, a little later each time, and subscribes anew", () => {
    const { sockets, waits, surroundings } = world();
    const statuses: Status[] = [];
    follow(topics, { onEvent: () => {}, onStatus: (status) => statuses.push(status) }, surroundings);

    // The node is not there yet: three attempts fail.
    for (const expected of [500, 1000, 2000]) {
      sockets.at(-1)?.onclose?.();
      expect(waits.at(-1)?.milliseconds).toBe(expected);
      waits.at(-1)?.run();
    }
    expect(sockets).toHaveLength(4);
    expect(statuses.filter((status) => status === "closed")).toHaveLength(3);

    // It answers: the subscription is sent on the new connection, and the patience starts over.
    sockets[3]?.onopen?.();
    expect(sockets[3]?.sent).toHaveLength(1);
    sockets[3]?.onclose?.();
    expect(waits.at(-1)?.milliseconds).toBe(500);
  });

  it("never waits longer than five seconds", () => {
    const { sockets, waits, surroundings } = world();
    follow(topics, { onEvent: () => {} }, surroundings);
    for (let attempt = 0; attempt < 8; attempt += 1) {
      sockets.at(-1)?.onclose?.();
      waits.at(-1)?.run();
    }
    expect(Math.max(...waits.map((wait) => wait.milliseconds))).toBe(5000);
  });

  it("stops for good when it is told to", () => {
    const { sockets, waits, surroundings } = world();
    const statuses: Status[] = [];
    const stop = follow(topics, { onEvent: () => {}, onStatus: (status) => statuses.push(status) }, surroundings);
    sockets[0]?.onopen?.();
    stop();
    expect(sockets[0]?.closed).toBe(true);
    expect(waits).toHaveLength(0);
    expect(statuses).toEqual(["connecting", "open"]);
  });
});
