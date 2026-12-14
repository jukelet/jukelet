import {fireEvent,render,screen,waitFor} from "@testing-library/svelte";
import {afterEach,expect,it,vi} from "vitest";
import Tools from "./Tools.svelte";
import * as api from "./api";

afterEach(()=>vi.restoreAllMocks());

it("lists tokens immediately, validates the name and duration and sends selected scopes",async()=>{
  vi.spyOn(api,"tokens").mockResolvedValue({tokens:[]});
  vi.spyOn(api,"current").mockResolvedValue({configuration:{profiles:{a:{name:"Alex"}}},origins:[],revision:"1"});
  const issue=vi.spyOn(api,"issue").mockRejectedValue(new api.ApiError("validation","Bad profile","no-such-profile"));
  vi.spyOn(window,"confirm").mockReturnValue(true);
  render(Tools,{operations:["token.list","token.make","config.get"]});
  expect(await screen.findByText("No entries yet.")).toBeTruthy();
  const name=screen.getByLabelText("Name") as HTMLInputElement;
  const days=screen.getByLabelText("Days") as HTMLInputElement;
  await fireEvent.input(name,{target:{value:"Invalid!"}});
  await fireEvent.input(days,{target:{value:"366"}});
  expect(name.validity.valid).toBe(false);
  expect(days.validity.valid).toBe(false);
  await fireEvent.input(name,{target:{value:"audio-1"}});
  await fireEvent.input(days,{target:{value:"7"}});
  await fireEvent.click(await screen.findByLabelText("Alex"));
  await fireEvent.click(screen.getByLabelText("Control"));
  await fireEvent.click(screen.getByText("Create token"));
  await waitFor(()=>expect(issue).toHaveBeenCalledWith({name:"audio-1",days:7,profiles:["a"],scopes:["read","control"]}));
  expect((await screen.findByRole("alert")).textContent).toContain("no-such-profile");
});

it("distinguishes no recording from zero and follows a continuation date",async()=>{
  const fetch=vi.fn().mockResolvedValueOnce(Response.json({
    profile:"alex",state:"not-recorded",all:{plays:0,"heard-ms":0},days:[],"more-from":"2026-01-02",
  })).mockResolvedValueOnce(Response.json({
    profile:"alex",state:"not-recorded",all:{plays:0,"heard-ms":0},days:[],
  }));
  vi.stubGlobal("fetch",fetch);
  try {
    render(Tools,{operations:["statistics.listening"]});
    for(const [field,value] of [["Profile","alex"],["From","2026-01-01"],["To","2026-01-02"]] as const)
      await fireEvent.input(screen.getByLabelText(field),{target:{value}});
    await fireEvent.click(screen.getByRole("button",{name:"Listening"}));
    expect(await screen.findByText(/Listening history is off/)).toBeTruthy();
    expect(screen.queryByText(/Plays 0/)).toBeNull();
    expect(fetch.mock.calls[1]?.[0]).toContain("from=2026-01-02");
  } finally {vi.unstubAllGlobals();}
});
