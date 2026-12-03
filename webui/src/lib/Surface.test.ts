import { fireEvent, render, screen } from "@testing-library/svelte";
import { describe, expect, it, vi } from "vitest";
import type { Shown } from "./api";
import Surface from "./Surface.svelte";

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
    expect(onpress.mock.calls).toEqual([[1], [3]]);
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
