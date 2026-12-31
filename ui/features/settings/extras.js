'use strict';
// Rows that look different from a plain switch or menu, and how the settings pages behave. After Tinycast (AGPL-3.0):
// Features/Settings/{SettingsHistory,SettingsSearchCatalog,FeatureSetup,FeatureSetupReview}.swift, Settings/Panes/{GeneralSettingsView,
// CompactShortcutsSection}.swift, AI/Settings/SystemPromptEditor.swift, Launcher/Settings/{AppPickerPopover,LauncherItemsSection}.swift.
const general = () => state.areas.find((a) => a.id === 'general')?.settings || {};

// ---- Which rows wait for another one

/** Each of these does nothing until the row it names is on. A menu counts as on when it isn't set to its "off" value. */
const NEEDS = {
  'Show Formatting Bar': 'Render Markdown', 'Only join known meeting services': 'Auto Join Meetings', 'Confirm before joining': 'Auto Join Meetings',
  'Show Upcoming Events': 'Calendar in System Tray', 'Only show events with meetings': 'Calendar in System Tray',
  'Hide when there are no upcoming events': 'Calendar in System Tray', 'Hide Current Event': 'Calendar in System Tray',
  'System prompt': 'Send a system prompt', 'Add MCP Server': 'Enable MCP servers', 'Your servers': 'Enable MCP servers',
  'Add Custom Command': 'Enable custom commands', 'Custom Commands': 'Enable custom commands', 'Import Raycast Scripts': 'Enable custom commands',
  'Upcoming meetings in launcher': 'Show in launcher',
};
/** Pages whose first switch doesn't rule the rest of the page. */
const FREE = new Set(['general', 'widgets', 'window-management']);
function valueOf(page, title) {
  const hit = [...placed.rows].find(([r]) => r[0] === title && page.groups?.some((g) => g.rows?.includes(r)))?.[1];
  return hit?.area.settings?.[hit.field.key];
}
const isOff = (value) => value === false || value === 'disabled' || value === 'off' || value === '0';
/** Where the rows beside the switch work without it, such as setting up a provider first. */
const READY_FIRST = new Set(['ai', 'extensions']);
function masterOff(page) {
  const first = page.groups?.[0]?.rows?.[0];
  return Array.isArray(first) && first[2] === 'toggle' && !FREE.has(page.id) && valueOf(page, first[0]) === false;
}
function dimRow(page, at, r, found) {
  const title = Array.isArray(r) ? r[0] : r.title;
  if (page.closed || (at === 0 && page.groups[0].rows?.[0] === r)) return found;
  const wait = NEEDS[title];
  if (at === 0 && READY_FIRST.has(page.id)) return found;
  const customPart = page.id === 'commands' && at > 1;
  if ((masterOff(page) && !customPart) || (wait && isOff(valueOf(page, wait))) || (customPart && r[0] === 'Show in launcher' && isOff(valueOf(page, 'Enable custom commands')))) {
    for (const node of [found].flat(Infinity)) if (node?.classList) { node.classList.add('dim'); node.inert = true; }
  }
  return found;
}
/** Nothing here provides this row yet. */
function isGrey(page, r) {
  if (r.custom === 'microphone') return !microphoneBlocked;
  if (!Array.isArray(r) || page.closed) return Boolean(page.closed);
  return !placed.rows.has(r) && !(r[2].startsWith('button') && (BUTTONS[r[0]]?.[0]() || commandNamed(page, [r[0], ...(r[4] || [])])));
}

// ---- Lists with a search field, and icons

