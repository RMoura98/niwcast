// Finding, installing and managing extensions. Wording follows Tinycast's
// `Features/Extensions/Settings/ExtensionsSettingsView.swift` and `ExtensionStorePanel.swift` (AGPL-3.0, commit c5328552^).
import { preference } from './command.js';
import { el, picture } from './dom.js';
import { fields } from './fields.js';

const RISK = 'Installing downloads its source from GitHub and builds it on this PC with your package manager. Building runs code from the extension and its packages with your own rights. '
  + 'Once installed, it asks before it reaches the network, your files, the clipboard or other programs.';

class Page {
  constructor(root, ctx) {
    this.root = root;
    this.ctx = ctx;
    this.text = '';
    this.index = 0;
    this.offs = [ctx.on('job', (job) => this.job(job))];
    this.pictures = new Map();
    root.classList.add('library');
  }
  unmount() { this.closed = true; this.offs.forEach((off) => off?.()); }
  call = (method, args = {}) => this.ctx.call(method, args);
  report = (error) => { if (!this.closed) this.ctx.status(String(error), true); };

  job(job) {
    if (this.closed) return;
    this.working = job && !job.done ? job : null;
    if (job?.done) this.ctx.status(job.error ? `${job.title} wasn't installed. ${job.error}` : `${job.title} is installed.`, Boolean(job.error));
    this.problem = job?.error ? `${job.title} wasn't installed.\n${job.error}` : '';
    if (job?.done) this.reload();
    else this.progress();
  }
  progress() {
    this.root.querySelector(':scope > .toasts')?.remove();
    if (this.working) this.root.append(el('div', { class: 'toasts' }, el('div', { class: 'toast animated' }, el('i'), el('strong', { textContent: this.working.title }), el('span', { textContent: this.working.message }),
      el('button', { textContent: 'Cancel', onclick: () => this.call('cancelInstall') }))));
    else if (this.problem) this.root.append(el('div', { class: 'toasts' }, el('div', { class: 'toast failure' }, el('i'), el('span', { class: 'long', textContent: this.problem }), el('button', { textContent: '✕', title: 'Hide', onclick: () => { this.problem = ''; this.progress(); } }))));
  }

  /** What is off can't install or run, and turning it on is the person's own choice. */
  gate() {
    this.ctx.searchVisible(false);
    const on = () => this.call('enable', { on: true }).then(() => this.reload()).catch(this.report);
    this.root.replaceChildren(el('div', { class: 'message' }, el('strong', { textContent: 'Enable Extensions' }),
      el('p', { textContent: 'Extensions are programs written by other people. Each one runs with limited memory and time, and asks before it reaches the network, your files, the clipboard or other programs. If you allow one to run programs, it can do anything you can do on this PC.' }),
      el('button', { class: 'main', textContent: 'Enable Extensions', onclick: on })));
    this.ctx.actions([{ id: 'enable', label: 'Enable Extensions', keys: [], run: on }]);
  }

  rows(rows, empty) {
    this.shown = rows;
    this.ctx.searchVisible(true);
    this.index = Math.min(this.index, Math.max(rows.length - 1, 0));
    const list = el('div', { class: 'items', role: 'listbox' });
    let section;
    rows.forEach((row, i) => {
      if (row.section && row.section !== section) list.append(el('h2', { textContent: section = row.section }));
      list.append(el('div', { class: 'row', role: 'option', 'aria-selected': String(i === this.index), onclick: () => this.select(i), ondblclick: () => row.actions[0]?.run() },
        row.icon ?? picture(row.symbol ?? 'plug-16'), el('span', { class: 'title', textContent: row.title }), el('span', { class: 'subtitle', textContent: row.subtitle ?? '' }), row.note ? el('span', { class: 'tag', textContent: row.note }) : null));
    });
    if (!rows.length) list.append(el('div', { class: 'message' }, el('strong', { textContent: empty })));
    this.root.replaceChildren(list);
    this.progress();
    this.select(this.index);
  }
  select(i) {
    const rows = [...this.root.querySelectorAll('.row')];
    if (!rows.length) return this.ctx.actions([]);
    this.index = Math.min(Math.max(i, 0), rows.length - 1);
    rows.forEach((row, at) => row.setAttribute('aria-selected', at === this.index));
    rows[this.index].scrollIntoView({ block: 'nearest' });
    this.ctx.actions(this.shown[this.index].actions);
  }
  /** A question over the page. Going through with it takes a step to the other button. */
  ask({ title, message, primary, run }) {
    const close = () => { this.cover?.remove(); this.cover = null; this.ctx.actions(this.before); };
    const no = el('button', { textContent: 'Cancel', onclick: close });
    this.cover = el('div', { class: 'cover' }, el('div', { class: 'dialog', role: 'alertdialog' }, el('strong', { textContent: title }), el('p', { textContent: message }),
      el('div', { class: 'buttons' }, no, el('button', { class: 'main danger', textContent: primary, onclick: () => { close(); run(); } }))));
    this.root.append(this.cover);
    this.ctx.actions([]);
    no.focus();
  }

