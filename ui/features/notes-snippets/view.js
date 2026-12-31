// Search Snippets, the snippet editor and the dictionary.
// Layout follows Tinycast (AGPL-3.0): Snippets/UI/{SnippetsScreen,SnippetEditorView}.swift and Dictionary/UI.

import { ask } from './ask.js';
import { glyph } from './glyphs.js';

const el = (tag, props = {}, ...children) => {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children.filter((c) => c != null));
  return node;
};
const message = (e) => tr(String(e?.message ?? e));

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
      const fields = [...root.querySelectorAll('input, textarea, button, [tabindex]')].filter((f) => f.tabIndex >= 0 && !f.disabled);
      e.preventDefault();
      fields[(fields.indexOf(document.activeElement) + (e.shiftKey ? fields.length - 1 : 1)) % fields.length]?.focus();
    }
  };
}

/** What the panel does after a snippet was used. */
function follow(ctx, outcome) {
  if (outcome?.kind === 'close') ctx.close();
  else if (outcome?.kind === 'status') ctx.status(outcome.value);
}

const step = (e, at, n) => {
  const by = { ArrowDown: 1, ArrowUp: -1, PageDown: 8, PageUp: -8 }[e.key];
  if (!by || !n || e.ctrlKey || e.altKey || e.shiftKey) return null;
  return Math.max(0, Math.min(n - 1, at + by));
};
const mark = (rows, id) => {
  for (const row of rows.querySelectorAll('.row')) {
    const on = row.dataset.id === id;
    row.setAttribute('aria-selected', String(on));
    if (on) row.scrollIntoView({ block: 'nearest' });
  }
};

// Search Snippets

/** What the list was showing when the snippet editor opened from it. */
let left = null, returning = false;