/** Only the rows change while typing, so the field keeps its place and its focus. */
function filtered(key, prompt, items, textOf, rowOf) {
  const find = el('input', { type: 'text', class: 's-filter', placeholder: prompt, 'aria-label': prompt, 'data-key': `filter/${key}`, spellcheck: false, autocomplete: 'off' });
  find.defaultValue = draft.filters[key] || '';
  const box = el('div', { class: 's-rows' });
  const list = () => {
    const words = find.value.trim().toLowerCase().split(/\s+/).filter(Boolean);
    const hits = items.filter((x) => { const text = tr(textOf(x)).toLowerCase(); return words.every((w) => text.includes(w)); });
    box.replaceChildren(...hits.slice(0, 200).map(rowOf), ...(hits.length ? [] : [el('div', { class: 's-list' }, raw(tr`No matches for “${find.value.trim()}”.`))]),
      ...(hits.length > 200 ? [el('div', { class: 's-list' }, `And ${hits.length - 200} more. Type a name to find them.`)] : []));
  };
  find.addEventListener('input', () => { draft.filters[key] = find.value; find.defaultValue = find.value; list(); });
  list();
  return [el('div', { class: 's-row' }, find), box];
}
const icons = new Map(); // app id to its picture, or null for none
const seen = new IntersectionObserver((all) => {
  for (const { isIntersecting, target } of all) if (isIntersecting) { seen.unobserve(target); fillIcon(target); }
});
async function fillIcon(box) {
  const { app } = box.dataset;
  if (!icons.has(app)) icons.set(app, window.__TAURI__.core.invoke('icon', { id: `app:${app}` }).catch(() => null));
  const picture = await icons.get(app);
  if (typeof picture === 'string') box.replaceChildren(el('img', { src: picture, alt: '' }));
}
function appIcon(app) {
  const box = el('span', { class: 's-app', 'data-app': app?.id }, niwcast.drawing('app'));
  if (app) seen.observe(box);
  return box;
}
const fileOf = (app) => (/\.exe$/i.test(app.path || '') ? app.path.split(/[\\/]/).pop() : null);
const appOfFile = (file) => apps?.find((a) => fileOf(a)?.toLowerCase() === file.toLowerCase());

/** Tinycast's list of installed apps, instead of a file window. */
function pickApp({ area, field }, taken, save) {
  const box = el('dialog', { class: 'd-box s-picker', 'aria-labelledby': 'box-title' });
  const known = new Set(taken.map((t) => t.toLowerCase()));
  // One program can have several entries, and a Store app names no file.
  const offered = [...new Map((apps || []).filter((a) => fileOf(a) && !known.has(fileOf(a).toLowerCase())).map((a) => [fileOf(a).toLowerCase(), a])).values()];
  const choice = (a) => el('button', { type: 'button', class: 's-row', onclick: () => { box.close(); save([...taken, fileOf(a)]); } }, appIcon(a), el('span', { class: 's-text' }, el('span', {}, raw(a.name)), el('small', {}, raw(fileOf(a)))));
  draft.filters.pick = '';
  box.append(...dialogParts({
    title: 'Add Application', extra: el('div', { class: 's-card' }, filtered('pick', 'Search applications', offered, (a) => a.name, choice)),
    buttons: [button('Cancel', () => box.close()), button('Choose a File…', () => { box.close(); act('addToList', { area: area.id, key: field.key, kind: 'app' }); })],
  }));
  document.body.append(box);
  box.addEventListener('close', () => box.remove());
  box.showModal();
  box.querySelector('input').focus();
}

// ---- Folders

