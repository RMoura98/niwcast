// Draws a running extension command from the tree its code renders.
// Behaviour follows Tinycast's `Features/Extensions/UI/ExtensionScreen.swift`, `ExtensionActionsPanel.swift`,
// `Model/ExtensionSearchState.swift` and `Model/ExtensionGridLayout.swift` (AGPL-3.0, commit c5328552^).
import { colour, el, picture, shortDate } from './dom.js';
import { fields } from './fields.js';
import { markdown } from './markdown.js';

const PAGE = 120;
const text = (v) => (v === null || v === undefined ? '' : typeof v === 'object' ? String(v.value ?? '') : String(v));
const tip = (v) => (v && typeof v === 'object' ? v.tooltip ?? undefined : undefined);

/** `Ctrl+Shift+C` for a shortcut as extensions write it. */
export function keysOf(shortcut) {
  const own = shortcut?.Windows ?? shortcut?.windows ?? shortcut;
  if (!own?.key) return [];
  const names = { cmd: 'Ctrl', ctrl: 'Ctrl', windows: 'Win', opt: 'Alt', alt: 'Alt', shift: 'Shift' };
  const held = new Set((own.modifiers ?? []).map((m) => names[m]).filter(Boolean));
  // Mac's cmd and ctrl are both Ctrl here, so a shortcut with both gets Alt to stay apart.
  if (own.modifiers?.includes('cmd') && own.modifiers.includes('ctrl')) held.add('Alt');
  const key = { return: 'Enter', enter: 'Enter', delete: 'Backspace', backspace: 'Backspace', deleteForward: 'Delete', arrowUp: 'Up', arrowDown: 'Down', arrowLeft: 'Left', arrowRight: 'Right', escape: 'Esc', space: 'Space', tab: 'Tab', pageUp: 'PageUp', pageDown: 'PageDown', home: 'Home', end: 'End' }[own.key] ?? own.key.toUpperCase();
  return ['Ctrl', 'Alt', 'Shift', 'Win'].filter((k) => held.has(k)).concat(key);
}
export function matches(event, keys) {
  if (!keys.length) return false;
  const names = { ArrowUp: 'Up', ArrowDown: 'Down', ArrowLeft: 'Left', ArrowRight: 'Right', Escape: 'Esc', ' ': 'Space' };
  const key = names[event.key] ?? (event.key.length === 1 ? event.key.toUpperCase() : event.key);
  const last = keys.at(-1);
  return event.ctrlKey === keys.includes('Ctrl') && event.altKey === keys.includes('Alt') && event.metaKey === keys.includes('Win')
    && event.shiftKey === keys.includes('Shift') && (key === last || event.code === `Key${last}` || event.code === `Digit${last}`);
}

export class CommandView {
  constructor(root, ctx) {
    this.root = root;
    this.ctx = ctx;
    this.search = '';
    this.pictures = new Map();
    this.root.classList.add('command');
    this.offs = [ctx.on('session', (e) => this.event(e)), ctx.on('changed', () => this.load())];
    this.load();
  }

  unmount() {
    this.closed = true;
    this.offs.forEach((off) => off?.());
    if (this.state?.session) this.ctx.call('leave', { session: this.state.session }).catch(() => {});
  }

  call(method, args = {}) {
    return this.ctx.call(method, { session: this.state.session, ...args });
  }
  report = (error) => { if (!this.closed) this.ctx.status(String(error), true); };

  async load() {
    let state;
    try { state = await this.ctx.call('state'); } catch (error) { return this.report(error); }
    if (this.closed) return;
    if (state.phase === 'setup') return this.setup(state);
    if (state.phase !== 'running') return this.message('No extension is running', 'Pick an extension command in the search.');
    if (this.state?.session !== state.running.session) {
      this.pictures.clear();
      this.selected = null;
      this.tree = null;
      this.screen = null;
      this.form = null;
      this.seeded = new Set();
      if (this.search) this.ctx.setQuery('');
      this.search = '';
    }
    this.state = state.running;
    this.toasts = this.state.toasts;
    this.accessories = this.state.accessories;
    this.draw();
    this.dirty = true;
    this.fetch();
  }

