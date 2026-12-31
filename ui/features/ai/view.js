// Quick AI, Plan Usage and AI Settings, inside the launcher's panel. Chat History is in history.js.
// Layout follows Tinycast (AGPL-3.0): Features/AI/Chat/UI/AIScreen.swift and Features/AI/PlanUsage/UI/PlanUsageView.swift
import { Chat } from './chat.js';
import { el, matches, message, sure } from './dom.js';
import { history } from './history.js';
import { settings } from './settings.js';

let handed = [];
/** The launcher gives files pasted there, then opens Quick AI, which attaches them once its chat is there. */
export function handOver(files) { handed = [...files]; }

const quick = {
  placeholder: tr('Ask AI…'),
  mount(root, ctx) {
    this.ctx = ctx;
    this.text = '';
    this.root = root;
    const chat = this.chat = new Chat(ctx, 'quick', { say: (t, bad) => ctx.status(t, bad), changed: () => this.draw(), top: root });
    this.model = el('button', { type: 'button', className: 'model', title: tr('Choose a model (Ctrl+P)'), onclick: () => chat.pickModel() });
    this.effort = el('button', { type: 'button', className: 'model', title: tr('Reasoning effort (Ctrl+E)'), onclick: () => chat.pickEffort() });
    this.name = el('span', { className: 'chat-name' });
    root.append(el('div', { className: 'quick' }, el('div', { className: 'bar' }, this.name, this.effort, this.model), chat.box, chat.ask, chat.staged));
    // Enter on a button inside presses that button, and doesn't send.
    root.onkeydown = (e) => {
      if (e.key === 'Enter' && e.target.closest('button, a, summary')) e.stopPropagation();
      if (e.key.startsWith('Arrow') && e.target.closest('pre, .table')) e.stopPropagation();
    };
    this.draw();
    const files = handed;
    handed = [];
    chat.load().then((c) => {
      if (c?.draft && !this.text) ctx.setQuery(c.draft);
      if (c && files.length) chat.attach(files);
    });
  },
  query(text) { this.text = text; },
  unmount() { this.chat.close(); },
  async send() {
    const { text, chat } = this;
    if (chat.now?.streaming) { chat.stop(); return; }
    if (await chat.send(text) && this.text === text) { this.text = ''; this.ctx.setQuery(''); }
  },
  draw() {
    const { ctx, chat } = this;
    if (!this.model || chat.closed) return;
    const m = chat.now?.model;
    this.name.textContent = chat.now?.entries.length ? chat.now.title : '';
    this.model.textContent = m ? `${m.name} · ${m.route}` : tr('No model');
    this.model.hidden = !chat.now;
    this.effort.hidden = !m?.efforts.length;
    this.effort.textContent = tr(m?.efforts.find((e) => e.id === m.effort)?.title) ?? tr('Default');
    const some = Boolean(chat.now?.entries.length);
    const busy = Boolean(chat.now?.streaming);
    const act = (id, label, keys, run) => ({ id, label, keys: keys ? keys.split('+') : [], run });
    this.list = !chat.now ? [act('settings', tr('AI Settings'), '', () => ctx.open('settings'))] : [
      busy ? act('stop', tr('Stop Response'), '', () => chat.stop()) : act('send', tr('Send'), '', () => this.send()),
      chat.asking && act('answer', tr('Answer the Tool Question'), 'Ctrl+T', () => chat.ask.querySelector('button')?.focus()),
      act('window', some ? tr('Continue in AI Chat') : tr('Open AI Chat'), 'Ctrl+J', () => chat.run(() => ctx.call('toWindow', { id: chat.now.id, draft: this.text }))),
      act('new', tr('New Chat'), 'Ctrl+N', () => chat.load({ new: true })),
      act('history', tr('Chat History'), 'Ctrl+Y', () => ctx.open('history')),
      act('model', tr('Choose Model'), 'Ctrl+P', () => chat.pickModel()),
      m?.efforts.length && act('effort', tr('Reasoning Effort'), 'Ctrl+E', () => chat.pickEffort()),
      busy && act('halt', tr('Stop Response'), 'Ctrl+.', () => chat.stop()),
      some && !busy && act('again', tr('Regenerate Response'), 'Ctrl+R', () => chat.regenerate()),
      some && act('copy', tr('Copy Last Response'), 'Ctrl+Shift+C', () => chat.copyLast()),
      chat.files.length > 0 && act('files', tr('Remove Attachments'), '', () => chat.setFiles([])),
      act('settings', tr('AI Settings'), 'Ctrl+Alt+,', () => ctx.open('settings')),
    ].filter(Boolean);
    ctx.actions(this.list);
  },
  key(e) {
    const hit = this.list?.find((a) => a.keys.length && matches(e, a.keys));
    if (hit) { hit.run(); return true; }
    const { files } = this.chat;
    // A held key stops here, so emptying the line never takes a file along.
    if (e.key === 'Backspace' && files.length && !this.text && document.activeElement?.tagName === 'INPUT') {
      if (!e.repeat) this.chat.setFiles(files.slice(0, -1));
      return true;
    }
    const { log } = this.chat;
    const step = { PageDown: log.clientHeight - 40, PageUp: 40 - log.clientHeight, ArrowDown: 48, ArrowUp: -48 }[e.key];
    if (step && !e.ctrlKey && !e.altKey) { log.scrollBy({ top: step }); return true; }
    return false;
  },
};

