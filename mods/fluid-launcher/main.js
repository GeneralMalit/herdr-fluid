// Palette: "New agent…". Starts an agent: pick the agent, say what it is for, then where to start.
import { notify, knownAgents, pickFolder, focused } from "herdr";
import { PickList } from "./picklist.js";
import { fluid } from "./fluid.js";
import { fluidSettings } from "./settings.js";

const lastSegment = (path) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;

export default class FluidLauncher extends PickList {
  init(props, cx) { this.stage = "agent"; super.init(props, cx); }
  title() { return this.stage === "agent" ? "New agent" : `Start ${this.agent.name}`; }
  placeholder() { return "Type here…"; }
  hint() {
    if (this.stage === "agent") return "Pick an agent to start";
    return "Choose where to start";
  }
  emptyText() { return "No installed agents found"; }

  async search(text) {
    if (this.stage === "folder") {
      const folder = focused()?.cwd ?? null;
      const here = { kind: "here", label: "Start here", detail: folder ? lastSegment(folder) : "home" };
      const back = { kind: "back", label: "← Back" };
      if (fluidSettings()["launcher.folder"] === "here") return [here, back];
      return [here, { kind: "pick", label: "Pick a folder…" }, back];
    }
    this.agents ??= (await knownAgents()).filter((a) => a.installed);
    const typed = text.trim().toLowerCase();
    return this.agents
      .filter((a) => a.name.toLowerCase().includes(typed))
      .map((a) => ({ kind: "agent", agent: a, label: a.name, detail: a.key }));
  }

  async pick(row, cx) {
    if (row.kind === "agent") {
      this.agent = row.agent;
      this.stage = "folder";
      this.resetInput();
      this.refresh(cx);
      return;
    }
    if (row.kind === "back") {
      this.stage = "agent";
      this.resetInput();
      this.refresh(cx);
      return;
    }
    let folder;
    if (row.kind === "here") folder = focused()?.cwd ?? null;
    else {
      folder = await pickFolder({ prompt: "Start here" });
      if (!folder) return;
    }
    return this.launchAgent(folder, cx);
  }

  async launchAgent(folder, cx) {
    this.say("Starting…", cx);
    const args = ["launch", "--argv-json", JSON.stringify(this.agent.run)];
    if (folder) args.push("--folder", folder);
    const r = await fluid(...args);
    const warnings = Array.isArray(r.warnings) ? r.warnings : [];
    notify({
      title: `Started ${this.agent.name}`,
      body: warnings.length ? warnings.join(" · ") : r.sessionId ? "thread id recorded" : undefined,
      level: warnings.length ? "warning" : "success",
    });
    this.close();
  }
}