  event({ session, kind, value }) {
    if (this.closed || session !== this.state?.session) return;
    if (kind === 'render') { this.dirty = true; this.fetch(); }
    else if (kind === 'toasts') { this.toasts = value; this.drawToasts(); }
    else if (kind === 'dialog') { this.state.dialog = value; this.drawDialog(); }
    else if (kind === 'failed') { this.state.error = value; this.draw(); }
    else if (kind === 'ended') { this.state.ended = true; this.draw(); }
    else if (kind === 'depth') this.state.depth = value;
    else if (kind === 'clearSearchBar') this.ctx.setQuery('');
    else if (kind === 'popToRoot') this.ctx.close();
  }

  /** One request at a time; changes that arrive meanwhile are covered by the next one. */
  async fetch() {
    if (this.fetching) return;
    this.fetching = true;
    while (this.dirty && !this.closed) {
      this.dirty = false;
      try {
        const session = this.state.session, tree = await this.call('tree');
        if (this.closed) return;
        if (tree && session === this.state.session) { this.tree = tree; this.draw(); }
      } catch { break; }
    }
    this.fetching = false;
  }

  load_picture = (source) => {
    if (!this.pictures.has(source)) this.pictures.set(source, this.call('image', { source }).catch(() => null).then((data) => {
      // Maybe allowed later on.
      if (!data) setTimeout(() => this.pictures.delete(source), 3000);
      return data;
    }));
    return this.pictures.get(source);
  };
  pic(spec, fallback) { return picture(spec, this.load_picture, fallback); }

  dispatch(handler, ...args) {
    if (handler?.$fn) this.call('dispatch', { handler: handler.$fn, args }).catch(this.report);
  }

  // ── Drawing ──

  message(title, more = '', kind = 'note') {
    this.ctx.searchVisible(true);
    this.ctx.actions([]);
    this.root.replaceChildren(el('div', { class: `message ${kind}` }, el('strong', { textContent: title }), el('p', { textContent: more })));
  }

  draw() {
    const screen = this.tree?.children?.find((s) => s.props.active) ?? this.tree?.children?.at(-1);
    const node = screen?.children?.[0];
    if (this.state.error) {
      this.message(`${this.state.title} stopped`, this.state.error.split('\n').slice(0, 6).join('\n'), 'error');
    } else if (!node) {
      const quiet = this.state.mode === 'no-view';
      this.message(this.state.ended ? `${this.state.title} is done` : quiet ? `Running ${this.state.title}…` : `Opening ${this.state.title}…`);
    } else {
      if (this.screen !== screen.id) {
        if (this.screen !== null && this.search) { this.search = ''; this.ctx.setQuery(''); }
        this.screen = screen.id;
        this.selected = null;
        this.limit = PAGE;
        this.form = null;
      }
      this.node = node;
      const draw = { List: this.list, Grid: this.list, Detail: this.detail, Form: this.drawForm }[node.type];
      if (draw) draw.call(this, node);
      else this.message('This command can\'t be shown', `Niwcast doesn't support ${node.type} yet.`);
    }
    this.drawToasts();
    this.drawDialog();
  }

  bar(node) {
    const accessory = node.props.searchBarAccessory;
    const parts = [];
    if (node.props.isLoading) parts.push(el('div', { class: 'loading' }));
    if (accessory) parts.push(this.dropdown(accessory));
    return parts;
  }

