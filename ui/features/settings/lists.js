'use strict';
// The things a person made or added, as lists to change on the settings pages. Rows, order and wording follow Tinycast (AGPL-3.0):
// Features/{CustomCommands,Quicklinks,Snippets,Fallbacks,Widgets,Calendar,AI,MCP,QuickActions,Extensions}/Settings.
// Each area is asked through its own page calls, so its own rules decide. Editors that belong to the launcher open there.
const area = (id) => { const own = niwcast.feature(id); return { ...own, here: () => state.areas.some((a) => a.id === id) }; };
const scripts = area('files-system'); const links = area('quicklinks'); const texts = area('notes-snippets');
const board = area('calendar-widgets'); const ai = area('ai'); const store = area('extensions');
const view = (id, name) => ctx.call('showView', { area: id, view: name });
const setItem = (id, collection, key, on) => ctx.call('setItem', { area: id, collection, key, on });
const commandsOf = (id) => state.areas.find((a) => a.id === id)?.commands || [];
/** The command an item has, if it is on. Two items with one name can't be told apart, so neither gets a shortcut here. */
function commandOf(id, prefix, title) {
  const hits = commandsOf(id).filter((c) => c.id.startsWith(prefix) && c.title === title);
  return hits.length === 1 ? `${id}:${hits[0].id}` : null;
}
const named = (items) => Object.entries(items).map(([id, item]) => ({ id, ...item })).sort((a, b) => a.name.localeCompare(b.name));
const firstLine = (text) => (text || '').trim().split('\n')[0].slice(0, 120);
const WIDGETS = { weather: 'Weather', flightTracker: 'Flight Tracker', agenda: 'Agenda', worldClocks: 'World Clocks', notes: 'Notes', aiUsage: 'AI Usage', chatSessions: 'AI Chat Sessions', nowPlaying: 'Now Playing', network: 'Network', memory: 'Memory', cpu: 'CPU' };

/**
 * `read` gives the rows: { id, title, note, problem, command, alias, on }, and what can be done to each as functions:
 * `edit`, `remove`, `flip(on)`, `up`, `down`, `more: [label, run]`. `remove` is asked about first, with `lost` as the reason.
 */
