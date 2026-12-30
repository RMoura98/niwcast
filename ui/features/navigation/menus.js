// Search Menu Bar Items. Follows Tinycast (AGPL-3.0): Features/MenuSearch/UI/{MenuSearchScreen,MenuSearchList}.swift.

const el = (tag, cls, ...children) => {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  node.append(...children.filter((c) => c != null && c !== false));
  return node;
};

export const menus = {
  placeholder: 'Search menu bar items...',
  mount(root, ctx) {
    Object.assign(this, { root, ctx, text: '', list: null, shown: [], at: 0, ticket: 0 });
    root.append(el('p', 'empty', 'Reading menu…'));
    ctx.call('menus.load').then((list) => {
      if (this.ctx !== ctx) return void (list.turn && ctx.call('menus.forget', { turn: list.turn }).catch(() => {})); // Closed meanwhile.
      this.list = list;
      return this.filter();
    }).catch((e) => { if (this.ctx === ctx) root.replaceChildren(el('p', 'empty', String(e?.message ?? e))); });
  },
  unmount() {
    if (this.list?.turn) this.ctx.call('menus.forget', { turn: this.list.turn }).catch(() => {});
    Object.assign(this, { ctx: null, root: null, list: null, shown: [] });
  },
  query(text) {
    if (text === this.text) return;
    Object.assign(this, { text, at: 0 });
    if (this.list) this.filter().catch((e) => this.ctx?.status(String(e?.message ?? e), true));
  },
  /** Everything in the menu's own order, or what the search finds, best first. */
  async filter() {
    const mine = ++this.ticket, { ctx, list } = this;
    const searching = !!this.text.trim() && list.items.length > 0;
    const found = searching ? await ctx.call('menus.find', { turn: list.turn, query: this.text }) : list.items.map((_, i) => i);
    if (mine !== this.ticket || this.ctx !== ctx) return;
    this.shown = found;
    this.draw(searching);
  },
  draw(searching) {
    const { root, list, shown } = this;
    if (!shown.length) {
      const hint = !list.items.length && list.hint;
      root.replaceChildren(el('div', 'empty', el('span', '', list.message ?? `No menu items found in ${list.name}`), hint && el('small', '', hint)));
      return this.ctx.actions([]);
    }
    const box = el('div', 'menu-items'), count = new Map();
    box.setAttribute('role', 'listbox');
    const section = (item) => (searching ? 'Results' : item.parents[0] ?? list.name);
    for (const i of shown) count.set(section(list.items[i]), (count.get(section(list.items[i])) ?? 0) + 1);
    if (list.note) box.append(el('p', 'note', list.note));
    let last = null;
    this.rows = shown.map((i, n) => {
      const item = list.items[i], title = section(item);
      if (title !== last) box.append(el('h2', '', title, el('small', '', String(count.get(title)))));
      last = title;
      const path = (searching ? item.parents : item.parents.slice(1)).join(' → ');
      const row = el('div', 'row', this.icon(), el('span', 'title', item.title), path && el('span', 'path', path),
        item.opens && el('span', 'accessory', 'Opens menu'),
        item.keys.length > 0 && el('span', 'keys', ...item.keys.map((k) => el('kbd', '', k))));
      row.setAttribute('role', 'option');
      row.title = [...item.parents, item.title].join(' → ');
      row.onclick = () => { this.select(n); this.activate(); };
      box.append(row);
      return row;
    });
    root.replaceChildren(box);
    this.select(Math.min(this.at, shown.length - 1));
  },
  icon() {
    const box = el('span', 'icon');
    if (!this.list.icon) { box.append(this.ctx.icon('window')); return box; }
    box.append(Object.assign(el('img'), { alt: '', src: this.list.icon }));
    return box;
  },
  select(n) {
    this.rows[this.at]?.removeAttribute('aria-selected');
    this.at = n;
    this.rows[n].setAttribute('aria-selected', 'true');
    if (n === 0) this.root.firstChild.scrollTop = 0; else this.rows[n].scrollIntoView({ block: 'nearest' });
    const { opens } = this.list.items[this.shown[n]];
    this.ctx.actions([{ id: 'menu', label: opens ? 'Open Menu' : 'Activate Menu Item', keys: ['Enter'], run: () => this.activate() }]);
  },
  activate() {
    const index = this.shown[this.at], { ctx } = this;
    if (index === undefined) return;
    ctx.call('menus.activate', { turn: this.list.turn, index }).catch((e) => { if (this.ctx === ctx) ctx.status(String(e?.message ?? e), true); });
  },
  key(e) {
    if (e.ctrlKey || e.altKey || e.metaKey) return false;
    if (e.key === 'Tab') return true;
    const count = this.shown.length;
    const by = { ArrowDown: 1, ArrowUp: -1 }[e.key], far = { PageDown: 8, PageUp: -8 }[e.key];
    if (!count || !(by || far)) return false;
    this.select(by ? (this.at + by + count) % count : Math.max(0, Math.min(count - 1, this.at + far)));
    return true;
  },
};
