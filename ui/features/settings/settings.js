'use strict';
// The settings window. Layout and wording follow Tinycast (AGPL-3.0): Features/Settings/{SettingsRootView,
// SettingsSidebarView,SettingsDetailView}.swift, Settings/Panes, Backup/Settings, CloudSync/Settings, About.
const $ = (id) => document.getElementById(id);
const PAGES = NIWCAST_PAGES.flatMap((s) => s.pages);
const LATER = "This setting isn't available yet.";
const PANEL = 'niwcast:panel';
let state = null;
let apps = null;
let tab = 'general';
let placed = null; // where each field and command goes
// What the person has typed or ticked but not sent.
const draft = { filters: {}, backup: {}, exportOff: new Set(), exportOn: new Set(), raycast: {}, report: null, };

// ---- Talking to the app

let sayTimer = 0;
function say(text, bad = false) {
  clearTimeout(sayTimer);
  $('say').textContent = tr(text);
  $('say').classList.toggle('bad', bad);
  if (text) sayTimer = setTimeout(() => say(''), bad ? 9000 : 5000);
}
/** Calls the app, shows what went wrong, and draws the page again either way so it shows what is really set. */
async function act(method, args = {}, done = '') {
  try {
    const answer = await ctx.call(method, args);
    say(done);
    await refresh(true);
    return answer ?? true;
  } catch (e) {
    say(message(e), true);
    await refresh(true);
    return undefined;
  }
}
function busyTyping() {
  const box = document.activeElement;
  return Boolean(stopRecording.now || (box?.matches('#page input:not([type=checkbox]), #page textarea') && box.value !== box.defaultValue));
}
let shown = '';
let waiting = false;
async function refresh(force = false) {
  let next;
  try { next = await ctx.call('state'); } catch (e) { say(message(e), true); return; }
  const text = JSON.stringify(next);
  if (!force && text === shown) return;
  // Someone is in the middle of typing or recording: wait until they're done.
  if (!force && busyTyping()) { waiting = true; return; }
  waiting = false;
  shown = text;
  state = next;
  useTheme(state);
  await niwcast.language.use(state.shownLanguage);
  $('side').setAttribute('aria-label', tr('Settings'));
  $('find').setAttribute('aria-label', tr('Search settings'));
  placed = place(state);
  draw();
  await readLists();
}
// ---- Which page shows what

const same = (a, b) => a.localeCompare(b, undefined, { sensitivity: 'base' }) === 0;
const rowsOf = (page) => (page.groups || []).flatMap((g) => g.rows || []).filter(Array.isArray);
const inArea = (page, area) => !page.area || page.area.test(area.id);

function place({ areas }) {
  const taken = new Set();
  const out = { rows: new Map(), extras: new Map(), commands: new Map(), pages: [] };
  const add = (map, page, item) => map.set(page, [...(map.get(page) || []), item]);
  const fields = areas.flatMap((area) => area.schema.map((field) => ({ area, field })));
  for (const f of fields) if (f.area.id === 'general' && f.field.key === 'hotkey') taken.add(f);
  for (const { takes } of PAGES.flatMap((p) => p.groups || [])) if (takes) for (const f of fields) if (f.area.id === 'general' && takes.test(f.field.key)) taken.add(f);
  // A setting goes where Tinycast has the row with its title. A page's own `key` decides between two that fit.
  for (const sure of [true, false]) {
    for (const page of PAGES) {
      if (page.closed) continue;
      for (const row of rowsOf(page)) {
        if (out.rows.has(row)) continue;
        const fits = fields.filter((f) => !taken.has(f) && [row[0], ...(row[4] || [])].some((t) => same(f.field.label, t)) && inArea(page, f.area));
        const hit = fits.find((f) => page.key?.test(f.field.key)) || (!sure || !page.key || fits.length === 1 ? fits[0] : null);
        if (hit) { out.rows.set(row, hit); taken.add(hit); }
      }
    }
  }
  const own = (area, text) => {
    const near = PAGES.filter((p) => p.area && !p.closed && p.area.test(area.id));
    return near.find((p) => p.key?.test(text)) || near.find((p) => !p.key);
  };
  const other = (area) => {
    let page = out.pages.find((p) => p.id === `area-${area.id}`);
    if (!page) out.pages.push(page = { id: `area-${area.id}`, title: area.title || area.id, icon: 'puzzle', tint: 'gray', words: '', groups: [{ title: 'Commands', custom: 'commands' }] });
    return page;
  };
  for (const f of fields) {
    if (!taken.has(f)) add(out.extras, own(f.area, `${f.field.key} ${f.field.label}`) || other(f.area), f);
  }
  const commandsPage = PAGES.find((p) => p.id === 'commands');
  for (const area of areas) {
    for (const command of area.commands) {
      const text = `${command.id} ${command.title}`;
      // A page has to list commands to be given one.
      let page = own(area, text);
      if (!page?.groups?.some((g) => g.custom === 'commands')) page = area.id === 'niwcast' || area.id === 'settings' || page ? commandsPage : null;
      if (!page && PAGES.some((p) => p.area?.test(area.id))) page = commandsPage;
      add(out.commands, page || other(area), { key: `${area.id}:${command.id}`, ...command });
    }
  }
  return out;
}
const sections = () => NIWCAST_PAGES.map((s) => (s.section === 'Features' ? { ...s, pages: [...s.pages, ...placed.pages] } : s));
const pageOf = (id) => PAGES.find((p) => p.id === id) || placed.pages.find((p) => p.id === id);

// ---- Rows

function row(title, help, end, more = {}) {
  return el('div', { class: `s-row${more.off ? ' off' : ''}${more.lead ? ' lead' : ''}`, 'data-row': typeof title === 'string' ? title : title.textContent, title: more.off ? more.why || LATER : '' },
    more.tile, el('div', { class: 's-text' }, el('span', {}, title), help ? el('small', {}, help) : null, more.problem ? el('small', { class: more.warn ? 's-warn' : 's-bad' }, more.problem) : null),
    end ? el('div', { class: 's-end' }, end) : null);
}
const group = (title, rows, foot, join) => el('section', { class: `s-group${join ? ' join' : ''}` }, title && !join ? el('h2', {}, title) : null, el('div', { class: 's-card' }, rows), foot ? el('p', { class: 's-foot' }, foot) : null);
const lead = (page) => tile(page.icon, page.tint, true);

