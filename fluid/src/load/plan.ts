import type { SaveFile, SaveNote, SaveNode, SavePane, SaveSpace, SaveTab } from "../schema";
import type { ArgValue, LoadPlan, LoadStep, PlanOptions, Ref } from "./types";

/** An existing pane or terminal that occupies the region a tree node must fill. */
type Anchor = { terminal: Ref } | { pane: Ref };
type Args = LoadStep["args"];
type Leaf = SavePane | SaveNote;
const NOTE_MOD = "fluid-notepad";

class Builder {
  readonly steps: LoadStep[] = [];
  readonly notes: string[] = [];

  add(command: string, args: Args, describe: string, startsAgent = false, purpose?: string | null): string {
    const id = `s${this.steps.length + 1}`;
    this.steps.push({ id, command, args, describe, startsAgent, ...(purpose ? { purpose } : {}) });
    return id;
  }
}

interface Ctx {
  b: Builder;
  restore: boolean;
  /** "space/tab", for notes. */
  where: string;
  noteTitle: (id: string) => string;
}

const ref = (id: string, key: string): Ref => ({ $ref: `${id}.${key}` });

function firstLeaf(node: SaveNode): Leaf {
  if (node.kind !== "split") return node;
  const child = node.children[0];
  if (!child) throw new Error("the save contains an empty split");
  return firstLeaf(child);
}

function resumeArgv(pane: SavePane, restore: boolean): string[] | null {
  const running = pane.running;
  if (running.type !== "agent") return null;
  const resume = running.thread?.resume;
  if (!resume) return null;
  // `--restore` exists only for omp.
  return restore && running.agent === "omp" ? resume.map(arg => (arg === "--resume" ? "--restore" : arg)) : [...resume];
}

/** Starting folder and, for a resumable agent, the argv that resumes it. */
function launchArgs(pane: SavePane, restore: boolean, fallbackFolder?: string | null): Args {
  const argv = resumeArgv(pane, restore);
  const folder = pane.cwd ?? fallbackFolder;
  return { ...(folder ? { folder } : {}), ...(argv ? { argv } : {}) };
}

function noteFor(pane: SavePane, where: string, restore: boolean): string | null {
  const running = pane.running;
  if (running.type === "agent" && !resumeArgv(pane, restore)) return `agent ${running.agent} in ${where} not resumed (no thread)`;
  if (running.type === "program") return `${running.processName ?? "a program"} was running in ${where} (not restarted)`;
  return null;
}

/** Creates the next sibling region by splitting `from`, and returns the anchor of the new pane. */
function splitFrom(ctx: Ctx, from: Anchor, direction: "right" | "down", leaf: Leaf): Anchor {
  ctx.b.add("pane.focus", from, "focus the pane to split");
  if (leaf.kind === "note") {
    const id = ctx.b.add(
      "pane.split",
      { direction, mod: NOTE_MOD, props: { file: leaf.note } },
      `split ${direction}: note "${ctx.noteTitle(leaf.note)}"`,
    );
    return { pane: ref(id, "pane") };
  }
  if (leaf.running.type === "mod") {
    // props come from a validated JSON save, so they are JSON-compatible.
    const props = leaf.running.props as ArgValue;
    const id = ctx.b.add("pane.split", { direction, mod: leaf.running.mod, props }, `split ${direction}: mod ${leaf.running.mod}`);
    return { pane: ref(id, "pane") };
  }
  const args = launchArgs(leaf, ctx.restore);
  const id = ctx.b.add(
    "terminal.open",
    { place: direction, ...args },
    `split ${direction}${args.argv ? " and resume agent" : ""}`,
    Boolean(args.argv),
    leaf.purpose,
  );
  return { terminal: ref(id, "terminal") };
}

/** Realizes `node` inside the region held by `anchor`. All sibling anchors exist before any child is subdivided. */
function build(ctx: Ctx, node: SaveNode, anchor: Anchor): void {
  if (node.kind === "note") {
    ctx.b.notes.push(`${ctx.where}: note "${ctx.noteTitle(node.note)}"`);
    return;
  }
  if (node.kind === "pane") {
    const note = noteFor(node, ctx.where, ctx.restore);
    if (note) ctx.b.notes.push(note);
    if (node.note) ctx.b.notes.push(`${ctx.where}: ${node.note}`);
    if (node.name) {
      ctx.b.add("pane.focus", anchor, "focus the pane to name it");
      ctx.b.add("pane.rename", { name: node.name }, `name pane "${node.name}"`);
    }
    return;
  }
  const direction = node.direction === "row" ? "right" : "down";
  const anchors = [anchor];
  for (const child of node.children.slice(1)) anchors.push(splitFrom(ctx, anchors[anchors.length - 1] ?? anchor, direction, firstLeaf(child)));
  node.children.forEach((child, i) => build(ctx, child, anchors[i] ?? anchor));
}

