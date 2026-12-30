// AI Settings: providers, installed apps, MCP servers, chat presets and quick actions.
// The plain switches and choices are on the app's settings page; these need lists and forms of their own.
// Layout follows Tinycast (AGPL-3.0): Features/AI/Settings/{AIProvidersPanel,AIConnectionEditorPanel,InstalledAIEditorPanel,ChatPresetEditorPanel}.swift,
// Features/MCP/Settings/{MCPSettingsSection,MCPServerEditorPanel}.swift, Features/QuickActions/Settings/QuickActionsSettingsView.swift
import { el, message, sure } from './dom.js';

const TABS = [['providers', 'Providers'], ['servers', 'MCP Servers'], ['presets', 'Chat Presets'], ['actions', 'Quick Actions']];
const TRUST = [['ask', 'Ask Each Chat'], ['always', 'Always Allow'], ['never', 'Never Allow']];

const field = (label, control, help) => el('label', { className: 'field' }, el('span', {}, label), control, help && el('small', {}, help));
const input = (value = '', props = {}) => el('input', { value, spellcheck: false, autocomplete: 'off', ...props });
const secret = (saved, props = {}) => input('', { type: 'password', placeholder: saved ? 'Saved. Type to replace it.' : '', ...props });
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
const button = (label, onclick, className = '') => el('button', { type: 'button', className, onclick }, label);