const when = (at) => {
  const minutes = Math.max(0, Math.round((at - Date.now()) / 60_000));
  if (minutes < 60) return tr`${minutes} min`;
  if (minutes < 1440) return tr`${Math.floor(minutes / 60)} h ${minutes % 60} min`;
  return tr`${Math.floor(minutes / 1440)} d ${Math.floor(minutes % 1440 / 60)} h`;
};

const usage = {
  placeholder: tr('Plan Usage'),
  mount(root, ctx) {
    this.ctx = ctx;
    this.root = root;
    this.box = el('div', { className: 'usage', tabIndex: 0 });
    root.append(this.box);
    ctx.searchVisible?.(false);
    ctx.on('usage', () => this.load());
    this.timer = setInterval(() => this.load(), 60_000);
    this.load();
    this.box.focus();
  },
  unmount() { clearInterval(this.timer); this.root = null; },
  async load() {
    let plans;
    try { plans = await this.ctx.call('usage'); } catch (e) { this.ctx.status(message(e), true); return; }
    if (!this.root) return;
    this.box.replaceChildren(...(plans.length ? plans.map((p) => this.plan(p)) : [
      el('div', { className: 'blank' }, el('p', {}, tr('Switch on Claude or Codex in AI Settings to see what is left of your plan.')))]));
    this.ctx.actions([
      { id: 'refresh', label: tr('Refresh'), keys: [], run: () => this.load() },
      { id: 'settings', label: tr('AI Settings'), keys: ['Ctrl', 'Alt', ','], run: () => this.ctx.open('settings') },
    ]);
  },
  plan(p) {
    const resets = p.plan?.resets;
    return el('section', {},
      el('h3', {}, p.title, p.plan?.plan && el('span', { className: 'badge' }, p.plan.plan)),
      ...(p.plan?.windows ?? []).map((w) => {
        const fill = el('i');
        fill.style.width = `${Math.min(100, Math.max(0, w.used))}%`;
        const pace = el('b');
        if (w.elapsed != null) pace.style.left = `${Math.min(100, w.elapsed * 100)}%`;
        return el('div', { className: `limit level${w.level}` },
          el('div', { className: 'limit-top' }, el('span', {}, tr(w.title)), el('span', {}, tr`${Math.round(w.used)}% used`)),
          el('div', { className: 'track', aria: { role: 'progressbar', label: tr(w.title), valuenow: Math.round(w.used) } }, fill, w.elapsed != null && pace),
          el('div', { className: 'limit-under' }, el('span', {}, w.resetsAt ? tr`Resets in ${when(w.resetsAt)}` : ''), w.runsOut && el('span', { className: 'warn' }, tr`At this pace it runs out in ${when(w.runsOut)}`)));
      }),
      // The last numbers stay, with a sign that they are old.
      p.plan && (p.error || p.seconds >= 900) && el('p', { className: 'dim', title: p.error ?? '' }, p.error ? tr`Couldn't refresh. ${tr(p.error)}` : tr`Updated ${when(Date.now() + p.seconds * 1000)} ago`),
      !p.plan && p.error && el('p', { className: 'dim' }, tr(p.error)), !p.plan && !p.error && el('p', { className: 'dim' }, tr('Reading…')),
      resets > 0 && el('div', { className: 'reset' },
        el('p', { className: 'dim' }, resets === 1 ? tr("Uses your one free reset. It can't be undone.") : tr`Uses one of your ${resets} free resets. It can't be undone.`),
        sure(tr('Reset ChatGPT limits…'), tr('Press again to use one reset'), async () => {
          try { this.ctx.status(await this.ctx.call('useReset', { confirmed: true })); this.load(); } catch (e) { this.ctx.status(message(e), true); }
        })));
  },
  key(e) {
    const step = { ArrowDown: 48, ArrowUp: -48, PageDown: 300, PageUp: -300 }[e.key];
    if (step) { this.box.scrollBy({ top: step }); return true; }
    if (matches(e, ['Ctrl', 'Alt', ','])) { this.ctx.open('settings'); return true; }
    return false;
  },
};

export default { quick, usage, history, settings };