/** What "Restore Defaults" puts back. */
const START = { appFolders: '', fileSearchScopes: '~', fileSearchIgnorePatterns: '' };
const OPEN_FOLDER = { snippetsFolder: () => texts.call('snippets.folder'), notesFolder: () => texts.call('notes.folder') };
const missingOf = new Map();
/** The folders of a setting that aren't there. Asked for once for each value, and the page is drawn again if there are any. */
function missingIn(key, area, field) {
  const value = `${key}=${area.settings?.[field.key]}`;
  if (!missingOf.has(value)) {
    missingOf.set(value, new Set());
    ctx.call('missing', { area: area.id, key: field.key }).then((gone) => { if (gone.length) { missingOf.set(value, new Set(gone)); if (!busyTyping()) draw(); } }).catch(() => {});
  }
  return missingOf.get(value);
}
function ago(ms) {
  const minutes = Math.round((Date.now() - ms) / 60000);
  const say = new Intl.RelativeTimeFormat(niwcast.language.locale, { numeric: 'auto' });
  return minutes < 60 ? say.format(-minutes, 'minute') : minutes < 60 * 24 ? say.format(-Math.round(minutes / 60), 'hour') : say.format(-Math.round(minutes / 1440), 'day');
}
function indexText(index) {
  const items = index.count === 1 ? tr('1 item') : tr`${index.count.toLocaleString(niwcast.language.locale)} items`;
  if (!index.on) return 'Not indexed';
  if (index.building) return raw(tr(`Indexing… ${items}`));
  if (index.failed) return 'The last build failed';
  return raw([tr(items), index.built && tr(`Built ${ago(index.built)}`)].filter(Boolean).join(' · '));
}
const snippetProblems = () => problems.map((p) => row('A snippet couldn’t be loaded', raw(p), button('Retry', () => readLists(), { key: 'snippets/retry' }), { tile: tile('warn', 'orange') }));

// ---- Controls with their own look

const segments = (field, value, save, key, choices) => el('div', { class: 's-segments', role: 'radiogroup', 'aria-label': field.label }, choices.map(([v, label, shown, className]) => el('button', {
  type: 'button', role: 'radio', class: className || '', 'aria-checked': String(String(value) === v), 'aria-label': label, title: label, 'data-key': `${key}/${v}`, onclick: () => save(v),
}, shown)));
const picture = (compact) => el('span', { class: `s-mode${compact ? ' slim' : ''}`, 'aria-hidden': 'true' }, el('i', {}, el('b'), compact ? null : [el('u'), el('u'), el('u'), el('u')]));
function eye(box, key) {
  const draw = (on) => { box.type = on ? 'text' : 'password'; look.classList.toggle('on', on); look.setAttribute('aria-label', tr(on ? 'Hide' : 'Show')); look.title = tr(on ? 'Hide' : 'Show'); };
  const look = el('button', { type: 'button', class: 's-remove', 'data-key': `${key}/eye`, onclick: () => draw(box.type === 'password') }, drawing('eye'));
  draw(false);
  return look;
}
/** By the key of the setting. */
const OWN_LOOK = {
  windowMode: ({ field, value, save, key }) => segments(field, value, save, key, [['compact', 'Compact', [picture(true), el('span', {}, 'Compact')], 'pic'], ['expanded', 'Expanded', [picture(false), el('span', {}, 'Expanded')], 'pic']]),
  interfaceSize: ({ field, value, save, key, options }) => segments(field, value, save, key, options.map(([v, label], i) => [v, label, raw('Aa'), `aa${i}`])),
  emojiSkinTone: ({ field, value, save, key, options }) => segments(field, value, save, key, options.map(([v, text]) => [v, { none: 'None', light: 'Light', mediumLight: 'Medium-Light', medium: 'Medium', mediumDark: 'Medium-Dark', dark: 'Dark' }[v] || v, raw(text)])),
  emojiColumns: ({ field, value, save, key, options }) => segments(field, value, save, key, options.map(([v, text]) => [v, text, raw(text)])),
  numberFormat({ field, value, save, key, options }) {
    const sample = (v) => new Intl.NumberFormat(v === 'english' ? 'en-US' : undefined, { minimumFractionDigits: 2 }).format(1234567.89);
    const menu = el('select', { 'aria-label': field.label, 'data-key': key }, options.map(([v, text]) => el('option', { value: v, selected: value === v }, raw(`${tr(text)} (${sample(v)})`))));
    menu.addEventListener('change', () => save(menu.value));
    return menu;
  },
  /** Blurred until asked for, so opening Settings while sharing the screen gives nothing away. */
  systemPrompt({ field, value, save, key }) {
    const text = String(value || '');
    const box = el('textarea', { rows: 5, 'aria-label': field.label, 'data-key': key, spellcheck: true });
    box.defaultValue = text;
    let sent = text;
    box.addEventListener('blur', () => { if (box.value !== sent) { sent = box.value; save(box.value); } else if (waiting) refresh(); });
    box.addEventListener('keydown', (e) => { if (e.key === 'Escape' && box.value !== sent) { e.stopPropagation(); box.value = sent; } });
    const look = el('button', { type: 'button', class: 's-remove', disabled: !text.trim(), 'data-key': `${key}/eye`, onclick: () => hide(draft.prompt) }, drawing('eye'));
    const hide = (on) => {
      draft.prompt = !on;
      box.readOnly = on; box.tabIndex = on ? -1 : 0;
      box.classList.toggle('blur', on); look.classList.toggle('on', !on);
      const label = tr(on ? 'Show the prompt' : 'Hide the prompt');
      look.setAttribute('aria-label', label); look.title = label;
    };
    hide(Boolean(text.trim()) && !draft.prompt);
    return el('div', { class: 's-prompt' }, el('div', {}, el('small', {}, text.trim() ? 'Added to every message' : 'Nothing added'), look), box);
  },
};
/** Switches that ask before they turn on, by the key of the setting. */
const CONSENT = {
  snippetsEnabled: askSnippets,
  'dictation/enabled': () => ask('Enable Dictation?', 'Dictation needs microphone access. Audio is processed on this PC.', 'Continue', { icon: 'wave' }),
};

