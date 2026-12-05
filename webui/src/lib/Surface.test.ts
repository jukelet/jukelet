import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import type { Shown } from "./api";
import Surface from "./Surface.svelte";

/** The household's times, other than the node's defaults, so that the tests show that the page takes them. */
const LONG_PRESS_MS = 1000;
const DOUBLE_PRESS_MS = 250;

const shown: Shown = {
  screen: "tunes",
  name: "Tunes",
  rows: 2,
  columns: 2,
  page: 0,
  pages: 1,
  keys: [
    {
      tile: "aaaa",
      label: "Twinkle, Twinkle",
      live: "playing",
      text: "Twinkle, Twinkle, playing",
      "double-press": false,
    },
    {
      tile: "bbbb",
      label: "Scale",
      live: "idle",
      text: "Scale",
      "double-press": false,
    },
    { tile: "cccc", label: "", live: "idle", text: "➡", "double-press": false },
    { tile: "dddd", label: "", live: "idle", text: "", "double-press": false },
  ],
  "long-press-ms": LONG_PRESS_MS,
  "double-press-ms": DOUBLE_PRESS_MS,
};

const starting: Shown = {
  ...shown,
  keys: [
    {
      tile: "eeee",
      label: "Scale",
      live: "starting",
      text: "Scale, starting",
      "double-press": false,
    },
    {
      tile: "ffff",
      label: "Scale",
      live: "starting",
      text: "now playing, Scale, starting",
      "double-press": false,
    },
    ...shown.keys.slice(1, 3),
  ],
};