  /** The view owns the choice: the stored one, the default or the first, reported once. */
  dropdown(node) {
    const options = [];
    const add = (list, into) => list.forEach((child) => {
      if (child.type.endsWith('.Section')) {
        const group = el('optgroup', { label: child.props.title ?? '' });
        add(child.children, group);
        into.push(group);
      } else {
        options.push(child.props.value ?? '');
        const option = el('option', { value: child.props.value ?? '', textContent: child.props.title ?? '' });
        into instanceof Array ? into.push(option) : into.append(option);
      }
    });
    const rows = [];
    add(node.children, rows);
    const props = node.props, key = `${this.state.command}:${props.id ?? ''}`, mark = `${this.screen}:${props.id ?? ''}`;
    this.choices ??= new Map();
    if (!this.seeded.has(mark) && options.length) {
      this.seeded.add(mark);
      const wanted = props.value ?? (props.storeValue ? this.accessories[key] : undefined) ?? props.defaultValue;
      const first = options.includes(wanted) ? wanted : options[0];
      this.choices.set(mark, first);
      if (props.value === undefined || props.value !== first) this.dispatch(props.onChange, first);
    }
    const select = el('select', { class: 'choice', title: props.tooltip, onchange: () => {
      this.choices.set(mark, select.value);
      if (props.storeValue) { this.accessories[key] = select.value; this.call('accessory', { key, value: select.value }).catch(() => {}); }
      this.dispatch(props.onChange, select.value);
      select.blur();
    } }, rows);
    select.value = props.value ?? this.choices.get(mark) ?? '';
    return select;
  }

  /** Sections with the items that match the search. */
  sections(node) {
    const words = node.props.filtering ? this.search.trim().toLowerCase().split(/\s+/).filter(Boolean) : [];
    const fits = ({ props: p }) => {
      const all = [text(p.title), text(p.subtitle), ...(p.keywords ?? [])].join(' ').toLowerCase();
      return words.every((w) => all.includes(w));
    };
    const out = [];
    let loose = null;
    for (const child of node.children) {
      if (child.type.endsWith('.Section')) {
        loose = null;
        const items = child.children.filter((c) => c.type.endsWith('.Item') && fits(c));
        if (items.length) out.push({ title: child.props.title, subtitle: child.props.subtitle, props: child.props, items });
      } else if (child.type.endsWith('.Item') && fits(child)) {
        if (!loose) out.push(loose = { props: {}, items: [] });
        loose.items.push(child);
      }
    }
    return out;
  }

