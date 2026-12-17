import { View, div } from 'gpui-kit';
import { h_flex } from 'gpui-base';
import { agents, focused, notify, run, theme, nextCommand, openOverlay, shared, setShared, commands } from 'herdr';
import { pending, nextTarget, snooze, summary, nameOf, snoozeLabel } from './queue.js';
import { decidePromotions } from './follow.js';
import { threadTitle } from './naming.js';
import { fluidSettings } from './settings.js';
import { iconButton, statusMark } from './style.js';

export default class FluidQueue extends View {
  init(_props, cx) {
    try {
      this.snoozed = JSON.parse(localStorage.getItem('snoozed') ?? '{}');
    } catch {
      this.snoozed = {};
    }
    this.followed = this.readFollowed();
    if (!Array.isArray(shared('queue.followed')) && this.followed.length) setShared('queue.followed', this.followed);
    this.prevStatus = {}; // every agent's status at the last follow tick
    this.lastMaster = {}; // tab -> { address, at }: the pane we made master, and when
    cx.spawn(async (cx) => {
      for (;;) {
        // Herdr's docs do not say whether this is "next" or "fluid-queue.next": accept both.
        const cmd = String(await nextCommand()).split('.').pop();
        if (cmd === 'next') this.jump();
        else if (cmd === 'snooze') this.snoozeTop();
        else if (cmd === 'follow') this.follow();
        else if (cmd === 'unfollow') this.unfollow();
        else if (cmd === 'main') this.makeMain();
        cx.notify();
      }
    });
    this.tick(cx);
    this.followTick(cx);
  }

  readFollowed() {
    const stored = shared('queue.followed');
    if (Array.isArray(stored)) return stored;
    try {
      const legacy = JSON.parse(localStorage.getItem('followed') ?? '[]');
      if (Array.isArray(legacy)) return legacy;
    } catch {}
    return [];
  }

  canArrange() {
    return commands().some((c) => c.name === 'pane.arrange' && c.args?.some((a) => a.name === 'master'));
  }

  tick(cx) {
    cx.timer.after(30000, () => {
      cx.notify();
      this.tick(cx);
    });
  }

  // Follow attention (docs/context-contract.md E): every 2 s, an agent that turned blocked
  // in a followed tab becomes that tab's master pane, without moving focus.
  followTick(cx) {
    cx.timer.after(2000, () => {
      this.followAttention();
      this.followTick(cx);
    });
  }

  followAttention() {
    this.followed = this.readFollowed();
    if (this.followed.length > 0 && !this.canArrange()) {
      const had = this.followed.length;
      this.followed = [];
      this.saveFollowed();
      notify({ title: 'Follow attention off', body: `${had} followed ${had === 1 ? 'tab was' : 'tabs were'} turned off: this Herdr has no master panes.`, level: 'warning' });
      return;
    }
    const list = agents();
    const r = decidePromotions({
      agents: list,
      prevStatus: this.prevStatus,
      followed: this.followed,
      lastMaster: this.lastMaster,
      // `focused` is set on the active tab's focused pane, so this catches the tab the user
      // is answering right now, which is the case the contract protects.
      focusedBlockedTabs: list.filter((a) => a.focused && a.status === 'blocked').map((a) => a.tab),
      now: Date.now(),
    });
    this.prevStatus = r.prevStatus;
    for (const p of r.promotions) {
      if (this.arrange({ tab: p.tab, master: p.address })) {
        this.lastMaster[p.tab] = { address: p.address, at: Date.now() };
        continue;
      }
      // A Herdr without the fork's master panes: stop following rather than retry every 2 s.
      const a = list.find((x) => x.address === p.address);
      this.stopFollowing(p.tab, `Herdr would not make ${a ? this.label(a) : p.address} the main pane.`);
    }
  }

  // pane.arrange in master mode; false when this Herdr rejects the fork's arguments.
  arrange(args) {
    try {
      run('pane.arrange', { mode: 'master', ...args });
      return true;
    } catch {
      return false;
    }
  }

