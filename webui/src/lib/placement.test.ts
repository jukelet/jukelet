import {expect,it} from "vitest";
import {previewGrid} from "./placement";

it("resolves profile anchors and reserves paging keys on overflow",()=>{
  const config={profiles:{alex:{"layout-template":"main"}},templates:{main:{slots:{
    back:{anchor:"top-left",action:"nav.back"},turn:{anchor:"top-right",action:"nav.next-page"}
  }}}};
  const page=previewGrid(config,"music",3,2,["a","b","c","d","e","f"],"alex");
  expect([...page.reserved.keys()]).toEqual([0,2,5]);
  expect(page.cells.slice(0,6)).toEqual(["","a","","b","c",""]);
  const tiny=previewGrid(config,"music",2,1,["a","b"],"alex");
  expect(tiny.cells).toEqual(["a","b"]);
});