describe("a control surface in the browser", () => {
  it("shows every key as a button named by the tile's text", () => {
    render(Surface, { shown, onpress: () => {} });
    const names = screen
      .getAllByRole("button")
      .map((button) => button.getAttribute("aria-label"));
    expect(names).toEqual([
      "Twinkle, Twinkle, playing",
      "Scale",
      "➡",
      "Empty key",
    ]);
    expect(screen.getByRole("group", { name: "Control surface" })).toBeTruthy();
  });

  it("shows the image the node rendered for each key, and leaves its naming to the button", () => {
    const { container } = render(Surface, { shown, onpress: () => {} });
    const images = [...container.querySelectorAll("img")];
    expect(images.map((image) => image.getAttribute("src"))).toEqual([
      "/api/v1/tiles/aaaa",
      "/api/v1/tiles/bbbb",
      "/api/v1/tiles/cccc",
      "/api/v1/tiles/dddd",
    ]);
    expect(images.every((image) => image.getAttribute("alt") === "")).toBe(
      true,
    );
  });

  it("lays the keys out in the device's columns", () => {
    const { container } = render(Surface, { shown, onpress: () => {} });
    const surface = container.querySelector<HTMLElement>(".surface");
    expect(surface?.style.getPropertyValue("--columns")).toBe("2");
  });

  it("says which key was pressed", async () => {
    const onpress = vi.fn();
    render(Surface, { shown, onpress });
    await fireEvent.click(screen.getByRole("button", { name: "Scale" }));
    await fireEvent.click(screen.getByRole("button", { name: "Empty key" }));
    expect(onpress.mock.calls).toEqual([
      [1, "press"],
      [3, "press"],
    ]);
  });

  it("sends a key held for the time of a long press as a long press while it is held, and nothing on its click", async () => {
    vi.useFakeTimers();
    try {
      const onpress = vi.fn();
      render(Surface, { shown, onpress });
      const key = screen.getByRole("button", { name: "Scale" });
      await fireEvent.pointerDown(key, { button: 0 });
      vi.advanceTimersByTime(LONG_PRESS_MS - 1);
      expect(onpress).not.toHaveBeenCalled();
      vi.advanceTimersByTime(1);
      expect(onpress.mock.calls).toEqual([[1, "long-press"]]);
      // A touch comes up, leaves the key, and then clicks: the click ends the long press.
      await fireEvent.pointerUp(key);
      await fireEvent.pointerLeave(key);
      await fireEvent.click(key);
      expect(onpress.mock.calls).toEqual([[1, "long-press"]]);
      // A key let go of before the time is a press.
      await fireEvent.pointerDown(key, { button: 0 });
      vi.advanceTimersByTime(LONG_PRESS_MS / 2);
      await fireEvent.pointerUp(key);
      await fireEvent.click(key);
      vi.advanceTimersByTime(LONG_PRESS_MS);
      expect(onpress.mock.calls).toEqual([
        [1, "long-press"],
        [1, "press"],
      ]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("presses with the primary button only, and forgets a long press whose pointer left the key", async () => {
    vi.useFakeTimers();
    try {
      const onpress = vi.fn();
      render(Surface, { shown, onpress });
      const key = screen.getByRole("button", { name: "Scale" });
      // A right click sends nothing, now or later.
      await fireEvent.pointerDown(key, { button: 2 });
      await fireEvent.pointerUp(key, { button: 2 });
      vi.advanceTimersByTime(LONG_PRESS_MS * 2);
      expect(onpress).not.toHaveBeenCalled();
      // A long press dragged off the key: a later click from the keyboard is a press.
      await fireEvent.pointerDown(key, { button: 0 });
      vi.advanceTimersByTime(LONG_PRESS_MS);
      await fireEvent.pointerLeave(key);
      await fireEvent.click(key);
      expect(onpress.mock.calls).toEqual([
        [1, "long-press"],
        [1, "press"],
      ]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("sends the press of a key that waits before the long press of another", async () => {
    vi.useFakeTimers();
    try {
      const onpress = vi.fn();
      const slow: Shown = {
        ...shown,
        keys: shown.keys.map((key, index) => ({
          ...key,
          "double-press": index === 1,
        })),
        "long-press-ms": 300,
        "double-press-ms": 600,
      };
      render(Surface, { shown: slow, onpress });
      await fireEvent.click(screen.getByRole("button", { name: "Scale" }));
      await fireEvent.pointerDown(
        screen.getByRole("button", { name: "Twinkle, Twinkle, playing" }),
        {
          button: 0,
        },
      );
      vi.advanceTimersByTime(300);
      vi.advanceTimersByTime(600);
      expect(onpress.mock.calls).toEqual([
        [1, "press"],
        [0, "long-press"],
      ]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("marks a key whose picture is shown as given, so that a wait does not shade it", async () => {
    vi.useFakeTimers();
    try {
      const given: Shown = {
        ...shown,
        keys: shown.keys.map((key, index) => ({
          ...key,
          "double-press": true,
          "artwork-as-given": index === 1,
        })),
      };
      render(Surface, { shown: given, onpress: vi.fn() });
      const key = screen.getByRole("button", { name: "Scale" });
      const other = screen.getByRole("button", {
        name: "Twinkle, Twinkle, playing",
      });
      expect(key.classList.contains("given")).toBe(true);
      expect(other.classList.contains("given")).toBe(false);
      await fireEvent.click(other);
      expect(other.classList.contains("waiting")).toBe(true);
      // A key that waits is shaded, as its image is.
      const shade = (button: HTMLElement) =>
        getComputedStyle(button.querySelector("img")!).filter;
      expect(shade(other)).toBe("brightness(0.5)");
      await fireEvent.click(other);
      await fireEvent.click(key);
      expect(key.classList.contains("waiting")).toBe(true);
      // The image of a key whose picture is shown as given is not: the key is outlined.
      expect(shade(key)).toBe("none");
      expect(getComputedStyle(key).outlineWidth).toBe("3px");
    } finally {
      vi.useRealTimers();
    }
  });

  it("waits on a key with a double press for a second click, and sends one click as a press after the wait", async () => {
    vi.useFakeTimers();
    try {
      const onpress = vi.fn();
      const doubled: Shown = {
        ...shown,
        keys: shown.keys.map((key, index) => ({
          ...key,
          "double-press": index === 1,
        })),
      };
      const { rerender } = render(Surface, { shown: doubled, onpress });
      const key = screen.getByRole("button", { name: "Scale" });
      await fireEvent.click(key);
      expect(key.classList.contains("waiting")).toBe(true);
      await fireEvent.click(key);
      expect(key.classList.contains("waiting")).toBe(false);
      expect(onpress.mock.calls).toEqual([[1, "double-press"]]);
      await fireEvent.click(key);
      vi.advanceTimersByTime(DOUBLE_PRESS_MS - 1);
      expect(onpress.mock.calls).toEqual([[1, "double-press"]]);
      vi.advanceTimersByTime(1);
      expect(onpress.mock.calls).toEqual([
        [1, "double-press"],
        [1, "press"],
      ]);
      // A click on another key ends the wait as a press and does nothing more; a key without a double press does
      // not wait.
      const other = screen.getByRole("button", {
        name: "Twinkle, Twinkle, playing",
      });
      await fireEvent.click(key);
      await fireEvent.click(other);
      await fireEvent.click(other);
      expect(onpress.mock.calls.slice(2)).toEqual([
        [1, "press"],
        [0, "press"],
      ]);
      // A surface that turns to another page meanwhile drops the click that waited.
      await fireEvent.click(key);
      await rerender({ shown: { ...doubled, page: 1, pages: 2 } });
      vi.advanceTimersByTime(DOUBLE_PRESS_MS);
      expect(onpress.mock.calls.slice(4)).toEqual([]);
    } finally {
      vi.useRealTimers();
    }
  });

  it("marks a key whose item is starting as busy, and no other", () => {
    render(Surface, { shown: starting, onpress: () => {} });
    const busy = screen
      .getAllByRole("button")
      .map((button) => button.getAttribute("aria-busy"));
    expect(busy).toEqual(["true", "true", null, null]);
  });

  it("says which page it is when there are several", () => {
    const { container, rerender } = render(Surface, {
      shown,
      onpress: () => {},
    });
    expect(container.querySelector(".page")).toBeNull();
    return rerender({ shown: { ...shown, page: 1, pages: 3 } }).then(() => {
      expect(container.querySelector(".page")?.textContent).toBe("Page 2 of 3");
    });
  });
});
