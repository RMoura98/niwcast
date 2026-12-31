// Chat History: the saved chats beside a look at the chosen one.
// Layout follows Tinycast (AGPL-3.0): Features/AI/Chat/UI/{ChatHistoryScreen,ChatHistoryView}.swift
import { Chat } from './chat.js';
import { confirm, day, el, matches, message, timeOf } from './dom.js';

export const history = {
  placeholder: tr('Search chats…'),
  mount(root, ctx) {
    Object.assign(this, { root, ctx, text: '', items: [], at: 0, shown: null });
    this.list = el('div', { className: 'chats', aria: { role: 'listbox', label: tr('Chats') } });
    this.look = new Chat(ctx, 'look', { say: (t, bad) => ctx.status(t, bad), changed() {}, top: root, only: true });
    this.page = el('div', { className: 'past' }, this.list, this.look.box);
    root.append(this.page);
    ctx.on('chats', () => this.load());
    ctx.on('prefs', () => this.load());
    this.load();
  },
  unmount() { this.look.close(); clearTimeout(this.typing); this.root = null; },
  query(text) {
    if (text === this.text) return;
    this.text = text;
    clearTimeout(this.typing);
    this.typing = setTimeout(() => { this.at = 0; this.load(); }, 60);
  },
  async load() {
    const turn = (this.turn = (this.turn ?? 0) + 1);
    let items = [], problem = '';
    try { items = await this.ctx.call('chats', { query: this.text }); } catch (e) { problem = message(e); }
    if (!this.root || turn !== this.turn) return;
    // The same chat stays chosen when the list changes around it.
    const held = this.at > 0 ? items.findIndex((i) => i.id === this.items[this.at]?.id) : 0;
    this.items = items;
    this.at = Math.min(held < 0 ? this.at : held, Math.max(0, items.length - 1));
    this.page.classList.toggle('none', !items.length);
    if (!items.length) {
      this.shown = null;
      this.list.replaceChildren(el('div', { className: 'blank' }, this.ctx.icon('chat'), el('p', { title: problem }, problem ? tr('Chat history is unavailable') : this.text.trim() ? tr('No matching chats') : tr('No chats yet'))));
      this.ctx.actions([]);
      return;
    }
    let section;
    this.rows = items.map((i, n) => {
      const row = el('div', { className: 'past-row', aria: { role: 'option' }, onclick: () => this.choose(n), ondblclick: () => this.open() },
        this.ctx.icon(i.pinned ? 'pin' : 'chat'), el('span', { className: 'words' }, el('span', { className: 'name' }, i.title), i.preview && el('small', {}, i.preview)),
        el('small', {}, i.streaming ? tr('Answering…') : timeOf(i.updated)));
      return row;
    });
    this.list.replaceChildren(...items.flatMap((i, n) => {
      const head = i.pinned ? tr('Pinned') : day(i.updated);
      const out = head === section ? [this.rows[n]] : [el('h2', {}, head), this.rows[n]];
      section = head;
      return out;
    }));
    this.choose(this.at);
  },
  choose(n) {
    this.at = n;
    this.rows.forEach((r, i) => r.setAttribute('aria-selected', i === n));
    // The heading above the first one shows too.
    if (n) this.rows[n].scrollIntoView({ block: 'nearest' }); else this.list.scrollTop = 0;
    this.offer();
    this.preview(this.items[n]);
  },
  async preview({ id }) {
    if (this.shown === id) return;
    this.shown = id;
    const chat = await this.ctx.call('peek', { id }).catch(() => null);
    if (!this.root || this.shown !== id) return;
    if (chat) this.look.show(chat); else this.look.empty(tr('That chat could not be read.'));
  },
  open() { const { id } = this.items[this.at]; this.look.run(async () => { await this.ctx.call('nextQuick', { id }); this.ctx.open('quick'); }); },
  offer() {
    const c = this.items[this.at], run = (method, args, done) => () => this.look.run(async () => { await this.ctx.call(method, { id: c.id, ...args }); if (done) this.ctx.status(done); });
    const act = (id, label, keys, go, more) => ({ id, label, keys: keys ? keys.split('+') : [], run: go, ...more });
    this.acts = [
      act('open', tr('Open Chat'), '', () => this.open()),
      act('window', tr('Continue in AI Chat'), 'Ctrl+J', run('toWindow', { draft: '' })),
      act('copy', tr('Copy Chat'), 'Ctrl+Shift+C', run('copy', {}, tr('Chat copied'))),
      act('pin', c.pinned ? tr('Unpin') : tr('Pin'), 'Ctrl+Shift+P', run('pin', { pinned: !c.pinned })),
      act('delete', tr('Delete Chat'), 'Ctrl+X', run('delete')),
      act('delete-all', tr('Delete All Chats…'), 'Ctrl+Shift+X', () => confirm(this.root, tr("Delete every chat that isn't pinned? It can't be undone."), tr('Delete All'),
        () => this.look.run(async () => this.ctx.status(tr`${await this.ctx.call('deleteAll')} chats deleted`)))),
    ];
    this.ctx.actions(this.acts);
  },
  key(e) {
    if (!this.items.length || this.root.querySelector('.shade')) return false;
    const field = document.activeElement;
    // Selected text in the search field is cut, as everywhere.
    if (matches(e, ['Ctrl', 'x']) && field?.selectionStart !== field?.selectionEnd) { document.execCommand('cut'); return true; }
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key], { log } = this.look;
    if (step && !e.ctrlKey && !e.altKey) { this.choose((this.at + step + this.items.length) % this.items.length); return true; }
    const page = { PageDown: log.clientHeight - 40, PageUp: 40 - log.clientHeight }[e.key];
    if (page) { log.scrollBy({ top: page }); return true; }
    return false;
  },
};
