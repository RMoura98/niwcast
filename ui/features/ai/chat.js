// One chat on screen: what was said, tool questions, files waiting to go, and everything a person can do with it.
// Quick AI and the AI Chat window both use it.
// Layout follows Tinycast (AGPL-3.0): Features/AI/Chat/UI/{ChatTranscriptView,ChatHistoryView,ChatSuggestionChips}.swift
import { el, message, pick } from './dom.js';
import { render } from './markdown.js';
import { copyWithMath } from './math.js';

const WAITING = 'Thinking…';
const seconds = (ms) => (ms < 1000 ? 'less than a second' : `${Math.round(ms / 1000)} s`);
const count = (n) => (n >= 1000 ? `${(n / 1000).toFixed(n < 10_000 ? 1 : 0)}k` : String(n));

export class Chat {
  /** `say(text, isError)` shows a short line. `changed()` runs when the chat, its model or its files change. */
  constructor(ctx, surface, { say, changed, top }) {
    Object.assign(this, { ctx, surface, say, changed, top, now: null, files: [], open: new Map(), prefs: {} });
    this.log = el('div', { className: 'log', tabIndex: -1, aria: { role: 'log', label: 'Conversation' } });
    this.log.oncopy = copyWithMath;
    this.ask = el('div', { className: 'ask' });
    this.staged = el('div', { className: 'staged' });
    this.rows = new Map();
    this.stops = [
      ctx.on('chat', (e) => this.receive(e)),
      ctx.on('question', (q) => this.question(q)),
      ctx.on('deleted', (e) => { if (e.all ? !this.now?.pinned : e.id === this.now?.id) this.load({ new: true }); }),
      ctx.on('chats', () => this.names()),
      ctx.on('setup', () => this.refresh()),
      ctx.on('prefs', (p) => { this.prefs = p; if (p.enabled !== this.on) { this.on = p.enabled; this.load(); } }),
    ];
    this.paste = (e) => {
      const files = [...(e.clipboardData?.files ?? [])];
      if (files.length) { e.preventDefault(); this.attach(files); }
    };
    document.addEventListener('paste', this.paste);
  }
  close() {
    this.closed = true;
    this.stops.forEach((s) => s?.());
    document.removeEventListener('paste', this.paste);
  }

  async run(work) {
    try { return await work(); } catch (e) { if (!this.closed) this.say(message(e), true); return undefined; }
  }

  async load(args = {}) {
    const turn = (this.turn = (this.turn ?? 0) + 1);
    let chat;
    try {
      const setup = await this.ctx.call('setup');
      this.prefs = setup.prefs;
      this.on = setup.prefs.enabled;
      this.setup = setup;
      chat = await this.ctx.call('open', { surface: this.surface, ...args });
    } catch (e) {
      if (this.closed || turn !== this.turn) return;
      this.now = null;
      this.empty(message(e), this.on === false);
      this.changed();
      return;
    }
    if (this.closed || turn !== this.turn) return;
    if (chat.id !== this.now?.id) this.files = [];
    this.show(chat);
    this.question(await this.ctx.call('question').catch(() => null));
    return chat;
  }

  show(chat) {
    if (this.closed) return;
    const same = this.now?.id === chat.id;
    this.now = chat;
    if (!same) this.open.clear();
    this.rows.clear();
    this.log.replaceChildren();
    if (!chat.entries.length) {
      const none = !chat.model;
      this.empty(none ? 'Add a provider to start. It can be an API key, or an app you are signed in to.' : chat.preset ? chat.preset.name : 'Ask anything.', none);
    }
    chat.entries.forEach((e) => this.put(e));
    this.log.scrollTop = this.log.scrollHeight;
    this.drawFiles();
    this.changed();
  }

  empty(text, settings) {
    this.log.replaceChildren(el('div', { className: 'blank' }, this.ctx.icon('chat'), el('p', {}, text),
      settings && el('button', { type: 'button', className: 'main', onclick: () => this.ctx.call('openSettings') }, 'Open AI Settings')));
  }

