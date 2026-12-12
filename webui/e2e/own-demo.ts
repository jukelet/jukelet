// A demo of a test's own, beside the one the configuration starts: with options of its own, as one that has every
// caller sign in, as one of the local network must on a node that runs. It prints where it runs and its setup code
// where it was started, which is where a test reads them.

import { type ChildProcess, spawn } from "node:child_process";
import { rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";

export interface OwnDemo {
  /** Where the demo runs, as `http://127.0.0.1:<port>`. */
  address: string;
  /** The setup code of its first user. */
  code: string;
  stop: () => void;
}

/** Starts `jukeletd demo --require-sign-in` with `options`, its files in a folder of `name`. */
export async function ownDemo(name: string, options: string[] = []): Promise<OwnDemo> {
  const folder = join(tmpdir(), name);
  rmSync(folder, { recursive: true, force: true });
  // The other tests' demo has built the program already.
  const demo: ChildProcess = spawn(
    "cargo",
    [
      "run", "--locked", "--quiet", "--package", "jukeletd", "--",
      "demo", "--port", "0", "--require-sign-in", "--dir", folder, ...options,
    ],
    { cwd: "..", stdio: ["ignore", "pipe", "inherit"] },
  );
  const lines = createInterface({ input: demo.stdout! });
  let address = "";
  let code = "";
  await new Promise<void>((started, failed) => {
    demo.once("exit", (status) => failed(new Error(`the demo ended with ${status}`)));
    lines.on("line", (line) => {
      address ||= line.match(/^Jukelet demo is running at (http:\/\/\S+)$/)?.[1] ?? "";
      code ||= line.match(/the setup code ([0-9A-Z]{4}-[0-9A-Z]{4})\.$/)?.[1] ?? "";
      if (address && code) {
        started();
      }
    });
  });
  return { address, code, stop: () => demo.kill() };
}