/** A feature that has its own screen for something offers a command with its name. */
function commandNamed(page, titles) {
  for (const title of titles) {
    for (const area of state.areas) {
      const hit = inArea(page, area) && area.commands.find((c) => same(c.title, title));
      if (hit) return `${area.id}:${hit.id}`;
    }
  }
  return null;
}
/** A setting that holds several entries with `;` between them, one row for each. */
function listRows({ area, field }, kind, help, more) {
  const saved = String(area.settings?.[field.key] || '').split(';').map((t) => t.trim()).filter(Boolean);
  // The app's own patterns are shown like the person's. Taking one out is saved as `!pattern`.
  const own = kind === 'pattern' ? ignoredByDefault : [];
  const items = [...own.filter((p) => !saved.includes(`!${p}`)), ...saved.filter((p) => !own.includes(p.replace(/^!/, '')))];
  const save = (list) => act('setField', { area: area.id, key: field.key, value: [...own.filter((p) => !list.includes(p)).map((p) => `!${p}`), ...list.filter((p) => !own.includes(p))].join('; ') });
  const key = `${area.id}/${field.key}`;
  const pick = (what) => () => act('addToList', { area: area.id, key: field.key, kind: what });
  const add = { text: () => null, app: () => button('Add Application…', () => pickApp({ area, field }, items, save), { key, label: `Add to ${field.label}` }) }[kind]?.()
    ?? (kind === 'text' ? null : [
      START[field.key] !== undefined && saved.join(';') !== START[field.key] ? button('Restore Defaults', () => save([...own, START[field.key]].filter(Boolean)), { key: `${key}/default`, label: `Restore the defaults of ${field.label}` }) : null,
      field.key === 'appFolders' ? button('Add App…', pick('program'), { key: `${key}/app`, label: 'Add an app' }) : null,
      button('Add Folder…', pick('folder'), { key, label: `Add a folder to ${field.label}` })]);
  const gone = kind === 'folder' ? missingIn(key, area, field) : new Set();
  const rows = items.map((item, i) => el('div', { class: 's-row item' }, kind === 'app' ? appIcon(appOfFile(item)) : null, el('div', { class: 's-text' }, el('span', {}, raw(kind === 'app' ? appOfFile(item)?.name || item : item)), gone.has(item) ? el('small', { class: 's-warn' }, 'Not found') : null),
    el('button', { type: 'button', class: 's-remove', 'aria-label': `Remove ${item}`, onclick: () => save(items.filter((_, n) => n !== i)) }, drawing('close'))));
  if (kind === 'text' || kind === 'pattern') {
    const box = el('input', { type: 'text', placeholder: 'Add…', 'aria-label': `Add to ${field.label}`, 'data-key': kind === 'pattern' ? `${key}/text` : key, spellcheck: false, autocomplete: 'off' });
    onDone(box, () => { const fresh = box.value.split(';').map((t) => t.trim()).filter((t) => t && !items.includes(t)); box.defaultValue = box.value; if (fresh.length) save([...items, ...fresh]); });
    rows.push(el('div', { class: 's-row item' }, box));
  }
  return [row(field.label, help, add, more), rows];
}
/** A row's own kind says it holds a list. So does a new setting whose help says "separated by semicolons". */
const listKind = (f, kind) => (typeControl(f.field) !== 'text' ? null : kind?.startsWith('list:') ? kind.slice(5) : /separated by semicolons/i.test(f.field.help) ? 'text' : null);
const typeControl = (field) => (field.control.type || Object.keys(field.control)[0] || '').toLowerCase();

/** A row of Tinycast's that nothing here provides yet. */
function missing([title, help, kind, , wanted], more = {}) {
  let end;
  if (title === 'Indexed Items' && fileIndex?.count !== undefined) help = indexText(fileIndex);
  const command = kind.startsWith('button') && !more.closed && commandNamed(more.page, [title, ...(wanted || [])]);
  // What is there already, such as the providers, instead of the text for none.
  const about = command && state.areas.flatMap((a) => a.commands.map((c) => [`${a.id}:${c.id}`, c.subtitle])).find(([key]) => key === command)?.[1];
  const [here, open] = BUTTONS[title] || [];
  if (!more.closed && here?.()) return row(title, about ? raw(about) : help, button(kind.slice(7), () => doing(open), { label: title, key: `open/${title}` }), more);
  if (command) return row(title, about ? raw(about) : help, button(kind.slice(7), () => act('runCommand', { command }), { label: title, key: `run/${command}` }), more);
  if (kind.startsWith('list')) end = button('Add…', () => {}, { disabled: true, label: title });
  else if (kind === 'toggle') end = toggle(false, () => {}, { disabled: true, label: title });
  else if (kind.startsWith('button')) end = button(kind.slice(7) || 'Open…', () => {}, { disabled: true, label: title });
  else end = el('select', { disabled: true, 'aria-label': title }, el('option', {}, kind));
  return row(title, help, end, { off: true, ...more });
}