  key(event) {
    if (this.cover) {
      const buttons = [...this.cover.querySelectorAll('button')], at = buttons.indexOf(document.activeElement);
      if (['ArrowLeft', 'ArrowRight', 'Tab'].includes(event.key)) buttons[(at + 1) % 2].focus();
      else if (event.key === 'Enter') buttons[at]?.click();
      return true;
    }
    if (this.inside) {
      if (event.target?.closest?.('.form')) return false;
      const step = { ArrowDown: 60, ArrowUp: -60, PageDown: 300, PageUp: -300 }[event.key];
      if (step) this.root.querySelector('.sheet')?.scrollBy({ top: step });
      return Boolean(step);
    }
    const step = { ArrowDown: 1, ArrowUp: -1, PageDown: 8, PageUp: -8 }[event.key];
    if (!step || event.ctrlKey || event.altKey) return false;
    this.select(this.index + step);
    return true;
  }
  back() {
    if (this.cover) { this.cover.querySelector('button').click(); return true; }
    if (!this.inside) return false;
    this.inside = null;
    this.reload();
    return true;
  }
  sheet(...children) {
    this.ctx.searchVisible(false);
    const before = this.root.querySelector('.sheet')?.scrollTop ?? 0;
    const sheet = el('div', { class: 'sheet', tabIndex: -1 }, children);
    this.root.replaceChildren(sheet);
    sheet.scrollTop = before;
    this.progress();
  }
}

export class StorePage extends Page {
  constructor(root, ctx) { super(root, ctx); this.reload(); }

  query(text) {
    if (text === this.text) return;
    this.text = text;
    this.index = 0;
    if (!this.inside) this.reload();
  }

  icon(row) {
    const load = () => {
      if (!this.pictures.has(row.folder)) this.pictures.set(row.folder, this.call('storeIcon', { folder: row.folder }).catch(() => null));
      return this.pictures.get(row.folder);
    };
    return picture('store:icon', load, 'plug-16');
  }

  async reload() {
    const asked = this.text;
    try {
      const found = await this.call('search', { query: asked });
      if (this.closed || asked !== this.text) return;
      if (!found.enabled) return this.gate();
      this.working = found.job;
      if (this.inside) {
        const again = found.rows.find((r) => r.folder === this.inside.folder);
        return this.open(again ?? this.inside);
      }
      const rows = found.rows.map((r) => ({
        icon: this.icon(r), title: r.title, subtitle: r.description, note: r.works ? 'Works on this PC' : r.installed ? 'Installed' : '', section: asked ? 'Results' : `${found.total} extensions that say they support Windows`,
        actions: [{ id: 'open', label: 'Show Details', keys: [], run: () => this.open(r) }],
      }));
      const place = /[/]/.test(asked) ? await this.call('github', { value: asked }).catch(() => null) : null;
      if (this.closed || asked !== this.text) return;
      if (place) rows.unshift({ symbol: 'branch-16', title: 'Install from GitHub', subtitle: place, section: 'GitHub', actions: [{ id: 'github', label: 'Show Details', keys: [], run: () => this.open({ github: asked, title: place, description: 'This is not from the list of known extensions, so nobody has reviewed it for you.', commands: [] }) }] });
      this.rows(rows, `No extension matches “${asked}”.`);
    } catch (error) { this.report(error); }
  }

  open(r) {
    this.inside = r;
    const install = () => this.call('install', r.github ? { kind: 'github', value: r.github } : { kind: 'store', value: r.folder }).catch(this.report);
    const page = r.github ? null : `https://github.com/raycast/extensions/tree/main/extensions/${r.folder}`;
    const label = r.installed ? 'Reinstall' : 'Install';
    this.sheet(
      el('div', { class: 'head' }, r.github ? picture('branch-16') : this.icon(r), el('div', {}, el('h1', { textContent: r.title }), el('p', { textContent: [r.author && `by ${r.author}`, r.license && `${r.license} licence`].filter(Boolean).join(', ') })),
        el('button', { class: 'main', textContent: label, onclick: install })),
      el('p', { textContent: r.description }),
      r.commands.length ? el('p', { class: 'dim', textContent: `Commands: ${r.commands.join(', ')}` }) : null,
      el('p', { class: 'dim', textContent: r.works ? 'This extension has run on this PC.' : r.github ? '' : 'Its author says it supports Windows. Niwcast hasn\'t tested it.' }),
      el('p', { class: 'notice', textContent: RISK }));
    this.ctx.actions([{ id: 'install', label, keys: [], run: install }, ...(page ? [{ id: 'source', label: 'Show Source on GitHub', keys: ['Ctrl', 'O'], run: () => this.call('openLink', { url: page }).catch(this.report) }] : [])]);
  }
}

