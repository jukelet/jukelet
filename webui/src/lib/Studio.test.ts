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
  ],expect.any(String),expect.any(String)));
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

it("assigns an empty button in the selected row and column in one change",async () => {
  vi.spyOn(api,"current").mockResolvedValue({
    configuration:{screens:{home:{}},sources:{music:{plugin:"spotify"}}},revision:"a",origins:[],
  });
  const edit = vi.spyOn(api,"editScreen").mockResolvedValue();
  render(Studio,{history:false,operations:["config.change"],preview:{screen:"home",columns:8,empty:17}});
  await fireEvent.input(await screen.findByLabelText("Spotify URI"),{target:{value:"spotify:track:example"}});
  await fireEvent.click(screen.getByText("Assign track"));
  await waitFor(() => expect(edit).toHaveBeenCalledTimes(1));
  const edits = edit.mock.calls[0]![0];
  expect(edits[0]).toMatchObject({set:{value:{item:{source:"music",uri:"spotify:track:example"}}}});
  expect(edits[2]).toMatchObject({set:{path:["screens","home","layout","variants","8x4",expect.any(String)],value:[3,2]}});
});

it("replaces only the item of a pinned placement",async () => {
  vi.spyOn(api,"current").mockResolvedValue({
    configuration:{sources:{files:{plugin:"local-files"}},screens:{home:{
      layout:{mode:"fixed",variants:{"3x2":{song:[2,2]}}},
      placements:{song:{label:"Song",item:{source:"files",path:"Old.wav"}}}
    }}},revision:"a",origins:[],
  });
  const edit = vi.spyOn(api,"editScreen").mockResolvedValue();
  render(Studio,{history:false,operations:["config.change"]});
  await fireEvent.click(await screen.findByText("Song"));
  const field = screen.getByLabelText("File path or item identifier") as HTMLInputElement;
  expect(field.value).toBe("Old.wav");
  await fireEvent.input(field,{target:{value:"New.wav"}});
  await fireEvent.click(screen.getByText("Replace track"));
  await waitFor(() => expect(edit).toHaveBeenCalledWith([{set:{
    path:["screens","home","placements","song","item"],value:{source:"files",path:"New.wav"}
  }}],expect.any(String),expect.any(String)));
});

it("follows screen buttons, searches by the parent and lets the shortcut itself be edited",async () => {
  vi.spyOn(api,"current").mockResolvedValue({
    configuration:{screens:{
      home:{name:"Start",placements:{link:{screen:"albums"}}},
      albums:{name:"Albums",placements:{disc:{screen:"disc"}}},
      disc:{name:"Disc one",placements:{loop:{screen:"home"}}},
    }},revision:"a",origins:[],
  });
  const edit = vi.spyOn(api,"editScreen");
  render(Studio,{history:false,operations:["config.change"]});
  await fireEvent.click(await screen.findByText("Albums"));
  await fireEvent.click(screen.getByText("Disc one"));
  await fireEvent.click(screen.getByRole("button",{name:"Albums"}));
  await fireEvent.click(screen.getByText("Edit shortcuts"));
  await fireEvent.click(screen.getByText("Disc one"));
  expect(screen.getByLabelText("Button label")).toBeTruthy();
  await fireEvent.click(screen.getByText("Find a screen"));
  await fireEvent.input(screen.getByRole("searchbox"),{target:{value:"albums disc"}});
  expect(screen.getByText("Start › Albums")).toBeTruthy();
  expect(edit).not.toHaveBeenCalled();
});

it("retains a sparse XL layout on a direct visit without a remote preview", async () => {
  vi.spyOn(api,"current").mockResolvedValue({
    configuration:{screens:{home:{
      layout:{mode:"fixed",variants:{"8x4":{song:[3,2]}}},
      placements:{song:{label:"Song"}}
    }}},revision:"a",origins:[],
  });
  render(Studio,{history:false,operations:["config.change"]});
  await fireEvent.click(await screen.findByText("Song"));
  expect(screen.getByText("18").getAttribute("aria-pressed")).toBe("true");
});

it("removes all pins with a button and shows a refusal from the node",async () => {
  vi.spyOn(window,"confirm").mockReturnValue(true);
  vi.spyOn(api,"current").mockResolvedValue({
    configuration:{screens:{home:{
      layout:{mode:"fixed",variants:{"3x2":{song:[1,2]},"8x4":{song:[3,2]}}},
      placements:{song:{label:"Song"}}
    }}},revision:"a",origins:[],
  });
  const edit = vi.spyOn(api,"editScreen").mockRejectedValue(new api.ApiError("validation","screen.yaml 3:7","in-use"));
  render(Studio,{history:false,operations:["config.change"]});
  await fireEvent.click(await screen.findByText("Song"));
  await fireEvent.click(screen.getByText("Delete"));
  expect((await screen.findByRole("alert")).textContent).toContain("screen.yaml 3:7 · in-use");
  expect(edit.mock.calls[0]?.[0]).toEqual([
    {drop:{path:["screens","home","layout","variants","3x2","song"]}},
    {drop:{path:["screens","home","layout","variants","8x4","song"]}},
    {drop:{path:["screens","home","placements","song"]}},
  ]);
});

it("pins a new track on the last row of a three by three surface",async () => {
  vi.spyOn(api,"current").mockResolvedValue({
    configuration:{screens:{home:{}},sources:{files:{plugin:"local-files"}}},revision:"a",origins:[],
  });
  const edit = vi.spyOn(api,"editScreen").mockResolvedValue();
  render(Studio,{history:false,operations:["config.change"],preview:{screen:"home",columns:3,rows:3,empty:6}});
  await fireEvent.input(await screen.findByLabelText("File path or item identifier"),{target:{value:"New.wav"}});
  await fireEvent.click(screen.getByText("Assign track"));
  await waitFor(() => expect(edit).toHaveBeenCalledTimes(1));
  expect(edit.mock.calls[0]![0][2]).toMatchObject({set:{path:["screens","home","layout","variants","3x3",expect.any(String)],value:[3,1]}});
});

it("shows who changed a document and fetches the next page of history",async()=>{
  const steps=vi.spyOn(api,"steps").mockResolvedValueOnce({kept:true,"more-after":"step1",steps:[{
    id:"step1",at:"2026-01-01T10:00:00Z",how:"change",who:{kind:"user",name:"tester"},
    patch:"+ New title",paths:[["screens","jazz"]]
  }]}).mockResolvedValueOnce({kept:true,steps:[{id:"step2",at:"2026-01-02T10:00:00Z",how:"file",patch:""}]});
  render(Studio,{history:true,operations:["config.history"]});
  expect(await screen.findByText("screens › jazz")).toBeTruthy();
  expect(screen.getByText(/tester/)).toBeTruthy();
  await fireEvent.click(screen.getByText("Show differences"));
  expect(screen.getByText("+ New title")).toBeTruthy();
  await fireEvent.click(screen.getByText("More results"));
  expect(await screen.findByText("File edited")).toBeTruthy();
  expect(steps).toHaveBeenLastCalledWith("step1");
});
