// First run: "What are you working on?" — name the task, pick the start folder,
// then choose a shell workspace or an installed agent. Flat layout: no cards,
// no borders, tint and type only.
import { View, div } from "gpui-kit";
import { v_flex, h_flex, InputState, Input } from "gpui-base";
import {
  theme,
  run,
  props,
  closeOverlay,
  notify,
  focused,
  home,
  pickFolder,
  knownAgents,
  setShared,
  checking,
} from "herdr";
import { fluid } from "./fluid.js";
import { SIZE, icon, iconButton, button, field, row as rowEl } from "./style.js";

const shorten = (path) => {
  const h = home();
  if (!path) return "~";
  if (path === h) return "~";
  if (path.startsWith(h + "/") || path.startsWith(h + "\\")) return "~" + path.slice(h.length);
  return path;
};

export default class FluidWelcome extends View {
  init(_props, cx) {
    if (!checking()) setShared("frame.welcomed", "fluid");
    this.step = 1;
    this.task = "";
    this.folder = focused()?.cwd ?? home();
    this.agents = null;
    this.agentsError = null;
    this.loadingAgents = false;
    this.busy = false;
    this.error = null;
    this.closed = false;
    this.at = 0;
    this.handle = cx.focus_handle();
    this.input = InputState.new({ placeholder: "Name this task…" });
    this.input.on("change", (_e, cx) => {
      if (this.error) this.error = null;
      cx.notify();
    });
    this.input.on("submit", (_e, cx) => {
      if (this.step === 1) this.goStep2(cx);
    });
    this.input.focus();
    cx.timer.after(80, () => this.input.focus());
  }

  close() {
    this.closed = true;
    closeOverlay(props().overlay);
  }

  goStep2(cx) {
    const task = this.input.value().trim();
    if (!task || this.busy) return;
    this.task = task;
    this.step = 2;
    this.at = 0;
    this.error = null;
    this.agents = null;
    this.agentsError = null;
    this.loadingAgents = true;
    this.input.blur();
    cx.notify();
    cx.timer.after(60, () => {
      if (!this.closed && this.step === 2) this.handle.focus();
    });
    cx.spawn(async (cx) => {
      let agents = [];
      let error = null;
      try {
        agents = (await knownAgents()).filter((a) => a.installed);
      } catch (e) {
        error = String(e?.message ?? e);
      }
      if (this.closed || this.step !== 2 || this.task !== task) return;
      this.agents = agents;
      this.agentsError = error;
      this.loadingAgents = false;
      cx.notify();
    });
  }

  back(cx) {
    this.step = 1;
    this.error = null;
    this.busy = false;
    cx.notify();
    this.input.focus();
    cx.timer.after(60, () => {
      if (!this.closed && this.step === 1) this.input.focus();
    });
  }

  changeFolder(cx) {
    cx.spawn(async (cx) => {
      try {
        const picked = await pickFolder({ prompt: "Start here" });
        if (picked && !this.closed) {
          this.folder = picked;
          this.error = null;
          cx.notify();
        }
      } catch (e) {
        if (this.closed) return;
        this.error = String(e?.message ?? e);
        cx.notify();
      }
    });
  }

  startAgent(agent, cx) {
    if (this.busy) return;
    const task = this.task;
    const folder = this.folder;
    this.busy = true;
    this.error = null;
    cx.notify();
    cx.spawn(async (cx) => {
      try {
        const args = ["launch", "--argv-json", JSON.stringify(agent.run), "--new-space", "--name", task];
        if (folder) args.push("--folder", folder);
        const r = await fluid(...args);
        const warnings = Array.isArray(r.warnings) ? r.warnings : [];
        notify({
          title: `Started ${agent.name}`,
          body: warnings.length ? warnings.join(" · ") : `New workspace “${task}”`,
          level: warnings.length ? "warning" : "success",
        });
        if (!this.closed) this.close();
      } catch (e) {
        if (this.closed) return;
        this.busy = false;
        this.error = String(e?.message ?? e);
        cx.notify();
      }
    });
  }

  startTerminal(cx) {
    if (this.busy) return;
    const task = this.task;
    const folder = this.folder;
    this.busy = true;
    this.error = null;
    cx.notify();
    try {
      run("space.new", { name: task, ...(folder ? { folder } : {}) });
    } catch (e) {
      this.busy = false;
      this.error = String(e?.message ?? e);
      cx.notify();
      return;
    }
    notify({ title: `Started ${task}`, body: "Terminal workspace created", level: "success" });
    if (!this.closed) this.close();
  }

  choices() {
    const agents = this.agents ?? [];
    return [
      { key: "terminal-only", title: "Terminal only", detail: "shell", icon: "terminal", start: (cx) => this.startTerminal(cx) },
      ...agents.map((agent) => ({
        key: `agent-${agent.key}`,
        title: agent.name,
        detail: agent.key,
        icon: "agent",
        start: (cx) => this.startAgent(agent, cx),
      })),
    ];
  }

  startSelected(cx) {
    if (this.busy) return;
    const list = this.choices();
    const option = list[this.at] ?? list[0];
    if (option) option.start(cx);
  }