  list(node) {
    const grid = node.type === 'Grid';
    this.ctx.searchVisible(true);
    this.form = null;
    const sections = this.sections(node);
    this.items = sections.flatMap((s) => s.items);
    const keyOf = (item) => item.props.id ?? item.id;
    const wanted = node.props.selectedItemId;
    if (wanted !== undefined && wanted !== this.wanted) this.selected = wanted;
    this.wanted = wanted;
    let index = this.items.findIndex((i) => keyOf(i) === this.selected);
    if (index < 0) index = Math.min(this.index ?? 0, Math.max(this.items.length - 1, 0));
    if (this.selected === null) index = 0;
    this.index = index;
    const current = this.items[index];
    this.selected = current ? keyOf(current) : null;
    if (index >= this.limit - 20) this.limit = index + PAGE;

    const list = el('div', { class: grid ? 'items grid' : 'items', role: 'listbox', onscroll: () => {
      if (list.scrollTop + list.clientHeight > list.scrollHeight - 300 && this.limit < this.items.length) { this.limit += PAGE; this.scroll = list.scrollTop; this.draw(); }
    } });
    this.columns = 1;
    let left = this.limit, at = 0;
    for (const section of sections) {
      if (left <= 0) break;
      if (section.title) list.append(el('h2', {}, section.title, section.subtitle ? el('span', { textContent: section.subtitle }) : null));
      const shown = section.items.slice(0, left);
      left -= shown.length;
      const rows = shown.map((item) => {
        const mine = at++;
        const row = grid ? this.tile(item) : this.row(item, node.props.isShowingDetail);
        row.setAttribute('role', 'option');
        row.setAttribute('aria-selected', mine === index);
        row.addEventListener('click', () => this.select(mine));
        row.addEventListener('dblclick', () => this.primary?.());
        return row;
      });
      if (grid) {
        const props = { ...node.props, ...Object.fromEntries(Object.entries(section.props).filter(([, v]) => v !== undefined && v !== null)) };
        const columns = Math.min(Math.max(Math.trunc(props.columns) || { small: 8, large: 3 }[props.itemSize] || 5, 1), 8);
        this.columns = columns;
        const [w, h = 1] = String(props.aspectRatio ?? '1').split('/').map(Number);
        const block = el('div', { class: `tiles ${props.fit === 'fill' ? 'fill' : ''}` }, rows);
        block.style.setProperty('--columns', columns);
        block.style.setProperty('--ratio', w > 0 && h > 0 ? w / h : 1);
        block.style.setProperty('--inset', { sm: '8%', md: '16%', lg: '24%' }[props.inset] ?? '0');
        list.append(block);
      } else list.append(...rows);
    }
    let body = list;
    if (!this.items.length) {
      const empty = node.children.find((c) => c.type.endsWith('.EmptyView'));
      if (node.props.isLoading && !empty) body = el('div', { class: 'message' });
      else body = el('div', { class: 'message' }, empty?.props.icon ? this.pic(empty.props.icon) : null,
        el('strong', { textContent: empty?.props.title ?? 'No results' }), el('p', { textContent: empty?.props.description ?? '' }));
    } else if (!grid && node.props.isShowingDetail) {
      body = el('div', { class: 'split' }, list, current?.props.detail ? this.pane(current.props.detail) : el('div', { class: 'pane' }));
    }
    const before = this.root.querySelector('.items')?.scrollTop ?? 0;
    const bar = this.bar(node);
    this.root.replaceChildren(...bar, body);
    list.scrollTop = this.scroll ?? before;
    this.scroll = undefined;
    if (this.reveal || !before) list.querySelector('[aria-selected=true]')?.scrollIntoView({ block: 'nearest' });
    this.reveal = false;
    if (this.selected !== this.reported) { this.reported = this.selected; this.dispatch(node.props.onSelectionChange, this.selected === null ? null : String(this.selected)); }
    const empty = !this.items.length && node.children.find((c) => c.type.endsWith('.EmptyView'));
    this.offer(current?.props.actions ?? (empty && empty.props.actions) ?? node.props.actions);
  }

  select(index) {
    if (!this.items?.length) return;
    index = Math.min(Math.max(index, 0), this.items.length - 1);
    this.selected = this.items[index].props.id ?? this.items[index].id;
    this.reveal = true;
    this.draw();
  }

  accessory(a) {
    const words = a.tag ?? a.text ?? a.date;
    const value = words && typeof words === 'object' && 'value' in words ? words.value : words;
    const shown = value?.$date ? shortDate(value.$date) : text(value);
    const tint = colour(words?.color) ?? colour(a.tintColor);
    const node = el('span', { class: a.tag ? 'tag' : 'extra', title: a.tooltip }, a.icon ? this.pic(a.icon) : null, shown || null);
    if (tint) node.style.color = tint;
    return node;
  }

  row(item, narrow) {
    const p = item.props;
    const icon = p.icon && typeof p.icon === 'object' && 'value' in p.icon ? p.icon.value : p.icon;
    return el('div', { class: 'row' }, icon ? this.pic(icon) : null, el('span', { class: 'title', textContent: text(p.title), title: tip(p.title) }),
      el('span', { class: 'subtitle', textContent: narrow ? '' : text(p.subtitle), title: tip(p.subtitle) }), (p.accessories ?? []).slice(0, 6).filter(Boolean).map((a) => this.accessory(a)));
  }

  tile(item) {
    const p = item.props;
    const content = p.content && typeof p.content === 'object' && 'value' in p.content ? p.content.value : p.content;
    const face = el('div', { class: 'face', title: p.content?.tooltip });
    if (content?.color) face.style.background = colour(content.color) ?? '';
    else face.append(this.pic(content));
    return el('div', { class: 'tile' }, face, p.title ? el('span', { class: 'title', textContent: text(p.title) }) : null, p.subtitle ? el('span', { class: 'subtitle', textContent: text(p.subtitle) }) : null);
  }

