// Search Quicklinks, the editor and the import review.
// Layout follows Tinycast (AGPL-3.0): Features/Quicklinks/UI/{QuicklinkListView,QuicklinkEditorView,QuicklinkArgumentsAccessory}.swift.

const el = (tag, props = {}, ...children) => {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children.filter((c) => c != null && c !== false));
  return node;
};
const message = (e) => String(e?.message ?? e);
const action = (id, label, keys, run) => ({ id, label, keys: keys ? keys.split('+') : [], run });
const fold = (s) => (s ?? '').normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();

/** The icon chosen for a quicklink, or one that fits what it opens. The app's own rows can use this too. */
export const symbol = (link) => link.icon
  || { web: 'globe', network: 'folder', path: /\.[a-z0-9]{1,5}$/i.test(link.link) ? 'file' : 'folder' }[link.kind] || 'link';

const drawn = (ctx, name) => (/^[a-z-]+$/.test(name) ? ctx.icon(name) : el('span', { className: 'glyph', textContent: name }));

/** Browser shortcuts such as find and print, which mean nothing here. */
const mute = (e) => { if (e.ctrlKey && /^[rpfgjuosnhtw]$/i.test(e.key)) e.preventDefault(); };

// Search Quicklinks

const search = {
  placeholder: 'Search quicklinks...',
  mount(root, ctx) {
    Object.assign(this, { root, ctx, text: '', data: null, selected: null, fields: [], asking: null, shownFor: undefined });
    this.rows = el('div', { className: 'list' });
    this.rows.setAttribute('role', 'listbox');
    this.detail = el('div', { className: 'detail' });
    // Beside the search field, which belongs to the app.
    this.strip = el('div', { className: 'arguments' });
    const header = document.querySelector('header')?.getBoundingClientRect();
    if (header) Object.assign(this.strip.style, { top: `${header.top}px`, height: `${header.height}px`, right: `${innerWidth - header.right + 16}px` });
    ctx.on('changed', () => this.load());
    this.load();
  },
  unmount() { this.root = null; },
  async load() {
    try {
      const data = await this.ctx.call('list');
      if (!this.root) return;
      this.data = data;
      this.selected = data.waiting?.id ?? data.selected ?? this.selected;
      if (data.waiting) this.shownFor = undefined;
      this.draw(data.waiting?.values);
      if (data.problem) this.ctx.status(data.problem, true);
      if (data.waiting) this.next();
    } catch (e) { this.ctx.status(message(e), true); }
  },
  query(text) {
    if (text === this.text) return;
    Object.assign(this, { text, selected: null, asking: null });
    this.draw();
  },
  matches() {
    const words = fold(this.text).split(/\s+/).filter(Boolean);
    return this.data.links.filter((l) => words.every((w) => `${fold(l.name)} ${fold(l.alias)}`.includes(w)));
  },
  draw(values) {
    if (!this.root || !this.data) return;
    if (this.asking) return;
    const { ctx } = this;
    this.found = this.data.enabled ? this.matches() : [];
    if (!this.found.some((l) => l.id === this.selected)) this.selected = this.found[0]?.id ?? null;
    if (!this.found.length) {
      const none = !this.data.enabled ? 'Quicklinks are turned off in Settings' : this.data.links.length ? 'No matching quicklinks' : 'No quicklinks yet';
      this.shownFor = undefined;
      this.fields = [];
      this.root.replaceChildren(el('div', { className: 'empty', textContent: none }));
      return ctx.actions(this.data.enabled ? [this.creating()] : []);
    }
    let section = null;
    this.rows.replaceChildren(...this.found.flatMap((l) => {
      const title = l.pinnedAt != null ? 'Pinned' : 'Quicklinks';
      const heading = title === section ? [] : [el('h2', { textContent: title })];
      section = title;
      const row = el('div', { className: 'row' }, el('span', { className: 'icon' }, drawn(ctx, symbol(l))),
        el('span', { className: 'names' }, el('span', { textContent: l.name }), el('small', { textContent: l.link })),
        l.hotkey && el('span', { className: 'keys' }, ...l.hotkey.map((k) => el('kbd', { textContent: k }))),
        l.alias && el('span', { className: 'accessory', textContent: l.alias }),
        !(l.showsInRootSearch && l.isEnabled) && el('span', { className: 'hidden-mark', textContent: 'Hidden', title: 'Not in the main search' }));
      row.setAttribute('role', 'option');
      row.dataset.id = l.id;
      row.onclick = () => { this.selected = l.id; this.select(); };
      row.ondblclick = () => this.open(l);
      return [...heading, row];
    }));
    this.root.replaceChildren(el('div', { className: 'split' }, this.rows, this.detail), this.strip);
    this.select(values);
  },
  current() { return this.found?.find((l) => l.id === this.selected); },
  select(values) {
    const { ctx } = this, l = this.current();
    for (const row of this.rows.querySelectorAll('.row')) {
      const on = row.dataset.id === l.id;
      row.setAttribute('aria-selected', String(on));
      if (on) row.scrollIntoView({ block: 'nearest' });
    }
    if (l === this.found[0]) this.rows.scrollTop = 0;
    const facts = [['Name', l.name], ['Link', l.link], ['Alias', l.alias], ['Open With', l.program ?? 'Default app'], ['Shortcut', l.hotkey?.join(' + ')],
      ['Created', l.createdAt && new Date(l.createdAt * 1000).toLocaleDateString(undefined, { dateStyle: 'medium' })]];
    this.detail.replaceChildren(el('div', { className: 'stage' }, drawn(ctx, symbol(l))), el('h2', { textContent: 'Information' }),
      el('dl', {}, ...facts.filter(([, v]) => v).map(([k, v]) => el('div', {}, el('dt', { textContent: k }), el('dd', { textContent: v, title: v })))));
    this.ask(l, values);
    ctx.actions([
      action('open', 'Open Quicklink', '', () => this.open(l)),
      l.openWith && action('open', 'Open With Default App', 'Ctrl+Enter', () => this.open(l, true)),
      action('copy', 'Copy Link', 'Ctrl+Shift+C', () => this.act(l, 'copy')),
      action('link', 'Copy Deeplink', '', () => this.act(l, 'copy-deeplink')),
      action('edit', 'Edit Quicklink', 'Ctrl+E', () => this.act(l, 'edit')),
      this.creating(),
      action('plus', 'Duplicate Quicklink', 'Ctrl+D', () => this.act(l, 'duplicate')),
      action('pin', l.pinnedAt != null ? 'Unpin Quicklink' : 'Pin Quicklink', 'Ctrl+.', () => this.act(l, 'pin')),
      l.isFile && action('folder', 'Show in File Explorer', 'Ctrl+F', () => this.act(l, 'reveal')),
      action('delete', 'Delete Quicklink', 'Ctrl+Shift+Delete', () => this.remove(l)),
    ].filter(Boolean));
  },
  creating() { return action('plus', 'Create Quicklink', 'Ctrl+N', () => this.ctx.call('create').then(() => this.ctx.open('editor'))); },
  /** One field for each value the link needs. What was typed stays while the same link is selected. */
  ask(l, values = {}) {
    const key = `${l.id} ${JSON.stringify(l.arguments)}`;
    if (key === this.shownFor) return;
    this.shownFor = key;
    this.fields = l.arguments.map((a) => {
      const label = a.name + (a.isOptional ? ' (optional)' : '');
      const field = a.options.length
        ? el('select', {}, el('option', { value: '', textContent: label }), ...a.options.map((o) => el('option', { value: o, textContent: o })))
        : el('input', { placeholder: label, autocomplete: 'off', spellcheck: false });
      field.setAttribute('aria-label', label);
      field.value = values[a.name] ?? '';
      const check = () => field.classList.toggle('missing', !a.isOptional && !field.value.trim());
      // Red only after it was left empty.
      field.onblur = () => { if (document.hasFocus()) check(); };
      field.oninput = () => { if (field.classList.contains('missing')) check(); };
      return Object.assign(field, { argument: a });
    });
    this.strip.replaceChildren(...this.fields);
  },
  /** Goes to the first field that still needs a value. */
  next() {
    const field = this.fields.find((f) => !f.argument.isOptional && !f.value.trim());
    field?.focus();
    return !!field;
  },
  async open(l, defaultApp = false) {
    if (this.busy || this.next()) return;
    this.busy = true;
    const values = Object.fromEntries(this.fields.map((f) => [f.argument.name, f.value.trim()]));
    await this.follow(this.ctx.call('open', { id: l.id, values, defaultApp }));
    this.busy = false;
  },
  act(l, name) { return this.follow(this.ctx.call('act', { id: l.id, action: name })); },
  async follow(asked) {
    const { ctx } = this;
    try {
      const { kind, value } = await asked;
      if (kind === 'close') ctx.close();
      else if (kind === 'view') { if (value === 'search') this.load(); else ctx.open(value); }
      else if (kind === 'status') ctx.status(value);
    } catch (e) { ctx.status(message(e), true); }
  },
  remove(l) {
    const { ctx } = this;
    if (!this.data.confirmsDelete) return this.act(l, 'delete');
    this.asking = l;
    const done = (sure) => { this.asking = null; if (sure) this.act(l, 'delete'); this.draw(); };
    const cancel = el('button', { type: 'button', textContent: 'Cancel', onclick: () => done(false) });
    const sure = el('button', { type: 'button', className: 'danger', textContent: 'Delete', onclick: () => done(true) });
    this.cancel = () => done(false);
    this.root.replaceChildren(el('div', { className: 'ask' }, el('h1', { textContent: `Delete “${l.name}”?` }),
      el('p', { textContent: 'Its shortcut, favorite slot and learned ranking go with it.' }), el('div', { className: 'buttons' }, cancel, sure)));
    ctx.actions([action('delete', 'Delete Quicklink', '', () => done(true)), action('close', 'Cancel', '', () => done(false))]);
  },
  back() {
    if (this.asking) { this.cancel(); return true; }
    if (this.fields?.includes(document.activeElement)) { document.getElementById('query')?.focus(); return true; }
    return false;
  },
  key(e) {
    mute(e);
    if (this.asking) return e.key !== 'Enter' && !e.ctrlKey && !e.altKey;
    if (e.key === 'Tab' && !e.ctrlKey && !e.altKey) {
      const stops = [document.getElementById('query'), ...this.fields ?? []].filter(Boolean);
      stops[(stops.indexOf(document.activeElement) + (e.shiftKey ? stops.length - 1 : 1)) % stops.length]?.focus();
      return true;
    }
    const step = { ArrowDown: 1, ArrowUp: -1, PageDown: 8, PageUp: -8 }[e.key], n = this.found?.length;
    if (!step || e.ctrlKey || e.altKey || e.shiftKey || document.activeElement.tagName === 'SELECT') return false;
    if (!n) return true;
    const at = this.found.findIndex((l) => l.id === this.selected);
    this.selected = this.found[Math.abs(step) === 1 ? (at + step + n) % n : Math.max(0, Math.min(n - 1, at + step))].id;
    const typing = this.fields.includes(document.activeElement);
    this.select();
    if (typing) document.getElementById('query')?.focus();
    return true;
  },
};

