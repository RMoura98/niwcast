// One chat on screen: what was said, tool questions, files waiting to go, and everything a person can do with it.
// Quick AI and the AI Chat window both use it.
// Layout follows Tinycast (AGPL-3.0): Features/AI/Chat/UI/{ChatTranscriptView,ChatHistoryView,ChatSuggestionChips}.swift
import { cite } from './citations.js';
import { el, message, pick, timeOf } from './dom.js';
import { render } from './markdown.js';
import { copyWithMath } from './math.js';

const WAITING = tr('Thinking…');
const seconds = (ms) => (ms < 1000 ? tr('less than a second') : `${Math.round(ms / 1000)} s`);
const count = (n) => (n >= 1000 ? `${(n / 1000).toFixed(n < 10_000 ? 1 : 0)}k` : String(n));

export class Chat {
  /** `say(text, isError)` shows a short line. `changed()` runs when the chat, its model or its files change. `only` just shows a chat. */
  constructor(ctx, surface, { say, changed, top, only = false }) {
    Object.assign(this, { ctx, surface, say, changed, top, only, now: null, files: [], open: new Map(), prefs: {} });
    this.log = el('div', { className: 'log', tabIndex: -1, aria: { role: 'log', label: tr('Conversation') } });
    this.log.oncopy = copyWithMath;
    this.jump = el('button', { type: 'button', className: 'jump', hidden: true, title: tr('Jump to Latest'), aria: { label: tr('Jump to Latest') }, onclick: () => this.latest() }, ctx.icon('move-down'));
    this.log.onscroll = () => { this.jump.hidden = this.near(); };
    this.box = el('div', { className: 'log-box' }, this.log, this.jump);
    this.ask = el('div', { className: 'ask' });
    this.staged = el('div', { className: 'staged' });
    this.rows = new Map();
    this.stops = [ctx.on('chat', (e) => this.receive(e))];
    if (only) { ctx.call('setup').then((s) => { this.prefs = s.prefs; }, () => {}); return; }
    this.stops.push(
      ctx.on('question', (q) => this.question(q)),
      ctx.on('deleted', (e) => { if (e.all ? !this.now?.pinned : e.id === this.now?.id) this.load({ new: true }); }),
      ctx.on('chats', () => this.names()),
      ctx.on('setup', () => this.refresh()),
      ctx.on('prefs', (p) => { this.prefs = p; if (p.enabled !== this.on) { this.on = p.enabled; this.load(); } }),
    );
    this.paste = (e) => {
      const files = [...(e.clipboardData?.files ?? [])];
      // Excel and Word put a picture beside the text they copy. Only a clipboard without text is a picture.
      if (files.length && !e.clipboardData.getData('text/plain')) { e.preventDefault(); this.attach(files); }
    };
    document.addEventListener('paste', this.paste);
  }
  close() {
    this.closed = true;
    this.stops.forEach((s) => s?.());
    if (this.paste) document.removeEventListener('paste', this.paste);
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
    this.files = chat.unsent.map(shown);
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
      this.empty(none ? tr('Add a provider to start. It can be an API key, or an app you are signed in to.') : chat.preset ? chat.preset.name : tr('Ask anything.'), none);
    }
    chat.entries.forEach((e) => this.put(e));
    this.latest();
    this.drawFiles();
    this.changed();
  }
  near() { return this.log.scrollHeight - this.log.scrollTop - this.log.clientHeight < 60; }
  latest() { this.log.scrollTop = this.log.scrollHeight; this.jump.hidden = true; }

  empty(text, settings) {
    this.log.replaceChildren(el('div', { className: 'blank' }, this.ctx.icon('chat'), el('p', {}, text),
      settings && el('button', { type: 'button', className: 'main', onclick: () => this.ctx.call('openSettings') }, tr('Open AI Settings'))));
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
    const near = this.near();
    const ended = this.now.streaming && !streaming;
    this.now.entries = this.now.entries.map((e) => (e.id === entry.id ? entry : e));
    this.now.streaming = streaming;
    this.put(entry);
    if (near) this.latest(); else this.jump.hidden = this.near();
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
    const pictures = e.files.filter((f) => f.kind === 'image'), rest = e.files.filter((f) => f.kind !== 'image');
    return el('div', { className: 'asked' },
      pictures.length > 0 && el('div', { className: 'files' }, ...pictures.map((f) => el('img', { className: 'picture', src: f.url, alt: f.name, title: f.name }))),
      rest.length > 0 && el('div', { className: 'files' }, ...rest.map((f) => this.file(f))),
      text && el('div', { className: 'bubble' }, e.server && el('b', {}, `@${e.server} `), text),
      el('div', { className: 'under' }, this.time(e), text && this.copyButton(text, tr('Copy this message'))));
  }
  time(e, more) {
    const at = new Date(e.sentAt);
    return el('time', { dateTime: at.toISOString(), title: [at.toLocaleString(niwcast.language.locale), more].filter(Boolean).join(' · ') }, timeOf(e.sentAt));
  }
  copyButton(text, label) { return el('button', { type: 'button', title: tr('Copy'), aria: { label }, onclick: () => this.copy(text) }, this.ctx.icon('copy')); }

  file(f, remove) {
    return el('span', { className: 'file', title: f.name },
      f.kind === 'image' ? el('img', { src: f.url, alt: '' }) : this.ctx.icon('file'), el('span', {}, f.name),
      remove && el('button', { type: 'button', title: tr('Remove'), aria: { label: tr`Remove ${f.name}` }, onclick: remove }, '×'));
  }

  answered(e) {
    const busy = e.state === 'streaming';
    const deal = { open: (url) => this.run(() => this.ctx.call('openLink', { url })), copy: (text) => this.copy(text) };
    const parts = e.segments.map((s, i) => {
      if (s.type === 'error') return el('p', { className: 'broke' }, tr(s.text));
      if (s.type === 'text') return el('div', { className: 'md' }, ...render(s.text, deal));
      if (s.type === 'thinking') return this.fold(e, i, s.ms == null && busy ? WAITING : tr`Thought for ${seconds(s.ms ?? 0)}`, s.text, deal);
      if (s.type === 'search') {
        return el('div', { className: 'step' }, this.ctx.icon('search'), `${s.done ? tr('Searched the web') : tr('Searching the web…')}${s.query ? `: ${s.query}` : ''}`);
      }
      return this.calls(e, i, s.uses);
    });
    if (!busy && e.sources.length) cite(parts.filter((p) => p.className === 'md'), e.sources, deal.open);
    if (busy && !e.segments.length) parts.push(el('div', { className: 'step wait' }, WAITING));
    const last = this.now?.entries.at(-1)?.id === e.id;
    if (!busy && e.sources.length) {
      parts.push(el('div', { className: 'sources' }, el('span', {}, tr('Sources')), ...e.sources.map((s, i) => el('a', { href: s.url, title: s.url, onclick: (ev) => { ev.preventDefault(); deal.open(s.url); } }, el('b', {}, i + 1), ` ${s.title}`))));
    }
    if (!busy && last && e.choices.length && this.surface === 'quick' && this.prefs.choices !== false) {
      parts.push(el('div', { className: 'choices' }, ...e.choices.map((c) => el('button', { type: 'button', onclick: () => this.send(c) }, c))));
    }
    if (!busy) {
      const u = e.usage;
      const used = u && [
        u.inputTokens != null && tr`${count(u.inputTokens + (u.cachedInputTokens ?? 0))} in`, u.outputTokens != null && tr`${count(u.outputTokens)} out`,
        u.contextWindow && tr`${Math.round(((u.inputTokens ?? 0) + (u.cachedInputTokens ?? 0)) / u.contextWindow * 100)}% of context`,
        u.costUsd > 0 && `$${u.costUsd.toFixed(u.costUsd < 0.1 ? 3 : 2)}`,
      ].filter(Boolean).join(' · ');
      parts.push(el('div', { className: 'under' },
        this.copyButton(this.words(e), tr('Copy this reply')),
        last && !this.only && el('button', { type: 'button', title: tr('Regenerate'), aria: { label: tr('Answer again') }, onclick: () => this.regenerate() }, this.ctx.icon('refresh')),
        this.time(e, used)));
    }
    return el('div', { className: `answered ${e.state}` }, ...parts);
  }

  /** Calls with nothing between them: the one running, then a count that opens to each. */
  calls(e, i, uses) {
    const step = (u) => el('div', { className: `step ${u.state}` }, this.ctx.icon(u.state === 'failed' ? 'close' : u.state === 'completed' ? 'check' : 'refresh'), `${u.origin} · ${u.title}`);
    const running = uses.findLast((u) => u.state === 'running');
    if (uses.length === 1 || running) return el('div', { className: 'steps' }, step(running ?? uses[0]));
    const failed = uses.filter((u) => u.state === 'failed').length, key = `${e.id}/${i}`;
    const d = el('details', { className: 'thought', open: this.open.get(key) ?? false },
      el('summary', { className: failed ? 'failed' : '' }, [tr`Called ${uses.length} tools`, failed && tr`${failed} failed`].filter(Boolean).join(' · ')), el('div', { className: 'steps' }, ...uses.map(step)));
    d.ontoggle = () => { if (d.isConnected) this.open.set(key, d.open); };
    return d;
  }

  fold(e, i, title, text, deal) {
    const key = `${e.id}/${i}`;
    const d = el('details', { className: 'thought', open: this.open.get(key) ?? Boolean(this.prefs.expandThinking) },
      el('summary', {}, title), el('div', { className: 'md' }, ...render(text, deal)));
    d.ontoggle = () => { if (d.isConnected) this.open.set(key, d.open); };
    return d;
  }

  words(e) { return e.segments.filter((s) => s.type === 'text').map((s) => s.text).join('').trim() || (e.segments.at(-1)?.text ?? ''); }
  /** What the last reply offers to say next. */
  get choices() {
    const e = this.now?.entries.at(-1);
    return e && !e.user && e.state !== 'streaming' && this.prefs.choices !== false ? e.choices : [];
  }

  question(q) {
    this.asking = q;
    this.ask.replaceChildren();
    if (!q) { this.changed(); return; }
    if (document.hasFocus()) this.ctx.call('questionSeen', { id: q.id }).catch(() => {});
    const say = (answer) => () => this.run(() => this.ctx.call('answer', { id: q.id, answer }));
    const about = q.chat === this.now?.id ? '' : `${tr('Another chat asks:')} `;
    this.ask.append(el('div', { className: 'notice' },
      el('p', {}, about, ...tr.parts`Allow ${el('b', {}, q.server)} to run ${el('b', {}, q.tool)}?`),
      q.arguments !== '{}' && el('pre', { tabIndex: 0 }, q.arguments),
      el('div', { className: 'buttons' },
        el('button', { type: 'button', onclick: say('no') }, tr("Don't Allow")),
        el('button', { type: 'button', onclick: say('chat') }, tr('Allow This Chat')),
        el('button', { type: 'button', onclick: say('always') }, tr('Always Allow')))));
    this.changed();
  }

  drawFiles() {
    this.staged.replaceChildren(...this.files.map((f) => this.file(f, () => this.setFiles(this.files.filter((x) => x !== f)))));
  }
  /** Files wait with the chat, so they are still there when the page comes back. */
  setFiles(files) {
    this.files = files;
    this.drawFiles();
    this.changed();
    if (this.now) this.ctx.call('keepUnsent', { id: this.now.id, files: files.map(sent) }).catch(() => {});
  }

  // Doing

  async attach(list) {
    let files = this.files;
    const { id } = this.now ?? {};
    if (!id) return;
    await this.run(async () => {
      for (const f of list) this.accept(f);
      for (const f of list) {
        if (files.length >= 6) throw new Error(tr('6 attachments is all one message can carry.'));
        if (f.size > 40_000_000) throw new Error(tr('That file is too large to attach.'));
        files = [...files, await read(f)];
      }
    });
    if (this.closed || id !== this.now?.id) return;
    this.setFiles(files);
  }
  /** Says at once what the model can't take, instead of on Send. */
  accept(f) {
    const can = this.now.model?.can ?? {};
    const end = /\.([^.]+)$/.exec(f.name)?.[1].toLowerCase() ?? '';
    if (/^(png|jpe?g|gif|webp|bmp)$/.test(end) || (!end && f.type.startsWith('image/'))) {
      if (!can.images) throw new Error(tr("This model can't read images. Switch model to attach one."));
    } else if (end === 'pdf') {
      if (!can.documents) throw new Error(tr("This model can't read PDFs. Switch model or paste the text."));
    } else if (!this.setup.textFiles.includes(end)) throw new Error(end ? tr`Can't attach .${end} files, only images, PDFs and text.` : tr('Only images, PDFs and text can be attached.'));
    else if (f.size > 32_768) throw new Error(tr('That text file is too big to attach. 32 KB is the limit.'));
  }

  /** Returns true once the message is on its way, so a field knows it may be emptied. */
  async send(text) {
    if (!this.now || this.sending || (!text.trim() && !this.files.length)) return false;
    const { id } = this.now;
    this.sending = true;
    const files = this.files.map(sent);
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
  copy(text) { return this.run(async () => { await this.ctx.call('copyText', { text }); this.say(tr('Copied')); }); }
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
    if (this.setup?.apps.some((a) => a.enabled && a.status.phase === 'checking')) items.push({ id: 'loading', title: tr('Loading models…'), section: ' ' });
    items.push({ id: 'configure', title: tr('Configure AI…'), section: ' ' });
    pick(this.top, {
      title: tr('Choose a model…'), items, onPick: ({ id, model }) => {
        if (id === 'configure') this.settings('providers');
        if (!model) return;
        const keep = model.efforts.some((e) => e.id === this.now.model?.effort) ? this.now.model.effort : '';
        this.change('setModel', { key: id, effort: keep });
      },
    });
  }
  pickEffort() {
    const m = this.now?.model;
    if (!m?.efforts.length) return;
    const own = m.efforts.some((e) => e.id === 'default') ? [] : [{ id: '', title: tr('Default') }];
    const items = [...own, ...m.efforts].map((e) => ({ ...e, title: tr(e.title), checked: e.id === (m.effort ?? (own.length ? '' : 'default')) }));
    pick(this.top, { title: tr('Reasoning effort'), items, onPick: (e) => this.change('setModel', { key: m.key, effort: e.id }) });
  }
  settings(at) { return this.run(() => this.ctx.call('openSettings', { at })); }
  pickPreset() {
    const now = this.now?.preset?.id ?? '';
    const items = [{ id: '', title: tr('No Preset'), checked: !now }, ...this.setup.presets.map((p) => ({ id: p.id, title: p.name, icon: p.symbol || 'chat', checked: p.id === now }))];
    const manage = this.setup.presets.length ? { id: 'presets', title: tr('Manage Presets…'), icon: 'settings', settings: true } : { id: 'presets/new', title: tr('Add Chat Preset…'), icon: 'plus', settings: true };
    pick(this.top, { title: tr('Chat preset'), items: [...items, manage], icon: this.ctx.icon, onPick: (p) => (p.settings ? this.settings(p.id) : this.change('setPreset', { preset: p.id || null })) });
  }
  pickTools() {
    const on = () => this.now.scope;
    const servers = this.setup.servers.filter((s) => s.server.enabled);
    if (!this.now.model?.can.tools) { this.say(tr("This model can't use tools. Switch model to use them.")); return; }
    const off = !this.prefs.mcpEnabled || !servers.length;
    const settings = { id: 'servers', title: tr('MCP Settings…'), section: ' ', settings: true };
    const items = off ? [{ ...settings, note: tr('No MCP servers are connected') }] : [{ id: '', title: tr('Use tools in this chat'), checked: on().enabled }, ...servers.map(({ server: s, status }) => ({ id: s.slug, title: s.name, note: tr(status), section: tr('Servers'), checked: !on().excluded.includes(s.slug) })), settings];
    pick(this.top, {
      title: tr('Tools'), items, stay: (i) => !i.settings, onPick: ({ id, settings: go }) => {
        if (go) { this.settings(id); return; }
        const { enabled, excluded } = on();
        const scope = id ? { enabled, excluded: excluded.includes(id) ? excluded.filter((x) => x !== id) : [...excluded, id] } : { enabled: !enabled, excluded };
        this.now.scope = scope;
        this.change('setScope', { scope });
      },
    });
  }
}