export class ManagePage extends Page {
  constructor(root, ctx) { super(root, ctx); this.reload(); }
  query(text) { if (text !== this.text) { this.text = text; this.index = 0; if (!this.inside) this.reload(); } }

  async reload() {
    try {
      if (this.inside) return await this.inside();
      const found = await this.call('installed');
      if (this.closed) return;
      if (!found.enabled) return this.gate();
      this.working = found.job;
      if (found.picked) {
        // Back from Windows' file window.
        const { keep, paths: [path] } = found.picked;
        if (keep?.folder) return this.folder(path ?? keep.value);
        if (keep?.name) {
          if (path) await this.call('setPreference', { name: keep.name, scope: keep.scope, key: keep.key, value: path });
          return this.details(keep.name);
        }
      }
      if (found.open) return this.details(found.open);
      const fits = (t) => t.toLowerCase().includes(this.text.trim().toLowerCase());
      const rows = found.rows.filter((r) => fits(r.title)).map((r) => ({
        icon: r.icon ? picture(r.icon, async (s) => s) : undefined, title: r.title, subtitle: r.author, note: !r.on ? 'Off' : this.updates?.has(r.name) ? 'Update available' : r.commands === 1 ? '1 command' : `${r.commands} commands`, section: 'Installed',
        actions: [{ id: 'open', label: 'Open', keys: [], run: () => this.details(r.name) }, ...(this.updates?.has(r.name) ? [{ id: 'update', label: 'Update', keys: ['Ctrl', 'U'], run: () => this.update(r.name) }] : [])],
      }));
      const more = [
        ['store-16', 'Search Extensions', 'Find new ones', () => this.ctx.open('store')],
        ['folder-16', 'Add from folder', 'A folder with package.json and built commands, or its source.', () => this.folder()],
        ['tray-16', 'Import from Raycast', 'Copies what Raycast has already built.', () => this.raycast()],
        ['arrow-clockwise-16', 'Check for updates', 'Asks GitHub about each installed extension', () => this.check()],
      ];
      this.rows([...rows, ...more.filter((m) => fits(m[1])).map(([symbol, title, subtitle, run]) => ({ symbol, title, subtitle, section: 'More', actions: [{ id: 'open', label: title, keys: [], run }] }))], 'Nothing installed yet.');
    } catch (error) { this.report(error); }
  }

  update(name) { this.call('install', { kind: 'update', value: name }).then(() => this.updates.delete(name)).catch(this.report); }
  async check() {
    this.ctx.status('Checking for updates…');
    try {
      const found = await this.call('updates');
      this.updates = new Set(found.map((f) => f.name));
      this.ctx.status(found.length ? `Updates available: ${found.length}` : 'Everything is up to date.');
      this.reload();
    } catch (error) { this.report(error); }
  }

  folder(value = '') {
    this.inside = async () => {
      const form = fields(), add = () => this.call('install', { kind: 'folder', value }).catch(this.report);
      form.update([{ key: 'folder', kind: 'Folder', pick: (folders) => this.call('pick', { view: 'manage', folders, keep: { folder: true, value } }).catch(this.report), props: { title: 'Folder', placeholder: 'C:\\…', value, info: 'Niwcast makes its own copy. A folder with source is built first, which runs code from the extension and its packages with your own rights.' }, changed: (v) => { value = v; } }]);
      this.sheet(el('h1', { textContent: 'Add from folder' }), form.root);
      form.focus();
      this.ctx.actions([{ id: 'add', label: 'Add', keys: [], run: add }]);
    };
    this.reload();
  }

  raycast() {
    this.inside = async () => {
      const found = await this.call('raycast');
      if (this.closed) return;
      this.sheet(el('h1', { textContent: 'Import from Raycast' }),
        found.length ? el('p', { class: 'dim', textContent: 'Copies what Raycast has already built. Raycast itself isn\'t changed.' }) : el('p', { textContent: 'No extensions from Raycast were found on this PC.' }),
        found.map((f) => el('div', { class: 'line' }, el('span', { textContent: f.title }), el('span', { class: 'dim', textContent: f.author }),
          el('button', { textContent: f.installed ? 'Replace' : 'Import', onclick: () => this.call('install', { kind: 'folder', value: f.folder }).catch(this.report) }))));
      this.ctx.actions([]);
    };
    this.reload();
  }

