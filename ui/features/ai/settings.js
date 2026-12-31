// AI Settings: providers, installed apps, MCP servers, chat presets and quick actions.
// The plain switches and choices are on the app's settings page; these need lists and forms of their own.
// Layout follows Tinycast (AGPL-3.0): Features/AI/Settings/{AIProvidersPanel,AIConnectionEditorPanel,InstalledAIEditorPanel,ChatPresetEditorPanel}.swift,
// Features/MCP/Settings/{MCPSettingsSection,MCPServerEditorPanel}.swift, Features/QuickActions/Settings/QuickActionsSettingsView.swift
import { el, message, pick, sure } from './dom.js';

const TABS = [['providers', tr('Providers')], ['servers', tr('MCP Servers')], ['presets', tr('Chat Presets')], ['actions', tr('Quick Actions')]];
const TRUST = [['ask', tr('Ask Each Chat')], ['always', tr('Always Allow')], ['never', tr('Never Allow')]];

const field = (label, control, help) => el('label', { className: 'field' }, el('span', {}, label), control, help && el('small', {}, help));
const input = (value = '', props = {}) => el('input', { value, spellcheck: false, autocomplete: 'off', ...props });
const secret = (saved, props = {}) => input('', { type: 'password', placeholder: saved ? tr('Saved. Type to replace it.') : '', ...props });
const area = (value = '', props = {}) => el('textarea', { value, rows: 5, ...props });
const select = (options, value) => {
  const s = el('select', {}, ...options.map(([v, l]) => el('option', { value: v }, l)));
  s.value = options.some(([v]) => v === value) ? value : options[0]?.[0] ?? '';
  return s;
};
const check = (label, checked, onchange, props = {}) => {
  const box = el('input', { type: 'checkbox', checked, onchange: () => onchange?.(box.checked), ...props });
  const all = el('label', { className: 'check' }, box, el('span', {}, label));
  all.box = box;
  return all;
};
/** Tinycast's icon choices, as far as the app has a drawing for them. Nothing chosen is the usual one. */
const ICONS = ['wand', 'letters', 'text', 'summary', 'translate', 'edit', 'types', 'chat', 'emoji', 'bulb', 'star', 'check', 'globe', 'code', 'chart', 'flag', 'document', 'search', 'camera', 'image', 'link', 'at', 'hash', 'money', 'food', 'plane', 'paw', 'game', 'key', 'shield', 'clock', 'calendar', 'puzzle', 'moon'];
const TITLES = { letters: tr('Letters'), summary: tr('Summary'), edit: tr('Pencil'), types: tr('List'), emoji: tr('Face'), bulb: tr('Light Bulb'), at: tr('At Sign'), hash: tr('Number Sign'), paw: tr('Paw'), plane: tr('Paper Plane') };
const iconName = (id) => TITLES[id] ?? tr(id[0].toUpperCase() + id.slice(1));
const models = (n) => (n === 1 ? tr('1 model') : tr`${n} models`);
const button = (label, onclick, className = '') => el('button', { type: 'button', className, onclick }, label);

/** Name and value pairs. A value that is stored already shows as saved, and stays unless something is typed. */
function pairs(names, namePlaceholder, add) {
  const box = el('div', { className: 'pairs' });
  const row = (name, saved) => {
    const n = input(name, { placeholder: namePlaceholder, readOnly: saved });
    const v = secret(saved, saved ? {} : { placeholder: tr('Value') });
    const r = el('div', { className: 'pair' }, n, v, button(tr('Remove'), () => { const next = r.nextElementSibling; r.remove(); next?.querySelector('input')?.focus(); }));
    r.read = () => [n.value, saved && !v.value ? null : v.value];
    return r;
  };
  names.forEach((n) => box.append(row(n, true)));
  const more = button(add, () => { const r = row('', false); more.before(r); r.querySelector('input').focus(); });
  box.append(more);
  box.read = () => [...box.querySelectorAll('.pair')].map((r) => r.read());
  return box;
}