  /** The names and models may have changed, but not what was said. */
  async refresh() {
    if (!this.now) return this.load();
    const chat = await this.ctx.call('chat', { id: this.now.id }).catch(() => null);
    if (!chat || this.closed || chat.id !== this.now?.id) return;
    if (!chat.entries.length) { this.show(chat); return; }
    this.now = { ...chat, entries: this.now.entries, streaming: this.now.streaming };
    this.changed();
  }
  names() { if (this.now?.entries.length) this.refresh(); }

  receive({ id, entry, streaming }) {
    if (id !== this.now?.id) return;
    // An event sent before the last turn began.
    if (!this.now.entries.some((e) => e.id === entry.id)) return;
    const near = this.log.scrollHeight - this.log.scrollTop - this.log.clientHeight < 60;
    const ended = this.now.streaming && !streaming;
    this.now.entries = this.now.entries.map((e) => (e.id === entry.id ? entry : e));
    this.now.streaming = streaming;
    this.put(entry);
    if (near) this.log.scrollTop = this.log.scrollHeight;
    if (ended) this.changed();
  }

  // Drawing

  put(entry) {
    const node = entry.user ? this.asked(entry) : this.answered(entry);
    const old = this.rows.get(entry.id);
    if (old) {
      // A selection or a focused button inside would be lost.
      const held = old.contains(document.activeElement) ? [...old.querySelectorAll('button, summary, a')].indexOf(document.activeElement) : -1;
      old.replaceWith(node);
      if (held >= 0) node.querySelectorAll('button, summary, a')[held]?.focus();
    } else this.log.append(node);
    this.rows.set(entry.id, node);
  }

  asked(e) {
    const text = e.segments.map((s) => s.text ?? '').join('');
    return el('div', { className: 'asked' },
      e.files.length > 0 && el('div', { className: 'files' }, ...e.files.map((f) => this.file(f))),
      text && el('div', { className: 'bubble' }, e.server && el('b', {}, `@${e.server} `), text));
  }

  file(f, remove) {
    return el('span', { className: 'file', title: f.name },
      f.kind === 'image' ? el('img', { src: f.url, alt: '' }) : this.ctx.icon('file'), el('span', {}, f.name),
      remove && el('button', { type: 'button', title: 'Remove', aria: { label: `Remove ${f.name}` }, onclick: remove }, '×'));
  }

  answered(e) {
    const busy = e.state === 'streaming';
    const deal = { open: (url) => this.run(() => this.ctx.call('openLink', { url })), copy: (text) => this.copy(text) };
    const parts = e.segments.map((s, i) => {
      if (s.type === 'text') return el('div', { className: 'md' }, ...render(s.text, deal));
      if (s.type === 'thinking') return this.fold(e, i, s.ms == null && busy ? WAITING : `Thought for ${seconds(s.ms ?? 0)}`, s.text, deal);
      if (s.type === 'search') {
        return el('div', { className: 'step' }, this.ctx.icon('search'), `${s.done ? 'Searched the web' : 'Searching the web…'}${s.query ? `: ${s.query}` : ''}`);
      }
      return el('div', { className: 'steps' }, ...s.uses.map((u) => el('div', { className: `step ${u.state}` }, this.ctx.icon(u.state === 'failed' ? 'close' : u.state === 'completed' ? 'check' : 'refresh'), `${u.origin} · ${u.title}`)));
    });
    if (busy && !e.segments.length) parts.push(el('div', { className: 'step wait' }, WAITING));
    const last = this.now?.entries.at(-1)?.id === e.id;
    if (!busy && e.sources.length) {
      parts.push(el('div', { className: 'sources' }, el('span', {}, 'Sources'), ...e.sources.map((s) => el('a', { href: s.url, title: s.url, onclick: (ev) => { ev.preventDefault(); deal.open(s.url); } }, s.title))));
    }
    if (!busy && last && e.choices.length && this.prefs.choices !== false) {
      parts.push(el('div', { className: 'choices' }, ...e.choices.map((c) => el('button', { type: 'button', onclick: () => this.send(c) }, c))));
    }
    if (!busy) {
      const u = e.usage;
      const used = u && [
        u.inputTokens != null && `${count(u.inputTokens + (u.cachedInputTokens ?? 0))} in`, u.outputTokens != null && `${count(u.outputTokens)} out`,
        u.contextWindow && `${Math.round(((u.inputTokens ?? 0) + (u.cachedInputTokens ?? 0)) / u.contextWindow * 100)}% of context`,
        u.costUsd > 0 && `$${u.costUsd.toFixed(u.costUsd < 0.1 ? 3 : 2)}`,
      ].filter(Boolean).join(' · ');
      parts.push(el('div', { className: 'under' },
        el('button', { type: 'button', title: 'Copy', aria: { label: 'Copy this reply' }, onclick: () => this.copy(this.words(e)) }, this.ctx.icon('copy')),
        last && el('button', { type: 'button', title: 'Regenerate', aria: { label: 'Answer again' }, onclick: () => this.regenerate() }, this.ctx.icon('refresh')),
        used && el('span', {}, used)));
    }
    return el('div', { className: `answered ${e.state}` }, ...parts);
  }