const list = {
  placeholder: tr('Search snippets...'),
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
        el('p', { textContent: tr('Snippets are off') }),
        el('p', { textContent: tr('They insert text you use often, from here or when you type a keyword such as !mail. To notice keywords, Niwcast watches what you type. It keeps only the last few characters, in memory, and never saves or sends them. It stays off in password fields that Windows reports.') })));
      return ctx.actions([
        { id: 'on', label: tr('Turn On Snippets'), keys: '', run: () => ctx.call('snippets.enable').then(() => this.load(), (e) => ctx.status(message(e), true)) },
        { id: 'folder', label: tr('Open Snippets Folder'), keys: 'Ctrl+Shift+O', run: () => this.folder() },
      ]);
    }
    if (!this.found.length) {
      const none = this.data.snippets.length ? tr('No matching snippets') : tr('No snippets yet');
      this.root.replaceChildren(el('div', { className: 'empty', textContent: none }));
      return this.actions(null);
    }
    let section = null;
    this.rows.replaceChildren(...this.found.flatMap((s) => {
      const title = s.pinned ? tr('Pinned') : tr('Snippets');
      const heading = title === section ? [] : [el('h2', { textContent: title })];
      section = title;
      const row = el('div', { className: `row${s.enabled ? '' : ' off'}` },
        el('span', { className: 'icon' }, glyph('braces')), el('span', { className: 'title', textContent: s.name }),
        s.keyword && el('span', { className: 'accessory', textContent: s.keyword }),
        s.shortcut && el('span', { className: 'caps' }, ...s.shortcut.map((k) => el('kbd', { textContent: k }))));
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
    const facts = [[tr('Name'), s.name], [tr('Keyword'), s.keyword], [tr('Shortcut'), s.shortcut?.join('+')], [tr('File'), s.id],
      [tr('Characters'), [...new Intl.Segmenter().segment(s.text)].length.toLocaleString(niwcast.language.locale)], [tr('Status'), s.enabled ? null : tr('Disabled')]].filter(([, v]) => v);
    this.preview.replaceChildren(el('pre', { textContent: s.text }),
      el('dl', {}, el('h2', { textContent: tr('Information') }), ...facts.map(([k, v]) => el('div', {}, el('dt', { textContent: k }), el('dd', { textContent: v, title: v })))));
    this.actions(s);
  },
  actions(s) {
    const { ctx } = this, other = this.data.defaultAction === 'paste' ? 'copy' : 'paste';
    const label = { paste: tr('Paste Snippet'), copy: tr('Copy Snippet') };
    const create = { id: 'create', label: tr('Create Snippet'), keys: 'Ctrl+N', run: () => this.edit(null) };
    const folder = { id: 'folder', label: tr('Open Snippets Folder'), keys: 'Ctrl+Shift+O', run: () => this.folder() };
    ctx.actions(!s ? [create, folder] : [
      { id: 'use', label: label[this.data.defaultAction], keys: '', run: () => this.use(s, this.data.defaultAction) },
      { id: 'other', label: label[other], keys: 'Ctrl+Enter', run: () => this.use(s, other) },
      { id: 'edit', label: tr('Edit Snippet'), keys: 'Ctrl+E', run: () => this.edit(s.id) },
      create,
      { id: 'pin', label: s.pinned ? tr('Unpin Snippet') : tr('Pin Snippet'), keys: 'Ctrl+.', run: () => this.change('snippets.pin', s) },
      { id: 'reveal', label: tr('Show in Explorer'), keys: 'Ctrl+F', run: () => this.ctx.call('snippets.reveal', { id: s.id }).then(() => ctx.close(), (e) => ctx.status(message(e), true)) },
      { id: 'delete', label: tr('Move to Recycle Bin'), keys: 'Ctrl+Shift+Delete', run: () => this.remove(s) },
    ]);
  },
  use(s, how) { return this.ctx.call('snippets.use', { id: s.id, how }).then((o) => follow(this.ctx, o), (e) => this.ctx.status(message(e), true)); },
  edit(id) { left = { text: this.text, selected: this.selected }; return this.ctx.call('snippets.edit', { id }).then(() => this.ctx.open('snippet-editor'), (e) => this.ctx.status(message(e), true)); },
  folder() { return this.ctx.call('snippets.folder').then(() => this.ctx.close(), (e) => this.ctx.status(message(e), true)); },
  async remove(s) {
    if (await ask(this.root, { title: tr`Delete “${s.name}”?`, message: tr`This moves ${s.id} from your snippets folder to the Recycle Bin.`, confirm: tr('Delete') })) await this.change('snippets.delete', s);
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
  [tr('Text'), ['{cursor}', '{clipboard}', '{selection}', '{uuid}']],
  [tr('Date & Time'), ['{date}', '{time}', '{datetime}', '{day}']],
  [tr('Arguments'), ['{argument name="Name"}']],
  [tr('Snippets'), ['{snippet name="Name"}']],
];

const editor = {
  placeholder: '',
  async mount(root, ctx) {
    Object.assign(this, { ctx, saving: false, draft: null, menu: null });
    const draft = this.draft = await ctx.call('snippets.draft') ?? {};
    const text = this.text = el('textarea', { value: draft.text ?? '', spellcheck: false });
    text.setAttribute('aria-label', tr('Snippet template'));
    // Tab goes to the next field, so Ctrl+Tab types one, as in Windows' own dialogs.
    text.onkeydown = (e) => {
      if (e.key !== 'Tab' || !e.ctrlKey || e.shiftKey || e.altKey) return;
      e.preventDefault();
      e.stopPropagation();
      this.put('\t');
    };
    const insert = this.insert = el('button', { type: 'button', className: 'insert', textContent: tr('Insert placeholder') });
    insert.append(glyph('chevron'));
    insert.setAttribute('aria-haspopup', 'menu');
    insert.setAttribute('aria-expanded', 'false');
    insert.onclick = () => (this.menu ? this.closeMenu() : this.openMenu());
    const field = (label, value, placeholder) => {
      const input = el('input', { value: value ?? '', placeholder, spellcheck: false, autocomplete: 'off' });
      return [input, el('label', {}, el('span', { textContent: label }), input)];
    };
    const check = (label, detail, checked) => {
      const input = el('input', { type: 'checkbox', checked });
      return [input, el('label', { className: 'check' }, input, el('span', {}, label, el('small', { textContent: detail })))];
    };
    const [name, nameField] = field(tr('Name'), draft.name, tr('Snippet name'));
    const [keyword, keywordField] = field(tr('Keyword'), draft.keyword, tr('Optional, for example !notes'));
    const [enabled, enabledField] = check(tr('Enabled'), tr('Disabled snippets cannot be expanded.'), draft.enabled ?? true);
    const [confirm, confirmField] = check(tr('Show confirmation'), tr('Confirm on screen after this snippet is inserted.'), draft.showConfirmation ?? false);
    this.problem = el('p', { className: 'problem', hidden: true });
    this.problem.setAttribute('role', 'alert');
    this.values = () => ({
      name: name.value.trim(), text: text.value, keyword: keyword.value.trim() || null, enabled: enabled.checked,
      showConfirmation: confirm.checked, pinned: draft.pinned ?? false,
    });
    this.start = JSON.stringify(this.values());
    this.name = name;
    root.replaceChildren(el('div', { className: 'form editor' },
      el('div', { className: 'template' }, el('span', { textContent: tr('Snippet') }), text, el('div', { className: 'placeholders' }, insert),
        el('small', { textContent: tr('Use placeholders for the clipboard, current date, arguments and more. Ctrl+Tab types a tab.') })),
      el('div', { className: 'fields' }, nameField, keywordField, enabledField, confirmField, this.problem)));
    form(root, ctx, () => this.save());
    ctx.actions([{ id: 'save', label: tr('Save Snippet'), keys: 'Ctrl+Enter', run: () => this.save() }]);
    text.focus();
  },
  /** Types into the template. This way Ctrl+Z takes it out again. */
  put(token) {
    const { text } = this;
    text.focus();
    if (!document.execCommand('insertText', false, token)) text.setRangeText(token, text.selectionStart, text.selectionEnd, 'end');
  },
  openMenu() {
    const { insert } = this;
    const search = el('input', { placeholder: tr('Search placeholders…'), spellcheck: false, autocomplete: 'off' });
    search.setAttribute('aria-label', tr('Search placeholders'));
    const items = el('div', {});
    items.setAttribute('role', 'menu');
    let all = [], at = 0;
    const pick = (i) => {
      at = i;
      all.forEach((b, n) => b.setAttribute('aria-selected', String(n === i)));
      all[i]?.scrollIntoView({ block: 'nearest' });
    };
    const fill = () => {
      const wanted = search.value.trim().toLowerCase();
      all = [];
      items.replaceChildren(...PLACEHOLDERS.flatMap(([label, tokens]) => {
        const found = tokens.filter((t) => t.toLowerCase().includes(wanted) || label.toLowerCase().includes(wanted));
        const buttons = found.map((t) => {
          const n = all.length;
          const b = el('button', { type: 'button', tabIndex: -1, textContent: t, onclick: () => { this.closeMenu(); this.put(t); }, onmousemove: () => { if (at !== n) pick(n); } });
          b.setAttribute('role', 'menuitem');
          all.push(b);
          return b;
        });
        return found.length ? [el('h2', { textContent: label }), ...buttons] : [];
      }));
      if (!all.length) items.append(el('h2', { textContent: tr('No placeholders found') }));
      pick(0);
    };
    this.menu = el('div', { className: 'popover' }, search, items);
    search.oninput = fill;
    this.menu.onkeydown = (e) => {
      if (e.isComposing || e.key === 'Escape') return;
      const by = { ArrowDown: 1, ArrowUp: -1 }[e.key];
      if (!by && !['Tab', 'Enter'].includes(e.key)) return;
      e.preventDefault();
      e.stopPropagation();
      if (by) { if (all.length) pick(Math.max(0, Math.min(all.length - 1, at + by))); }
      else if (e.key === 'Tab') { this.closeMenu(); insert.focus(); }
      else if (!e.repeat) all[at]?.click();
    };
    // Focus that goes elsewhere closes it.
    this.menu.addEventListener('focusout', (e) => { if (e.relatedTarget !== insert && !this.menu?.contains(e.relatedTarget)) this.closeMenu(); });
    insert.after(this.menu);
    insert.setAttribute('aria-expanded', 'true');
    fill();
    search.focus();
  },
  closeMenu() {
    const { menu } = this;
    this.menu = null; // First, since taking it out moves the focus.
    menu?.remove();
    this.insert?.setAttribute('aria-expanded', 'false');
  },
  fail(text) { this.problem.textContent = text; this.problem.hidden = false; },
  async save() {
    if (this.saving) return;
    const snippet = this.values();
    if (!snippet.name) { this.fail(tr('Give the snippet a name.')); return this.name.focus(); }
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
  /** Esc closes the menu, or asks once about unsaved changes. */
  back(ctx) {
    if (this.menu) { this.closeMenu(); this.insert.focus(); return true; }
    if (!this.values || this.asked || JSON.stringify(this.values()) === this.start) {
      this.asked = false;
      if (!this.draft) return false;
      this.leave();
      return true;
    }
    this.asked = true;
    ctx.status(tr('Not saved yet. Esc again leaves without saving.'), true);
    setTimeout(() => { this.asked = false; }, 4000);
    return true;
  },
  query() {},
  key() { return false; },
  unmount() { this.closeMenu(); this.ctx?.searchVisible?.(true); this.values = null; },
};

// Define Word

const SCOPES = [['dictionary', tr('Dictionary'), 'text'], ['thesaurus', tr('Thesaurus'), 'letters']];
const related = (s) => s.synonyms.length + s.opposites.length > 0;

/** An entry as text, the way the page shows it. */
function written(entry, thesaurus) {
  let part = null, n = 0;
  return [[entry.word, entry.pronunciation].filter(Boolean).join('  '), ...entry.senses.flatMap((s) => {
    const heading = s.part === part ? [] : ['', tr(s.part)];
    if (heading.length) { part = s.part; n = 0; }
    return [...heading, `${++n}. ${s.definition}`, ...(thesaurus ? [] : s.examples.map((x) => `   “${x}”`)),
      ...[[tr('Similar'), s.synonyms], [tr('Opposite'), s.opposites]].filter(([, list]) => list.length).map(([label, list]) => `   ${label}: ${list.join(', ')}`)];
  })].join('\n');
}

const define = {
  placeholder: tr('Define a word...'),
  mount(root, ctx) {
    this.ctx = ctx;
    this.root = root;
    this.asked = 0;
    this.items = [];
    this.scope = 'dictionary';
    this.last = [null, ''];
    ctx.filter?.(SCOPES, this.scope, (id) => { this.scope = id; this.draw(...this.last); });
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
    const { ctx } = this, thesaurus = this.scope === 'thesaurus';
    this.last = [found, term];
    // What a thesaurus shows is the senses that have other words.
    const entries = (found?.entries ?? []).map((e) => (thesaurus ? { ...e, senses: e.senses.filter(related) } : e)).filter((e) => e.senses.length);
    this.items = [];
    const item = (node, actions) => {
      node.classList.add('item');
      node.setAttribute('role', 'option');
      this.items.push({ node, actions });
      node.onclick = () => this.select(this.items.findIndex((i) => i.node === node));
      return node;
    };
    const go = (word) => ({ id: `go:${word}`, label: tr`Look Up “${word}”`, keys: '', run: () => ctx.setQuery(word) });
    const copy = (id, label, text, keys) => ({ id, label, keys, run: () => ctx.call('copy', { text }).then(() => ctx.close(), (e) => ctx.status(message(e), true)) });
    let body;
    if (!found) body = [el('div', { className: 'empty', textContent: tr('Type an English word') })];
    else if (!found.entries.length) {
      body = found.suggestions.length
        ? [el('h2', { textContent: tr`Nothing for “${term}”. Words that start with it` }), ...found.suggestions.map((w) => item(el('div', { className: 'row' }, el('span', { className: 'title', textContent: w })), [go(w)]))]
        : [el('div', { className: 'empty', textContent: tr`Nothing for “${term}”` })];
    } else if (!entries.length) {
      body = [el('div', { className: 'empty', textContent: tr`No other words for “${term}”` })];
    } else {
      body = entries.flatMap((entry) => {
        const head = el('h3', {}, entry.word, entry.pronunciation && el('span', { textContent: entry.pronunciation }));
        let part = null, n = 0;
        return [head, ...entry.senses.flatMap((s) => {
          const heading = s.part === part ? [] : [el('h2', { textContent: tr(s.part) })];
          if (heading.length) { part = s.part; n = 0; }
          const words = (label, list) => (list.length ? el('p', { className: 'words' }, `${label} `, ...list.flatMap((w, i) => {
            const link = el('button', { textContent: w, tabIndex: -1, onclick: (e) => { e.stopPropagation(); ctx.setQuery(w); } });
            return i ? [', ', link] : [link];
          })) : null);
          const sense = el('div', { className: 'sense' }, el('span', { className: 'number', textContent: String(++n) }), el('div', {},
            el('p', { className: thesaurus ? 'meaning' : '', textContent: s.definition }), ...(thesaurus ? [] : s.examples).map((x) => el('p', { className: 'example', textContent: `“${x}”` })),
            words(tr('Similar:'), s.synonyms), words(tr('Opposite:'), s.opposites)));
          return [...heading, item(sense, [
            copy('copy', thesaurus ? tr('Copy Entry') : tr('Copy Definition'), written(entry, thesaurus), ''),
            copy('sense', tr('Copy This Sense'), s.definition, 'Ctrl+Enter'),
            copy('word', tr('Copy Word'), entry.word, 'Ctrl+Shift+C'),
            ...[...s.synonyms, ...s.opposites].slice(0, 8).map(go),
          ])];
        })];
      });
      body.push(el('p', { className: 'source', textContent: tr('Open English WordNet, CC BY 4.0') }));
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

// What a link offers to add. It adds nothing by itself, and going elsewhere is a no.

const offered = {
  placeholder: '',
  async mount(root, ctx) {
    ctx.searchVisible(false);
    try {
      const names = await ctx.call('snippets.offered');
      if (!root.isConnected) return;
      if (!names.length) return ctx.back();
      const yes = await ask(root, {
        title: names.length === 1 ? tr('Add 1 snippet from a link?') : tr`Add ${names.length} snippets from a link?`,
        message: new Intl.ListFormat(niwcast.language.locale).format(names), confirm: tr('Add'), danger: false,
      });
      await ctx.call('snippets.offered.answer', { yes });
      if (yes) ctx.close(); else if (root.isConnected) ctx.back();
    } catch (e) { ctx.status(message(e), true); }
  },
  query() {},
  key() { return false; },
  unmount() {},
};

export default { snippets: list, 'snippet-editor': editor, define, import: offered };