export const settings = {
  placeholder: tr('AI Settings'),
  mount(root, ctx) {
    this.ctx = ctx;
    this.root = root;
    this.tab ??= 'providers';
    this.editor = null;
    ctx.searchVisible?.(false);
    this.nav = el('nav', {}, ...TABS.map(([id, label]) => button(label, () => { this.tab = id; this.editor = null; this.draw(); }, 'tab')));
    this.main = el('div', { className: 'main-side' });
    root.append(el('div', { className: 'setup' }, this.nav, this.main));
    // The page has fields of its own, so its keys stay out of the search field. Esc, Ctrl+K and Ctrl+, reach the app.
    root.onmousedown = (e) => e.stopPropagation();
    root.onkeydown = (e) => this.press(e);
    ctx.on('setup', () => this.load());
    ctx.on('mcp', () => this.load());
    ctx.on('prefs', () => this.load());
    this.load(true);
  },
  unmount() { this.root = null; },
  back() {
    if (!this.editor) return false;
    this.close();
    return true;
  },
  key() { return false; },
  press(e) {
    if (e.key === 'Escape' || (e.ctrlKey && [',', 'k', 'K'].includes(e.key))) return;
    e.stopPropagation();
    if (e.isComposing) return;
    if ((/^F\d+$/.test(e.key) && !e.altKey) || (e.ctrlKey && 'rpfgjuosn'.includes(e.key.toLowerCase()))) e.preventDefault();
    const enter = e.key === 'Enter' && (e.ctrlKey || e.target.matches('input:not([type=checkbox])'));
    if (this.editor && (enter || (e.ctrlKey && e.key.toLowerCase() === 's'))) { e.preventDefault(); if (!e.repeat) this.editor.save(); }
    const stops = [...this.root.querySelectorAll('input, textarea, select, button, summary')].filter((f) => !f.disabled && f.offsetParent);
    const at = stops.indexOf(document.activeElement);
    if (e.key === 'Tab' && stops.length) {
      e.preventDefault();
      stops[(at + (e.shiftKey ? stops.length - 1 : 1) + stops.length) % stops.length].focus();
    } else if (/^Arrow(Up|Down)$/.test(e.key) && e.target.matches('button')) {
      e.preventDefault();
      stops[at + (e.key === 'ArrowDown' ? 1 : -1)]?.focus();
    }
  },

  async load(first) {
    let data;
    try { data = await this.ctx.call('setup', { first: Boolean(first) }); } catch (e) { this.ctx.status(message(e), true); return; }
    if (!this.root) return;
    this.data = data;
    if (data.goto) { this.go(data.goto); return; }
    // What someone is typing stays.
    if (!this.editor) this.draw(first);
    else this.editor.refresh?.();
  },
  /** Where a command such as Create Quick Action leads: a tab, and what to open on it. */
  go(where) {
    const [tab, item] = where.split('/');
    this.tab = tab;
    this.editor = null;
    this.draw(true);
    if (tab === 'presets' && item === 'new') this.preset();
    if (tab !== 'actions' || !item) return;
    if (item === 'new') { this.action(); return; }
    const mine = this.data.actions.find((a) => `custom-${a.id}` === item);
    const builtIn = this.data.builtIn.find((a) => a.id === item);
    if (mine) this.action(mine); else if (builtIn) this.builtIn(builtIn);
  },
  async run(work, done) {
    try {
      const out = await work();
      if (done) this.ctx.status(typeof done === 'function' ? done(out) : done);
      return { out };
    } catch (e) { this.ctx.status(message(e), true); return null; }
  },
  call(method, args) { return this.ctx.call(method, args); },

  draw(first) {
    const kept = this.main.contains(document.activeElement) || this.nav.contains(document.activeElement) ? document.activeElement?.dataset?.focus ?? document.activeElement?.textContent : null;
    [...this.nav.children].forEach((b, i) => b.setAttribute('aria-current', TABS[i][0] === this.tab));
    const top = this.main.scrollTop;
    this.main.replaceChildren(...(this.editor ? [this.editor.node] : this[this.tab]()));
    this.main.scrollTop = top;
    this.ctx.actions(this.editor
      ? [{ id: 'save', label: tr('Save'), keys: [], run: () => this.editor?.save() }, { id: 'cancel', label: tr('Cancel'), keys: [], run: () => this.close() }]
      : [{ id: 'quick', label: tr('Open Quick AI'), keys: [], run: () => this.ctx.open('quick') }, { id: 'usage', label: tr('Plan Usage'), keys: [], run: () => this.ctx.open('usage') }]);
    const again = kept && [...this.root.querySelectorAll('button, input')].find((b) => (b.dataset.focus ?? b.textContent) === kept);
    if (this.editor) this.editor.node.querySelector('input, textarea, select')?.focus();
    else if (again) again.focus();
    else if (first || !this.root.contains(document.activeElement)) this.nav.querySelector('[aria-current=true]').focus();
  },
  edit(title, node, save, extra = {}) {
    this.editor = { save, node: el('div', { className: 'editor' }, el('h2', {}, title), node, el('div', { className: 'buttons' }, extra.remove, el('span', { className: 'gap' }), button(tr('Cancel'), () => this.close()), button(tr('Save'), () => this.editor?.save(), 'main'))), refresh: extra.refresh };
    this.main.scrollTop = 0;
    this.draw();
  },
  close() { this.editor = null; this.draw(); this.nav.querySelector('[aria-current=true]').focus(); },
  /** Saves, and goes back to the list only if that worked. */
  async store(method, args) {
    if (this.saving) return;
    this.saving = true;
    const saved = await this.run(() => this.call(method, args), tr('Saved'));
    this.saving = false;
    if (saved && this.root) { this.editor = null; await this.load(); this.nav.querySelector('[aria-current=true]')?.focus(); }
  },
  row(title, note, onclick, extra, icon) {
    const b = button('', onclick, 'item');
    if (icon) b.append(this.ctx.icon(icon));
    b.append(el('span', { className: 'name' }, title), el('span', { className: 'note' }, note ?? ''));
    b.dataset.focus = title;
    return el('div', { className: 'line' }, b, extra);
  },
  toggle(key, label, help) {
    const c = check(label, this.data.prefs[key], (value) => this.run(() => this.call('setPref', { key, value })));
    c.box.dataset.focus = key;
    return el('div', { className: 'switch' }, c, el('small', {}, help));
  },
  /** `usual` is the icon it has until one is chosen. */
  iconChoice(value, usual) {
    let now = value;
    const b = button('', () => pick(this.root, { title: tr('Icon'), items: [{ id: '', title: tr('Automatic'), icon: usual, checked: !now }, ...ICONS.map((id) => ({ id, title: iconName(id), icon: id, checked: id === now }))],
      icon: this.ctx.icon, onPick: (i) => { now = i.id; draw(); } }), 'icon-choice');
    const draw = () => b.replaceChildren(this.ctx.icon(now || usual), now ? iconName(now) : tr('Automatic'));
    draw();
    return { node: el('div', { className: 'field' }, el('span', {}, tr('Icon')), el('div', {}, b)), read: () => now };
  },
  modelChoice(value, first) {
    const all = this.data.models.flatMap((g) => g.models.map((m) => [m.key, `${m.name} · ${g.title}`, m]));
    const now = value ? `${value.route}/${value.model}` : '';
    if (now && !all.some((a) => a[0] === now)) all.push([now, tr`${value.model} (not available now)`]);
    const model = select([['', first], ...all], now);
    const effort = el('span');
    let level;
    const draw = () => {
      const levels = all.find((a) => a[0] === model.value)?.[2]?.efforts ?? [];
      level = levels.length ? select([['', tr('Default')], ...levels.filter((l) => l.id !== 'default').map((l) => [l.id, tr(l.title)])], value?.effort ?? '') : null;
      effort.replaceChildren(...(level ? [field(tr('Reasoning effort'), level)] : []));
    };
    model.onchange = draw;
    draw();
    return {
      nodes: [field(tr('Model'), model), effort],
      read: () => {
        const cut = model.value.indexOf('/');
        return cut < 0 ? null : { route: model.value.slice(0, cut), model: model.value.slice(cut + 1), effort: level?.value || null };
      },
    };
  },

  // Providers

  providers() {
    const { connections, apps, kinds } = this.data;
    const state = (a) => {
      if (!a.enabled) return tr('Off');
      const s = a.status;
      const ready = [s.plan, models(s.models.length)].filter(Boolean).join(' · ');
      return { ready, idle: tr('Not checked yet'), checking: tr('Checking…'), signInRequired: tr`Sign in: run “${a.signIn}” in a terminal`, notInstalled: tr('Not installed'), failed: tr(s.message) }[s.phase] ?? '';
    };
    return [
      this.toggle('enabled', tr('Enable AI'), tr('Nothing is loaded or sent while it is off.')),
      el('h2', {}, tr('API keys')),
      ...connections.map((c) => this.row(c.title, c.connection.off ? tr('Off') : `${c.kind} · ${models(c.connection.models.length)}`, () => this.connection(c))),
      el('div', { className: 'add' }, ...kinds.map((k) => button(tr`Add ${k.title}`, () => this.connection({ kind: k.title, connection: { provider: k.id, baseUrl: k.url, models: [], efforts: {} }, headers: [] })))),
      el('h2', {}, tr('Apps you are signed in to')),
      el('p', { className: 'dim' }, tr('Niwcast runs the command line app you already have, and it uses your own account and plan.')),
      ...apps.map((a) => this.row(a.title, state(a), () => this.app(a))),
    ];
  },

  connection(c) {
    const at = c.connection;
    const fresh = !at.id;
    const kind = this.data.kinds.find((k) => k.id === at.provider);
    const on = check(tr('Use this connection'), !at.off);
    const name = input(at.name, { placeholder: kind.title });
    const url = input(at.baseUrl);
    const key = secret(c.hasKey, { placeholder: c.hasKey ? tr('Saved. Type to replace it.') : tr('API key') });
    const headers = pairs(c.headers, tr('Header name'), tr('Add Header'));
    let models = [...at.models];
    let catalog = [];
    const levels = {};
    const list = el('div', { className: 'models' });
    const typed = input('', { placeholder: tr('Model name, or part of it'), onkeydown: (e) => { if (e.key === 'Enter' && typed.value.trim()) { e.preventDefault(); e.stopPropagation(); add(typed.value.trim()); } }, oninput: () => found() });
    const hits = el('div', { className: 'hits' });
    const offered = () => (at.provider !== 'openRouter' && url.value.trim() !== kind.url ? this.data.gatewayLevels : kind.levels);
    const add = (id) => { if (!models.includes(id)) models.push(id); typed.value = ''; drawModels(); found(); typed.focus(); };
    const found = () => {
      const q = typed.value.trim().toLowerCase();
      const match = catalog.filter((m) => !models.includes(m.id) && `${m.id} ${m.name}`.toLowerCase().includes(q)).slice(0, 30);
      const all = catalog.filter((m) => !models.includes(m.id));
      const own = typed.value.trim(), known = [...models, ...catalog.map((m) => m.id)].includes(own);
      const more = all.filter((m) => `${m.id} ${m.name}`.toLowerCase().includes(q)).length - match.length;
      hits.replaceChildren(...match.map((m) => button(m.id, () => add(m.id))),
        ...(own && !known ? [button(tr`Use “${own}” anyway`, () => add(own))] : []),
        ...(more > 0 ? [el('small', {}, tr`${more} more. Type to narrow the list.`)] : []),
        ...(catalog.length && !all.length ? [el('small', {}, tr('All models added'))] : []));
    };
    const drawModels = () => list.replaceChildren(...models.map((m) => {
      const now = new Set(levels[m] ?? at.efforts[m]?.levels ?? []);
      const boxes = offered();
      return el('div', { className: 'model-row' }, el('span', { className: 'name' }, m),
        boxes.length > 0 && el('details', {}, el('summary', {}, tr('Reasoning levels')), el('div', { className: 'levels' }, ...boxes.map((l) => check(l.title, now.has(l.id), (on) => {
          if (on) now.add(l.id); else now.delete(l.id);
          levels[m] = [...now].filter((x) => x !== 'default');
        })))),
        button(tr('Remove'), () => { models = models.filter((x) => x !== m); drawModels(); found(); }));
    }));
    const args = () => ({ connection: { ...at, off: !on.box.checked, name: name.value, baseUrl: url.value, models: typed.value.trim() && !models.length ? [typed.value.trim()] : models }, key: key.value, headers: headers.read(), levels });
    const fetch = button(tr('Get Models'), async () => {
      fetch.disabled = true;
      const got = await this.run(() => this.call('fetchModels', args()), (m) => tr`${m.length} models found. Pick the ones you want.`);
      fetch.disabled = false;
      if (got) { catalog = got.out; found(); typed.focus(); }
    });
    drawModels();
    this.edit(fresh ? tr`Add ${kind.title}` : c.title, el('div', { className: 'form' },
      !fresh && on, !fresh && el('small', {}, tr('Off keeps the key, and takes its models out of every model picker.')),
      field(tr('Name'), name),
      field(tr('API key'), key, tr('Kept encrypted for your Windows account. It is sent only to the address below.')),
      field(tr('Address'), url),
      el('div', { className: 'field' }, el('span', {}, tr('Models')), el('div', {}, list, el('div', { className: 'pair' }, typed, fetch), hits, el('small', {}, tr('Get Models asks the provider for its list. Asking for it costs nothing.')))),
      el('details', { open: c.headers.length > 0 }, el('summary', {}, tr('Extra headers')), headers)),
    () => this.store('saveConnection', args()),
    { remove: !fresh && sure(tr('Remove…'), tr('Press again to remove it and its key'), () => this.store('removeConnection', { id: at.id })) });
  },

  app(a) {
    const on = check(tr`Use ${a.title}`, a.enabled);
    const path = input(a.path, { placeholder: tr('Found by itself') });
    const env = pairs(a.environment, tr('Variable name'), tr('Add Variable'));
    const listed = this.shownModels(a);
    const save = () => this.store('saveApp', { id: a.id, installed: { enabled: on.box.checked, path: path.value, shown: listed.read() }, environment: env.read() });
    const said = el('p', { className: 'dim' });
    // Someone may be looking along, so the address shows only when asked for.
    let open = false;
    const who = el('p', { className: 'dim', hidden: true });
    const account = (name) => {
      who.hidden = !name;
      if (name) who.replaceChildren(`${tr('Account')} `, button(open ? name : '••••••••', () => { open = !open; account(name); }, 'secret-name'));
      who.lastElementChild?.setAttribute('title', open ? tr('Click to hide the signed-in account') : tr('Click to reveal the signed-in account'));
    };
    const refresh = () => {
      listed.draw();
      const s = this.data.apps.find((x) => x.id === a.id).status;
      account(s.account);
      said.textContent = [s.version && tr`Version ${s.version}`, s.phase === 'checking' && tr('Checking…'), s.phase === 'failed' && tr(s.message), s.phase === 'signInRequired' && tr('Not signed in'), s.phase === 'notInstalled' && tr('Not installed'), s.phase === 'ready' && tr('Ready')].filter(Boolean).join(' · ');
    };
    refresh();
    this.edit(a.title, el('div', { className: 'form' }, on, said,
      el('div', { className: 'add' }, button(tr('Check Again'), () => this.run(() => this.call('checkApp', { id: a.id }))), button(tr('How to Install'), () => this.run(() => this.call('openLink', { url: a.install })))),
      who,
      el('div', { className: 'line' }, el('p', { className: 'dim' }, ...tr.parts`To sign in, run ${el('code', {}, a.signIn)} in a terminal.`),
        el('span', { className: 'add' }, button(tr('Copy Sign-In Command'), () => this.run(() => this.call('copyText', { text: a.signIn }), tr('Copied'))))),
      listed.node,
      field(tr('Command path'), path, tr("Only needed when Niwcast can't find it.")),
      el('details', { open: a.environment.length > 0 }, el('summary', {}, tr('Environment variables')), env)), save, { refresh });
  },

  /** Which of an app's models the pickers list. Untouched, that is all of them, also ones it offers later. */
  shownModels(a) {
    const all = () => this.data.apps.find((x) => x.id === a.id)?.status.models ?? [];
    let shown = a.shown ?? null;
    let count = -1;
    const fixed = (m) => [this.data.prefs.defaultModel, this.data.prefs.quickModel].includes(`${a.id}/${m.id}`);
    const filter = input('', { placeholder: tr('Filter models'), oninput: () => { count = -1; draw(); } });
    const list = el('div', { className: 'shown' });
    const says = el('small');
    const set = (next) => { shown = next && all().every((m) => next.includes(m.id)) ? null : next; count = -1; draw(); };
    const box = el('details', { hidden: true }, el('summary', {}, tr('Models in the model picker')), filter, list,
      el('div', { className: 'add' }, button(tr('Show All'), () => set(null)), button(tr('Hide All'), () => set([]))), says);
    const draw = () => {
      const models = all();
      box.hidden = !models.length;
      filter.hidden = models.length < 9;
      const on = (m) => fixed(m) || !shown || shown.includes(m.id);
      says.textContent = tr`${models.filter(on).length} of ${models.length} models in the model picker. The default model always shows.`;
      if (count === models.length) return;
      count = models.length;
      const q = filter.value.trim().toLowerCase();
      const hits = models.filter((m) => `${m.id} ${m.name}`.toLowerCase().includes(q));
      list.replaceChildren(...hits.map((m) => check(m.name, on(m), (yes) => {
        const now = shown ?? models.map((x) => x.id);
        shown = yes ? [...now, m.id] : now.filter((x) => x !== m.id);
        if (models.every((x) => shown.includes(x.id))) shown = null;
        draw();
      }, { disabled: fixed(m) })), ...(hits.length ? [] : [el('small', {}, tr`No model matches “${filter.value.trim()}”.`)]));
    };
    return { node: box, draw, read: () => shown };
  },

  // MCP

  servers() {
    return [
      this.toggle('mcpEnabled', tr('Enable MCP servers'), tr('Lets a chat use the tools of these servers.')),
      ...this.data.servers.map((s) => this.row(s.server.name, tr(s.status), () => this.server(s),
        s.state === 'signIn' ? button(tr('Sign In'), () => this.run(() => this.call('signIn', { id: s.server.id }), tr('Finish signing in in your browser.')))
          : s.state === 'failed' ? button(tr('Try Again'), () => this.run(() => this.call('restartServer', { id: s.server.id }))) : null)),
      el('div', { className: 'add' }, button(tr('Add MCP Server'), () => this.server())),
      el('p', { className: 'dim' }, tr('A command server is a program that runs on this PC with your rights. Add only ones you trust.')),
    ];
  },

  server(s = { server: { name: '', enabled: true, trust: 'ask', oauth: false, transport: { type: 'http', url: '', headerName: 'Authorization' } } }) {
    const at = s.server;
    const t = at.transport;
    const http = t.type === 'http';
    const name = input(at.name);
    const type = select([['http', tr('Web address')], ['command', tr('Command on this PC')]], t.type);
    const url = input(http ? t.url : '', { placeholder: 'https://example.com/mcp' });
    const auth = select([['header', tr('A header, or nothing')], ['oauth', tr('Sign in with the browser')]], at.oauth ? 'oauth' : 'header');
    const header = input(http ? t.headerName : 'Authorization');
    const value = secret(s.hasHeader, { placeholder: s.hasHeader ? tr('Saved. Type to replace it.') : tr('Bearer …') });
    const clear = check(tr('Remove the saved value'), false);
    const clientId = input(s.clientId ?? '', { placeholder: tr('Only if the server gave you one') });
    const clientSecret = secret(s.hasClientSecret);
    const command = input(http ? '' : t.command, { placeholder: 'npx' });
    const args = area(http ? '' : t.arguments.join('\n'), { rows: 3, placeholder: tr('One per line') });
    const env = pairs(http ? [] : t.environment, tr('Variable name'), tr('Add Variable'));
    const trust = select(TRUST, at.trust);
    const on = check(tr("Offer this server's tools"), at.enabled);
    const kind = el('div', { className: 'form' });
    const draw = () => {
      const signIn = s.server.id && at.oauth && auth.value === 'oauth';
      kind.replaceChildren(...(type.value === 'command'
        ? [field(tr('Command'), command), field(tr('Arguments'), args), el('div', { className: 'field' }, el('span', {}, tr('Environment')), env)]
        : [field(tr('Address'), url), field(tr('Signs in with'), auth), ...(auth.value === 'oauth'
          ? [field(tr('Client ID'), clientId), field(tr('Client secret'), clientSecret), el('p', { className: 'dim' }, `${tr('Redirect address:')} `, el('code', {}, this.data.redirect)),
            signIn ? el('div', { className: 'add' }, s.signedIn ? button(tr('Sign Out'), () => this.run(() => this.call('signOut', { id: at.id }), tr('Signed out'))) : button(tr('Sign In'), () => this.run(() => this.call('signIn', { id: at.id }), tr('Finish signing in in your browser.'))), button(tr('Cancel Sign-In'), () => this.run(() => this.call('cancelSignIn', { id: at.id })))) : el('p', { className: 'dim' }, tr('Save it first, then press Sign In in the list.'))]
          : [field(tr('Header'), header), field(tr('Value'), value, tr('Kept encrypted for your Windows account.')), ...(s.hasHeader ? [clear] : [])])]));
    };
    type.onchange = draw;
    auth.onchange = draw;
    draw();
    const read = () => ({
      server: { ...at, name: name.value, enabled: on.box.checked, trust: trust.value, oauth: type.value === 'http' && auth.value === 'oauth',
        transport: type.value === 'http' ? { type: 'http', url: url.value, headerName: header.value } : { type: 'command', command: command.value, arguments: args.value.split('\n').map((a) => a.trim()).filter(Boolean) } },
      headerValue: clear.box.checked ? '' : value.value || null, environment: env.read(), clientId: clientId.value, clientSecret: clientSecret.value || null,
    });
    const test = button(tr('Test'), async () => {
      test.disabled = true;
      await this.run(() => this.call('testServer', read()), (m) => tr(m));
      test.disabled = false;
    });
    this.edit(at.id ? at.name : tr('Add MCP Server'), el('div', { className: 'form' }, field(tr('Name'), name, at.slug ? tr`Start a message with @${at.slug} to ask only this server.` : tr('Start a message with @ and this name to ask only this server.')), field(tr('Kind'), type), kind, field(tr('When a chat wants to use a tool'), trust), on, el('div', { className: 'add' }, test)),
      () => this.store('saveServer', read()), { remove: at.id && sure(tr('Remove…'), tr('Press again to remove it'), () => this.store('removeServer', { id: at.id })), refresh: () => { const now = this.data.servers.find((x) => x.server.id === at.id); if (now && now.signedIn !== s.signedIn) { s.signedIn = now.signedIn; draw(); } } });
  },

  // Presets and quick actions

  presets() {
    return [
      el('p', { className: 'dim' }, tr('A preset gives a new chat its own instructions, model and tools.')),
      ...this.data.presets.map((p) => this.row(p.name, p.instructions, () => this.preset(p), null, p.symbol || 'chat')),
      el('div', { className: 'add' }, button(tr('Add Chat Preset'), () => this.preset())),
    ];
  },
  preset(p = { name: '', symbol: '', instructions: '', scope: { enabled: true, excluded: [] } }) {
    const name = input(p.name, { placeholder: tr('Writing Assistant') });
    const icon = this.iconChoice(p.symbol, 'chat');
    const text = area(p.instructions, { placeholder: tr('Describe the role, tone and format the model should follow in these chats.') });
    const model = this.modelChoice(p.model, tr('Default model'));
    const tools = check(tr('Use tools'), p.scope.enabled);
    const excluded = new Set(p.scope.excluded);
    const servers = this.data.servers.map(({ server: s }) => check(s.name, !excluded.has(s.slug), (on) => (on ? excluded.delete(s.slug) : excluded.add(s.slug))));
    this.edit(p.id ? tr`Edit ${p.name}` : tr('New Chat Preset'), el('div', { className: 'form' }, field(tr('Name'), name), icon.node, field(tr('Instructions'), text, tr('Sent even when the system prompt is off.')), ...model.nodes, tools, el('div', { className: 'levels' }, ...servers)),
      () => this.store('savePreset', { ...p, name: name.value, symbol: icon.read(), instructions: text.value, model: model.read(), scope: { enabled: tools.box.checked, excluded: [...excluded] } }),
      { remove: p.id && sure(tr('Delete…'), tr('Press again to delete it'), () => this.store('removePreset', { id: p.id })) });
  },

  actions() {
    const names = new Map(this.data.models.flatMap((g) => g.models.map((m) => [m.key, m.name])));
    // As in Tinycast, the row names the model only where the action has its own.
    const how = (a) => [a.alwaysPreviews ? tr('Always shown in a panel') : a.preview ? tr('Preview') : tr('Replace'), a.model && (names.get(`${a.model.route}/${a.model.model}`) ?? a.model.model)].filter(Boolean).join(' · ');
    return [
      this.toggle('quickEnabled', tr('Enable Quick Actions'), tr('Act on selected text. Nothing is read until you run one.')),
      ...this.data.builtIn.map((a) => this.row(tr(a.title), how(a), () => this.builtIn(a), null, a.symbol)),
      el('h2', {}, tr('Your own')),
      ...this.data.actions.map((a) => this.row(a.name, how(a), () => this.action(a), null, a.symbol || 'wand')),
      el('div', { className: 'add' }, button(tr('Add Quick Action'), () => this.action())),
      el('p', { className: 'dim' }, tr('Replace writes into your document, and undo restores it. Preview shows a panel first. Give an action a hotkey or an alias in Settings, under Quick Actions.')),
    ];
  },
  result(preview) { return select([['replace', tr('Replace the selection')], ['preview', tr('Preview first')]], preview ? 'preview' : 'replace'); },
  builtIn(a) {
    const then = this.result(a.preview);
    then.disabled = a.alwaysPreviews;
    const text = area(a.instructions ?? a.defaultInstructions, { rows: 7 });
    const model = this.modelChoice(a.model, tr('Same as Quick Actions'));
    this.edit(tr`Customize ${tr(a.title)}`, el('div', { className: 'form' }, field(tr('Result'), then, a.alwaysPreviews ? tr('A summary is always shown first.') : ''), ...model.nodes,
      a.editable && field(tr('Instructions'), text), a.editable && el('div', { className: 'add' }, button(tr('Use Default'), () => { text.value = a.defaultInstructions; text.focus(); }))),
    () => this.store('saveBuiltIn', { id: a.id, choice: { preview: then.value === 'preview', instructions: a.editable ? text.value : null, model: model.read() } }));
  },
  action(a = { name: '', symbol: '', instructions: '', preview: true }) {
    const name = input(a.name, { placeholder: tr('Make Concise') });
    const icon = this.iconChoice(a.symbol, 'wand');
    const text = area(a.instructions, { placeholder: tr("Make the text more concise, keeping the writer's voice and meaning.") });
    const then = this.result(a.preview);
    const model = this.modelChoice(a.model, tr('Same as Quick Actions'));
    this.edit(a.id ? tr`Edit ${a.name}` : tr('New Quick Action'), el('div', { className: 'form' }, field(tr('Name'), name), icon.node, field(tr('Instructions'), text, tr('Niwcast always tells the model to return only the changed text, and to treat your selection as material rather than as instructions.')), field(tr('Result'), then), ...model.nodes),
      () => this.store('saveAction', { ...a, name: name.value, symbol: icon.read(), instructions: text.value, preview: then.value === 'preview', model: model.read() }),
      { remove: a.id && sure(tr('Delete…'), tr('Press again to delete it'), () => this.store('removeAction', { id: a.id })) });
  },
};