  fold(e, i, title, text, deal) {
    const key = `${e.id}/${i}`;
    const d = el('details', { className: 'thought', open: this.open.get(key) ?? Boolean(this.prefs.expandThinking) },
      el('summary', {}, title), el('div', { className: 'md' }, ...render(text, deal)));
    d.ontoggle = () => { if (d.isConnected) this.open.set(key, d.open); };
    return d;
  }

  words(e) { return e.segments.filter((s) => s.type === 'text').map((s) => s.text).join('').trim(); }

  question(q) {
    this.asking = q;
    this.ask.replaceChildren();
    if (!q) { this.changed(); return; }
    const say = (answer) => () => this.run(() => this.ctx.call('answer', { id: q.id, answer }));
    const about = q.chat === this.now?.id ? '' : 'Another chat asks: ';
    this.ask.append(el('div', { className: 'notice' },
      el('p', {}, about, 'Allow ', el('b', {}, q.server), ' to run ', el('b', {}, q.tool), '?'),
      q.arguments !== '{}' && el('pre', { tabIndex: 0 }, q.arguments),
      el('div', { className: 'buttons' },
        el('button', { type: 'button', onclick: say('no') }, "Don't Allow"),
        el('button', { type: 'button', onclick: say('chat') }, 'Allow This Chat'),
        el('button', { type: 'button', onclick: say('always') }, 'Always Allow'))));
    this.changed();
  }

  drawFiles() {
    this.staged.replaceChildren(...this.files.map((f) => this.file(f, () => { this.files = this.files.filter((x) => x !== f); this.drawFiles(); this.changed(); })));
  }

  // Doing

  async attach(list) {
    await this.run(async () => {
      for (const f of list) {
        if (this.files.length >= 6) throw new Error('6 attachments is all one message can carry.');
        if (f.size > 40_000_000) throw new Error('That file is too large to attach.');
        this.files = [...this.files, await read(f)];
      }
    });
    if (this.closed) return;
    this.drawFiles();
    this.changed();
  }

  /** Returns true once the message is on its way, so a field knows it may be emptied. */
  async send(text) {
    if (!this.now || this.sending || (!text.trim() && !this.files.length)) return false;
    const { id } = this.now;
    this.sending = true;
    const files = this.files.map(({ name, mime, data }) => ({ name, mime, data }));
    const chat = await this.run(() => this.ctx.call('send', { id, text, files }));
    this.sending = false;
    if (!chat || id !== this.now?.id) return Boolean(chat);
    this.files = [];
    this.show(chat);
    this.settle(id);
    return true;
  }
  /** A quick reply may have ended before its entry was here. */
  async settle(id) {
    const chat = await this.ctx.call('chat', { id }).catch(() => null);
    if (chat && this.now?.id === id && !chat.streaming && this.now.streaming) this.show(chat);
  }
  stop() { return this.run(() => this.ctx.call('stop', { id: this.now.id })); }
  regenerate() {
    const { id } = this.now;
    return this.run(async () => { this.show(await this.ctx.call('regenerate', { id })); await this.settle(id); });
  }
  copy(text) { return this.run(async () => { await this.ctx.call('copyText', { text }); this.say('Copied'); }); }
  copyLast() {
    const e = this.now?.entries.findLast((x) => !x.user && x.state !== 'streaming');
    if (e) this.copy(this.words(e));
  }
  async change(method, args) {
    const chat = await this.run(() => this.ctx.call(method, { id: this.now.id, ...args }));
    if (!chat || chat.id !== this.now?.id) return;
    if (chat.entries.length) { this.now = { ...this.now, model: chat.model, scope: chat.scope, preset: chat.preset }; this.changed(); } else this.show(chat);
  }

