import { fireEvent, render, screen, waitFor } from "@testing-library/svelte";
import { afterEach, expect, it, vi } from "vitest";
import Studio from "./Studio.svelte";
import { bundles } from "./i18n.svelte";
import * as api from "./api";

afterEach(() => {vi.restoreAllMocks();});

it("ships the same messages in both languages", () => {
  expect([...bundles[0]!._messages.keys()].sort()).toEqual([...bundles[1]!._messages.keys()].sort());
});

function setup(hidden:string[][] = []) {
  const snapshot = {configuration:{screens:{home:{placements:{
    first:{order:10,label:"Jazz"}, second:{order:20,label:"News"}
  }}}},revision:"a",origins:[],withheld:hidden};
  const get = vi.spyOn(api,"current").mockResolvedValue(snapshot);
  const edit = vi.spyOn(api,"editScreen").mockResolvedValue();
  render(Studio,{history:false,operations:["config.change"]});
  return {edit,get,snapshot};
}

it("moves a tile with a tap and submits one history step",async () => {
  const {edit} = setup();
  await fireEvent.click(await screen.findByText("News"));
  await fireEvent.click(screen.getByText("Move earlier"));
  await waitFor(() => expect(edit).toHaveBeenCalledWith([
    {set:{path:["screens","home","placements","second","order"],value:1}},
    {set:{path:["screens","home","placements","first","order"],value:2}}
  ],expect.any(String)));
});

it("refreshes stale data before sending an edit",async () => {
  const {edit,get,snapshot} = setup();
  await fireEvent.click(await screen.findByText("News"));
  get.mockResolvedValue({...snapshot,revision:"b"});
  await fireEvent.click(screen.getByText("Move earlier"));
  expect((await screen.findByRole("alert")).textContent).toContain("Someone changed");
  expect(edit).not.toHaveBeenCalled();
});

it("does not offer to replace a withheld label", async () => {
  setup([["screens","home","placements","first","label"]]);
  await fireEvent.click(await screen.findByText("Jazz"));
  expect(screen.queryByLabelText("Button label")).toBeNull();
});

it("changes the preview width locally and moves a button by its position", async () => {
  const {edit} = setup();
  await fireEvent.click(await screen.findByText("Jazz"));
  await fireEvent.change(screen.getByLabelText("Preview columns"), {target:{value:"8"}});
  expect(await screen.findByText("Right · 5–8")).toBeTruthy();
  expect(edit).not.toHaveBeenCalled();
  await fireEvent.click(screen.getByRole("button",{name:"2"}));
  await waitFor(() => expect(edit).toHaveBeenCalledTimes(1));
  expect(edit.mock.calls[0]?.[0][1]).toEqual({set:{path:["screens","home","placements","first","order"],value:2}});
});

it("opens the selected device screen at its width even with just one placement", async () => {
  vi.spyOn(api,"current").mockResolvedValue({
    configuration:{screens:{other:{},music:{placements:{radio:{label:"Radio"}}}}},
    revision:"a",origins:[],withheld:[],
  });
  render(Studio,{history:false,operations:["config.change"],preview:{screen:"music",columns:8}});
  expect(await screen.findByText("Radio")).toBeTruthy();
  expect(screen.getByText("Right · 5–8")).toBeTruthy();
});