// The editor

const PLACEHOLDERS = [
  ['Argument', '{argument}'], ['Named Argument', '{argument name="Query"}'], ['Clipboard', '{clipboard}'], ['Selected Text', '{selection}'],
  ['Date', '{date}'], ['Time', '{time}'], ['Date & Time', '{datetime}'], ['Custom Date Format', '{date format="yyyy-MM-dd"}'], ['UUID', '{uuid}'],
];
const ICONS = ['link', 'globe', 'search', 'star', 'flag', 'folder', 'file', 'document', 'image', 'film', 'code', 'puzzle',
  'chat', 'calendar', 'clock', 'chart', 'money', 'game', 'plane', 'food', 'bulb', 'mic', 'camera'];
const KINDS = {
  web: 'Opens a web page.', network: 'Opens a network location.', deeplink: 'Opens a link in another app.', path: 'Opens a file, folder or program.',
  unknown: 'Resolved when you open it. Placeholders are filled in first.', none: 'This doesn\'t look like a URL, file path, or deeplink.',
};

const editor = {
  placeholder: '',
  async mount(root, ctx) {
    Object.assign(this, { root, ctx, saving: false, asked: false, values: null });
    ctx.searchVisible(false);
    let draft;
    try { draft = await ctx.call('draft'); } catch (e) { ctx.open('search'); return ctx.status(message(e), true); }
    if (this.root !== root) return;
    const start = draft ?? {};
    const link = el('textarea', { value: start.link ?? '', placeholder: 'https://github.com/search?q={argument}', spellcheck: false, id: 'ql-link' });
    const hint = el('small');
    const insert = el('select', { title: 'Insert a placeholder' }, el('option', { textContent: 'Insert Placeholder', value: '' }),
      ...PLACEHOLDERS.map(([label, value]) => el('option', { textContent: label, value })));
    insert.setAttribute('aria-label', 'Insert Placeholder');
    insert.onchange = () => {
      link.focus();
      link.setRangeText(insert.value, link.selectionStart, link.selectionEnd, 'end');
      insert.value = '';
      look();
    };
    let kind = 'none', turn = 0;
    const look = async () => {
      const mine = ++turn, text = link.value.trim();
      const found = text ? await ctx.call('kind', { link: text }).catch(() => 'none') : 'none';
      if (mine !== turn) return;
      kind = found;
      const filled = text.includes('{') && text.includes('}');
      hint.textContent = !text ? 'A web address, a file or folder, or a link such as mailto: or ms-settings:.' : KINDS[filled ? 'unknown' : kind];
      hint.classList.toggle('problem', !!text && !filled && kind === 'none');
      automatic.replaceChildren(drawn(ctx, symbol({ kind, link: text })));
    };
    link.oninput = look;
    const input = (value, placeholder) => el('input', { value: value ?? '', placeholder, spellcheck: false, autocomplete: 'off' });
    const field = (label, ...nodes) => el('label', {}, el('span', { textContent: label }), ...nodes);
    const name = input(start.name, 'Search GitHub'), alias = input(start.alias, 'gh');
    let icon = start.icon ?? null;
    const icons = el('div', { className: 'icons' });
    icons.setAttribute('role', 'radiogroup');
    icons.setAttribute('aria-label', 'Icon');
    const choice = (value) => {
      const button = el('button', { type: 'button', title: value ?? 'Automatic', onclick: () => { icon = value; mark(); } }, value && drawn(ctx, value));
      button.setAttribute('role', 'radio');
      button.setAttribute('aria-label', value ?? 'Automatic');
      return Object.assign(button, { choice: value });
    };
    const automatic = choice(null);
    icons.append(automatic, ...[...new Set([...(icon ? [icon] : []), ...ICONS])].map(choice));
    const mark = () => {
      for (const b of icons.children) { b.setAttribute('aria-checked', String(b.choice === icon)); b.tabIndex = b.choice === icon ? 0 : -1; }
    };
    icons.onkeydown = (e) => {
      const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key], all = [...icons.children];
      if (!step) return;
      e.preventDefault();
      const to = all[(all.findIndex((b) => b.choice === icon) + step + all.length) % all.length];
      icon = to.choice;
      mark();
      to.focus();
    };
    mark();
    const program = el('select', {}, el('option', { value: '', textContent: 'Default app' }));
    const offer = (path, title) => program.append(el('option', { value: path, textContent: title }));
    if (start.openWith) offer(start.openWith, start.openWith.split(/[\\/]/).pop());
    program.value = start.openWith ?? '';
    ctx.call('programs').then((all) => {
      for (const p of all) {
        const known = [...program.options].find((o) => o.value.toLowerCase() === p.path.toLowerCase());
        if (known) known.textContent = p.name; else offer(p.path, p.name);
      }
    }, () => {});
    const check = (label, detail, checked) => {
      const box = el('input', { type: 'checkbox', checked });
      return [box, el('label', { className: 'check' }, box, el('span', {}, label, el('small', { textContent: detail })))];
    };
    const [shown, shownField] = check('Show in root search', 'List this quicklink alongside apps and commands.', start.showsInRootSearch ?? true);
    const [pinned, pinnedField] = check('Pin to top', 'Keep it above the other quicklinks.', start.pinnedAt != null);
    this.problem = el('p', { className: 'problem', hidden: true });
    this.problem.setAttribute('role', 'alert');
    this.values = () => ({
      id: start.id ?? null, name: name.value.trim(), link: link.value.trim(), alias: alias.value.trim() || null, icon,
      openWith: program.value || null, showsInRootSearch: shown.checked, pinned: pinned.checked,
    });
    this.start = JSON.stringify(this.values());
    this.inputs = { name, link };
    const form = el('div', { className: 'form' },
      el('div', { className: 'side' }, field('Link', link), hint, insert, field('Open With', program)),
      el('div', { className: 'side' }, el('div', { className: 'pair' }, field('Name', name), field('Alias', alias)),
        el('div', { className: 'group' }, el('span', { textContent: 'Icon' }), icons), shownField, pinnedField, this.problem));
    form.oninput = () => { this.problem.hidden = true; };
    // Its own fields, so its keys stay out of the launcher's. Esc, Ctrl+K and Ctrl+, still reach the app.
    form.onkeydown = (e) => {
      if (e.key === 'Escape' || (e.ctrlKey && [',', 'k', 'K'].includes(e.key))) return;
      e.stopPropagation();
      if (e.isComposing) return;
      mute(e);
      if (e.key === 'Enter' && (e.ctrlKey || e.target.matches('input, textarea')) || (e.ctrlKey && e.key.toLowerCase() === 's')) {
        e.preventDefault(); // A link is one line, so Enter saves from there too.
        if (!e.repeat) this.save();
      }
      if (e.key === 'Tab') {
        e.preventDefault();
        const all = [...form.querySelectorAll('input, textarea, select, button')].filter((f) => f.tabIndex >= 0);
        all[(all.indexOf(document.activeElement) + (e.shiftKey ? all.length - 1 : 1)) % all.length]?.focus();
      }
    };
    root.replaceChildren(form);
    ctx.actions([action('check', 'Save Quicklink', 'Ctrl+S', () => this.save())]);
    look();
    link.focus();
  },
  fail(text, field) { this.problem.textContent = text; this.problem.hidden = false; field?.focus(); },
  async save() {
    if (this.saving || !this.values) return;
    const draft = this.values(), { ctx } = this;
    if (!draft.link) return this.fail('Enter a link to open.', this.inputs.link);
    if (!draft.name) return this.fail('Enter a name for the quicklink.', this.inputs.name);
    this.saving = true;
    try {
      const done = await ctx.call('save', draft);
      ctx.open('search');
      ctx.status(done);
    } catch (e) { this.fail(message(e)); }
    this.saving = false;
  },
  /** Back to the list. With unsaved changes it asks once. */
  back(ctx) {
    if (this.values && !this.asked && JSON.stringify(this.values()) !== this.start) {
      this.asked = true;
      ctx.status('Not saved yet. Esc again leaves without saving.', true);
      setTimeout(() => { this.asked = false; }, 4000);
      return true;
    }
    ctx.open('search');
    return true;
  },
  query() {},
  key() { return false; },
  unmount() { this.root = null; this.values = null; },
};