  tools = {
    link: (url) => (/^https?:/i.test(url) ? this.call('openLink', { url }).catch(this.report) : this.ctx.status('Only web links can be opened from here.', true)),
    image: (source, alt) => el('span', { class: 'image', title: alt }, this.pic(source.split('?raycast-')[0])),
  };

  pane(node) {
    return el('div', { class: 'pane', tabIndex: -1 }, node.props.isLoading ? el('div', { class: 'loading' }) : null,
      node.props.markdown ? el('div', { class: 'markdown' }, markdown(node.props.markdown, this.tools)) : null, node.props.metadata ? this.metadata(node.props.metadata) : null);
  }

  metadata(node) {
    return el('dl', { class: 'metadata' }, node.children.map(({ type, props: p, children }) => {
      if (type.endsWith('.Separator')) return el('hr');
      const value = type.endsWith('.Link') ? el('a', { href: '#', textContent: p.text ?? p.target, title: p.target, onclick: (e) => { e.preventDefault(); this.tools.link(p.target ?? ''); } })
        : type.endsWith('.TagList') ? children.map((t) => this.accessory({ tag: { value: t.props.text ?? '', color: t.props.color }, icon: t.props.icon }))
        : el('span', {}, p.icon ? this.pic(p.icon) : null, text(p.text));
      if (colour(p.text?.color)) value.style.color = colour(p.text.color);
      return el('div', {}, el('dt', { textContent: p.title ?? '' }), el('dd', {}, value));
    }));
  }

  detail(node) {
    this.ctx.searchVisible(false);
    this.items = [];
    this.form = null;
    const before = this.root.querySelector('.markdown')?.scrollTop ?? 0;
    const pane = this.pane(node);
    pane.classList.add('whole');
    this.root.replaceChildren(...this.bar(node), pane);
    const scroller = pane.querySelector('.markdown');
    if (scroller) scroller.scrollTop = before;
    this.offer(node.props.actions);
  }

  drawForm(node) {
    this.ctx.searchVisible(false);
    this.items = [];
    const list = node.children.map((child) => ({
      key: child.props.id ?? `#${child.id}`, kind: child.type.replace('Form.', ''), props: child.props,
      options: this.options(child), changed: (v) => this.dispatch(child.props.onHostChange, v),
      left: () => this.dispatch(child.props.onHostBlur), entered: () => this.dispatch(child.props.onHostFocus), link: this.tools.link,
    }));
    if (!this.form || !this.root.contains(this.form.root)) {
      this.form = fields();
      this.root.replaceChildren(this.form.root);
    }
    this.form.update(list);
    this.root.querySelectorAll(':scope > .loading, :scope > .choice').forEach((n) => n.remove());
    this.root.prepend(...this.bar(node));
    this.offer(node.props.actions);
  }

  options(node) {
    return node.children.flatMap((c) => (c.type.endsWith('.Section') ? c.children.map((o) => [o.props.value, o.props.title ?? o.props.value, c.props.title]) : [[c.props.value, c.props.title ?? c.props.value]]));
  }

  // ── Actions ──

  offer(panel) {
    const list = [];
    const walk = (nodes, prefix) => nodes.forEach((node) => {
      if (node.type === 'Action') {
        const p = node.props;
        const run = () => (p.pickDate ? this.pickDate(p) : this.dispatch(p.onAction));
        list.push({ id: String(node.id), label: prefix + text(p.title), keys: keysOf(p.shortcut), run, first: p.autoFocus });
      } else if (node.type === 'ActionPanel.Submenu') {
        this.opened ??= new Set();
        // Its items may be made only when it opens; everything is listed at once here.
        if (node.props.onOpen && !this.opened.has(node.id)) { this.opened.add(node.id); this.dispatch(node.props.onOpen); }
        walk(node.children, `${prefix}${text(node.props.title)}: `);
      } else walk(node.children, prefix);
    });
    if (panel) walk(panel.children ?? [], '');
    this.choices_open = list;
    this.primary = list[0]?.run;
    if (!this.state.dialog) this.ctx.actions(list.map(({ id, label, keys, run }) => ({ id, label, keys, run })));
  }

