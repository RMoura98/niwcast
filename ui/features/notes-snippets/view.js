// Search Notes, Search Snippets, the snippet editor, snippet arguments and the dictionary.
// Layout follows Tinycast (AGPL-3.0): Snippets/UI/SnippetsScreen.swift, SnippetEditorView.swift and SnippetArgumentFields.swift.

import { ask } from './ask.js';

const el = (tag, props = {}, ...children) => {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children.filter((c) => c != null));
  return node;
};
const message = (e) => String(e?.message ?? e);

/**
 * A form has fields of its own, so its keys and clicks stay out of the launcher's search field.
 * Esc, Ctrl+K and Ctrl+, still reach the app.
 */
function form(root, ctx, submit) {
  ctx.searchVisible?.(false);
  root.onmousedown = (e) => e.stopPropagation();
  root.onkeydown = (e) => {
    if (e.key === 'Escape' || (e.ctrlKey && [',', 'k', 'K'].includes(e.key))) return;
    e.stopPropagation();
    if (e.isComposing) return;
    // The browser's own keys, such as reload and print.
    if ((/^F\d+$/.test(e.key) && !e.altKey) || (e.ctrlKey && 'rpfgjuosn'.includes(e.key.toLowerCase()))) e.preventDefault();
    const save = e.ctrlKey && (e.key === 'Enter' || e.key.toLowerCase() === 's');
    if (save || (e.key === 'Enter' && e.target.matches('input:not([type=checkbox])'))) { e.preventDefault(); if (!e.repeat) submit(); }
    if (e.key === 'Tab') {
      // Around the form, and not into the panel's buttons.
      const fields = [...root.querySelectorAll('input, textarea, select, button')].filter((f) => f.tabIndex >= 0 && !f.disabled);
      e.preventDefault();
      fields[(fields.indexOf(document.activeElement) + (e.shiftKey ? fields.length - 1 : 1)) % fields.length]?.focus();
    }
  };
}

/** What the panel does after a snippet was used. The app opens the arguments view by itself. */
function follow(ctx, outcome) {
  if (outcome?.kind === 'close') ctx.close();
  else if (outcome?.kind === 'status') ctx.status(outcome.value);
}

const step = (e, at, n) => {
  const by = { ArrowDown: 1, ArrowUp: -1, PageDown: 8, PageUp: -8 }[e.key];
  if (!by || !n || e.ctrlKey || e.altKey || e.shiftKey) return null;
  return Math.abs(by) === 1 ? (at + by + n) % n : Math.max(0, Math.min(n - 1, at + by));
};
const mark = (rows, id) => {
  for (const row of rows.querySelectorAll('.row')) {
    const on = row.dataset.id === id;
    row.setAttribute('aria-selected', String(on));
    if (on) row.scrollIntoView({ block: 'nearest' });
  }
};

// Search Notes