function control({ area, field }) {
  const kind = typeof field.control === 'string' ? field.control : field.control.type || Object.keys(field.control)[0];
  const type = kind.toLowerCase();
  const detail = typeof field.control === 'string' ? {} : field.control.type ? field.control : Object.values(field.control)[0] || {};
  const value = area.settings?.[field.key];
  const key = `${area.id}/${field.key}`;
  const save = (v) => act('setField', { area: area.id, key: field.key, value: v });
  const own = OWN_LOOK[field.key]?.({ area, field, value, save, key, options: detail.options });
  if (own) return own;
  if (type === 'toggle') return toggle(value === true, async (on) => {
    const consent = CONSENT[key] || CONSENT[field.key];
    return !on || !consent || await consent() ? save(on) : refresh(true);
  }, { label: field.label, key });
  if (type === 'choice') {
    const menu = el('select', { 'aria-label': field.label, 'data-key': key }, detail.options.map(([v, text]) => el('option', { value: v, selected: String(value) === v }, text)));
    menu.addEventListener('change', () => save(menu.value));
    return menu;
  }
  if (type === 'folder') {
    return [value ? null : el('span', { class: 's-value' }, 'Default folder'),
      button('Choose…', () => act('pickFolder', { area: area.id, key: field.key }), { key, label: `Choose ${field.label}` }),
      value ? button('Use Default', () => save(''), { key: `${key}/default`, label: `Use the default for ${field.label}` }) : null,
      OPEN_FOLDER[field.key] ? button('Open Folder', () => doing(OPEN_FOLDER[field.key]), { key: `${key}/open`, label: `Open ${field.label}` }) : null];
  }
  if (type === 'secret') {
    const has = area.secrets.includes(field.key);
    const box = el('input', { type: 'password', placeholder: has ? 'Saved' : '', autocomplete: 'off', 'aria-label': field.label, 'data-key': key });
    onDone(box, () => box.value && act('setSecret', { area: area.id, key: field.key, value: box.value }, 'Saved.'));
    return [box, has ? button('Remove', () => act('setSecret', { area: area.id, key: field.key, value: null }), { danger: true, label: `Remove ${field.label}` }) : null];
  }
  const number = type === 'number';
  const box = el('input', { type: number ? 'number' : 'text', 'aria-label': field.label, 'data-key': key, spellcheck: false, autocomplete: 'off', min: number ? detail.min : undefined, max: number ? detail.max : undefined, step: number ? 'any' : undefined });
  box.defaultValue = value === undefined || value === null ? '' : String(value);
  onDone(box, () => (number ? box.value !== '' && box.validity.valid ? save(box.valueAsNumber) : (say(`Choose a number from ${detail.min} to ${detail.max}.`, true), refresh(true)) : save(box.value)));
  return box;
}
/** Runs once when the person leaves the box or presses Enter, and only if they changed it. */
function onDone(box, fn) {
  let sent = box.defaultValue;
  const go = () => { if (box.value !== sent) { sent = box.value; fn(); } else if (waiting) refresh(); };
  box.addEventListener('blur', go);
  box.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') go();
    if (e.key === 'Escape' && box.value !== box.defaultValue) { e.stopPropagation(); box.value = sent = box.defaultValue; }
  });
}
/** The programs a backup brings, and the shortcuts that could start them, by name. */
function whatRuns({ commands = [], shortcuts = [] }) {
  const some = (title, lines) => (lines.length ? [el('strong', {}, title), ...lines.slice(0, 8).map((t) => el('span', {}, raw(t))), lines.length > 8 ? el('span', {}, `and ${lines.length - 8} more`) : null] : []);
  return el('div', { class: 's-card s-runs' }, some('Custom Commands', commands), some('Shortcuts', shortcuts.map(([name, keys]) => `${name} · ${keys.split('+').join(' + ')}`)));
}
function fieldRow(f, more = {}) {
  const list = listKind(f, more.kind);
  if (list) return listRows(f, list, more.help || f.field.help, more);
  const at = f.field.control.type === 'folder' && f.area.settings[f.field.key];
  // The path stands under the title, because beside three buttons there is no room for one.
  return row(more.title || f.field.label, at ? raw(String(at)) : f.field.help || more.help, control(f), more);
}

// Dictation's own page API, so its downloads show here as they do in Tinycast.
// How many files the index holds, for its row on the File Search page.
const files = niwcast.feature('files-system');
let fileIndex = null;
let ignoredByDefault = [];
async function readIndex(given) {
  if (!given) try { const list = await files.call('ignoredByDefault'); ignoredByDefault = Array.isArray(list) ? list : []; } catch { ignoredByDefault = []; }
  try { fileIndex = given || await files.call('status'); } catch { fileIndex = null; }
  if (tab === 'file-search') draw();
}
const dictation = niwcast.feature('dictation');
let models = [];
let microphoneBlocked = false;
async function readModels(given) {
  try { models = (given || await dictation.call('models'))?.models || []; } catch { models = []; }
  if (tab === 'dictation') draw();
}
async function readMicrophone() {
  const blocked = await dictation.call('microphoneBlocked').catch(() => false);
  if (blocked === microphoneBlocked) return;
  microphoneBlocked = blocked;
  if (tab === 'dictation') draw();
}
// The person comes back from Windows Settings, where the switch is.
addEventListener('focus', () => { if (tab === 'dictation') readMicrophone(); });

function shortcutDone(text, bad) { if (text) say(text, bad); return refresh(true); }
function commandRow({ key, title, subtitle, symbol }, off) {
  const parts = commandParts({ key, title });
  const icon = key.startsWith('app:') ? appIcon({ id: key.slice(4) }) : symbolTile(symbol);
  if (off) return row(title, state.shortcuts[key] ? 'Shortcut saved while this feature is off.' : subtitle, [parts.alias, parts.recorder, parts.show], { tile: icon });
  return row(title, [subtitle, parts.hidden && (state.shortcuts[key] ? 'Hidden from search · Shortcut still works' : 'Hidden from search')].filter(Boolean).map(tr).join(' · '),
    [parts.alias, parts.recorder, parts.show], { tile: icon, problem: parts.problem });
}
/** The app itself says "Deeplink copied", because the toast also shows over other windows. No link quits the app. */
const linkCopier = (command) => (command === 'niwcast:quit' ? null : () => ctx.call('copyLink', { command }).catch((e) => say(message(e), true)));
function commandParts({ key, title }) {
  const alias = el('input', { type: 'text', class: 's-alias', placeholder: 'Alias', 'aria-label': `Alias for ${title}`, 'data-key': `alias/${key}`, spellcheck: false, autocomplete: 'off' });
  alias.defaultValue = state.aliases[key] || '';
  onDone(alias, () => act('setAlias', { command: key, text: alias.value }));
  const hidden = Boolean(state.hidden[key] ?? state.hidden.includes?.(key));
  const shortcut = state.shortcuts[key];
  return {
    alias, hidden, problem: shortcut?.problem,
    recorder: recorder({ command: key, shortcut, label: title, key: `keys/${key}`, done: shortcutDone, copyLink: linkCopier(key) }),
    show: check(!hidden, (on) => act('setHidden', { command: key, on: !on }), { label: `Show ${title} in search`, title: 'Show in search', key: `show/${key}` }),
  };
}

