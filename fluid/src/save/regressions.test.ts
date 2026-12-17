// Bugs found by running the saver against a real (isolated) Herdr instance.
import { expect, test } from "bun:test";
import { emptyStore } from "../purpose";
import { convertSpaces } from "./convert";
import { slugCandidates } from "./omp";
import type { DocSpace, TerminalInfo } from "./types";

test("omp names session folders under the home and temp folders differently", () => {
  const home = "C:\\Users\\u";
  const tmp = "C:\\Users\\u\\AppData\\Local\\Temp";
  expect(slugCandidates("D:\\Desktop\\chats", home, tmp)).toEqual(["--D--Desktop-chats--"]);
  expect(slugCandidates("C:\\Users\\u\\AppData\\Local\\Temp\\x\\work", home, tmp)).toEqual([
    "--C--Users-u-AppData-Local-Temp-x-work--",
    "-AppData-Local-Temp-x-work",
    "-tmp-x-work",
  ]);
  // Matching is case-insensitive and respects folder boundaries.
  expect(slugCandidates("c:\\users\\u\\proj", home, tmp)).toContain("-proj");
  expect(slugCandidates("C:\\Users\\user2\\proj", home, tmp)).toHaveLength(1);
});

test("a pane's name comes from its document leaf title", async () => {
  const term: TerminalInfo = { address: "t1", agent: "pwsh.exe", cwd: "C:\\w", title: null, shellPid: 1, paneName: null };
  const spaces: DocSpace[] = [{
    id: "s", name: "w", folder: "C:\\w",
    tabs: [{ id: "tb", name: "1", root: { id: "n", type: "block", title: "api", content: { terminal: "t1" } } }],
  }];
  const [space] = await convertSpaces(spaces, [term], [], async () => ({ thread: null }), emptyStore());
  const root = space?.tabs[0]?.root;
  expect(root?.kind === "pane" ? root.name : "wrong node").toBe("api");
});