const notes = {
  placeholder: 'Search notes...',
  mount(root, ctx) {
    Object.assign(this, { root, ctx, text: '', asked: 0, found: null, selected: null });
    root.append(this.rows = el('div', { className: 'list full' }));
    this.rows.setAttribute('role', 'listbox');
    ctx.on('note-deleted', () => this.load());
    ctx.on('notes-changed', () => this.load());
  },
  unmount() { this.root = null; },
  query(text) { this.text = text; this.selected = null; return this.load(); },
  async load() {
    const mine = ++this.asked;
    try {
      const found = await this.ctx.call('notes.list', { query: this.text });
      if (this.root && mine === this.asked) { this.found = found; this.draw(); }
    } catch (e) { this.ctx.status(message(e), true); }
  },
  draw() {
    const { ctx, found } = this;
    if (!found.some((n) => n.id === this.selected)) this.selected = found[this.next ?? 0]?.id ?? found.at(-1)?.id ?? null;
    this.next = null;
    this.rows.replaceChildren(...found.map((n) => {
      const row = el('div', { className: 'row' }, el('span', { className: 'icon tile yellow' }, ctx.icon('file')), el('span', { className: 'title', textContent: n.title }),
        el('span', { className: 'accessory', textContent: new Date(n.modified).toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' }) }));
      row.setAttribute('role', 'option');
      row.dataset.id = n.id;
      row.onclick = () => { this.selected = n.id; this.select(); };
      row.ondblclick = () => this.run('notes.show', n);
      return row;
    }));
    if (!found.length) this.rows.append(el('div', { className: 'empty', textContent: this.text.trim() ? 'No notes found' : 'No notes yet' }));
    this.select();
  },
  select() {
    const n = this.found.find((x) => x.id === this.selected);
    mark(this.rows, this.selected);
    const create = { id: 'create', label: 'Create Note', keys: 'Ctrl+N', run: () => this.run('notes.new') };
    const folder = { id: 'folder', label: 'Open Notes Folder', keys: 'Ctrl+Shift+O', run: () => this.run('notes.folder') };
    this.ctx.actions(!n ? [create, folder] : [
      { id: 'open', label: 'Open Note', keys: '', run: () => this.run('notes.show', n) },
      { id: 'copy', label: 'Copy Note', keys: 'Ctrl+Shift+C', run: () => this.run('notes.copy', n) },
      create, folder,
      { id: 'delete', label: 'Move to Recycle Bin', keys: 'Ctrl+Shift+Delete', run: () => this.remove(n) },
    ]);
  },
  async run(method, n) {
    try {
      await this.ctx.call(method, n ? { id: n.id } : {});
      if (method === 'notes.copy') this.ctx.status('Copied'); else this.ctx.close();
    } catch (e) { this.ctx.status(message(e), true); }
  },
  async remove(n) {
    if (!await ask(this.root, { title: `Move “${n.title}” to the Recycle Bin?`, message: 'You can get it back from there.', confirm: 'Move to Recycle Bin' })) return;
    this.next = this.found.indexOf(n);
    await this.ctx.call('notes.delete', { id: n.id }).then(() => this.load(), (e) => this.ctx.status(message(e), true));
  },
  key(e) {
    const to = step(e, this.found?.findIndex((n) => n.id === this.selected), this.found?.length);
    if (to === null) return false;
    e.preventDefault();
    this.selected = this.found[to].id;
    this.select();
    return true;
  },
};

// Search Snippets

/** What the list was showing when the snippet editor opened from it. */
let left = null, returning = false;

const list = {
  placeholder: 'Search snippets...',
  mount(root, ctx) {
    this.ctx = ctx;
    this.text = '';
    this.data = null;
    this.selected = null;
    this.rows = el('div', { className: 'list' });
    this.preview = el('div', { className: 'preview' });
    this.root = root;
    ctx.on('snippets-changed', () => this.load());
    ctx.on('settings-changed', () => this.load());
    this.load();
    if (returning && left) {
      const { text, selected } = left;
      // Once the app has finished opening the view.
      setTimeout(() => { if (this.root === root) { if (text) ctx.setQuery(text); this.selected = selected; this.draw(); } });
    }
    returning = false;
    left = null;
  },
  unmount() { this.root = null; },
  async load() {
    // Loading reads the folder again, which can itself report a change. One at a time, and once more if asked meanwhile.
    if (this.loading) { this.again = true; return; }
    this.loading = true;
    try {
      const data = await this.ctx.call('snippets.list');
      if (JSON.stringify(data) !== JSON.stringify(this.data)) { this.data = data; this.draw(); }
      if (data.problems.length) this.ctx.status(data.problems[0], true);
    } catch (e) { this.ctx.status(message(e), true); }
    this.loading = false;
    if (this.again) { this.again = false; this.load(); }
  },
  query(text) { this.text = text; this.selected = null; this.draw(); },
  /** Every word in the name, keyword or text. Matches in the name or keyword come first, and pinned before the rest. */
  matches() {
    const fold = (s) => (s ?? '').normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();
    const words = fold(this.text).split(/\s+/).filter(Boolean);
    const score = (s) => {
      const top = `${fold(s.name)} ${fold(s.keyword)}`, body = fold(s.text);
      return words.every((w) => top.includes(w)) ? 0 : words.every((w) => top.includes(w) || body.includes(w)) ? 1 : 2;
    };
    return this.data.snippets.map((s) => [score(s), s]).filter(([n]) => n < 2)
      .sort(([a, x], [b, y]) => y.pinned - x.pinned || a - b).map(([, s]) => s);
  },
  draw() {
    if (!this.root || !this.data) return;
    const { ctx } = this, enabled = this.data.enabled;
    this.found = this.matches();
    if (!this.found.some((s) => s.id === this.selected)) this.selected = this.found[0]?.id ?? null;
    if (!enabled) {
      this.root.replaceChildren(el('div', { className: 'empty about' },
        el('p', { textContent: 'Snippets are off' }),
        el('p', { textContent: 'They insert text you use often, from here or when you type a keyword such as !mail. To notice keywords, Niwcast watches what you type. It keeps only the last few characters, in memory, and never saves or sends them. It stays off in password fields that Windows reports.' })));
      return ctx.actions([
        { id: 'on', label: 'Turn On Snippets', keys: '', run: () => ctx.call('snippets.enable').then(() => this.load(), (e) => ctx.status(message(e), true)) },
        { id: 'folder', label: 'Open Snippets Folder', keys: 'Ctrl+Shift+O', run: () => this.folder() },
      ]);
    }
    if (!this.found.length) {
      const none = this.data.snippets.length ? 'No matching snippets' : 'No snippets yet';
      this.root.replaceChildren(el('div', { className: 'empty', textContent: none }));
      return this.actions(null);
    }
    let section = null;
    this.rows.replaceChildren(...this.found.flatMap((s) => {
      const title = s.pinned ? 'Pinned' : 'Snippets';
      const heading = title === section ? [] : [el('h2', { textContent: title })];
      section = title;
      const row = el('div', { className: `row${s.enabled ? '' : ' off'}` },
        el('span', { className: 'title', textContent: s.name }), s.keyword && el('span', { className: 'accessory', textContent: s.keyword }));
      row.setAttribute('role', 'option');
      row.dataset.id = s.id;
      row.onclick = () => { this.selected = s.id; this.select(); };
      row.ondblclick = () => this.use(s, this.data.defaultAction);
      return [...heading, row];
    }));
    this.rows.setAttribute('role', 'listbox');
    this.root.replaceChildren(el('div', { className: 'split' }, this.rows, this.preview));
    this.select();
  },
  select() {
    const s = this.found.find((x) => x.id === this.selected);
    mark(this.rows, s.id);
    if (s === this.found[0]) this.rows.scrollTop = 0;
    const facts = [['Name', s.name], ['Keyword', s.keyword], ['Shortcut', s.shortcut?.join('+')], ['File', s.id],
      ['Characters', [...new Intl.Segmenter().segment(s.text)].length.toLocaleString()], ['Status', s.enabled ? null : 'Disabled']].filter(([, v]) => v);
    this.preview.replaceChildren(el('pre', { textContent: s.text }),
      el('dl', {}, el('dt', { className: 'heading', textContent: 'Information' }), ...facts.flatMap(([k, v]) => [el('dt', { textContent: k }), el('dd', { textContent: v })])));
    this.actions(s);
  },
  actions(s) {
    const { ctx } = this, other = this.data.defaultAction === 'paste' ? 'copy' : 'paste';
    const label = { paste: 'Paste Snippet', copy: 'Copy Snippet' };
    const create = { id: 'create', label: 'Create Snippet', keys: 'Ctrl+N', run: () => this.edit(null) };
    const folder = { id: 'folder', label: 'Open Snippets Folder', keys: 'Ctrl+Shift+O', run: () => this.folder() };
    ctx.actions(!s ? [create, folder] : [
      { id: 'use', label: label[this.data.defaultAction], keys: '', run: () => this.use(s, this.data.defaultAction) },
      { id: 'other', label: label[other], keys: 'Ctrl+Enter', run: () => this.use(s, other) },
      { id: 'edit', label: 'Edit Snippet', keys: 'Ctrl+E', run: () => this.edit(s.id) },
      create,
      { id: 'pin', label: s.pinned ? 'Unpin Snippet' : 'Pin Snippet', keys: 'Ctrl+.', run: () => this.change('snippets.pin', s) },
      folder,
      { id: 'delete', label: 'Move to Recycle Bin', keys: 'Ctrl+Shift+Delete', run: () => this.remove(s) },
    ]);
  },
  use(s, how) { return this.ctx.call('snippets.use', { id: s.id, how }).then((o) => follow(this.ctx, o), (e) => this.ctx.status(message(e), true)); },
  edit(id) { left = { text: this.text, selected: this.selected }; return this.ctx.call('snippets.edit', { id }).then(() => this.ctx.open('snippet-editor'), (e) => this.ctx.status(message(e), true)); },
  folder() { return this.ctx.call('snippets.folder').then(() => this.ctx.close(), (e) => this.ctx.status(message(e), true)); },
  async remove(s) {
    if (await ask(this.root, { title: `Delete “${s.name}”?`, message: `This moves ${s.id} from your snippets folder to the Recycle Bin.`, confirm: 'Delete' })) await this.change('snippets.delete', s);
  },
  change(method, s) { return this.ctx.call(method, { id: s.id }).then(() => this.load(), (e) => this.ctx.status(message(e), true)); },
  key(e) {
    if (!this.data?.enabled) return false;
    const to = step(e, this.found?.findIndex((s) => s.id === this.selected), this.found?.length);
    if (to === null) return false;
    e.preventDefault();
    this.selected = this.found[to].id;
    this.select();
    return true;
  },
};

// The snippet editor

const PLACEHOLDERS = [
  ['Text', ['{cursor}', '{clipboard}', '{selection}', '{uuid}']],
  ['Date & Time', ['{date}', '{time}', '{datetime}', '{day}']],
  ['Arguments', ['{argument name="Name"}']],
  ['Snippets', ['{snippet name="Name"}']],
];

const editor = {
  placeholder: '',
  async mount(root, ctx) {
    this.ctx = ctx;
    this.saving = false;
    const draft = this.draft = await ctx.call('snippets.draft') ?? {};
    const text = this.text = el('textarea', { value: draft.text ?? '', spellcheck: false });
    text.setAttribute('aria-label', 'Snippet template');
    const insert = el('select', { title: 'Insert a placeholder' }, el('option', { textContent: 'Insert placeholder', value: '' }));
    insert.setAttribute('aria-label', 'Insert placeholder');
    for (const [label, tokens] of PLACEHOLDERS) insert.append(el('optgroup', { label }, ...tokens.map((t) => el('option', { textContent: t, value: t }))));
    insert.onchange = () => {
      text.focus();
      text.setRangeText(insert.value, text.selectionStart, text.selectionEnd, 'end');
      insert.value = '';
    };
    const field = (label, value, placeholder) => {
      const input = el('input', { value: value ?? '', placeholder, spellcheck: false, autocomplete: 'off' });
      return [input, el('label', {}, el('span', { textContent: label }), input)];
    };
    const check = (label, detail, checked) => {
      const input = el('input', { type: 'checkbox', checked });
      return [input, el('label', { className: 'check' }, input, el('span', {}, label, el('small', { textContent: detail })))];
    };
    const [name, nameField] = field('Name', draft.name, 'Snippet name');
    const [keyword, keywordField] = field('Keyword', draft.keyword, 'Optional, for example !notes');
    const [enabled, enabledField] = check('Enabled', 'Disabled snippets cannot be expanded.', draft.enabled ?? true);
    const [confirm, confirmField] = check('Show confirmation', 'Confirm on screen after this snippet is inserted.', draft.showConfirmation ?? false);
    this.problem = el('p', { className: 'problem', hidden: true });
    this.problem.setAttribute('role', 'alert');
    this.values = () => ({
      name: name.value.trim(), text: text.value, keyword: keyword.value.trim() || null, enabled: enabled.checked,
      showConfirmation: confirm.checked, pinned: draft.pinned ?? false,
    });
    this.start = JSON.stringify(this.values());
    this.name = name;
    root.replaceChildren(el('div', { className: 'form editor' },
      el('div', { className: 'template' }, el('span', { textContent: 'Snippet' }), text, insert,
        el('small', { textContent: 'Use placeholders for the clipboard, current date, arguments and more.' })),
      el('div', { className: 'fields' }, nameField, keywordField, enabledField, confirmField, this.problem)));
    form(root, ctx, () => this.save());
    ctx.actions([{ id: 'save', label: 'Save Snippet', keys: 'Ctrl+Enter', run: () => this.save() }]);
    text.focus();
  },
  fail(text) { this.problem.textContent = text; this.problem.hidden = false; },
  async save() {
    if (this.saving) return;
    const snippet = this.values();
    if (!snippet.name) { this.fail('Give the snippet a name.'); return this.name.focus(); }
    this.saving = true;
    try {
      const { id } = await this.ctx.call('snippets.save', { snippet, id: this.draft.id ?? null, revision: this.draft.revision ?? null });
      if (this.draft.from === 'snippets' && left) left.selected = id;
      this.leave();
    } catch (e) { this.fail(message(e)); }
    this.saving = false;
  },
  /** Back to where the editor was opened from, with the search as it was. */
  leave() {
    if (this.draft.from !== 'snippets') { this.values = null; return this.ctx.back(); }
    returning = true;
    this.ctx.open('snippets');
  },
  /** Esc with unsaved changes asks once. */
  back(ctx) {
    if (!this.values || this.asked || JSON.stringify(this.values()) === this.start) {
      this.asked = false;
      if (this.draft?.from !== 'snippets') return false;
      this.leave();
      return true;
    }
    this.asked = true;
    ctx.status('Not saved yet. Esc again leaves without saving.', true);
    setTimeout(() => { this.asked = false; }, 4000);
    return true;
  },
  query() {},
  key() { return false; },
  unmount() { this.ctx?.searchVisible?.(true); this.values = null; },
};

// Snippet arguments

const args = {
  placeholder: '',
  async mount(root, ctx) {
    this.ctx = ctx;
    this.sent = false;
    const asked = await ctx.call('arguments.get');
    if (!asked) return ctx.back();
    const { name, arguments: wanted, copies } = asked;
    const inputs = wanted.map((a) => {
      const input = a.options.length
        ? el('select', {}, ...a.options.map((o) => el('option', { textContent: o, value: o })))
        : el('input', { placeholder: a.name, autocomplete: 'off', spellcheck: false });
      input.setAttribute('aria-label', a.name);
      return input;
    });
    const submit = () => {
      if (this.sent) return;
      this.sent = true;
      const values = Object.fromEntries(wanted.map((a, i) => [a.name, inputs[i].value]));
      ctx.call('arguments.submit', { values }).then((o) => follow(ctx, o), (e) => { this.sent = false; ctx.status(message(e), true); });
    };
    root.replaceChildren(el('div', { className: 'form arguments' }, el('h2', { textContent: name }),
      ...wanted.map((a, i) => el('label', {}, el('span', { textContent: a.name }), inputs[i]))));
    form(root, ctx, submit);
    ctx.actions([{ id: 'go', label: copies ? 'Copy Snippet' : 'Paste Snippet', keys: '', run: submit }]);
    root.addEventListener('keydown', (e) => { if (e.key === 'Enter' && e.target.matches('select')) { e.preventDefault(); submit(); } });
    inputs[0].focus();
  },
  query() {},
  key() { return false; },
  unmount() {
    this.ctx?.searchVisible?.(true);
    if (!this.sent) this.ctx?.call('arguments.cancel').catch(() => {});
  },
};

// Define Word

const define = {
  placeholder: 'Define a word...',
  mount(root, ctx) {
    this.ctx = ctx;
    this.root = root;
    this.asked = 0;
    this.items = [];
    ctx.call('define.start').then((term) => { if (term && this.root) ctx.setQuery(term); });
  },
  unmount() { this.root = null; clearTimeout(this.timer); },
  query(text) {
    clearTimeout(this.timer);
    const term = text.trim(), mine = ++this.asked;
    if (!term) return this.draw(null, '');
    this.timer = setTimeout(async () => {
      try {
        const found = await this.ctx.call('define', { term });
        if (this.root && mine === this.asked) this.draw(found, term);
      } catch (e) { this.ctx.status(message(e), true); }
    }, 60);
  },
  draw(found, term) {
    const { ctx } = this;
    this.items = [];
    const item = (node, actions) => {
      node.classList.add('item');
      node.setAttribute('role', 'option');
      this.items.push({ node, actions });
      node.onclick = () => this.select(this.items.findIndex((i) => i.node === node));
      return node;
    };
    const go = (word) => ({ id: `go:${word}`, label: `Look Up “${word}”`, keys: '', run: () => ctx.setQuery(word) });
    const copy = (id, label, text, keys) => ({ id, label, keys, run: () => ctx.call('copy', { text }).then(() => ctx.status('Copied'), (e) => ctx.status(message(e), true)) });
    let body;
    if (!found) body = [el('div', { className: 'empty', textContent: 'Type an English word' })];
    else if (!found.entries.length) {
      body = found.suggestions.length
        ? [el('h2', { textContent: `Nothing for “${term}”. Words that start with it` }), ...found.suggestions.map((w) => item(el('div', { className: 'row' }, el('span', { className: 'title', textContent: w })), [go(w)]))]
        : [el('div', { className: 'empty', textContent: `Nothing for “${term}”` })];
    } else {
      body = found.entries.flatMap((entry) => {
        const head = el('h3', {}, entry.word, entry.pronunciation && el('span', { textContent: entry.pronunciation }));
        let part = null, n = 0;
        return [head, ...entry.senses.flatMap((s) => {
          const heading = s.part === part ? [] : [el('h2', { textContent: s.part })];
          if (heading.length) { part = s.part; n = 0; }
          const words = (label, list) => (list.length ? el('p', { className: 'words' }, `${label} `, ...list.flatMap((w, i) => {
            const link = el('button', { textContent: w, tabIndex: -1, onclick: (e) => { e.stopPropagation(); ctx.setQuery(w); } });
            return i ? [', ', link] : [link];
          })) : null);
          const sense = el('div', { className: 'sense' }, el('span', { className: 'number', textContent: String(++n) }), el('div', {},
            el('p', { textContent: s.definition }), ...s.examples.map((x) => el('p', { className: 'example', textContent: `“${x}”` })),
            words('Similar:', s.synonyms), words('Opposite:', s.opposites)));
          return [...heading, item(sense, [
            copy('copy', 'Copy Definition', s.definition, ''),
            copy('word', 'Copy Word', entry.word, 'Ctrl+Shift+C'),
            ...[...s.synonyms, ...s.opposites].slice(0, 8).map(go),
          ])];
        })];
      });
      body.push(el('p', { className: 'source', textContent: 'Open English WordNet, CC BY 4.0' }));
    }
    const scroller = el('div', { className: 'define' }, ...body);
    if (this.items.length) scroller.setAttribute('role', 'listbox');
    this.root.replaceChildren(scroller);
    if (this.items.length) this.select(0); else ctx.actions([]);
  },
  select(i) {
    this.at = i;
    this.items.forEach(({ node }, n) => node.setAttribute('aria-selected', String(n === i)));
    if (i) this.items[i].node.scrollIntoView({ block: 'nearest' }); else this.root.firstChild.scrollTop = 0;
    this.ctx.actions(this.items[i].actions);
  },
  key(e) {
    const by = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (!by || e.ctrlKey || e.altKey || e.shiftKey) return false;
    e.preventDefault();
    const n = this.items.length;
    if (n) this.select(Math.max(0, Math.min(n - 1, this.at + by)));
    return true;
  },
};

export default { notes, snippets: list, 'snippet-editor': editor, arguments: args, define };