/** The page's commands, without those that a list on it shows already. */
function commandsOn(page) {
  const others = claimed(page);
  return (placed.commands.get(page) || []).filter((c) => !others.has(c.key));
}
const CUSTOM = {
  list: (r) => listGroup(r.list),
  soon: (page) => row('Coming Soon', 'You’ll be able to run extensions from the launcher.', null, { tile: lead(page), lead: true }),
  panelShortcut: () => [row('Show Launcher', '', recorder({ command: PANEL, shortcut: state.shortcuts[PANEL], label: 'Show Launcher', key: 'panel', clearable: false, done: shortcutDone, copyLink: linkCopier(PANEL) }), { problem: state.shortcuts[PANEL]?.problem, warn: state.shortcuts[PANEL]?.now })],
  launchAtLogin: () => row('Launch at login', '', toggle(state.launchAtLogin, (on) => act('setLaunchAtLogin', { on }), { label: 'Launch at login', key: 'login' })),
  language() {
    const menu = el('select', { 'aria-label': 'Language', 'data-key': 'language' }, el('option', { value: 'system', selected: state.language === 'system' }, 'Same as Windows'),
      Object.entries(niwcast.language.all).map(([code, name]) => el('option', { value: code, selected: state.language === code }, raw(name))));
    menu.addEventListener('change', () => act('setLanguage', { language: menu.value }));
    return row('Language', '', menu);
  },
  autoUpdates: () => row('Automatically check for updates', 'You can still check for updates manually.', toggle(state.updates && state.autoUpdates, (on) => act('setAutoUpdates', { on }), { disabled: !state.updates, label: 'Automatically check for updates', key: 'autoupdates' }), { off: !state.updates, why: 'Updates aren’t set up yet.' }),
  dictationModels: () => models.map((m) => {
    const mb = (n) => `${Math.ceil(n / 1e6).toLocaleString(niwcast.language.locale)} MB`;
    const go = (method) => async () => { try { await dictation.call(method, { id: m.id }); } catch (e) { say(message(e), true); } await readModels(); };
    if (m.progress) {
      const { received, unpacking } = m.progress, part = Math.min(1, received / m.downloadBytes);
      const stage = unpacking ? 'Finishing download…' : received ? 'Downloading model…' : 'Preparing download…';
      const percent = new Intl.NumberFormat(niwcast.language.locale, { style: 'percent' }).format(part);
      return row(raw(m.name), stage, [
        el('div', { class: 's-download' }, el('progress', { class: 's-bar', max: 1, value: received ? part : null, 'aria-label': `Downloading ${m.name}` }),
          received ? el('small', {}, el('span', {}, `${mb(received)} of ${mb(m.downloadBytes)}`), el('span', {}, raw(percent))) : null),
        button('Cancel', go('cancelDownload'), { key: `model/${m.id}` })]);
    }
    return row(raw(m.name), m.summary, m.installed ? [el('span', { class: 's-value' }, raw(mb(m.installedBytes || m.downloadBytes))), button('Remove', go('remove'), { danger: true, key: `model/${m.id}`, label: `Remove ${m.name}` })]
        : [el('span', { class: 's-value' }, raw(mb(m.downloadBytes))), button('Download', go('download'), { key: `model/${m.id}`, label: `Download ${m.name}` })]);
  }),
  microphone: () => row('Microphone access required', 'Needed to record your dictation.', button('Open Windows Settings', () => act('openPrivacy', { page: 'privacy-microphone' }), { key: 'microphone' }), { tile: tile('warn', 'orange') }),
  welcome: () => row('Welcome guide', '', button('Show Again', () => act('welcome'), { key: 'welcome' })),
  ranking: () => row('Learned ranking', 'Learned privately from the results you pick.', button('Reset…', async () => {
    if (await ask('Reset learned ranking?', 'Results go back to their first order. This can’t be undone.', 'Reset', { danger: true })) act('resetRanking', {}, 'Learned ranking was reset.');
  }, { key: 'ranking', danger: true, disabled: state.ranked === false })),
  hyper() {
    const { key, quickPress, includesShift } = state.hyper;
    const set = (more) => act('setHyper', { key, quickPress, includesShift, ...more });
    const menu = (label, options, value, change, disabled) => {
      const m = el('select', { 'aria-label': label, 'data-key': label, disabled }, options.map(([v, text]) => el('option', { value: v, selected: v === value }, text)));
      m.addEventListener('change', () => change(m.value));
      return m;
    };
    const names = [['none', 'None'], ['capsLock', 'Caps Lock'], ['rightControl', 'Right Ctrl'], ['rightShift', 'Right Shift'], ['menu', 'Menu key']];
    const off = key === 'none';
    const name = names.find(([k]) => k === key)[1];
    return [
      row('Hyper Key', `Hold it as ${includesShift ? 'Ctrl + Alt + Shift + Win' : 'Ctrl + Alt + Win'} in Niwcast’s shortcuts.`, menu('Hyper Key', names, key, (v) => set({ key: v }))),
      row('Quick Press', 'When you tap the key without holding it.', menu('Quick Press', [['none', 'Does Nothing'], ['escape', 'Trigger Escape'], ...(off ? [] : [['original', `Trigger ${name}`]])], quickPress, (v) => set({ quickPress: v }), off), { off, why: 'Choose a Hyper Key first.' }),
      row('Include Shift', '', toggle(includesShift, (on) => set({ includesShift: on }), { disabled: off, label: 'Include Shift', key: 'shift' }), { off, why: 'Choose a Hyper Key first.' }),
      off ? null : hyperStatus(),
    ];
  },
  links: () => (state.links.length ? state.links.map((l) => row(l.title, l.text, el('button', { type: 'button', class: 's-remove', 'aria-label': `Stop allowing ${l.title}`, onclick: () => act('removeLink', { key: l.key }) }, drawing('close'))))
    : [el('div', { class: 's-list' }, 'None. A link from another app or a web page asks before it runs a command.')]),
  compactBar, snippetProblems,
  commands(page) {
    const all = commandsOn(page);
    const off = masterOff(page);
    return all.length > 12 ? filtered(page.id, 'Search commands', all, (c) => c.title, (c) => commandRow(c, off)) : all.map((c) => commandRow(c, off));
  },
  apps() {
    if (!apps) return [el('div', { class: 's-list' }, 'Reading your apps…')];
    const off = masterOff(pageOf('applications'));
    return filtered('apps', 'Search applications', apps, (a) => a.name, (a) => commandRow({ key: `app:${a.id}`, title: raw(a.name) }, off));
  },
};

// ---- Whole pages

