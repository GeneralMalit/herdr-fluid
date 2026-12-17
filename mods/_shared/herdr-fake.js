// The one fake "herdr" module for bun tests. `bun test mods` runs every test file in one process and
// the first mocked "herdr" sticks, so every test file registers this same, complete fake:
//   mock.module("herdr", () => herdrFake);
// Tests that need files set `herdrFake.files = new Map()` and clear it again.
export const herdrFake = {
  store: {},
  files: null,
  checking: () => false,
  home: () => "/home/me",
  exec: async (command, args = []) => {
    if (herdrFake.files && command === "rm") herdrFake.files.delete(args[args.length - 1]);
    return { code: 0, stdout: "", stderr: "" };
  },
  window: () => ({ platform: "linux" }),
  readTextFile: async (path) => (herdrFake.files ? herdrFake.files.get(path) ?? null : null),
  writeTextFile: async (path, text, expected) => {
    if (!herdrFake.files) return null;
    const current = herdrFake.files.get(path) ?? null;
    if (current !== expected) throw new Error("The file changed outside Herdr.");
    herdrFake.files.set(path, text);
    return null;
  },
  watchFolder: async () => [],
  shared: (key) => herdrFake.store[key],
  setShared: (key, value) => {
    herdrFake.store[key] = value;
  },
};
