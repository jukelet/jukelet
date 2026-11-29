import { describe, expect, it } from "vitest";
import type { Now } from "./api";
import { decide } from "./player";

const tune = (state: Now["state"], more: Partial<Now> = {}): Now => ({
  item: "itm_twinkle",
  title: "Twinkle, Twinkle",
  state,
  stream: "http://127.0.0.1:7878/media/twinkle.wav",
  ...more,
});

describe("what the audio element does when the node says what plays", () => {
  it("starts a tune when it is asked for", () => {
    expect(decide(null, tune("starting"))).toBe("start");
  });

  it("keeps playing as the output goes from starting to playing", () => {
    expect(decide(tune("starting"), tune("playing"))).toBe("resume");
    expect(decide(tune("playing"), tune("playing"))).toBe("none");
  });

  it("starts again from the beginning when the same tune is asked for again", () => {
    expect(decide(tune("playing"), tune("starting"))).toBe("start");
    expect(decide(tune("starting"), tune("starting"))).toBe("none");
  });

  it("starts the other tune when one replaces another", () => {
    const scale = tune("starting", { item: "itm_scale", stream: "http://127.0.0.1:7878/media/scale.wav" });
    expect(decide(tune("playing"), scale)).toBe("start");
    expect(decide(tune("starting"), scale)).toBe("start");
  });

  it("joins a tune that was already playing when the page opened", () => {
    expect(decide(null, tune("playing"))).toBe("start");
  });

  it("pauses and resumes with the output", () => {
    expect(decide(tune("playing"), tune("paused"))).toBe("pause");
    expect(decide(tune("paused"), tune("playing"))).toBe("resume");
  });

  it("is silent when nothing plays", () => {
    expect(decide(tune("playing"), null)).toBe("silence");
    expect(decide(null, null)).toBe("none");
  });

  it("leaves alone what an output plays without a stream", () => {
    const onSpeaker = tune("playing", { stream: undefined });
    expect(decide(null, onSpeaker)).toBe("none");
    expect(decide(tune("playing"), onSpeaker)).toBe("silence");
  });
});