function updateRow() {
  const u = state.update;
  const go = (method) => () => act(method);
  if (!state.updates) return row('Check for Updates', 'Updates aren’t set up yet.', button('Check', () => {}, { disabled: true, label: 'Check for updates' }), { off: true, why: 'Updates aren’t set up yet.' });
  if (u.stage === 'available') {
    return row(`Version ${u.version} is available.`, state.installed ? 'Niwcast checks its signature before anything is installed.' : 'This copy wasn’t installed with the setup file, so it can’t update itself.', button('Download', go('downloadUpdate'), { main: true, disabled: !state.installed, key: 'updates' }));
  }
  if (u.stage === 'downloading') return row(`Downloading version ${u.version}…`, '', [el('progress', { class: 's-bar', max: u.total || 1, value: u.received, 'aria-label': 'Downloading' }), button('Cancel', go('cancelUpdate'), { key: 'updates' })]);
  if (u.stage === 'ready') return row(`Version ${u.version} is ready.`, 'Niwcast closes, installs it and opens again.', button('Install and Restart', go('installUpdate'), { main: true, key: 'updates' }));
  const looked = state.updateChecked ? `Last checked ${ago(state.updateChecked)}` : 'Not checked yet';
  const help = { checking: 'Checking…', newest: 'This is the newest version.' }[u.stage] || raw(tr(looked));
  return row('Check for Updates', help, button(u.stage === 'failed' ? 'Try Again' : 'Check', go('checkUpdates'), { disabled: u.stage === 'checking', key: 'updates', label: 'Check for updates' }), { problem: u.stage === 'failed' ? u.message : '' });
}