const LISTS = {
  customCommands: {
    here: scripts.here, icon: 'terminal', none: 'No custom commands yet.',
    async read() {
      return named(await ctx.call('items', { area: 'files-system', collection: 'custom-commands' })).map((c) => ({
        id: c.id, title: c.name, note: firstLine(c.command), command: c.isEnabled && commandsOf('files-system').some((x) => x.id === `cmd.${c.id}`) ? `files-system:cmd.${c.id}` : null, on: c.isEnabled,
        edit: async () => { await scripts.call('commandAction', { id: c.id, action: 'edit' }); await view('files-system', 'command-editor'); },
        flip: (on) => setItem('files-system', 'custom-commands', c.id, on), remove: () => setItem('files-system', 'custom-commands', c.id),
      }));
    },
  },
  quicklinks: {
    here: links.here, area: links, events: ['changed'], icon: 'link', none: 'No quicklinks yet.',
    async read() {
      return named(await ctx.call('items', { area: 'quicklinks', collection: 'quicklinks' })).map((l) => ({
        id: l.id, title: l.name, note: [l.alias, l.link].filter(Boolean).join(' · '), command: commandOf('quicklinks', 'link.', l.name), alias: false, on: l.isEnabled,
        edit: async () => { await links.call('act', { id: l.id, action: 'edit' }); await view('quicklinks', 'editor'); },
        flip: (on) => setItem('quicklinks', 'quicklinks', l.id, on), remove: () => links.call('act', { id: l.id, action: 'delete' }),
      }));
    },
  },
  snippets: {
    here: texts.here, area: texts, events: ['snippets-changed'], icon: 'braces', none: 'No snippets yet.',
    async read() {
      const all = await texts.call('snippets.list');
      problems = all.problems || [];
      return all.snippets.map((s) => ({
        id: s.id, title: s.name, note: [s.keyword, firstLine(s.text)].filter(Boolean).join(' · '), command: commandOf('notes-snippets', 'snippet.', s.name), on: s.enabled,
        edit: async () => { await texts.call('snippets.edit', { id: s.id }); await view('notes-snippets', 'snippet-editor'); },
        flip: (on) => setItem('notes-snippets', 'snippets', s.id, on), remove: () => texts.call('snippets.delete', { id: s.id }),
      }));
    },
  },
  fallbacks: {
    here: () => true, icon: 'fallback', none: 'Nothing takes the typed text yet. Add a quicklink with {query} in it.',
    async read() {
      const all = await ctx.call('fallbacks');
      const save = (list, off) => ctx.call('setFallbacks', { order: list.map((f) => f.id), off: off || all.filter((f) => !f.on).map((f) => f.id) });
      const swap = (i, j) => { const next = [...all]; [next[i], next[j]] = [next[j], next[i]]; return save(next); };
      return all.map((f, i) => ({
        id: f.id, title: f.title, symbol: f.symbol, note: tr(f.kind), on: f.on,
        flip: (on) => save(all, all.filter((x) => (x.id === f.id ? !on : !x.on)).map((x) => x.id)),
        up: i > 0 && (() => swap(i, i - 1)), down: i < all.length - 1 && (() => swap(i, i + 1)), arranged: true,
      }));
    },
  },
  widgets: {
    here: board.here, area: board, events: ['layout'], icon: 'widgets', none: '',
    async read() {
      const { cards, kinds } = await board.call('home');
      const shown = cards.map((c) => c.id);
      const change = (what, id, by) => board.call('layout', { do: what, id, by });
      return [...shown, ...kinds.filter((k) => !shown.includes(k))].map((id, i) => ({
        id, title: tr(WIDGETS[id] || id), note: '', on: shown.includes(id), arranged: shown.includes(id), flip: (on) => change(on ? 'add' : 'remove', id),
        up: i > 0 && i < shown.length && (() => change('move', id, -1)), down: i < shown.length - 1 && (() => change('move', id, 1)),
      }));
    },
  },
  clocks: {
    here: board.here, area: board, events: ['home', 'layout'], icon: 'widgets', none: 'No clocks yet.', lost: 'You can add it again.',
    async read() {
      const rows = (await ctx.call('rows', { area: 'calendar-widgets', view: 'clocks' })).filter((r) => r.id.startsWith('clock:'));
      const go = (r, action) => () => ctx.call('actOnRow', { area: 'calendar-widgets', id: r.id, action });
      // The time isn't shown, because it would be old after a minute.
      return rows.map((r, i) => ({ id: r.id, title: r.title, note: r.subtitle, arranged: true, up: i > 0 && go(r, 'up'), down: i < rows.length - 1 && go(r, 'down'), remove: rows.length > 1 && go(r, 'remove') }));
    },
  },
  calendars: {
    here: board.here, area: board, events: ['agenda'], icon: 'calendar', none: 'No calendars yet.', verb: 'Remove', lost: 'Niwcast forgets its address. The calendar itself stays as it is.',
    async read() {
      return (await ctx.call('rows', { area: 'calendar-widgets', view: 'calendars' })).filter((r) => r.id.startsWith('calendar:')).map((r) => {
        const go = (action) => () => ctx.call('actOnRow', { area: 'calendar-widgets', id: r.id, action });
        return { id: r.id, title: r.title, note: r.subtitle, on: r.accessory !== 'Hidden', flip: go('toggle'), remove: r.actions.some((a) => a.id === 'remove') && go('remove') };
      });
    },
  },
  providers: {
    here: ai.here, area: ai, events: ['setup', 'prefs'], icon: 'key', none: '', lost: 'Its API key is deleted too.', verb: 'Remove',
    async read() {
      const { connections, apps } = await ai.call('setup');
      const models = (n) => tr(n === 1 ? '1 model' : `${n} models`);
      return [...connections.map((c) => ({ id: c.connection.id, title: c.title, note: c.connection.off ? tr('Off') : `${tr(c.kind)} · ${models(c.connection.models.length)}`, edit: () => editAi((page) => page.connection(c)), remove: () => ai.call('removeConnection', { id: c.connection.id }) })),
        ...apps.filter((a) => a.enabled).map((a) => ({ id: a.id, title: a.title, note: a.status.phase === 'ready' ? models(a.status.models.length) : a.status.phase === 'notInstalled' ? tr('Not installed') : a.status.phase === 'signInRequired' ? tr('Not signed in') : '', problem: a.status.phase === 'failed' ? a.status.message : '', edit: () => editAi((page) => page.app(a)) }))];
    },
  },
  presets: {
    here: ai.here, area: ai, events: ['setup'], icon: 'chat', none: 'No chat presets yet.',
    async read() {
      return (await ai.call('setup')).presets.map((p) => ({ id: p.id, title: p.name, symbol: p.symbol || 'chat', note: firstLine(p.instructions), edit: () => editAi((page) => page.preset(p)), remove: () => ai.call('removePreset', { id: p.id }) }));
    },
  },
  servers: {
    here: ai.here, area: ai, events: ['setup', 'mcp'], icon: 'puzzle', none: 'No MCP servers yet.',
    async read() {
      return (await ai.call('setup')).servers.map((s) => ({
        id: s.server.id, title: s.server.name, note: s.state === 'failed' ? '' : tr(s.status), problem: s.state === 'failed' ? s.status : '', on: s.server.enabled,
        // What is saved and left out here, such as a header's value, is kept.
        flip: (enabled) => {
          const { environment, ...transport } = s.server.transport;
          return ai.call('saveServer', { server: { ...s.server, transport, enabled }, headerValue: null, environment: (environment || []).map((name) => [name, null]), clientId: s.clientId ?? '', clientSecret: null });
        },
        more: s.state === 'signIn' ? ['Sign In', () => ai.call('signIn', { id: s.server.id })] : s.state === 'failed' ? ['Try Again', () => ai.call('restartServer', { id: s.server.id })] : null,
        edit: () => editAi((page) => page.server(s)), remove: () => ai.call('removeServer', { id: s.server.id }),
      }));
    },
  },
  quickActions: {
    here: ai.here, area: ai, events: ['setup', 'prefs'], icon: 'wand', none: '',
    async read() {
      const { builtIn, actions } = await ai.call('setup');
      const row = (a, title, id = `act.${a.id}`) => ({ id: a.id, title, symbol: a.symbol || 'wand', note: tr(a.preview ? 'Preview' : 'Replace'), command: commandsOf('ai').some((c) => c.id === id) ? `ai:${id}` : null });
      return [...builtIn.map((a) => ({ ...row(a, tr(a.title)), edit: () => editAi((page) => page.builtIn(a)) })),
        ...actions.map((a) => ({ ...row(a, a.name, `act.custom-${a.id}`), edit: () => editAi((page) => page.action(a)), remove: () => ai.call('removeAction', { id: a.id }) }))];
    },
  },
  extensions: {
    here: store.here, area: store, events: ['changed'], icon: 'puzzle', none: 'No extensions installed yet.', verb: 'Uninstall', lost: 'Its settings and data are deleted too.',
    async read() {
      return (await store.call('installed')).rows.map((x) => ({ id: x.name, title: x.title, note: [x.author, `${x.commands} ${x.commands === 1 ? 'command' : 'commands'}`].filter(Boolean).join(' · '),
        edit: () => view('extensions', 'manage'), remove: () => store.call('uninstall', { name: x.name }) }));
    },
  },
};

