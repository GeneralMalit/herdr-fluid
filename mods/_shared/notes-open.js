// Opens notes in notepad panes. A note that is already open gets its pane focused instead of a
// second pane. New notes are separate pages recorded with the space they were made in.
import { run, panes, spaces, focused } from "herdr";
import { fluidSettings } from "./settings.js";
import { newId, createNote, openPanes } from "./notes.js";

export function openNote(noteId) {
  const open = openPanes();
  const pane = Object.keys(open).find((id) => open[id] === noteId);
  if (pane && panes().some((p) => p.pane === pane && p.mod === "fluid-notepad")) {
    run("pane.focus", { pane });
    return;
  }
  run("pane.split", {
    direction: fluidSettings()["notepad.direction"],
    mod: "fluid-notepad",
    props: { file: noteId },
  });
}

function currentSpace() {
  return focused()?.space ?? spaces().find((s) => s.active)?.id ?? null;
}

let queue = Promise.resolve();

// Creates a note in the current space (or `spaceId`) and opens it. Calls run one after another, so
// two quick clicks never collide on an id or the index file.
export function newNote(spaceId = currentSpace()) {
  const job = queue.then(async () => {
    const id = newId();
    await createNote(id, spaceId);
    openNote(id);
    return id;
  });
  queue = job.catch(() => {});
  return job;
}