const FULL = {
  permissions: () => [
    group('', [
      row('Microphone', 'Allows dictating text.', [allowed(state.allowed?.microphone), button('Open…', () => act('openPrivacy', { page: 'privacy-microphone' }), { label: 'Open microphone privacy', key: 'privacy/mic' })], { tile: tile('mic', 'pink', true) }),
      row('Camera', 'Allows the camera preview before a meeting.', [allowed(state.allowed?.webcam), button('Open…', () => act('openPrivacy', { page: 'privacy-webcam' }), { label: 'Open camera privacy', key: 'privacy/cam' })], { tile: tile('camera', 'red', true) }),
    ], 'Opens Windows Settings, where you choose which apps may use them. Windows needs no permission for pasting or for finding files. Apps running as administrator can’t be pasted into.'),
  ],
  sync() {
    const s = state.sync;
    const flip = async (on) => {
      if (on && !s.folder) { say('Choose a folder first.', true); return refresh(true); }
      const yes = on
        ? await ask('Turn on Sync?', 'Selected items will sync, but what starts with Windows and permissions stay on each PC.', 'Turn On', { icon: 'cloud' })
        : await ask('Turn off Sync?', 'This PC stops syncing. Its data, and the copy in the folder, stay as they are.', 'Turn Off', { icon: 'cloud' });
      return yes ? act('setSync', { on }) : refresh(true);
    };
    const when = (ms) => new Date(ms).toLocaleString(niwcast.language.locale, { dateStyle: 'medium', timeStyle: 'short' });
    const status = !s.enabled ? '' : s.error || (s.last ? `Last synced ${when(s.last)}` : 'Syncing…');
    const count = (id) => { const c = s.counts?.[id]; return s.enabled && c ? [tr`${c[0]} here, ${c[1]} in the folder`, c[0] < c[1] ? tr('Waiting on this PC') : c[0] > c[1] ? tr('Not all sent yet') : ''].filter(Boolean).join(' · ') : ''; };
    const about = (x) => { const text = [x.sensitive && tr('May hold private text. Off until you tick it.'), count(x.id)].filter(Boolean).join(' '); return text && raw(text); };
    const item = (x) => row(x.title, about(x), toggle(s.chosen.includes(x.id), (on) => act('setSyncCategory', { id: x.id, on }), { label: `Sync ${x.title}`, key: `sync/${x.id}` }));
    const basic = (x) => x.id === 'settings' || x.id === 'shortcuts';
    const may = state.sources.filter((x) => x.sync);
    const runs = state.sources.filter((x) => x.executable);
    const page = pageOf('sync');
    return [
      group('', [
        row('Sync with a folder', 'Sync content and shortcuts through a folder that OneDrive, Dropbox or another app keeps on each PC.', toggle(s.enabled, flip, { label: 'Sync with a folder', key: 'sync' }), { tile: lead(page), lead: true, problem: s.enabled && s.error ? s.error : '' }),
        row('Folder', s.folder ? raw(s.folder) : 'None chosen', [
          s.cloudFolder && !s.folder.startsWith(s.cloudFolder) ? button('Use OneDrive', () => act('useCloudFolder'), { key: 'onedrive' }) : null,
          button('Choose…', () => act('chooseSyncFolder'), { key: 'syncfolder', label: 'Choose the sync folder' })]),
        s.enabled ? row('Sync now', s.error ? '' : status, button(s.error ? 'Retry' : 'Sync', () => act('syncNow', {}, 'Syncing…'), { key: 'syncnow' })) : null,
      ], s.enabled ? '' : 'Choose what syncs before you turn Sync on. Niwcast makes its own “Niwcast Sync” folder inside the one you choose.'),
      s.enabled && setupGroup(state.sources.filter((x) => s.counts?.[x.id]?.[0]).map((x) => x.title)),
      s.problems?.length ? group('Left alone', s.problems.map((p) => row(p, '', null))) : null,
      group('Synced Content', may.filter((x) => !basic(x)).map(item), may.some((x) => x.sensitive) ? 'Items in the folder aren’t encrypted by Niwcast. Anyone who can open the folder can read them.' : ''),
      group('Synced Settings', may.filter(basic).map(item)),
      group('Not Synced', [el('ul', { class: 's-list' },
        [['API keys and passwords', 'They stay encrypted on this PC.'], ['Language', 'Each PC has its own.'], ['Launch at login and folders', 'Each PC has its own.'], ['Links you allowed', 'Each PC asks for itself.'],
          ...runs.map((x) => [x.title, 'It can run programs, so move it with a backup instead.'])].map(([t, why]) => el('li', {}, el('b', {}, t), raw(' · '), why)))]),
      s.devices.length ? group('Synced PCs', [...s.devices].sort((a, b) => (b.id === s.thisDevice) - (a.id === s.thisDevice) || b.lastSeen - a.lastSeen).map((d) => {
        const mine = d.id === s.thisDevice;
        const note = [mine ? 'This PC' : `Last seen ${when(d.lastSeen)}`, d.version && `Niwcast ${d.version}`].filter(Boolean).map(tr).join(' · ');
        if (!mine) {
          return row(raw(d.name), raw(note), button('Remove…', async () => {
            if (await ask(`Remove “${d.name}”?`, 'It stops syncing until sync is turned on there again. Its data stays.', 'Remove', { danger: true })) act('removePc', { id: d.id });
          }, { danger: true, key: `pc/${d.id}`, label: `Remove ${d.name}` }), { tile: tile('pc', 'gray') });
        }
        const name = el('input', { type: 'text', 'aria-label': 'Name of this PC', 'data-key': 'pcname', spellcheck: false, autocomplete: 'off', maxLength: 60 });
        name.defaultValue = s.name || d.name;
        onDone(name, () => act('renameThisPc', { name: name.value }));
        return row(raw(s.name || d.name), raw(note), name, { tile: tile('pc', 'gray') });
      })) : null,
      group('', [row('Delete Synced Data', 'Removes everything Niwcast stored in the folder. Each PC keeps its own data.', button('Delete…', async () => {
        if (await ask('Delete synced data?', 'This deletes Niwcast’s data and PCs from the folder and turns off sync. Data on each PC stays.', 'Delete', { danger: true })) act('deleteSyncData', {}, 'The synced data was deleted.');
      }, { danger: true, disabled: !s.folder, key: 'syncdelete', label: 'Delete synced data' }), { off: !s.folder, why: 'No folder is chosen.' })]),
    ];
  },
  backup() {
    const ticks = (list, isOn, change, key) => list.map((x) => el('label', { class: 's-row' }, check(isOn(x.id), (on) => { change(x.id, on); draw(); }, { key: `${key}/${x.id}` }), el('span', { class: 's-text' }, el('span', {}, x.title), x.help ? el('small', {}, x.help) : null)));
    // Shortcuts travel with the settings, as one line.
    const sources = state.sources.filter((x) => x.backup && x.id !== 'shortcuts').map((x) => ({ ...x, title: x.id === 'settings' ? 'Settings and Shortcuts' : x.title, help: x.sensitive ? 'May hold private text, saved unencrypted. Off until you tick it.' : x.executable ? 'Can run programs.' : '' }));
    const exporting = (id) => (sources.find((x) => x.id === id).sensitive ? draft.exportOn.has(id) : !draft.exportOff.has(id));
    const put = (set, id, on) => { if (on) set.add(id); else set.delete(id); };
    const b = draft.backup; const r = draft.raycast;
    const inFile = b.file ? Object.entries(b.file.categories).filter(([id]) => id !== 'shortcuts' || !b.file.categories.settings).sort(([x], [y]) => (y === 'settings') - (x === 'settings')).map(([id, c]) => ({ id, title: id === 'settings' ? 'Settings and Shortcuts' : c.title, help: `${c.count} ${c.count === 1 ? 'item' : 'items'}` })) : [];
    const kinds = [['snippets', 'Snippets'], ['quicklinks', 'Quicklinks'], ['clipboard', 'Clipboard History'], ['shortcuts', 'Shortcuts'], ['aliases', 'App aliases'], ['favorites', 'Favorites'], ['settings', 'Settings']].map(([id, title]) => ({ id, title }));
    const pass = el('input', { type: 'password', placeholder: 'Export password', 'aria-label': 'Passphrase', 'data-key': 'passphrase', autocomplete: 'off', disabled: !r.file?.valid });
    pass.addEventListener('input', () => { r.passphrase = pass.value; document.querySelector('[data-key=rayimport]').disabled = !pass.value; });
    pass.addEventListener('keydown', (e) => { if (e.key === 'Enter' && pass.value) document.querySelector('[data-key=rayimport]').click(); });
    if (r.passphrase) pass.value = r.passphrase;
    const work = async (what, fn) => {
      draft.busy = what; draw();
      try { await fn(); } catch (e) { say(message(e), true); }
      draft.busy = ''; await refresh(true);
    };
    const load = (confirmed) => work('backup', async () => {
      const answer = await ctx.call('importBackup', { categories: [...b.on], confirmed });
      if (answer.confirm) {
        if (await ask('Import items that can run programs?', 'This backup holds custom commands. Import them only if you made this backup yourself or trust who did.', 'Import', { danger: true, extra: whatRuns(answer) })) await load(true);
        return;
      }
      draft.report = { from: 'backup', ...answer };
      draft.backup = {};
    });
    return [
      draft.report ? group('Imported', [el('div', { class: 's-row' }, el('div', { class: 's-text' }, reportOf(draft.report)), button('Done', () => { draft.report = null; draw(); }, { key: 'reportdone' }))]) : null,
      draft.report ? setupGroup(draft.report.applied.filter(([, n]) => n).map(([title]) => title)) : null,
      group('Export', [
        row('Export Backup', 'The ticked items, as one .niwcast file.', button('Export…', () => work('export', async () => {
          const done = await ctx.call('exportBackup', { categories: sources.map((x) => x.id).filter(exporting) });
          if (done) say(done.count === 1 ? tr`Saved 1 item to ${done.name}.` : tr`Saved ${done.count} items to ${done.name}.`);
        }), { disabled: Boolean(draft.busy) || !sources.some((x) => exporting(x.id)), key: 'export' })),
        ticks(sources, exporting, (id, on) => (sources.find((x) => x.id === id).sensitive ? put(draft.exportOn, id, on) : put(draft.exportOff, id, !on)), 'export'),
      ]),
      group('Not Included', [el('ul', { class: 's-list' }, [['API keys and passwords', 'They stay encrypted on this PC.'], ['AI Chat History', 'Conversations stay on the PC that had them.'], ['Chat Presets', 'Standing instructions must never arrive on another PC unread.'], ['Quick Actions', 'An import must never change what an action does to your text.'],
        ['MCP Servers', 'A server runs code and depends on credentials saved on this PC.'], ['Dictation', 'Models and microphone access belong to this PC.'], ['Links you allowed', 'Each PC asks for itself.'], ['Sync folder', 'Choose it on each PC.']].map(([t, why]) => el('li', {}, el('b', {}, t), raw(' · '), why)))]),
      group('Import', [
        row('Backup File', b.file ? raw(b.file.name) : 'A .niwcast file exported from Niwcast.', button('Choose…', () => work('choose', async () => {
          const file = await ctx.call('chooseBackup');
          if (file) draft.backup = { file, on: new Set(Object.keys(file.categories).filter((id) => !state.sources.find((x) => x.id === id)?.executable)) };
        }), { disabled: Boolean(draft.busy), key: 'choosebackup', label: 'Choose a backup file' })),
        b.file ? ticks(inFile, (id) => b.on.has(id), (id, on) => put(b.on, id, on), 'import') : null,
        b.file ? row('Import', 'Adds to what is here. Notes and snippets with the same name are both kept, and other matching items are replaced. Nothing is deleted.', button(draft.busy === 'backup' ? 'Importing…' : 'Import', () => load(false), { main: true, disabled: Boolean(draft.busy) || !b.on.size, key: 'importbackup' })) : null,
      ]),
      group('Import from Raycast', [
        row('Raycast Export', !r.file ? 'A .rayconfig file from Raycast 2.0 or later.' : r.file.valid ? r.file.name : `${r.file.name} isn’t a Raycast export.`, button('Choose…', () => work('choose', async () => {
          const file = await ctx.call('chooseRaycast');
          if (file) draft.raycast = { file, passphrase: '', on: new Set(['snippets', 'quicklinks', 'shortcuts', 'aliases', 'favorites', 'settings']) };
        }), { disabled: Boolean(draft.busy), key: 'chooseraycast', label: 'Choose a Raycast export' })),
        r.file?.valid ? ticks(kinds, (id) => r.on.has(id), (id, on) => put(r.on, id, on), 'raycast') : null,
        row('Passphrase', '', [pass, r.file?.valid ? eye(pass, 'passphrase') : null], { off: !r.file?.valid, why: 'Choose an export first.' }),
        r.file?.valid ? row('Import', '', button(draft.busy === 'raycast' ? 'Importing…' : 'Import', () => work('raycast', async () => {
          const answer = await importRaycast(r.passphrase, [...r.on]);
          if (!answer) return;
          draft.report = { from: 'raycast', ...answer };
          draft.raycast = {};
        }), { main: true, disabled: Boolean(draft.busy) || !r.on.size || !r.passphrase, key: 'rayimport' })) : null,
        state.raycastRunning ? row('Raycast is running', 'Quit it to avoid shortcut conflicts.', button('Quit Raycast', () => work('quit', async () => {
          if (!await ctx.call('quitRaycast')) say('Raycast is still running. Quit it from its icon in the system tray.', true);
        }), { disabled: Boolean(draft.busy), key: 'quitraycast' }), { tile: tile('warn', 'orange') }) : null,
      ], state.raycastRunning ? '' : 'Unset matching Raycast shortcuts to avoid conflicts.'),
      group('Settings File', [row('Settings file', 'Edit it by hand and your changes apply as soon as you save. Shortcuts and aliases are in it too.', button('Show in File Explorer', () => act('revealSettingsFile'), { key: 'reveal' }))]),
    ];
  },
  about: () => [
    group('', [el('div', { class: 's-about' }, el('img', { src: '../../logo.svg', alt: '' }), el('h2', {}, 'Niwcast'), el('p', {}, `Version ${state.version}`), el('p', {}, 'A launcher for Windows. Fast, lightweight, and free software.'))]),
    group('', [updateRow()]),
    group('Support', [row('Sponsor Niwcast', 'Niwcast is free. Sponsoring helps to keep it going.', button('Sponsor on GitHub', () => act('sponsor'), { key: 'sponsor' }))]),
    group('Links', [row('Website', '', button('Open…', () => act('website'), { key: 'website', label: 'Open the website' }))]),
    group('Credits', [row('Tinycast', 'Much of Niwcast is ported from Tinycast, an open source launcher for the Mac.', button('Open on GitHub', () => act('openSource'), { key: 'source' })),
      row('Licence', 'Niwcast is free software under the GNU Affero General Public License, version 3.', null),
      row('Dictionary', 'Open English WordNet, CC BY 4.0.', null), row('Note editor', 'CodeMirror, MIT licence.', null), row('Typeface', 'Inter, SIL Open Font License.', null)]),
  ],
};