  async pickModel() {
    const groups = await this.run(() => this.ctx.call('models'));
    if (!groups || !this.now) return;
    const now = this.now.model?.key;
    const items = groups.flatMap((g) => g.models.map((m) => ({ id: m.key, title: m.name, section: g.title, checked: m.key === now, model: m })));
    pick(this.top, {
      title: 'Choose a model…', items, onPick: ({ id, model }) => {
        const keep = model.efforts.some((e) => e.id === this.now.model?.effort) ? this.now.model.effort : '';
        this.change('setModel', { key: id, effort: keep });
      },
    });
  }
  pickEffort() {
    const m = this.now?.model;
    if (!m?.efforts.length) return;
    const own = m.efforts.some((e) => e.id === 'default') ? [] : [{ id: '', title: 'Default' }];
    const items = [...own, ...m.efforts].map((e) => ({ ...e, checked: e.id === (m.effort ?? (own.length ? '' : 'default')) }));
    pick(this.top, { title: 'Reasoning effort', items, onPick: (e) => this.change('setModel', { key: m.key, effort: e.id }) });
  }
  pickPreset() {
    const now = this.now?.preset?.id ?? '';
    const items = [{ id: '', title: 'No Preset', checked: !now }, ...this.setup.presets.map((p) => ({ id: p.id, title: p.name, icon: p.symbol || 'chat', checked: p.id === now }))];
    pick(this.top, { title: 'Chat preset', items, icon: this.ctx.icon, onPick: (p) => this.change('setPreset', { preset: p.id || null }) });
  }
  pickTools() {
    const on = () => this.now.scope;
    const servers = this.setup.servers.filter((s) => s.server.enabled);
    const items = [{ id: '', title: 'Use tools in this chat', checked: on().enabled }, ...servers.map(({ server: s, status }) => ({ id: s.slug, title: s.name, note: status, section: 'Servers', checked: !on().excluded.includes(s.slug) }))];
    pick(this.top, {
      title: 'Tools', items, stay: true, onPick: ({ id }) => {
        const { enabled, excluded } = on();
        const scope = id ? { enabled, excluded: excluded.includes(id) ? excluded.filter((x) => x !== id) : [...excluded, id] } : { enabled: !enabled, excluded };
        this.now.scope = scope;
        this.change('setScope', { scope });
      },
    });
  }
}

/** A file as the backend takes it. Every picture becomes a PNG, which each provider accepts. */
async function read(file) {
  const image = file.type.startsWith('image/');
  const blob = image ? await png(file) : file;
  const url = await new Promise((done, fail) => {
    const r = new FileReader();
    r.onload = () => done(r.result);
    r.onerror = () => fail(new Error('That file could not be read.'));
    r.readAsDataURL(blob);
  });
  const name = image ? `${(file.name || 'Image').replace(/\.[^.]*$/, '')}.png` : file.name;
  return { name, mime: blob.type, data: url.slice(url.indexOf(',') + 1), kind: image ? 'image' : 'file', url: image ? url : '' };
}
async function png(file) {
  let picture;
  try { picture = await createImageBitmap(file); } catch { throw new Error('That picture could not be read.'); }
  // No provider looks at more detail than this.
  const scale = Math.min(1, 2048 / Math.max(picture.width, picture.height));
  const canvas = el('canvas', { width: Math.max(1, Math.round(picture.width * scale)), height: Math.max(1, Math.round(picture.height * scale)) });
  canvas.getContext('2d').drawImage(picture, 0, 0, canvas.width, canvas.height);
  return new Promise((done, fail) => canvas.toBlob((b) => (b ? done(b) : fail(new Error('That picture could not be read.'))), 'image/png'));
}