  follow() {
    const f = focused();
    if (!f?.tab) return;
    if (!this.canArrange() || !this.arrange({ tab: f.tab })) {
      notify({ title: 'Cannot follow attention', body: 'This Herdr has no master panes.', level: 'warning' });
      return;
    }
    delete this.lastMaster[f.tab]; // its master is now the tab's focused pane
    if (!this.followed.includes(f.tab)) {
      this.followed = [...this.followed, f.tab];
      this.saveFollowed();
    }
  }

  unfollow() {
    const tab = focused()?.tab;
    this.followed = this.readFollowed();
    if (!tab || !this.followed.includes(tab)) return;
    this.followed = this.followed.filter((t) => t !== tab);
    this.saveFollowed();
  }

  makeMain() {
    const f = focused();
    const master = f?.pane ?? f?.terminal;
    if (!f?.tab || !master) return;
    if (!this.canArrange() || !this.arrange({ tab: f.tab, master })) {
      notify({ title: 'Cannot make it the main pane', body: 'This Herdr has no master panes.', level: 'warning' });
      return;
    }
    // Remembered so an agent that is already master is not promoted to it again.
    this.lastMaster[f.tab] = { address: f.terminal ?? master, at: 0 };
  }

  stopFollowing(tab, body) {
    this.followed = this.readFollowed().filter((t) => t !== tab);
    this.saveFollowed();
    notify({ title: 'Follow attention off', body, level: 'warning' });
  }

  saveFollowed() {
    setShared('queue.followed', this.followed);
    localStorage.setItem('followed', JSON.stringify(this.followed));
  }

  label(a) {
    if (fluidSettings()['pane.threadNames']) return nameOf(a, null, threadTitle(a.title, a.program?.name));
    // Off: the terminal title is the thread title, so blank it too; nameOf then falls to the program.
    return nameOf({ ...a, title: '' }, null, '');
  }

  queue() {
    return pending(agents(), this.snoozed, Date.now(), { done: fluidSettings()['queue.done'] });
  }

  target(queue = this.queue()) {
    return nextTarget(queue, focused()?.terminal ?? null) ?? queue[0] ?? null;
  }

  jump() {
    const t = this.target();
    if (t) run('pane.focus', { terminal: t.address });
  }

  snoozeTop() {
    const t = this.target();
    if (t) {
      this.snoozed = snooze(this.snoozed, t.address, fluidSettings()['queue.snoozeMinutes'], Date.now());
      localStorage.setItem('snoozed', JSON.stringify(this.snoozed));
    }
  }

  // The pill is one row with no frame of its own: Herdr draws the floating block around it.
  // Count text takes the accent while something needs you.
  render() {
    const settings = fluidSettings();
    if (!settings['queue.show']) return div();
    const t = theme();
    const q = this.queue();
    if (q.length === 0) return div();
    const target = this.target(q);
    const s = summary(q);
    return h_flex()
      .id('fq-pill')
      .h(30)
      .pl(12)
      .pr(4)
      .gap(8)
      .items_center()
      .text_size(12)
      .cursor_pointer()
      .on_click(() => this.jump())
      .on_mouse_down('right', (_e, cx) => {
        cx.stop_propagation();
        openOverlay({ mod: 'fluid-settings', kind: 'window', key: 'settings', width: 900, height: 620, props: { section: 'attention' } });
      })
      .tooltip(`${s.text} · ${this.label(target)} · Click to jump, right-click for settings`)
      .child(statusMark(t, target.status, 7))
      .child(div().flex_none().font_medium().text_color(s.blocked > 0 ? t.accent : t.foreground).child(s.text))
      .child(div().min_w(0).max_w(160).truncate().text_color(t.dim).child(this.label(target)))
      .child(iconButton(t, 'fq-snooze', 'clock', snoozeLabel(settings['queue.snoozeMinutes']), (_e, cx) => {
        this.snoozeTop();
        cx.notify();
      }, { size: 26, iconSize: 14 }));
  }
}