function drawPage(page) {
  if (FULL[page.custom]) return FULL[page.custom]();
  const parts = [];
  let grey = false;
  const commands = commandsOn(page);
  if (page.banner) parts.push(el('div', { class: 's-banner', role: 'note' }, drawing('info'), el('div', {}, el('strong', {}, page.banner[0]), el('p', {}, page.banner[1]))));
  const why = page.closed ? 'Not done for now, because Windows already has this.' : LATER;
  page.groups.forEach((g, i) => {
    if (g.custom === 'commands' && !commands.length) return;
    if (g.when && state.areas.find((a) => a.id === 'general')?.settings[g.when[0]] !== g.when[1]) return;
    if (g.custom === 'snippetProblems') { if (problems.length) parts.push(group('', snippetProblems())); return; }
    if (g.custom === 'dictationModels' && !models.length) return;
    if (g.custom === 'list' && !listed[g.list]?.length && !(listed[g.list] && LISTS[g.list].none)) return;
    const dimmed = (found, r) => dimRow(page, i, r, found);
    const rows = g.custom ? dimmed(CUSTOM[g.custom](g.list ? g : page), g) : g.rows.map((r, n) => dimmed(drawRow(r, n), r));
    function drawRow(r, n) {
      if (r.custom) return r.custom === 'microphone' && !microphoneBlocked ? null : CUSTOM[r.custom](r);
      const more = i === 0 && n === 0 && !g.title && page.id !== 'general' ? { tile: lead(page), lead: true } : {};
      const hit = placed.rows.get(r);
      if (hit) return fieldRow(hit, { ...more, title: r[0], help: r[1], kind: r[2] });
      const other = missing(r, { why, ...more, page, closed: page.closed });
      grey ||= other.classList.contains('off');
      return other;
    }
    parts.push(group(g.title, rows, g.footer, g.join && parts.at(-1)?.querySelector('h2')?.textContent === tr(g.title)));
  });
  const extras = placed.extras.get(page) || [];
  if (extras.length) parts.push(group('More', extras.map((f) => dimRow(page, 1, [f.field.label], fieldRow(f)))));
  if (grey && !page.closed) parts.push(el('p', { class: 's-foot' }, 'Greyed-out settings aren’t available yet.'));
  return parts;
}

// ---- Drawing