/** Rows whose button opens one of these, by the row's title. */
const BUTTONS = {
  Providers: [ai.here, () => editAi()],
  'Add Chat Preset': [ai.here, () => editAi((page) => page.preset())],
  'Add MCP Server': [ai.here, () => editAi((page) => page.server())],
  'Add Quick Action': [ai.here, () => editAi((page) => page.action())],
  'Add Calendar': [board.here, () => view('calendar-widgets', 'add-calendar')],
  'Add Clock': [board.here, () => view('calendar-widgets', 'add-clock')],
  'Manage Extensions': [store.here, () => view('extensions', 'manage')],
  'Clear history': [() => state.areas.some((a) => a.id === 'general' && a.settings.clipboardHistory !== undefined), async () => {
    if (!await ask('Clear clipboard history?', 'Removes every entry except pinned ones. This can’t be undone.', 'Clear', { danger: true })) return;
    await ctx.call('clearClipboard');
    say('Clipboard history was cleared.');
  }],
};

// ---- Reading and drawing

let problems = []; // snippet files that couldn't be read
const listed = {}; // the rows of each list, once read
const listsOn = (page) => (page?.groups || []).flatMap((g) => [g.list, ...(g.rows || []).map((r) => r.list)]).filter((id) => id && LISTS[id].here());
const claimed = (page) => new Set(listsOn(page).flatMap((id) => (listed[id] || []).map((r) => r.command)).filter(Boolean));

