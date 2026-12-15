// F-MCP-1: every action of the page is an operation of the API, so that what a person does in the panel is one of the
// operations an assistant's tools are made from, offered to it or refused with a reason.
//
// The page reaches the node through `api.ts` alone, whose `query` and `command` take only the names of operations the
// API's published document lists (`QueryName`, `CommandName`), so a name outside it fails the type check. This test
// reads the page's own source and fails where that does not hold: a request made elsewhere, by `fetch` or anything else
// that reaches the network, an address of the API written elsewhere, or a name in `api.ts` that the document does not
// list, also one cast past the type check.

import { readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";
import { describe, expect, it } from "vitest";

const SOURCE = join(import.meta.dirname, "..");
const DOCUMENT = join(import.meta.dirname, "../../../schemas/openapi.json");

/** Every file of the page's source but its tests, by its path within `src`. */
function sources(folder: string = SOURCE): Map<string, string> {
  const found = new Map<string, string>();
  for (const entry of readdirSync(folder, { withFileTypes: true })) {
    const path = join(folder, entry.name);
    if (entry.isDirectory()) {
      for (const [name, text] of sources(path)) {
        found.set(name, text);
      }
    } else if (/\.(ts|js|svelte)$/.test(entry.name) && !/\.test\.ts$/.test(entry.name)) {
      found.set(relative(SOURCE, path), readFileSync(path, "utf8"));
    }
  }
  return found;
}

/**
 * What reaches the network or names the API, and the files that alone may do so; `api-types.ts`, generated from the
 * API's document, names its routes as types only.
 */
const REACHES: [string, RegExp, string[]][] = [
  ["fetch", /\bfetch\s*\(/, ["lib/api.ts"]],
  ["XMLHttpRequest", /\bXMLHttpRequest\b/, []],
  ["sendBeacon", /\bsendBeacon\b/, []],
  ["EventSource", /\bEventSource\b/, []],
  ["WebSocket", /\bnew\s+WebSocket\b/, ["lib/stream.ts"]],
  ["an address of the API", /\/api\/v\d/, ["lib/api.ts", "lib/stream.ts", "lib/api-types.ts"]],
];

/** The operations of the API, by kind, as its published document lists them. */
function operations(): { queries: Set<string>; commands: Set<string> } {
  const document = JSON.parse(readFileSync(DOCUMENT, "utf8")) as { paths: Record<string, unknown> };
  const queries = new Set<string>();
  const commands = new Set<string>();
  for (const path of Object.keys(document.paths)) {
    const query = /^\/api\/v1\/queries\/(.+)$/.exec(path);
    const command = /^\/api\/v1\/commands\/(.+)$/.exec(path);
    if (query?.[1]) queries.add(query[1]);
    if (command?.[1]) commands.add(command[1]);
  }
  return { queries, commands };
}

describe("the page's actions as operations of the API (F-MCP-1)", () => {
  const files = sources();

  it("reaches the node through api.ts and the event stream alone", () => {
    expect(files.has("lib/api.ts")).toBe(true);
    const outside: string[] = [];
    for (const [name, text] of files) {
      for (const [what, pattern, allowed] of REACHES) {
        if (pattern.test(text) && !allowed.includes(name)) {
          outside.push(`${name} uses ${what}`);
        }
      }
    }
    expect(
      outside,
      "the page calls the node through the functions of lib/api.ts, each an operation of the API",
    ).toEqual([]);
  });

  it("calls in api.ts only what the API's document lists", () => {
    const text = files.get("lib/api.ts") ?? "";
    const { queries, commands } = operations();
    expect(queries.size).toBeGreaterThan(0);
    expect(commands.size).toBeGreaterThan(0);
    // The routes api.ts builds are those of operations, and of the tiles' images, which are no action.
    const routes = [...text.matchAll(/\$\{BASE\}\/([a-z-]+)\//g)].map((match) => match[1]);
    expect(new Set(routes)).toEqual(new Set(["queries", "commands", "tiles"]));
    const called = [...text.matchAll(/\b(query|command|send)\s*(?:<[^()]*?>)?\(\s*(["'`])([^"'`]*)\2/g)];
    expect(called.length).toBeGreaterThan(0);
    // A name made of a template with a part filled in is left to the type check, which knows the part's values.
    const unknown = called
      .filter(([, , , name]) => !name?.includes("${"))
      .filter(([, kind, , name]) => !(kind === "query" ? queries : commands).has(name ?? ""))
      .map(([, kind, , name]) => `${kind} ${name}`);
    expect(unknown, "a call of api.ts names no operation of schemas/openapi.json").toEqual([]);
  });
});