  pickDate(props) {
    const timed = props.pickDate.type !== 'date';
    const input = el('input', { type: timed ? 'datetime-local' : 'date' });
    const close = () => { this.picker = null; this.overlay(null); this.offer_again(); };
    const done = () => { close(); this.dispatch(props.onHostChange, input.value ? { $date: new Date(timed ? input.value : `${input.value}T00:00`).toISOString() } : null); };
    this.picker = { close, done };
    this.overlay(el('div', { class: 'dialog' }, el('strong', { textContent: text(props.title) }), input,
      el('div', { class: 'buttons' }, el('button', { textContent: 'Cancel', onclick: close }), el('button', { class: 'main', textContent: 'Choose', onclick: done }))));
    this.ctx.actions([]);
    input.focus();
  }

  offer_again() { if (this.node && !this.state.error) this.draw(); }

  // ── On top ──

  overlay(content) {
    this.cover?.remove();
    this.cover = content && el('div', { class: 'cover' }, content);
    if (this.cover) this.root.append(this.cover);
  }

  drawDialog() {
    const dialog = this.state.dialog;
    if (this.picker) return;
    if (!dialog) {
      if (this.asked) { this.asked = null; this.overlay(null); this.offer_again(); }
      return;
    }
    if (this.asked === dialog.id && this.cover?.isConnected) return;
    this.asked = dialog.id;
    this.askedAt = performance.now();
    const answer = (yes) => {
      // A key pressed while typing must not answer a question that just appeared.
      if (performance.now() - this.askedAt < 400) return;
      this.call('answer', { id: dialog.id, yes }).catch(this.report);
    };
    this.answer = answer;
    const no = el('button', { textContent: dialog.dismiss, onclick: () => answer(false) });
    const yes = el('button', { class: dialog.destructive ? 'main danger' : 'main', textContent: dialog.primary, onclick: () => answer(true) });
    this.overlay(el('div', { class: 'dialog', role: 'alertdialog' }, el('strong', { textContent: dialog.title }), dialog.message ? el('p', { textContent: dialog.message }) : null,
      dialog.detail ? el('code', { textContent: dialog.detail }) : null, el('div', { class: 'buttons' }, no, yes)));
    this.ctx.actions([]);
    // Giving access or deleting takes a deliberate step to the other button.
    (dialog.type === 'permission' || dialog.destructive ? no : yes).focus();
  }

  drawToasts() {
    this.root.querySelector(':scope > .toast')?.remove();
    const toast = this.toasts?.at(-1);
    if (!toast) return;
    const action = (a) => a && el('button', { textContent: a.title, onclick: () => this.call('toastAction', { token: a.token }).catch(this.report) });
    this.root.append(el('div', { class: `toast ${String(toast.style).toLowerCase()}` }, el('i'), el('strong', { textContent: toast.title ?? '' }), el('span', { textContent: toast.message ?? '' }),
      action(toast.primaryAction), action(toast.secondaryAction), el('button', { textContent: '✕', title: 'Hide', onclick: () => this.call('hideToast', { id: toast.id }).catch(() => {}) })));
    clearTimeout(this.toastTimer);
    if (toast.style === 'SUCCESS') this.toastTimer = setTimeout(() => !this.closed && this.call('hideToast', { id: toast.id }).catch(() => {}), 4000);
  }

  // ── What is needed first ──