const sent = ({ name, mime, data }) => ({ name, mime, data });
/** A file that waited in the backend, as the page draws it. */
const shown = (f) => {
  const image = f.mime.startsWith('image/');
  return { ...f, kind: image ? 'image' : 'file', url: image ? `data:${f.mime};base64,${f.data}` : '' };
};

/** A file as the backend takes it. Every picture becomes a PNG, which each provider accepts. */
async function read(file) {
  const image = file.type.startsWith('image/');
  const blob = image ? await png(file) : file;
  const url = await new Promise((done, fail) => {
    const r = new FileReader();
    r.onload = () => done(r.result);
    r.onerror = () => fail(new Error(tr('That file could not be read.')));
    r.readAsDataURL(blob);
  });
  const name = image ? `${(file.name || tr('Image')).replace(/\.[^.]*$/, '')}.png` : file.name;
  return { name, mime: blob.type, data: url.slice(url.indexOf(',') + 1), kind: image ? 'image' : 'file', url: image ? url : '' };
}
async function png(file) {
  let picture;
  try { picture = await createImageBitmap(file); } catch { throw new Error(tr('That picture could not be read.')); }
  // No provider looks at more detail than this.
  const scale = Math.min(1, 2048 / Math.max(picture.width, picture.height));
  const canvas = el('canvas', { width: Math.max(1, Math.round(picture.width * scale)), height: Math.max(1, Math.round(picture.height * scale)) });
  canvas.getContext('2d').drawImage(picture, 0, 0, canvas.width, canvas.height);
  return new Promise((done, fail) => canvas.toBlob((b) => (b ? done(b) : fail(new Error(tr('That picture could not be read.')))), 'image/png'));
}