/** Creates a tab's first terminal (or note): `space.new` for a space's first tab, `tab.new` for the rest. */
function createTab(ctx: Ctx, space: SaveSpace, tab: SaveTab, spaceStep: string | null): { anchor: Anchor; spaceStep: string } {
  const first = firstLeaf(tab.root);
  if (first.kind === "note") {
    if (spaceStep !== null) {
      const id = ctx.b.add(
        "tab.new",
        {
          space: ref(spaceStep, "space"),
          focus: false,
          ...(tab.named ? { name: tab.name } : {}),
          mod: NOTE_MOD,
          props: { file: first.note },
        },
        `open tab "${tab.name}" with note "${ctx.noteTitle(first.note)}"`,
      );
      return { anchor: { pane: ref(id, "pane") }, spaceStep };
    }
    const folder = space.folder ? { folder: space.folder } : {};
    const spaceId = ctx.b.add(
      "space.new",
      { focus: false, ...(space.named ? { name: space.name } : {}), ...(tab.named ? { tab: tab.name } : {}), ...folder },
      `open space "${space.name}"`,
    );
    ctx.b.notes.push(`${ctx.where}: a note pane cannot be a space's first pane; opened beside a shell`);
    const direction = tab.root.kind === "split" && tab.root.direction === "column" ? "down" : "right";
    ctx.b.add("pane.focus", { terminal: ref(spaceId, "terminal") }, "focus the pane to split");
    const splitId = ctx.b.add(
      "pane.split",
      { direction, mod: NOTE_MOD, props: { file: first.note } },
      `split ${direction}: note "${ctx.noteTitle(first.note)}"`,
    );
    return { anchor: { pane: ref(splitId, "pane") }, spaceStep: spaceId };
  }
  const isMod = first.running.type === "mod";
  if (isMod) ctx.b.notes.push(`${ctx.where}: a mod pane cannot be a tab's first pane; opened as a shell`);
  const fallbackFolder = spaceStep === null ? space.folder : null;
  // A mod has no folder of its own: its stand-in shell opens in the space folder.
  const launch = isMod ? (fallbackFolder ? { folder: fallbackFolder } : {}) : launchArgs(first, ctx.restore, fallbackFolder);
  const startsAgent = Boolean(launch.argv);

  if (spaceStep === null) {
    const id = ctx.b.add(
      "space.new",
      { focus: false, ...(space.named ? { name: space.name } : {}), ...(tab.named ? { tab: tab.name } : {}), ...launch },
      `open space "${space.name}"`,
      startsAgent,
      first.purpose,
    );
    return { anchor: { terminal: ref(id, "terminal") }, spaceStep: id };
  }
  const id = ctx.b.add(
    "tab.new",
    { space: ref(spaceStep, "space"), focus: false, ...(tab.named ? { name: tab.name } : {}), ...launch },
    `open tab "${tab.name}"`,
    startsAgent,
    first.purpose,
  );
  return { anchor: { terminal: ref(id, "terminal") }, spaceStep };
}

/** Pure: turns a save into the `herdr-app do` steps that rebuild it. Never closes or changes anything existing. */
export function planLoad(save: SaveFile, opts: PlanOptions = {}): LoadPlan {
  const selected = opts.spaces ?? save.spaces.map((_, i) => i + 1);
  const b = new Builder();
  const noteTitle = opts.noteTitle ?? ((id: string) => id);
  let hasSplit = false;

  for (const index of selected) {
    const space = save.spaces[index - 1];
    if (!space) throw new Error(`space ${index} is out of range (the save has ${save.spaces.length})`);
    let spaceStep: string | null = null;
    for (const tab of space.tabs) {
      const ctx: Ctx = { b, restore: opts.restore ?? false, where: `${space.name}/${tab.name}`, noteTitle };
      const created = createTab(ctx, space, tab, spaceStep);
      spaceStep = created.spaceStep;
      build(ctx, tab.root, created.anchor);
      hasSplit ||= tab.root.kind === "split";
    }
  }
  if (hasSplit) b.notes.push("split sizes are approximated");
  return { steps: b.steps, notes: b.notes };
}