/** One row for each button, a command only once, and "Off" beside one whose feature is off. */
function compactBar() {
  const area = state.areas.find((a) => a.id === 'general');
  const slots = area.schema.filter((f) => /^barButton/.test(f.key));
  const options = slots[0].control.options || Object.values(slots[0].control)[0]?.options || [];
  const all = options.filter(([id]) => id);
  const chosen = slots.map((f) => area.settings[f.key]).filter((id, i, list) => id && list.indexOf(id) === i);
  const find = (id) => state.areas.flatMap((a) => a.commands.map((c) => [a.id === 'niwcast' ? `cmd:${c.id}` : `f:${a.id}/${c.id}`, c])).find(([row]) => row === id)?.[1];
  const save = (list) => doing(async () => {
    for (const [i, f] of slots.entries()) if ((area.settings[f.key] || '') !== (list[i] || '')) await ctx.call('setField', { area: 'general', key: f.key, value: list[i] || '' });
  });
  const menu = (label, key, given, first, change) => {
    const on = given.filter(([id]) => find(id)); const off = given.filter(([id]) => !find(id));
    const list = (some) => some.map(([id, title]) => el('option', { value: id, selected: id === first }, title));
    const m = el('select', { 'aria-label': label, 'data-key': key }, first ? null : el('option', { value: '', selected: true }, label), list(on), off.length ? el('optgroup', { label: tr('Off') }, list(off)) : null);
    m.addEventListener('change', () => m.value && change(m.value));
    return m;
  };
  const swap = (i, j) => { const next = [...chosen]; [next[i], next[j]] = [next[j], next[i]]; return save(next); };
  const rows = chosen.map((id, i) => {
    const title = all.find(([x]) => x === id)?.[1] || id;
    return el('div', { class: 's-row' }, symbolTile(find(id)?.symbol),
      el('div', { class: 's-text' }, menu(title, `bar/${i}`, all.filter(([x]) => x === id || !chosen.includes(x)), id, (next) => save(chosen.map((x) => (x === id ? next : x))))),
      el('div', { class: 's-end' }, find(id) ? null : el('span', { class: 's-value' }, 'Off'), small('up', `Move ${title} up`, i > 0 && (() => swap(i, i - 1)), { key: `bar/${i}/up` }),
        small('up', `Move ${title} down`, i < chosen.length - 1 && (() => swap(i, i + 1)), { key: `bar/${i}/down`, turn: true }), small('close', `Remove ${title}`, () => save(chosen.filter((x) => x !== id)), { key: `bar/${i}/remove` })));
  });
  const left = all.filter(([id]) => !chosen.includes(id));
  if (chosen.length < slots.length && left.length) rows.push(el('div', { class: 's-row' }, menu('Add Shortcut', 'bar/add', left, null, (id) => save([...chosen, id]))));
  return rows;
}