// What a file would add, before anything is added

const review = {
  placeholder: '',
  async mount(root, ctx) {
    ctx.searchVisible(false);
    try {
      const { links, skipped } = await ctx.call('import.review');
      if (!links.length) return ctx.open('search');
      const many = `${links.length} Quicklink${links.length === 1 ? '' : 's'}`;
      const note = (l) => [l.program && `Opens in ${l.program}`, { path: 'Opens a file or program', network: 'Opens a network location', deeplink: 'Opens another app', unknown: 'Depends on what you fill in' }[l.kind]].filter(Boolean).join(', ');
      this.list = el('div', { className: 'list', tabIndex: 0 }, ...links.map((l) => el('div', { className: 'row' }, el('span', { className: 'icon' }, drawn(ctx, symbol(l))),
        el('span', { className: 'names' }, el('span', { textContent: l.name }), el('small', { textContent: l.link, title: l.link })), el('span', { className: `accessory${l.kind === 'web' ? '' : ' problem'}`, textContent: note(l) }))));
      root.replaceChildren(el('div', { className: 'review' }, el('h1', { textContent: `Import ${many}?` }),
        el('p', { textContent: `Check where they go before you add them.${skipped ? ` ${skipped} already in your library will be skipped.` : ''}` }), this.list));
      this.list.focus();
      let busy = false;
      ctx.actions([action('check', `Import ${many}`, '', async () => {
        if (busy) return;
        busy = true;
        try { const done = await ctx.call('import.add'); ctx.open('search'); ctx.status(done); } catch (e) { busy = false; ctx.status(message(e), true); }
      })]);
    } catch (e) { ctx.status(message(e), true); }
  },
  query() {},
  key(e) {
    mute(e);
    const step = { ArrowDown: 48, ArrowUp: -48, PageDown: 240, PageUp: -240 }[e.key];
    if (step) this.list?.scrollBy(0, step);
    return !!step;
  },
  unmount() { this.list = null; },
};

export default { search, editor, import: review };