  setup(state) {
    this.state = null;
    this.tree = null;
    this.ctx.searchVisible(false);
    const values = { preferences: {}, arguments: { ...state.given } }; // A link may have brought some of them.
    const list = [
      ...state.preferences.map((p) => ({ ...preference(p), changed: (v) => { values.preferences[p.scope ? `${p.scope}/${p.name}` : p.name] = v; } })),
      ...state.arguments.map((a) => ({
        key: `argument ${a.name}`, kind: { password: 'PasswordField', dropdown: 'Dropdown' }[a.kind] ?? 'TextField', options: [['', a.placeholder], ...a.options],
        props: { title: a.placeholder, value: state.given?.[a.name] ?? '', placeholder: a.required ? 'Required' : 'Optional' }, changed: (v) => { values.arguments[a.name] = v; },
      })),
    ];
    this.form = fields();
    this.form.update(list);
    this.root.replaceChildren(el('h1', { textContent: state.title }), this.form.root);
    this.form.focus();
    this.ctx.actions([{ id: 'submit', label: 'Continue', keys: [], run: () => this.ctx.call('submit', values).catch(this.report) }]);
  }

  // ── Keys ──

  query(value) {
    if (value === this.search) return;
    this.search = value;
    if (!this.node || !this.state || this.state.error) return;
    if (this.node.type === 'List' || this.node.type === 'Grid') {
      this.dispatch(this.node.props.onSearchTextChange, value);
      if (this.node.props.filtering) { this.selected = null; this.limit = PAGE; this.draw(); }
    }
  }

  key(event) {
    if (this.state?.dialog || this.picker) {
      if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
        const buttons = [...this.cover.querySelectorAll('button')];
        buttons[(buttons.indexOf(document.activeElement) + 1) % buttons.length]?.focus();
        return true;
      }
      if (event.key === 'Enter') { (document.activeElement?.closest?.('.cover button') ?? (this.picker && this.cover.querySelector('.main')))?.click(); return true; }
      return event.key !== 'Tab';
    }
    if (!this.node) return false;
    const action = this.choices_open?.find((a) => matches(event, a.keys));
    if (action) { action.run(); return true; }
    if (event.ctrlKey && !event.altKey && event.key.toLowerCase() === 'p') { this.root.querySelector('select.choice')?.focus(); return true; }
    if (event.target?.closest?.('select, .form')) return false;
    if (!this.items?.length) {
      const pane = this.root.querySelector('.markdown'), step = { ArrowDown: 60, ArrowUp: -60, PageDown: 300, PageUp: -300 }[event.key];
      if (pane && step) { pane.scrollBy({ top: step }); return true; }
      return false;
    }
    if (event.ctrlKey || event.altKey) return false;
    const step = { ArrowDown: this.columns, ArrowUp: -this.columns, PageDown: this.columns * 8, PageUp: -this.columns * 8 }[event.key]
      ?? (this.node.type === 'Grid' ? { ArrowRight: 1, ArrowLeft: -1 }[event.key] : undefined);
    if (!step) return false;
    this.select(this.index + step);
    return true;
  }

  back() {
    if (this.picker) { this.picker.close(); return true; }
    if (this.state?.dialog) { this.askedAt = 0; this.answer(false); return true; }
    if (this.state?.depth > 1 && !this.state.error) { this.call('pop').catch(this.report); return true; }
    return false;
  }
}

/** A preference from a manifest as a form field. */
export function preference(p) {
  const kind = { checkbox: 'Checkbox', password: 'PasswordField', dropdown: 'Dropdown' }[p.kind] ?? 'TextField';
  const hint = { file: 'Full path of a file', directory: 'Full path of a folder', appPicker: 'Full path of a program' }[p.kind] ?? '';
  return { key: `${p.scope}/${p.name}`, kind, options: p.options,
    props: { title: p.title || p.name, label: p.label, info: p.description, placeholder: p.set && p.kind === 'password' ? 'Saved. Type to replace it.' : p.placeholder || hint, value: p.value ?? (kind === 'Checkbox' ? false : '') } };
}