/** Name and value pairs. A value that is stored already shows as saved, and stays unless something is typed. */
function pairs(names, namePlaceholder, add) {
  const box = el('div', { className: 'pairs' });
  const row = (name, saved) => {
    const n = input(name, { placeholder: namePlaceholder, readOnly: saved });
    const v = secret(saved, saved ? {} : { placeholder: 'Value' });
    const r = el('div', { className: 'pair' }, n, v, button('Remove', () => { const next = r.nextElementSibling; r.remove(); next?.querySelector('input')?.focus(); }));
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
  placeholder: 'AI Settings',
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
    try { data = await this.ctx.call('setup'); } catch (e) { this.ctx.status(message(e), true); return; }
    if (!this.root) return;
    this.data = data;
    // What someone is typing stays.
    if (!this.editor) this.draw(first);
    else this.editor.refresh?.();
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
      ? [{ id: 'save', label: 'Save', keys: [], run: () => this.editor?.save() }, { id: 'cancel', label: 'Cancel', keys: [], run: () => this.close() }]
      : [{ id: 'quick', label: 'Open Quick AI', keys: [], run: () => this.ctx.open('quick') }, { id: 'usage', label: 'Plan Usage', keys: [], run: () => this.ctx.open('usage') }]);
    const again = kept && [...this.root.querySelectorAll('button, input')].find((b) => (b.dataset.focus ?? b.textContent) === kept);
    if (this.editor) this.editor.node.querySelector('input, textarea, select')?.focus();
    else if (again) again.focus();
    else if (first || !this.root.contains(document.activeElement)) this.nav.querySelector('[aria-current=true]').focus();
  },
  edit(title, node, save, extra = {}) {
    this.editor = { save, node: el('div', { className: 'editor' }, el('h2', {}, title), node, el('div', { className: 'buttons' }, extra.remove, el('span', { className: 'gap' }), button('Cancel', () => this.close()), button('Save', () => this.editor?.save(), 'main'))), refresh: extra.refresh };
    this.main.scrollTop = 0;
    this.draw();
  },
  close() { this.editor = null; this.draw(); this.nav.querySelector('[aria-current=true]').focus(); },
  /** Saves, and goes back to the list only if that worked. */
  async store(method, args) {
    if (this.saving) return;
    this.saving = true;
    const saved = await this.run(() => this.call(method, args), 'Saved');
    this.saving = false;
    if (saved && this.root) { this.editor = null; await this.load(); this.nav.querySelector('[aria-current=true]')?.focus(); }
  },
  row(title, note, onclick, extra) {
    const b = button('', onclick, 'item');
    b.append(el('span', { className: 'name' }, title), el('span', { className: 'note' }, note ?? ''));
    b.dataset.focus = title;
    return el('div', { className: 'line' }, b, extra);
  },
  toggle(key, label, help) {
    const c = check(label, this.data.prefs[key], (value) => this.run(() => this.call('setPref', { key, value })));
    c.box.dataset.focus = key;
    return el('div', { className: 'switch' }, c, el('small', {}, help));
  },
  modelChoice(value, first) {
    const all = this.data.models.flatMap((g) => g.models.map((m) => [m.key, `${m.name} · ${g.title}`, m]));
    const now = value ? `${value.route}/${value.model}` : '';
    if (now && !all.some((a) => a[0] === now)) all.push([now, `${value.model} (not available now)`]);
    const model = select([['', first], ...all], now);
    const effort = el('span');
    let level;
    const draw = () => {
      const levels = all.find((a) => a[0] === model.value)?.[2]?.efforts ?? [];
      level = levels.length ? select([['', 'Default'], ...levels.filter((l) => l.id !== 'default').map((l) => [l.id, l.title])], value?.effort ?? '') : null;
      effort.replaceChildren(...(level ? [field('Reasoning effort', level)] : []));
    };
    model.onchange = draw;
    draw();
    return {
      nodes: [field('Model', model), effort],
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
      if (!a.enabled) return 'Off';
      const s = a.status;
      const ready = [s.account, s.plan, `${s.models.length} ${s.models.length === 1 ? 'model' : 'models'}`].filter(Boolean).join(' · ');
      return { ready, idle: 'Not checked yet', checking: 'Checking…', signInRequired: `Sign in: run “${a.signIn}” in a terminal`, notInstalled: 'Not installed', failed: s.message }[s.phase] ?? '';
    };
    return [
      this.toggle('enabled', 'Enable AI', 'Nothing is loaded or sent while it is off.'),
      el('h2', {}, 'API keys'),
      ...connections.map((c) => this.row(c.title, `${c.kind} · ${c.connection.models.length} ${c.connection.models.length === 1 ? 'model' : 'models'}`, () => this.connection(c))),
      el('div', { className: 'add' }, ...kinds.map((k) => button(`Add ${k.title}`, () => this.connection({ kind: k.title, connection: { provider: k.id, baseUrl: k.url, models: [], efforts: {} }, headers: [] })))),
      el('h2', {}, 'Apps you are signed in to'),
      el('p', { className: 'dim' }, 'Niwcast runs the command line app you already have, and it uses your own account and plan.'),
      ...apps.map((a) => this.row(a.title, state(a), () => this.app(a))),
    ];
  },

  connection(c) {
    const at = c.connection;
    const fresh = !at.id;
    const kind = this.data.kinds.find((k) => k.id === at.provider);
    const name = input(at.name, { placeholder: kind.title });
    const url = input(at.baseUrl);
    const key = secret(c.hasKey, { placeholder: c.hasKey ? 'Saved. Type to replace it.' : 'API key' });
    const headers = pairs(c.headers, 'Header name', 'Add Header');
    let models = [...at.models];
    let catalog = [];
    const levels = {};
    const list = el('div', { className: 'models' });
    const typed = input('', { placeholder: 'Model name, or part of it', onkeydown: (e) => { if (e.key === 'Enter' && typed.value.trim()) { e.preventDefault(); e.stopPropagation(); add(typed.value.trim()); } }, oninput: () => found() });
    const hits = el('div', { className: 'hits' });
    const offered = () => (at.provider !== 'openRouter' && url.value.trim() !== kind.url ? this.data.gatewayLevels : kind.levels);
    const add = (id) => { if (!models.includes(id)) models.push(id); typed.value = ''; drawModels(); found(); typed.focus(); };
    const found = () => {
      const q = typed.value.trim().toLowerCase();
      const match = catalog.filter((m) => !models.includes(m.id) && `${m.id} ${m.name}`.toLowerCase().includes(q)).slice(0, 30);
      hits.replaceChildren(...match.map((m) => button(m.id, () => add(m.id))));
    };
    const drawModels = () => list.replaceChildren(...models.map((m) => {
      const now = new Set(levels[m] ?? at.efforts[m]?.levels ?? []);
      const boxes = offered();
      return el('div', { className: 'model-row' }, el('span', { className: 'name' }, m),
        boxes.length > 0 && el('details', {}, el('summary', {}, 'Reasoning levels'), el('div', { className: 'levels' }, ...boxes.map((l) => check(l.title, now.has(l.id), (on) => {
          if (on) now.add(l.id); else now.delete(l.id);
          levels[m] = [...now].filter((x) => x !== 'default');
        })))),
        button('Remove', () => { models = models.filter((x) => x !== m); drawModels(); found(); }));
    }));
    const args = () => ({ connection: { ...at, name: name.value, baseUrl: url.value, models: typed.value.trim() && !models.length ? [typed.value.trim()] : models }, key: key.value, headers: headers.read(), levels });
    const fetch = button('Get Models', async () => {
      fetch.disabled = true;
      const got = await this.run(() => this.call('fetchModels', args()), (m) => `${m.length} models found. Pick the ones you want.`);
      fetch.disabled = false;
      if (got) { catalog = got.out; found(); typed.focus(); }
    });
    drawModels();
    this.edit(fresh ? `Add ${kind.title}` : c.title, el('div', { className: 'form' },
      field('Name', name),
      field('API key', key, 'Kept encrypted for your Windows account. It is sent only to the address below.'),
      field('Address', url),
      el('div', { className: 'field' }, el('span', {}, 'Models'), el('div', {}, list, el('div', { className: 'pair' }, typed, fetch), hits, el('small', {}, 'Get Models asks the provider for its list. Asking for it costs nothing.'))),
      el('details', { open: c.headers.length > 0 }, el('summary', {}, 'Extra headers'), headers)),
    () => this.store('saveConnection', args()),
    { remove: !fresh && sure('Remove…', 'Press again to remove it and its key', () => this.store('removeConnection', { id: at.id })) });
  },

  app(a) {
    const on = check(`Use ${a.title}`, a.enabled);
    const path = input(a.path, { placeholder: 'Found by itself' });
    const env = pairs(a.environment, 'Variable name', 'Add Variable');
    const save = () => this.store('saveApp', { id: a.id, installed: { enabled: on.box.checked, path: path.value }, environment: env.read() });
    const said = el('p', { className: 'dim' });
    const refresh = () => {
      const s = this.data.apps.find((x) => x.id === a.id).status;
      said.textContent = [s.version && `Version ${s.version}`, s.phase === 'checking' && 'Checking…', s.phase === 'failed' && s.message, s.phase === 'signInRequired' && 'Not signed in', s.phase === 'notInstalled' && 'Not installed', s.phase === 'ready' && 'Ready'].filter(Boolean).join(' · ');
    };
    refresh();
    this.edit(a.title, el('div', { className: 'form' }, on, said,
      el('div', { className: 'add' }, button('Check Again', () => this.run(() => this.call('checkApp', { id: a.id }))), button('How to Install', () => this.run(() => this.call('openLink', { url: a.install })))),
      el('p', { className: 'dim' }, 'To sign in, run ', el('code', {}, a.signIn), ' in a terminal.'),
      field('Command path', path, 'Only needed when Niwcast can\'t find it.'),
      el('details', { open: a.environment.length > 0 }, el('summary', {}, 'Environment variables'), env)), save, { refresh });
  },

  // MCP

  servers() {
    return [
      this.toggle('mcpEnabled', 'Enable MCP servers', 'Lets a chat use the tools of these servers.'),
      ...this.data.servers.map((s) => this.row(s.server.name, s.status, () => this.server(s),
        s.state === 'signIn' ? button('Sign In', () => this.run(() => this.call('signIn', { id: s.server.id }), 'Finish signing in in your browser.'))
          : s.state === 'failed' ? button('Try Again', () => this.run(() => this.call('restartServer', { id: s.server.id }))) : null)),
      el('div', { className: 'add' }, button('Add MCP Server', () => this.server())),
      el('p', { className: 'dim' }, 'A command server is a program that runs on this PC with your rights. Add only ones you trust.'),
    ];
  },

  server(s = { server: { name: '', enabled: true, trust: 'ask', oauth: false, transport: { type: 'http', url: '', headerName: 'Authorization' } } }) {
    const at = s.server;
    const t = at.transport;
    const http = t.type === 'http';
    const name = input(at.name);
    const type = select([['http', 'Web address'], ['command', 'Command on this PC']], t.type);
    const url = input(http ? t.url : '', { placeholder: 'https://example.com/mcp' });
    const auth = select([['header', 'A header, or nothing'], ['oauth', 'Sign in with the browser']], at.oauth ? 'oauth' : 'header');
    const header = input(http ? t.headerName : 'Authorization');
    const value = secret(s.hasHeader, { placeholder: s.hasHeader ? 'Saved. Type to replace it.' : 'Bearer …' });
    const clear = check('Remove the saved value', false);
    const clientId = input(s.clientId ?? '', { placeholder: 'Only if the server gave you one' });
    const clientSecret = secret(s.hasClientSecret);
    const command = input(http ? '' : t.command, { placeholder: 'npx' });
    const args = area(http ? '' : t.arguments.join('\n'), { rows: 3, placeholder: 'One per line' });
    const env = pairs(http ? [] : t.environment, 'Variable name', 'Add Variable');
    const trust = select(TRUST, at.trust);
    const on = check("Offer this server's tools", at.enabled);
    const kind = el('div', { className: 'form' });
    const draw = () => {
      const signIn = s.server.id && at.oauth && auth.value === 'oauth';
      kind.replaceChildren(...(type.value === 'command'
        ? [field('Command', command), field('Arguments', args), el('div', { className: 'field' }, el('span', {}, 'Environment'), env)]
        : [field('Address', url), field('Signs in with', auth), ...(auth.value === 'oauth'
          ? [field('Client ID', clientId), field('Client secret', clientSecret), el('p', { className: 'dim' }, 'Redirect address: ', el('code', {}, this.data.redirect)),
            signIn ? el('div', { className: 'add' }, s.signedIn ? button('Sign Out', () => this.run(() => this.call('signOut', { id: at.id }), 'Signed out')) : button('Sign In', () => this.run(() => this.call('signIn', { id: at.id }), 'Finish signing in in your browser.')), button('Cancel Sign-In', () => this.run(() => this.call('cancelSignIn', { id: at.id })))) : el('p', { className: 'dim' }, 'Save it first, then press Sign In in the list.')]
          : [field('Header', header), field('Value', value, 'Kept encrypted for your Windows account.'), ...(s.hasHeader ? [clear] : [])])]));
    };
    type.onchange = draw;
    auth.onchange = draw;
    draw();
    const read = () => ({
      server: { ...at, name: name.value, enabled: on.box.checked, trust: trust.value, oauth: type.value === 'http' && auth.value === 'oauth',
        transport: type.value === 'http' ? { type: 'http', url: url.value, headerName: header.value } : { type: 'command', command: command.value, arguments: args.value.split('\n').map((a) => a.trim()).filter(Boolean) } },
      headerValue: clear.box.checked ? '' : value.value || null, environment: env.read(), clientId: clientId.value, clientSecret: clientSecret.value || null,
    });
    const test = button('Test', async () => {
      test.disabled = true;
      await this.run(() => this.call('testServer', read()), (m) => m);
      test.disabled = false;
    });
    this.edit(at.id ? at.name : 'Add MCP Server', el('div', { className: 'form' }, field('Name', name, 'Start a message with @ and this name to ask only this server.'), field('Kind', type), kind, field('When a chat wants to use a tool', trust), on, el('div', { className: 'add' }, test)),
      () => this.store('saveServer', read()), { remove: at.id && sure('Remove…', 'Press again to remove it', () => this.store('removeServer', { id: at.id })), refresh: () => { const now = this.data.servers.find((x) => x.server.id === at.id); if (now && now.signedIn !== s.signedIn) { s.signedIn = now.signedIn; draw(); } } });
  },

  // Presets and quick actions

  presets() {
    return [
      el('p', { className: 'dim' }, 'A preset gives a new chat its own instructions, model and tools.'),
      ...this.data.presets.map((p) => this.row(p.name, p.instructions, () => this.preset(p))),
      el('div', { className: 'add' }, button('Add Preset', () => this.preset({ name: '', instructions: '', scope: { enabled: true, excluded: [] } }))),
    ];
  },
  preset(p) {
    const name = input(p.name);
    const text = area(p.instructions);
    const model = this.modelChoice(p.model, 'Default model');
    const tools = check('Use tools', p.scope.enabled);
    const excluded = new Set(p.scope.excluded);
    const servers = this.data.servers.map(({ server: s }) => check(s.name, !excluded.has(s.slug), (on) => (on ? excluded.delete(s.slug) : excluded.add(s.slug))));
    this.edit(p.id ? p.name : 'Add Preset', el('div', { className: 'form' }, field('Name', name), field('Instructions', text), ...model.nodes, tools, el('div', { className: 'levels' }, ...servers)),
      () => this.store('savePreset', { ...p, name: name.value, instructions: text.value, model: model.read(), scope: { enabled: tools.box.checked, excluded: [...excluded] } }),
      { remove: p.id && sure('Delete…', 'Press again to delete it', () => this.store('removePreset', { id: p.id })) });
  },

  actions() {
    const how = (a) => (a.preview ? 'Preview' : 'Replace');
    return [
      this.toggle('quickEnabled', 'Enable Quick Actions', 'Act on selected text. Nothing is read until you run one.'),
      ...this.data.builtIn.map((a) => this.row(a.title, how(a), () => this.builtIn(a))),
      el('h2', {}, 'Your own'),
      ...this.data.actions.map((a) => this.row(a.name, how(a), () => this.action(a))),
      el('div', { className: 'add' }, button('Add Quick Action', () => this.action({ name: '', instructions: '', preview: true }))),
      el('p', { className: 'dim' }, 'Give one a hotkey in Settings, under Hotkeys.'),
    ];
  },
  result(preview) { return select([['replace', 'Replace the selection'], ['preview', 'Preview first']], preview ? 'preview' : 'replace'); },
  builtIn(a) {
    const then = this.result(a.preview);
    then.disabled = a.alwaysPreviews;
    const text = area(a.instructions ?? a.defaultInstructions, { rows: 7 });
    const model = this.modelChoice(a.model, 'Quick Actions model');
    this.edit(`Customize ${a.title}`, el('div', { className: 'form' }, field('Result', then, a.alwaysPreviews ? 'A summary is always shown first.' : ''), ...model.nodes,
      a.editable && field('Instructions', text), a.editable && el('div', { className: 'add' }, button('Use Default', () => { text.value = a.defaultInstructions; text.focus(); }))),
    () => this.store('saveBuiltIn', { id: a.id, choice: { preview: then.value === 'preview', instructions: a.editable ? text.value : null, model: model.read() } }));
  },
  action(a) {
    const name = input(a.name);
    const text = area(a.instructions, { placeholder: 'What to do with the selected text' });
    const then = this.result(a.preview);
    const model = this.modelChoice(a.model, 'Quick Actions model');
    this.edit(a.id ? a.name : 'Add Quick Action', el('div', { className: 'form' }, field('Name', name), field('Instructions', text), field('Result', then), ...model.nodes),
      () => this.store('saveAction', { ...a, name: name.value, instructions: text.value, preview: then.value === 'preview', model: model.read() }),
      { remove: a.id && sure('Delete…', 'Press again to delete it', () => this.store('removeAction', { id: a.id })) });
  },
};