  hero(t, title, subtitle) {
    return h_flex()
      .flex_none()
      .px(22)
      .pt(20)
      .pb(12)
      .gap(10)
      .items_start()
      .child(
        v_flex()
          .flex_1()
          .min_w(0)
          .gap(4)
          .child(div().text_size(SIZE.hero).font_semibold().text_color(t.foreground).child(title))
          .when(Boolean(subtitle), (el) => el.child(div().text_size(SIZE.small).text_color(t.dim).child(subtitle))),
      )
      .child(iconButton(t, "fw-close", "x", "Close", () => this.close()));
  }

  stepOne(t) {
    const can = this.input.value().trim().length > 0;
    return [
      this.hero(t, "What are you working on?", "Name this task and pick where it starts."),
      v_flex().flex_1().min_h(0).w_full().px(22).gap(12)
        .child(field(t, Input.new(this.input).flex_1().min_w(0).h_full().text_size(SIZE.body).text_color(t.foreground)))
        .child(
          h_flex().w_full().gap(8).items_center().px(4)
            .child(icon("folder", t.dim))
            .child(div().flex_1().min_w(0).truncate().text_color(t.muted).child(shorten(this.folder)))
            .child(button(t, "fw-change-folder", "Change…", (_e, cx) => this.changeFolder(cx), { kind: "ghost" })),
        )
        .when(Boolean(this.error), (el) => el.child(div().px(2).text_size(SIZE.small).text_color(t.blocked).child(this.error))),
      h_flex()
        .flex_none()
        .w_full()
        .px(22)
        .pb(18)
        .items_center()
        .justify_between()
        .child(button(t, "fw-skip", "Skip", () => this.close(), { kind: "ghost" }))
        .child(button(t, "fw-continue", "Continue", (_e, cx) => this.goStep2(cx), { kind: "primary", disabled: !can })),
    ];
  }

  choiceRow(t, option, index) {
    const selected = index === this.at;
    return rowEl(t, `fw-choice-${option.key}`, { selected, height: 32 })
      .on_click((_e, cx) => {
        this.at = index;
        cx.notify();
      })
      .child(icon(option.icon, selected ? t.foreground : t.muted))
      .child(div().flex_1().min_w(0).truncate().font_medium().text_color(t.foreground).child(option.title))
      .when(Boolean(option.detail), (el) =>
        el.child(div().flex_none().text_size(SIZE.small).text_color(t.dim).child(option.detail)));
  }

  stepTwo(t) {
    const agents = this.agents ?? [];
    const list = this.choices();
    if (this.at >= list.length) this.at = Math.max(0, list.length - 1);
    const can = !this.busy && list.length > 0;
    return [
      this.hero(t, "What are you working on?", `How should “${this.task}” start?`),
      v_flex()
        .id("fw-choices")
        .flex_1()
        .min_h(0)
        .w_full()
        .px(22)
        .gap(2)
        .overflow_y_scrollbar()
        .children(list.map((option, index) => this.choiceRow(t, option, index)))
        .when(this.loadingAgents, (el) => el.child(div().px(8).py(6).text_size(SIZE.small).text_color(t.dim).child("Looking for agents…")))
        .when(Boolean(this.agentsError), (el) =>
          el.child(div().px(8).py(6).text_size(SIZE.small).text_color(t.blocked).child(`Couldn't list agents: ${this.agentsError}`)))
        .when(!this.loadingAgents && !this.agentsError && agents.length === 0, (el) =>
          el.child(div().px(8).py(6).text_size(SIZE.small).text_color(t.dim).child("No installed agents found"))),
      ...(this.error ? [div().flex_none().px(22).pb(4).text_size(SIZE.small).text_color(t.blocked).child(this.error)] : []),
      h_flex()
        .flex_none()
        .w_full()
        .px(22)
        .pb(18)
        .items_center()
        .justify_between()
        .child(button(t, "fw-back", "Back", (_e, cx) => this.back(cx), { kind: "ghost" }))
        .child(button(t, "fw-start", this.busy ? "Starting…" : "Start", (_e, cx) => this.startSelected(cx), {
          kind: "primary",
          disabled: !can,
        })),
    ];
  }

  render() {
    const t = theme();
    return v_flex()
      .id("fw-root")
      .track_focus(this.handle)
      .size_full()
      .bg(t.popover)
      .text_size(SIZE.body)
      .text_color(t.foreground)
      .on_key_down((e, cx) => {
        if (e.key === "escape") {
          if (this.step === 1) this.close();
          else this.back(cx);
          cx.stop_propagation();
          return;
        }
        if (this.step !== 2) return;
        const list = this.choices();
        if (!list.length) return;
        if (e.key === "down" || e.key === "up") {
          const delta = e.key === "down" ? 1 : -1;
          this.at = (this.at + delta + list.length) % list.length;
        } else if (e.key === "enter") {
          this.startSelected(cx);
        } else {
          return;
        }
        cx.stop_propagation();
        cx.notify();
      })
      .children(this.step === 1 ? this.stepOne(t) : this.stepTwo(t));
  }
}