/** Reads the lists on the page being shown, and draws it again if one changed. */
async function readLists() {
  const ids = listsOn(pageOf(tab));
  const before = JSON.stringify([ids.map((id) => listed[id]), problems]);
  await Promise.all(ids.map(async (id) => {
    // An area that can't answer leaves its list out, and the page works as before.
    try { listed[id] = await LISTS[id].read(); } catch (e) { delete listed[id]; console.warn(id, message(e)); }
  }));
  if (JSON.stringify([ids.map((id) => listed[id]), problems]) !== before && !busyTyping()) draw();
}
async function doing(fn) {
  try { await fn(); } catch (e) { say(message(e), true); }
  await refresh(true);
}
/** A command's or action's `symbol`: one of the app's drawings, or an emoji. */
const symbolTile = (symbol) => el('span', { class: 's-tile', 'data-tint': 'gray' }, niwcast.SHAPES[symbol] || /^[a-z-]*$/i.test(symbol || '') ? niwcast.drawing(niwcast.SHAPES[symbol] ? symbol : 'right') : raw(symbol));
const small = (icon, label, run, more = {}) => el('button', { type: 'button', class: `s-remove${more.turn ? ' turn' : ''}`, 'aria-label': label, title: label, disabled: !run, 'data-key': more.key, onclick: () => doing(run) }, drawing(icon));

function itemRow(id, item) {
  const list = LISTS[id];
  const key = `${id}/${item.id}`;
  const keys = item.command && commandParts({ key: item.command, title: item.title });
  const verb = list.verb || 'Delete';
  const gone = async () => { if (await ask(`${tr(verb)} “${item.title}”?`, list.lost || 'This can’t be undone.', verb, { danger: true })) await item.remove(); };
  return row(raw(item.title), item.note ? raw(item.note) : '', [
    item.more ? button(item.more[0], () => doing(item.more[1]), { key: `${key}/more` }) : null,
    keys && item.alias !== false ? keys.alias : null, keys?.recorder,
    item.arranged ? [small('up', `Move ${item.title} up`, item.up, { key: `${key}/up` }), small('up', `Move ${item.title} down`, item.down, { key: `${key}/down`, turn: true })] : null,
    item.edit ? small('pencil', `Edit ${item.title}`, item.edit, { key: `${key}/edit` }) : null,
    item.remove ? small('trash', `${verb} ${item.title}`, gone, { key: `${key}/remove` }) : null,
    item.flip ? toggle(item.on, (on) => doing(() => item.flip(on)), { label: item.title, key: `${key}/on` }) : null,
  ], { tile: item.symbol ? symbolTile(item.symbol) : tile(list.icon, 'gray'), problem: item.problem || keys?.problem });
}
function listGroup(id) {
  const rows = listed[id];
  if (!rows) return [];
  if (rows.length > 8) return filtered(`list/${id}`, 'Search', rows, (r) => `${r.title} ${r.note}`, (r) => itemRow(id, r));
  return rows.length ? rows.map((r) => itemRow(id, r)) : LISTS[id].none ? [el('div', { class: 's-list' }, LISTS[id].none)] : [];
}

/**
 * Opens one of the AI area's own editors over the page. Without `open` it shows the list of providers.
 * The editor asks for its style and its page only now, because most visits to Settings never need them.
 */
async function editAi(open) {
  const { settings: own } = await import('../ai/settings.js');
  if (!document.querySelector('link[href="../ai/style.css"]')) {
    await new Promise((done) => { const link = el('link', { rel: 'stylesheet', href: '../ai/style.css', onload: done, onerror: done }); document.head.append(link); });
  }
  const offs = [];
  const root = el('div', { class: 'f-ai' });
  const note = el('p', { class: 's-note', role: 'status' });
  const box = el('dialog', { class: 'd-box s-editor', 'aria-label': 'AI' }, root, note, open ? null : el('div', { class: 'd-buttons' }, button('Done', () => box.close())));
  const page = Object.create(own);
  let ready = !open;
  page.draw = (first) => {
    if (open && ready && !page.editor) { box.close(); return; }
    own.draw.call(page, first);
  };
  const host = {
    ...ai, on: (event, fn) => { const off = ai.on(event, fn); offs.push(off); return off; },
    status: (text, bad) => { note.textContent = text || ''; note.classList.toggle('bad', Boolean(bad)); }, actions() {}, open() {}, searchVisible() {},
  };
  document.body.append(box);
  const closed = new Promise((done) => { box.addEventListener('close', () => { offs.forEach((off) => off()); page.unmount(); box.remove(); done(); }); });
  box.showModal();
  page.tab = 'providers';
  page.mount(root, host);
  await page.load();
  if (open && page.data) { open(page); ready = true; }
  await closed;
}

for (const list of Object.values(LISTS)) {
  for (const event of list.events || []) list.area.on(event, () => { if (state && listsOn(pageOf(tab)).some((id) => LISTS[id].area === list.area)) readLists(); });
}