let drawnTab = null;
function draw() {
  const page = pageOf(tab) || PAGES[0];
  tab = page.id;
  const main = $('main');
  const focus = $('page').contains(document.activeElement) ? document.activeElement.dataset.key : null;
  const top = main.scrollTop;
  stopRecording.now?.();
  $('title').textContent = tr(page.title);
  document.title = tr('Niwcast Settings');
  $('find').placeholder = tr('Search');
  $('page').replaceChildren(...drawPage(page).filter(Boolean));
  const fresh = drawnTab !== tab;
  main.scrollTop = fresh ? 0 : top;
  drawnTab = tab;
  if (focus) $('page').querySelector(`[data-key="${CSS.escape(focus)}"]`)?.focus({ preventScroll: true });
  drawTabs();
  drawMoves();
  if (page.id === 'dictation' && fresh) { readModels(); readMicrophone(); }
  if (page.id === 'file-search' && fresh) readIndex();
  if (fresh) readLists();
  if (['applications', 'clipboard', 'navigation'].includes(page.id) && !apps) {
    ctx.call('apps').then((list) => { apps = list.sort((a, b) => a.name.localeCompare(b.name)); if (['applications', 'clipboard', 'navigation'].includes(tab)) draw(); }).catch((e) => say(message(e), true));
  }
}
function tabButton(page, more = {}) {
  return el('button', { type: 'button', class: 's-tab', 'aria-current': !more.crumb && page.id === tab ? 'page' : null, 'data-tab': page.id, onclick: () => show(page.id, more.row) },
    tile(page.icon, page.tint), el('span', {}, more.title || page.title, more.crumb ? el('small', {}, more.crumb) : null));
}
function drawTabs() {
  const words = $('find').value.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const box = $('tabs');
  const top = box.scrollTop;
  const focus = box.contains(document.activeElement) ? document.activeElement.dataset.tab : null;
  if (!words.length) {
    box.replaceChildren(...sections().flatMap((s) => [el('h2', {}, s.section), ...s.pages.map((p) => tabButton(p))]));
  } else {
    const hits = searchAll(words);
    box.replaceChildren(...(hits.length ? [el('h2', {}, 'Results'), ...hits.map(({ page, row, title, crumb }) => tabButton(page, { row, title, crumb }))] : [el('p', { class: 's-nothing' }, `No results for “${$('find').value.trim()}”`)]));
  }
  box.scrollTop = top;
  if (focus && !words.length) box.querySelector(`[data-tab="${CSS.escape(focus)}"]`)?.focus({ preventScroll: true });
  // Only a new page brings its entry into view, so the list stays where the person scrolled it.
  if (!words.length && drawTabs.last !== tab) { drawTabs.last = tab; box.querySelector('[aria-current]')?.scrollIntoView({ block: 'nearest' }); }
}
function searchAll(words) {
  const hits = [];
  for (const section of sections()) {
    for (const page of section.pages) {
      const add = (title, group, notes, row) => {
        const score = searchScore(words, [tr(title), title], [notes || '', tr(group || ''), tr(page.title)], !row);
        if (score) hits.push({ page, row, title, crumb: [section.section, row ? page.title : null, group].filter(Boolean).map(tr).join(' › '), score });
      };
      add(page.title, '', page.words);
      for (const [title, notes] of page.find || []) add(title, '', notes, title);
      for (const g of page.groups || []) {
        for (const [title, notes] of g.find || []) add(title, g.title, notes, title);
        for (const r of g.rows || []) if (!isGrey(page, r)) add(r.title || r[0], g.title, r.custom ? r.words : `${r[3]} ${r[1]}`, r.title || r[0]);
      }
      for (const { field } of placed.extras.get(page) || []) add(field.label, 'More', field.help, field.label);
      for (const c of placed.commands.get(page) || []) add(c.title, 'Commands', '', c.title);
    }
  }
  return hits.sort((a, b) => b.score - a.score).slice(0, 50);
}
function show(id, rowTitle, moving) {
  const to = pageOf(id) ? id : 'general';
  if (!moving) remember(to);
  tab = to;
  draw();
  if (!rowTitle) return;
  const target = [...document.querySelectorAll('#page [data-row]')].find((r) => r.dataset.row === rowTitle)
    || [...document.querySelectorAll('#page h2')].find((h) => same(h.textContent, tr(rowTitle)));
  if (!target) return;
  target.scrollIntoView({ block: 'center' });
  target.classList.add('found');
}

// ---- Keyboard

$('find').addEventListener('input', drawTabs);
$('find').addEventListener('keydown', (e) => {
  if (e.key === 'ArrowDown') { e.preventDefault(); $('tabs').querySelector('button')?.focus(); }
  if (e.key === 'Enter' && $('find').value.trim()) $('tabs').querySelector('button')?.click();
});
$('tabs').addEventListener('keydown', (e) => {
  const list = [...$('tabs').querySelectorAll('button')];
  const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
  if (!step) return;
  e.preventDefault();
  const next = list.indexOf(document.activeElement) + step;
  if (next < 0) { $('find').focus(); return; }
  if (!list[next]) return;
  const { tab: id } = list[next].dataset;
  if (!$('find').value.trim()) list[next].click();
  // The list was drawn again.
  const now = $('find').value.trim() ? list[next] : $('tabs').querySelector(`[data-tab="${CSS.escape(id)}"]`);
  now.focus();
  now.scrollIntoView({ block: 'nearest' });
});
addEventListener('keydown', (e) => {
  if (stopRecording.now || document.querySelector('dialog[open]')) return;
  if (e.ctrlKey && e.key.toLowerCase() === 'f') { e.preventDefault(); $('find').focus(); $('find').select(); }
  if (e.key === 'Escape') {
    if ($('find').value) { $('find').value = ''; drawTabs(); $('find').focus(); } else ctx.close();
  }
  if (e.ctrlKey && e.key.toLowerCase() === 'w') ctx.close();
  if (e.altKey && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) { e.preventDefault(); move(e.key === 'ArrowLeft' ? 'back' : 'forward'); }
});
addEventListener('pagehide', () => { ctx.call('record', { on: false }).catch(() => {}); });
addEventListener('focus', () => refresh());

// The side buttons of a mouse.
addEventListener('mouseup', (e) => { if (e.button === 3 || e.button === 4) { e.preventDefault(); move(e.button === 3 ? 'back' : 'forward'); } });
setInterval(() => { if (tab === 'permissions' && !document.hidden) refresh(); }, 2000);

$('glass').append(drawing('search'));
ctx.on('changed', () => refresh());
ctx.on('synced', () => refresh());
dictation.on('models', readModels);
files.on('files', readIndex);
ctx.on('show', ({ tab: id }) => { if (state) show(id); });
(async () => {
  await refresh(true);
  if (state) show(state.tab || 'general');
})();