  details(name) {
    this.inside = async () => {
      let d;
      try { d = await this.call('details', { name }); } catch (error) { this.inside = null; this.report(error); return this.reload(); }
      if (this.closed) return;
      const save = (method, args) => this.call(method, { name, ...args }).then(() => this.ctx.status('Saved.')).catch(this.report);
      const timers = {};
      const form = (list) => {
        const f = fields();
        f.update(list.map((p) => ({ ...preference(p), apps: () => this.call('apps'), pick: (folders) => this.call('pick', { view: 'manage', folders, keep: { name, scope: p.scope, key: p.name } }).catch(this.report), changed: (value) => {
          clearTimeout(timers[`${p.scope}/${p.name}`]);
          timers[`${p.scope}/${p.name}`] = setTimeout(() => save('setPreference', { scope: p.scope, key: p.name, value }), 400);
        } })));
        return f.root;
      };
      const toggle = (label, checked, set) => el('label', { class: 'check' }, el('input', { type: 'checkbox', checked, onchange: (e) => set(e.target.checked) }), el('span', { textContent: label }));
      const every = (s) => (s % 86400 === 0 ? `${s / 86400} d` : s % 3600 === 0 ? `${s / 3600} h` : `${Math.round(s / 60)} min`);
      // Tinycast's words, from Features/Extensions/Settings/ExtensionPageView.swift.
      const remove = () => this.ask({
        title: `Uninstall ${d.title}?`, primary: 'Uninstall', message: 'The extension and its data move to the Recycle Bin. Its passwords and sign-ins are deleted.',
        run: () => this.call('uninstall', { name }).then(() => { this.inside = null; this.ctx.status(`${d.title} is removed.`); this.reload(); }).catch(this.report),
      });
      this.sheet(
        el('div', { class: 'head' }, picture(d.icon, async (s) => s, 'plug-16'), el('div', {}, el('h1', { textContent: d.title }), el('p', { textContent: [d.author && `by ${d.author}`, d.license && `${d.license} licence`].filter(Boolean).join(', ') })),
          el('button', { class: 'remove', textContent: 'Uninstall', onclick: remove })),
        toggle('Enabled', d.on, (on) => save('setExtension', { on })),
        el('p', { textContent: d.description }), d.version ? el('p', { class: 'dim', textContent: `Version ${d.version}` }) : null, d.source ? el('p', { class: 'dim', textContent: `From ${d.source}` }) : null,
        el('h2', { textContent: 'Permissions' }),
        d.permissions.map((p) => {
          const select = el('select', { onchange: () => save('setPermission', { id: p.id, choice: select.value }), 'aria-label': p.title }, [['ask', 'Ask'], ['allow', 'Allow'], ['deny', 'Don\'t allow']].map(([value, title]) => el('option', { value, textContent: title })));
          select.value = p.choice;
          return el('div', { class: 'line' }, el('span', {}, p.title, el('small', { textContent: p.explanation })), select);
        }),
        d.preferences.length ? [el('h2', { textContent: 'Preferences' }), form(d.preferences)] : null,
        el('h2', { textContent: 'Commands' }),
        d.commands.map((c) => el('div', { class: 'block' }, el('strong', { textContent: c.title }), c.description ? el('small', { textContent: c.description }) : null,
          toggle('Show in launcher', c.shown, (on) => save('setCommand', { command: c.name, shown: on })),
          c.mode === 'menu-bar' ? toggle('Show by the clock', c.inTray, (on) => save('setCommand', { command: c.name, tray: on })) : null,
          c.interval ? toggle(`Background refresh, every ${every(c.interval)}`, c.refresh?.on === true, (on) => save('setCommand', { command: c.name, refresh: on })) : null,
          c.refresh?.error ? el('small', { class: 'problem', textContent: `Last error: ${c.refresh.error}` }) : null,
          c.preferences.length ? form(c.preferences) : null)));
      this.ctx.actions(this.before = [
        ...(d.fromGitHub ? [{ id: 'update', label: 'Reinstall', keys: [], run: () => this.call('install', { kind: 'update', value: name }).catch(this.report) }] : []),
        { id: 'folder', label: 'Show in Explorer', keys: [], run: () => this.call('showFolder', { name }).catch(this.report) },
        { id: 'remove', label: 'Uninstall', keys: ['Ctrl', 'Delete'], run: remove },
      ]);
      if (this.root.querySelector('.sheet').scrollTop === 0) this.root.querySelector('.sheet').focus();
    };
    this.reload();
  }
}