function hyperStatus() {
  const { blocked, tools } = state.hyper;
  const what = blocked ? 'Blocked' : stopRecording.now ? 'Paused' : 'Active';
  const help = blocked ? 'Windows refused to let Niwcast watch the keyboard.' : tools?.length ? `${tools.join(' and ')} can change keys too. If the Hyper Key doesn’t work, look there first.` : '';
  return row('Status', help, [el('span', { class: blocked ? 's-bad' : 's-value' }, what), button('Restart', () => act('restartHyper', {}, 'The Hyper Key was restarted.'), { key: 'hyper/restart', label: 'Restart Hyper Key' })]);
}
const allowed = (on) => (typeof on === 'boolean' ? el('span', { class: on ? 's-value' : 's-bad' }, on ? 'Granted' : 'Not granted') : null);

function setupGroup(titles) {
  const rows = setupRows(state, titles, (field) => act('setField', field)).map((r) => row(...r));
  return rows.length ? group('Finish setup on this PC', rows) : null;
}

// ---- Back and forward

const moves = { back: [], forward: [] };
function remember(to) {
  if (to === tab || !drawnTab) return;
  moves.back.push(tab);
  moves.forward = [];
}
function move(way) {
  const to = moves[way].pop();
  if (!to) return;
  moves[way === 'back' ? 'forward' : 'back'].push(tab);
  show(to, null, true);
}
function drawMoves() {
  const one = (way, label) => el('button', { type: 'button', class: 's-remove', 'aria-label': label, title: label, disabled: !moves[way].length, 'data-move': way, onclick: () => move(way) }, drawing(way));
  const focus = $('moves').contains(document.activeElement) && document.activeElement.dataset.move;
  $('moves').replaceChildren(one('back', 'Back'), one('forward', 'Forward'));
  if (focus) $('moves').querySelector(`[data-move=${focus}]`).focus();
}

// ---- Search

/** 0 when the word isn't there. Letters may be left out, and one may be wrong in a word of four or more. */
function wordScore(word, text) {
  const at = text.indexOf(word);
  if (at === 0) return 100;
  if (at > 0) return /[\p{L}\p{N}]/u.test(text[at - 1]) ? 60 : 80;
  let best = 0;
  for (const part of text.split(/[^\p{L}\p{N}]+/u)) {
    if (part[0] !== word[0] || word.length < 3) continue;
    let i = 0;
    for (const c of part) if (c === word[i]) i += 1;
    if (i === word.length && word.length * 2 >= part.length) best = Math.max(best, 40);
    if (word.length > 3 && [-1, 0, 1].some((n) => oneOff(word, part.slice(0, word.length + n)))) best = Math.max(best, 30);
  }
  return best;
}
/** Whether one letter changed, added, dropped, or swapped with its neighbour makes them equal. */
function oneOff(a, b) {
  if (Math.abs(a.length - b.length) > 1) return false;
  let i = 0;
  while (i < a.length && a[i] === b[i]) i += 1;
  const rest = (x, n) => x.slice(i + n);
  return rest(a, 1) === rest(b, 1) || rest(a, 1) === rest(b, 0) || rest(a, 0) === rest(b, 1) || (a[i] === b[i + 1] && a[i + 1] === b[i] && rest(a, 2) === rest(b, 2));
}
/** Every word must be somewhere. One found in the title counts for more, and a page for more than its rows. */
function searchScore(words, titles, others, isPage) {
  let inTitle = 0; let sum = 0;
  for (const word of words) {
    const hit = Math.max(...titles.map((t) => wordScore(word, t.toLowerCase())));
    if (hit) { inTitle += 1; sum += hit; } else if (!others.some((o) => wordScore(word, o.toLowerCase()))) return 0;
  }
  return 1 + sum + (inTitle === words.length ? 20000 : inTitle ? 10000 : 0) + (isPage ? 5000 : 0);
}
