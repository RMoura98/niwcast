'use strict';
const { invoke } = window.__TAURI__.core;
const $ = (id) => document.getElementById(id);
const el = (tag, cls, text) => {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text != null) node.textContent = text;
  return node;
};

const { SHAPES, drawing } = window.niwcast;

const VIEWS = {
  root: 'Search for apps and commands…',
  clipboard: 'Type to filter entries…',
  emoji: 'Search emoji and symbols…',
  calculator: 'Search calculations…',
  fallbacks: 'Search fallbacks…',
};
let COLUMNS = 8;
// The menu at the top right of a page. Titles and order from Tinycast (AGPL-3.0):
// Tinycast/Features/Clipboard/Model/ClipboardFilter.swift and Tinycast/Features/Emoji/Model/EmojiCatalog.swift
const FILTERS = {
  clipboard: [
    ['all', 'All Types', 'types', 'Clipboard history is empty'],
    ['text', 'Text Only', 'text', 'No text in clipboard history'],
    ['image', 'Images Only', 'image', 'No images in clipboard history'],
    ['file', 'Files Only', 'file', 'No files in clipboard history'],
    ['color', 'Colors Only', 'dropper', 'No colors in clipboard history'],
    ['link', 'Links Only', 'link', 'No links in clipboard history'],
    ['email', 'Emails Only', 'at', 'No email addresses in clipboard history'],
  ],
  emoji: [
    ['all', 'All Categories', 'grid'],
    ...[['Pinned', 'pin'], ['Frequently Used', 'clock'], ['Smileys & People', 'emoji'], ['Animals & Nature', 'paw'],
      ['Food & Drink', 'food'], ['Activity', 'game'], ['Travel & Places', 'plane'], ['Objects', 'bulb'], ['Symbols', 'hash'],
      ['Flags', 'flag'], ['Arrows', 'arrow'], ['Currency', 'money'], ['Math', 'root'], ['Shapes & Punctuation', 'triangle'],
      ['CJK Symbols', 'globe'], ['Keys & Technical', 'key']].map(([title, symbol]) => [title, title, symbol, 'No emoji found']),
  ],
};
let trail = []; // The screens to go back to, with their search text and selected row.
let filter = 'all';
// A feature's own view sets its menu with `ctx.filter`.
const filters = () => custom?.filters ?? FILTERS[view];
const filterNow = () => filters()?.find(([id]) => id === filter);
let view = 'root', rows = [], selected = 0, ticket = 0, menu = null, info = { version: '', hotkey: '', problems: [] };
let slim = false; // Compact mode's bar, before it grows into the full panel.
let custom = null, strips = []; // A feature's own view, and what features show above an empty search.
let asked = null; // The row that `ask` is about, while its title is all that is typed.
let pointer = null; // Where the mouse stood when rows last moved by themselves.

const status = (text = '', error = false) => {
  $('status').textContent = text ?? '';
  $('status').classList.toggle('error', error);
};

const icons = new Map(); // id to a data URL, or null when there is none
const loading = new Map();
function loadIcon(id) {
  if (!loading.has(id)) {
    loading.set(id, invoke('icon', { id }).catch(() => null).then((src) => (src && id.startsWith('clip:') ? shrink(src) : src)).then((src) => {
      if (icons.size > 400) icons.clear();
      icons.set(id, src);
      loading.delete(id);
      return src;
    }));
  }
  return loading.get(id);
}
// A copied picture can be huge, so rows keep only a small square of it.
async function shrink(src) {
  const img = picture(src);
  try { await img.decode(); } catch { return null; }
  const side = 66, canvas = el('canvas'), scale = side / Math.min(img.width, img.height);
  canvas.width = canvas.height = side;
  canvas.getContext('2d').drawImage(img, (side - img.width * scale) / 2, (side - img.height * scale) / 2, img.width * scale, img.height * scale);
  return canvas.toDataURL();
}
function picture(src) {
  const img = el('img');
  img.src = src;
  img.alt = '';
  return img;
}

// `color:rgba(…)` is a sample of that colour.
function swatch(symbol, cls = 'swatch') {
  const node = el('span', cls);
  node.style.setProperty('--sample', symbol.slice('color:'.length));
  return node;
}
// Each command has its own colour, as in Tinycast (AGPL-3.0): Tinycast/Features/Launcher/Model/CommandID.swift
const TINTS = [
  [/^(fallback|choice):fallback:(quick-ai|define-word|run-shell-command)$/, 'gray'],
  [/^(link|fallback|choice|web):|^f:quicklinks\/|\/(search-files|rebuild-index)$/, 'blue'],
  [/^cmd:(clipboard|paste-next)$/, 'indigo'], [/^cmd:emoji$/, 'orange'], [/^cmd:quit$/, 'red'], [/^cmd:calculator$/, 'green'],
  [/\/notes\./, 'yellow'], [/\/(define$|snippet)/, 'brown'],
  [/\/(cmd\.|create-command|search-commands|command-output|import-scripts)/, 'graphite'],
  [/^f:navigation\//, 'graphite'],
  // Tinycast/Features/SystemActions/Model/SystemAction.swift, tint(for:)
  [/\/sys\.(lock-screen|toggle-system-appearance)$/, 'graphite'],
  [/\/sys\.(sleep|hibernate|sleep-displays)$/, 'indigo'],
  [/\/sys\.restart$/, 'orange'],
  [/\/sys\.show-screen-saver$/, 'cyan'],
  [/\/sys\.(play-pause|next-track|previous-track)$/, 'pink'],
  [/\/sys\.(log-out|open-trash|eject-all-disks)$/, 'gray'],
  [/\/sys\.(show-desktop|toggle-hidden-files|hide-all-apps-except-frontmost|unhide-all-hidden-apps|toggle-bluetooth)$/, 'blue'],
  [/\/sys\./, 'red'],
  [/^(cmd|win|f):/, 'gray'],
];
function icon(row) {
  const box = el('span', 'icon');
  const tint = TINTS.find(([id]) => id.test(row.id))?.[1];
  if (tint) box.classList.add('tile', tint);
  if (row.symbol.startsWith('color:')) { box.append(swatch(row.symbol)); return box; }
  if (SHAPES[row.symbol]) box.append(drawing(row.symbol));
  else if (/^[a-z-]+$/.test(row.symbol)) box.append(drawing('link')); // An icon name from somewhere else.
  else box.textContent = row.symbol;
  if (row.hasIcon) {
    const known = icons.get(row.id);
    if (known) box.replaceChildren(picture(known));
    else if (known === undefined) {
      box.classList.add('waiting');
      loadIcon(row.id).then((src) => { box.classList.remove('waiting'); if (src) box.replaceChildren(picture(src)); });
    }
  }
  return box;
}

function title(row) {
  const node = el('span', 'title');
  let at = 0;
  for (const [start, end] of row.highlights) {
    node.append(row.title.slice(at, start), el('b', '', row.title.slice(start, end)));
    at = end;
  }
  node.append(row.title.slice(at));
  return node;
}

// A meeting about to start leads the empty search as a card of its own.
const isMeeting = (row) => row.id.includes('/meeting-card:');
// Rows are drawn a screenful or two at a time: the emoji view has over 2,000.
const CHUNK = 120;
let drawn = 0, section = null, home = null;
function drawMore(upTo = drawn + CHUNK) {
  const list = $('list');
  for (; drawn < Math.min(upTo, rows.length); drawn++) {
    const row = rows[drawn];
    if (row.section !== section) {
      section = row.section;
      if (section && !isMeeting(row)) {
        const heading = el('h2', '', section);
        if (view === 'emoji') heading.append(el('small', '', String(rows.filter((r) => r.section === section).length)));
        // The rates and the fallbacks have a button at the end of their heading, as in Tinycast.
        const extra = row.actions.find((a) => (row.id.startsWith('calc') && a.id === 'refresh-rates') || (row.id.startsWith('fallback:') && a.id === 'configure'));
        if (extra) {
          const button = el('button'), at = drawn;
          button.type = 'button';
          button.title = extra.label;
          button.setAttribute('aria-label', extra.label);
          button.append(drawing(extra.id === 'configure' ? 'settings' : 'refresh'));
          button.onclick = () => { select(at, false); act(extra.id); };
          heading.append(button);
        }
        list.append(heading);
      }
      home = list;
      if (view === 'emoji') list.append(home = el('div', 'grid'));
    }
    home.append(drawRow(row, drawn));
  }
}
/** The calendar's colour beside a meeting. */
function bar(color) {
  const node = el('i', 'bar');
  node.style.background = color;
  return node;
}
function drawRow(row, i) {
  let node;
  if (row.id.startsWith('calc')) {
    node = el('div', 'card');
    const side = (text, badge) => {
      const box = el('div');
      // Long answers shrink instead of being cut off.
      box.append(el('span', text.length > 34 ? 'tiny' : text.length > 19 ? 'small' : '', text));
      if (badge) box.append(el('small', '', badge));
      return box;
    };
    node.append(side(row.subtitle, row.badges?.[0]), el('i'), side(row.title, row.badges?.[1]));
    node.querySelector('i').append(drawing('right'));
    if (row.id === 'calc-error:') node.classList.add('error');
  } else if (row.id.startsWith('color:')) {
    node = el('div', 'card color');
    node.append(swatch(row.symbol, 'swatch large'), el('i'), el('div', '', row.title));
  } else if (isMeeting(row)) {
    node = el('div', 'meeting');
    const words = el('div'), under = el('small');
    if (row.color) under.append(bar(row.color));
    under.append(el('span', '', row.subtitle));
    words.append(title(row), under);
    node.append(drawing(SHAPES[row.symbol] ? row.symbol : 'calendar'), words);
    if (row.accessory) node.append(el('span', 'pill', row.accessory));
  } else if (view === 'emoji') {
    node = el('div', 'cell');
    node.dataset.glyph = row.symbol;
    node.append(el('span', '', row.symbol));
    node.title = row.title;
  } else {
    node = el('div', 'row');
    node.append(icon(row), ...(row.color ? [bar(row.color)] : []), title(row), el('span', 'subtitle', row.subtitle), el('span', 'accessory', row.accessory));
    if (row.alias) node.querySelector('.subtitle').before(el('span', 'alias', row.alias));
    if (row.hotkey) {
      const keys = el('span', 'keys');
      keys.append(...row.hotkey.map((k) => el('kbd', '', k)));
      node.querySelector('.subtitle').before(keys);
    }
    const digit = digitOf(i);
    if (digit) {
      const keys = el('span', 'digit');
      keys.append(el('kbd', '', 'Ctrl'), el('kbd', '', digit));
      node.append(keys);
    }
  }
  node.id = 'r' + i;
  node.setAttribute('role', 'option');
  // One click runs a row, except in the two lists people browse. RowClick.swift
  const browsed = view === 'clipboard' || view === 'emoji';
  node.onclick = () => { stripFocus = null; select(i, false); if (!browsed) act(); };
  if (browsed) node.ondblclick = () => act();
  node.oncontextmenu = () => { stripFocus = null; select(i, false); if (menu) closeMenu(); toggleMenu('actions'); };
  niwcast.extras?.row(node, row);
  return node;
}

// Ctrl and a digit opens the first ten favorites, or pastes the first ten pinned entries.
const NUMBERED = ['Favorites', 'Pinned'];
const digitOf = (i) => {
  if (view === 'emoji' || !NUMBERED.includes(rows[i].section)) return '';
  const n = i - rows.findIndex((r) => NUMBERED.includes(r.section)); // A meeting may come before them.
  return n < 10 ? String((n + 1) % 10) : '';
};

function draw() {
  const list = $('list');
  list.replaceChildren();
  drawn = 0;
  section = null;
  home = list;
  drawMore();
  if (!rows.length) {
    const typed = !!$('query').value.trim();
    const none = !$('query').value && filterNow()?.[3] || { emoji: 'No emoji found', clipboard: 'No matching entries', calculator: typed ? 'No matching calculations' : 'No calculations yet' }[view] || 'No results';
    list.append(nothing(none, !typed && { clipboard: 'clipboard', calculator: 'calculator' }[view] || 'search'));
  }
  const strip = stripFocus;
  select(Math.min(selected, Math.max(rows.length - 1, 0)));
  if (strip) unselect();
  edges();
}
// While a card above the results has the keyboard, no row looks selected.
function unselect() {
  document.querySelector('#list [aria-selected=true]')?.removeAttribute('aria-selected');
  $('query').setAttribute('aria-activedescendant', '');
  drawInputs();
  footer();
}

function nothing(text, symbol) {
  const node = el('div', 'empty');
  node.append(drawing(symbol), el('p', '', text));
  return node;
}

// How far the rows at each end have faded, from how much is hidden there.
function edges() {
  const list = $('list'), hidden = list.scrollHeight - list.clientHeight, fades = !custom && hidden > 1;
  list.classList.toggle('fades', fades);
  if (!fades) return;
  list.style.setProperty('--top-ink', 1 - .85 * Math.min(list.scrollTop / 88, 1));
  list.style.setProperty('--low-ink', 1 - .75 * Math.min((hidden - list.scrollTop) / 80, 1));
}


function select(i, scroll = true) {
  document.querySelector('#list [aria-selected=true]')?.removeAttribute('aria-selected');
  selected = i;
  if (i >= drawn) drawMore(i + CHUNK);
  const node = $('r' + i), row = rows[i];
  footer();
  preview();
  niwcast.extras?.selected(row);
  $('query').setAttribute('aria-activedescendant', node ? node.id : '');
  rowInputs();
  if (!row) return;
  node.setAttribute('aria-selected', 'true');
  if (scroll) i === 0 ? ($('list').scrollTop = 0) : node.scrollIntoView({ block: 'nearest' });
  if (view === 'emoji') status(row.title);
}

// The clipboard page shows the selected entry beside the list, as Tinycast does.
let previewed = null, detailTicket = 0;
async function preview() {
  const id = view === 'clipboard' && !custom ? rows[selected]?.id ?? null : null;
  document.body.classList.toggle('split', !!id);
  $('preview').hidden = !id;
  if (id === previewed) return;
  previewed = id;
  const mine = ++detailTicket;
  if (!id) return $('preview').replaceChildren();
  const [d, src] = await Promise.all([invoke('clip_detail', { id }), rows[selected].hasIcon ? invoke('icon', { id }).catch(() => null) : null]);
  if (mine !== detailTicket || !d) return;
  const stage = el('div', 'stage');
  if (d.color) stage.append(swatch('color:' + d.color, 'swatch sample'), el('code', '', d.text));
  else if (d.text != null) stage.append(el('pre', '', d.text));
  else if (src) stage.append(picture(src));
  else stage.append(drawing(SHAPES[d.symbol] ? d.symbol : 'image'));
  const facts = [
    ['Source', d.source?.name], ['Type', d.type], ['Characters', d.characters?.toLocaleString()], ['Words', d.words?.toLocaleString()],
    ['Dimensions', d.size?.join('×')], ['Path', d.path], ['Size', d.missing ? 'File not found' : bytes(d.bytes)], ['Copied', copied(d.copiedAt)],
  ];
  const table = el('dl');
  for (const [label, value] of facts) {
    if (value == null) continue;
    const line = el('div'), out = el('dd');
    if (label === 'Path') { out.append(el('bdi', '', value)); out.className = 'path'; out.title = value; } else out.textContent = value;
    if (label === 'Source' && d.source.id) loadIcon(d.source.id).then((icon) => { if (icon) out.prepend(picture(icon)); });
    line.append(el('dt', '', label), out);
    table.append(line);
  }
  $('preview').replaceChildren(stage, el('h2', '', 'Information'), table);
}
function bytes(n) {
  if (n == null) return null;
  const units = ['bytes', 'KB', 'MB', 'GB', 'TB'];
  let at = 0;
  while (n >= 1000 && at < 4) { n /= 1024; at++; }
  return `${n.toLocaleString(undefined, { maximumFractionDigits: at > 1 ? 1 : 0 })} ${units[at]}`;
}
function copied(ms) {
  const at = new Date(ms), day = (d) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const ago = Math.round((day(new Date()) - day(at)) / 864e5);
  const date = ago === 0 ? 'Today' : ago === 1 ? 'Yesterday' : at.toLocaleDateString(undefined, { dateStyle: 'medium' });
  return `${date} at ${at.toLocaleTimeString()}`;
}

// Fields beside the search field, for a row or a page that needs values. The words above `ctx.inputs` say how a page uses them.
// Behaviour ported from Tinycast (AGPL-3.0): Tinycast/Palette/RootPaletteView.swift and Tinycast/DesignSystem/InlineArgumentFields.swift
const given = new Map(); // What was typed for each row, until the panel opens afresh.
let inputs = null; // { key, list, nodes, values, shape }
const inputAt = () => inputs?.nodes.indexOf(document.activeElement) ?? -1;
/** `beside` keeps the search field at full width. `sign` is the row's symbol. */
function drawInputs(key, list = [], { values, beside = false, sign } = {}) {
  if (!list.length) {
    if (!inputs) return;
    const inside = inputAt() >= 0;
    inputs = null;
    $('inputs').hidden = true;
    $('inputs').replaceChildren();
    $('query').closest('header').classList.remove('asking');
    placeholder();
    if (inside) focusField();
    return;
  }
  const shape = JSON.stringify([key, list, beside]);
  if (inputs?.shape === shape && !values) return;
  const inside = inputAt() >= 0;
  if (!given.has(key)) given.set(key, Object.fromEntries(list.map((a) => [a.id, a.value ?? ''])));
  const now = given.get(key);
  // What is typed behind a quicklink's alias lands in its first field.
  list.forEach((a) => {
    const before = inputs?.key === key ? inputs.list.find((b) => b.id === a.id)?.value : '';
    if ((a.value ?? '') !== (before ?? '')) now[a.id] = a.value ?? '';
    now[a.id] ??= '';
  });
  Object.assign(now, values);
  const nodes = list.map((a) => {
    const node = el(a.options?.length ? 'button' : 'input'), label = a.label || a.id;
    const owed = () => node.classList.toggle('missing', !a.isOptional && !now[a.id]);
    node.title = `${label} (${a.isOptional ? 'optional' : 'required'})`;
    node.setAttribute('aria-label', node.title);
    node.style.width = `${Math.min(Math.max(label.length * 7 + 50, 88), 176)}px`;
    if (a.options?.length) {
      node.type = 'button';
      node.setAttribute('aria-haspopup', 'menu');
      const show = () => {
        node.classList.toggle('blank', !now[a.id]);
        node.replaceChildren(el('span', '', a.options.find(([value]) => value === now[a.id])?.[1] ?? label), drawing('chevron'));
      };
      node.choose = (value) => { now[a.id] = value; show(); owed(); };
      node.onclick = () => { node.focus(); toggleMenu('choice'); };
      show();
    } else {
      Object.assign(node, { type: a.isSecret ? 'password' : 'text', value: now[a.id], placeholder: label, autocomplete: 'off', spellcheck: false });
      node.oninput = () => { now[a.id] = node.value; if (node.classList.contains('missing')) owed(); };
    }
    // Red only after it was left empty.
    node.onblur = () => { if (document.hasFocus() && menu?.kind !== 'choice') owed(); };
    return node;
  });
  inputs = { key, list, nodes, values: now, shape };
  const mark = !beside && sign && SHAPES[sign] ? drawing(sign) : null;
  mark?.classList.add('sign');
  $('inputs').replaceChildren(...(mark ? [mark] : []), ...nodes);
  $('inputs').hidden = false;
  $('query').closest('header').classList.toggle('asking', !beside);
  placeholder();
  if (inside) focusField();
}
/** What the selected row asks for. The compact bar has no room for it. */
function rowInputs() {
  const row = rows[selected];
  if (!custom) drawInputs(row?.id, slim ? [] : row?.inputs, { sign: row?.symbol });
}
/** Goes to the first field that still needs a value. False when none does. */
function askMissing() {
  const at = inputs?.list.findIndex((a) => !a.isOptional && !inputs.values[a.id]) ?? -1;
  if (at < 0) return false;
  setSlim(false);
  inputs.nodes[at].focus();
  return true;
}
/** Tab and the arrow keys at a field's edge go round: the search field, each field, and back. */
function nextInput(back) {
  const stops = [$('query'), ...inputs.nodes], to = stops[(Math.max(0, inputAt() + 1) + (back ? stops.length - 1 : 1)) % stops.length];
  to.focus();
  to.select?.();
}
/** True when the key was for the fields. */
function inputKey(e, key) {
  if (!inputs) return false;
  const at = inputAt(), node = inputs.nodes[at], field = document.activeElement;
  if (at < 0 && field !== $('query')) return false;
  if (key === 'Tab' || key === 'Shift+Tab') { nextInput(e.shiftKey); return true; }
  const typing = field.tagName === 'INPUT', empty = field.selectionStart === field.selectionEnd;
  if (key === 'ArrowRight' && (!typing || (empty && field.selectionEnd === field.value.length))) { nextInput(false); return true; }
  if (at < 0) return false;
  if (key === 'ArrowLeft' && (!typing || (empty && field.selectionStart === 0))) { nextInput(true); return true; }
  if (!typing && (key === ' ' || (key === 'Enter' && !inputs.values[inputs.list[at].id]))) { node.click(); return true; }
  return false;
}
// The field beside typed text has no room for words of its own.
let hint = '';
function placeholder(text = hint) {
  hint = text;
  drawHint();
  $('query').placeholder = $('query').closest('header').classList.contains('asking') ? '' : hint;
}
/** The main search on one row alone, with the cursor in the first field it needs. */
async function ask({ id, values }) {
  const row = await invoke('row', { id });
  if (!row) return status('That is no longer available.', true);
  asked = { id, title: row.title };
  await open('root', row.title);
  drawInputs(row.id, row.inputs, { sign: row.symbol, values });
  askMissing();
}

function drawFilter() {
  const now = filterNow();
  $('filter').hidden = !now;
  if (now) $('filter').replaceChildren(drawing(now[2]), el('span', '', now[1]), drawing('chevron'));
}
function setFilter(id) {
  filter = id;
  custom?.pick?.(id);
  closeMenu();
  drawFilter();
  return search();
}

function setSlim(on) {
  if (on === slim) return;
  slim = on;
  sizeSlim();
  rowInputs();
  drawStrips();
  drawHint();
}
// Compact mode may show the widgets under the bar instead of its buttons. PalettePresentation.swift
const slimWidgets = () => slim && !!info.compactWidgets && $('strips').offsetHeight > 0;
function sizeSlim() {
  const on = slimWidgets(), was = document.body.classList.contains('slim-widgets');
  document.body.classList.toggle('slim', slim);
  document.body.classList.toggle('slim-widgets', on);
  if (on !== was) drawHint();
  // Until they are drawn, the window keeps the height it had with them last time.
  invoke('slim', { on: slim, widgets: on ? $('strips').offsetHeight + 8 : null });
  clearTimeout(noWidgets);
  if (slim && info.compactWidgets && !on) noWidgets = setTimeout(() => { if (slim && document.hasFocus()) invoke('slim', { on: true, widgets: 0 }); }, 400);
}
let noWidgets = 0;
new ResizeObserver(() => { if (slim && info?.compactWidgets) sizeSlim(); }).observe($('strips'));
// Taken away and put back within one frame, they have not changed size.
new MutationObserver(() => { if (slim && slimWidgets() !== document.body.classList.contains('slim-widgets')) sizeSlim(); }).observe($('strips'), { childList: true, subtree: true, attributes: true, attributeFilter: ['class'] });
const light = matchMedia('(prefers-color-scheme: light)');
function look() {
  const theme = info.appearance === 'system' ? (light.matches ? 'light' : 'dark') : info.appearance;
  document.documentElement.dataset.theme = theme;
  document.documentElement.toggleAttribute('data-glass', !!info.glass);
  document.documentElement.toggleAttribute('data-still', !info.animations);
  document.documentElement.dataset.icons = info.iconStyle ?? 'system';
  drawSlots();
  drawHint();
  COLUMNS = info.emojiColumns || 8;
  document.documentElement.style.setProperty('--columns', COLUMNS);
}
light.addEventListener('change', look);

// The compact bar's buttons. A command that is turned off has none.
function drawSlots() {
  $('slots').replaceChildren(...info.bar.map(({ id, title, symbol }) => {
    const button = el('button');
    button.type = 'button';
    button.title = title;
    button.setAttribute('aria-label', title);
    button.append(drawing(symbol));
    button.onclick = () => act('open', id);
    return button;
  }));
}

const askAi = () => act('open', $('query').value.trim() ? 'f:ai/ask' : 'f:ai/quick-ai');
// Nothing else says where Tab goes.
const drawHint = () => { $('ask-ai').hidden = view !== 'root' || slim || !!inputs || !info.asksAi; };

const cap = (key) => ({ Enter: '↵', ArrowUp: '↑', ArrowDown: '↓', ArrowLeft: '←', ArrowRight: '→' }[key] ?? key);
const actionsNow = () => custom || stripFocus
  ? (custom ?? stripFocus).actions.map((a, i) => (i || !custom || !inputs ? a : { ...a, run: () => { if (!askMissing()) a.run(); } }))
  : (rows[selected]?.actions ?? []).map((a) => ({ ...a, run: () => act(a.id) }));
function footer() {
  const [first] = actionsNow();
  $('primary').hidden = $('actions-button').hidden = !first;
  $('primary').replaceChildren(el('span', '', first?.label ?? ''), ...(first?.keys?.length ? first.keys : ['Enter']).map((k) => el('kbd', '', cap(k))));
}

async function search(keep = false) {
  const mine = ++ticket;
  drawStrips();
  if (custom) return void guard(() => custom.view.query?.($('query').value, custom.ctx));
  try {
    const query = $('query').value, alone = view === 'root' && asked?.title === query ? await invoke('row', { id: asked.id }) : null;
    if (!alone) asked = null;
    const found = alone ? [alone] : await invoke('search', { view, query, filter });
    if (mine !== ticket) return; // A newer keystroke already asked again.
    rows = found;
    // Clipboard history starts on the newest copy, below the pinned ones. ClipboardStore.swift, `landingIndex`
    if (!keep) selected = view === 'clipboard' && !query.trim() ? Math.max(0, rows.findIndex((r) => r.section !== 'Pinned')) : 0;
    draw();
  } catch (e) { status(String(e), true); }
}

// Going back returns to the screen before, as it was left. Ported from Tinycast (AGPL-3.0): Tinycast/Palette/PaletteState.swift
function go(next, query = '') {
  if (next === 'root') trail = [];
  else if (view !== next) {
    const before = query ? -1 : trail.findLastIndex((t) => t.view === next);
    if (before >= 0) return back(trail.splice(before)[0]);
    // A form is not a place to return to.
    if (!$('query').hidden) trail.push({ view, query: $('query').value, filter, id: rows[selected]?.id, at: selected });
  }
  return open(next, query);
}
/** False when there is nothing to go back to. */
function back(to = trail.pop()) {
  if (!to) return false;
  return open(to.view, to.query, to).then(() => {
    if (custom || !rows.length || view !== to.view) return true;
    const at = rows.findIndex((r) => r.id === to.id);
    if ($('query').value === to.query) select(at < 0 ? Math.min(to.at, rows.length - 1) : at);
    return true;
  });
}
const leave = () => back() || invoke('hide', { startOver: true });

function open(next, query = '', was = null) {
  closeCustom();
  if (view !== next) filter = 'all';
  if (was && FILTERS[next]) filter = was.filter;
  view = next;
  invoke('viewing', { view });
  drawFilter();
  preview();
  const small = !!info.compact && next === 'root' && !query;
  slim = small; // The window already has this size when the panel opens.
  sizeSlim();
  $('back').hidden = view === 'root';
  $('glass').hidden = view !== 'root';
  placeholder(VIEWS[view] ?? pages.get(view)?.placeholder ?? 'Search…');
  $('query').value = query;
  status(view === 'root' ? info.problems[0] : '', view === 'root' && info.problems.length > 0);
  closeMenu();
  $('query').hidden = false;
  $('query').focus();
  if (pages.has(view)) openCustom(view);
  return search();
}

// Views and strips that features draw themselves. See "A custom view" in the feature notes.
const pages = new Map(), homes = new Map();
function guard(work) {
  try { return work(); } catch (e) { status(`This view has a problem: ${e.message}`, true); }
}
function context(area, onActions) {
  const base = niwcast.feature(area), stops = [];
  // Pages may write keys as `Ctrl+N` too.
  const listed = (actions, { title } = {}) => onActions(actions.map((a) => (typeof a.keys === 'string' ? { ...a, keys: a.keys.split('+').filter(Boolean) } : a)), title);
  return {
    ...base,
    on(event, fn) { stops.push(base.on(event, fn)); },
    close: () => invoke('hide'),
    back: leave,
    open: (name) => go(`${area}/${name}`),
    showActions: () => { closeMenu(); toggleMenu('actions'); },
    /** Asks over the panel, as `await ctx.confirm({ title, text, yes, danger, symbol })`. True for yes. */
    confirm: (question) => new Promise((answer) => niwcast.extras.confirm(question, answer)),
    setQuery(text) { $('query').value = text; return search(); },
    status,
    placeholder,
    actions: listed,
    searchVisible(show) { $('query').hidden = !show; if (show) $('query').focus(); },
    release() { stops.forEach((stop) => stop()); },
  };
}
function openCustom(name) {
  const area = name.split('/')[0], root = el('div', `f-${area}`);
  const view = pages.get(name);
  rows = [];
  drawInputs();
  $('list').replaceChildren(root);
  $('list').classList.add('custom');
  const ctx = context(area, (actions, heading) => { if (custom?.ctx === ctx) { Object.assign(custom, { actions, heading }); footer(); } });
  custom = { view, ctx, actions: [] };
  ctx.filter = (options, id, pick) => {
    if (custom?.ctx !== ctx) return;
    Object.assign(custom, { filters: options, pick });
    filter = id;
    drawFilter();
  };
  // `inputs(key, list, values)` shows a field beside the search field for each of `list`, which has the shape of `Input` in
  // the feature crate: `{ id, label, options, isOptional, isSecret, value }`. `key` names the row they belong to: what was typed
  // stays with it. `values` fills some in. An empty list takes them away. The first action waits until every required one is
  // filled. Others check with `missing()`, which goes to the first empty one and says true. `values()` reads them.
  ctx.inputs = (key, list, values) => { if (custom?.ctx === ctx) drawInputs(`${name} ${key}`, list, { values, beside: true }); };
  ctx.missing = () => custom?.ctx === ctx && askMissing();
  ctx.values = () => (custom?.ctx === ctx && inputs ? { ...inputs.values } : {});
  footer();
  guard(() => view.mount(root, ctx));
}
function closeCustom() {
  dropStrips();
  if (!custom) return;
  const { view, ctx } = custom;
  custom = null;
  guard(() => view.unmount?.());
  ctx.release();
  drawInputs();
  $('list').classList.remove('custom');
  $('list').replaceChildren();
}
function drawStrips() {
  const wanted = view === 'root' && (!slim || info.compactWidgets) && !$('query').value && document.hasFocus();
  if (!wanted) return dropStrips();
  if (strips.length) return;
  for (const [area, home] of homes) {
    const root = el('div', `f-${area}`), ctx = context(area, (actions, heading) => { Object.assign(strip, { actions, heading }); footer(); });
    const strip = { home, ctx, root, actions: [] };
    /** Gives this strip the keyboard, for a click on one of its cards. */
    ctx.focus = () => { if (!strips.includes(strip)) return; stripFocus = strip; unselect(); };
    strips.push(strip);
    if (guard(() => home.mount(root, ctx)) === false) { ctx.release(); strips.pop(); } else $('strips').append(root);
  }
}
function dropStrips() {
  strips.forEach(({ home, ctx }) => { guard(() => home.unmount?.()); ctx.release(); });
  strips = [];
  stripFocus = null;
  $('strips').replaceChildren();
}
let stripFocus = null;
async function loadPages(features) {
  await Promise.all(features.map(async ({ id, view, style }) => {
    if (style) {
      const link = el('link');
      link.rel = 'stylesheet';
      link.href = `features/${id}/style.css`;
      document.head.append(link);
    }
    if (!view) return;
    try {
      const { home, ...views } = (await import(`./features/${id}/view.js`)).default;
      if (home) homes.set(id, home);
      for (const [name, page] of Object.entries(views)) pages.set(`${id}/${name}`, page);
    } catch (e) { console.error(id, e); }
  }));
}

async function act(action, id) {
  const row = id ? { id } : rows[selected];
  if (!row) return;
  const wanted = action ?? (row.actions ? row.actions[0]?.id : 'open');
  if (!wanted) return;
  closeMenu();
  const mine = !id && inputs?.key === row.id;
  if (mine && wanted === row.actions?.[0]?.id && askMissing()) return;
  if (!id && niwcast.extras?.act(row, wanted)) return;
  try {
    const done = await invoke('run', { id: row.id, action: wanted, query: $('query').value, values: mine ? inputs.values : null });
    if (done.kind === 'view') await go(done.value, row.id === 'fallback:fallback:search-files' ? $('query').value : '');
    else if (done.kind === 'ask') await ask(done.value);
    else if (done.kind === 'fill') { $('query').value = done.value; await search(); }
    else if (done.kind === 'refresh') {
      if (view === 'calculator') status(); // "Press again" has been answered.
      await search(true);
      const at = wanted.startsWith('move-') ? rows.findIndex((r) => r.id === row.id) : -1;
      if (at >= 0) select(at); // The selection goes along.
    }
    else if (done.kind === 'status') status(done.value);
  } catch (e) { status(String(e), true); }
}

// Menus: the Niwcast menu at the bottom left, and the actions for the selected row.
// Check for Updates and Changelog join it with the first release: until then there is nothing for them to show.
const APP_MENU = () => [
  { label: 'About Niwcast', symbol: 'about', run: () => act('open', 'f:settings/about') },
  { label: 'Support Niwcast', symbol: 'heart', run: () => { closeMenu(); invoke('feature_call', { area: 'settings', method: 'sponsor', args: {} }).then(() => invoke('hide'), (e) => status(String(e), true)); } },
  { label: 'Settings', symbol: 'settings', keys: ['Ctrl', ','], run: () => act('open', 'f:settings/open') },
  { label: 'Quit Niwcast', symbol: 'quit', destructive: true, run: () => act('open', 'cmd:quit') },
];
// Actions that take something away are red. They and what changes the row itself start a new group.
const DESTRUCTIVE = /^(delete|remove|trash|uninstall|clear|force-quit)/, GROUPS = /^(favorite|pin)$/;
const grouped = (items) => items.map((item, i) => ({ ...item, divider: i > 0 && (item.divider || GROUPS.test(item.id) || (item.destructive && !items[i - 1].destructive)) }));
function toggleMenu(kind) {
  if (slim) setSlim(false);
  if (menu?.kind === kind) return closeMenu();
  const actions = actionsNow();
  if ((kind === 'actions' && !actions.length) || (kind === 'filter' && !filters())) return;
  closeMenu();
  const field = kind === 'choice' && inputs.nodes[inputAt()], input = field && inputs.list[inputs.nodes.indexOf(field)];
  if (kind === 'choice' && !field) return;
  menu = kind === 'choice'
    ? { kind, field, heading: input.label, all: [...(input.isOptional ? [['', 'None']] : []), ...input.options]
        .map(([value, label]) => ({ label, plain: true, on: (inputs.values[input.id] ?? '') === value, run: () => { field.choose(value); closeMenu(); } })) }
    : kind === 'filter'
    ? { kind, all: filters().map(([id, label, symbol], i, [first]) => ({ label, symbol, on: id === filter, divider: i === 1 && first[0] === 'all', run: () => setFilter(id) })) }
    : kind === 'app'
    ? { kind, heading: `Niwcast v${info.version}`, all: grouped(APP_MENU()) }
    : { kind, heading: custom || stripFocus ? (custom ?? stripFocus).heading ?? 'Actions' : rows[selected].title, all: grouped(actions.map((a) => ({ id: a.id, label: a.label, symbol: SHAPES[a.symbol] ? a.symbol : a.id, keys: a.keys, divider: a.divider, destructive: DESTRUCTIVE.test(a.id), run: () => { closeMenu(); a.run(); } }))) };
  $('menu').className = { app: 'left', actions: 'right', filter: 'top', choice: 'top choice' }[kind];
  $('menu').style.left = field ? `${Math.max(8, Math.min(field.getBoundingClientRect().left, innerWidth - 228))}px` : '';
  (field || $({ app: 'menu-button', actions: 'actions-button', filter: 'filter' }[kind])).setAttribute('aria-expanded', 'true');
  $('menu').hidden = false;
  drawMenu();
  if (kind === 'filter' || kind === 'choice') pick(Math.max(0, menu.all.findIndex((item) => item.on)));
  $('menu-query').focus();
}
function leaveMenu() {
  const node = $('menu');
  if (!info.animations || reduced.matches) { node.hidden = true; return; }
  node.classList.add('leave');
  node.onanimationend = () => { if (!menu) node.hidden = true; };
}
const reduced = matchMedia('(prefers-reduced-motion: reduce)');
function closeMenu() {
  if (!menu) return;
  const { field } = menu;
  menu = null;
  leaveMenu();
  field?.removeAttribute('aria-expanded');
  $('menu-query').value = '';
  $('menu-button').removeAttribute('aria-expanded');
  $('actions-button').removeAttribute('aria-expanded');
  $('filter').removeAttribute('aria-expanded');
  field?.isConnected ? field.focus() : focusField();
}
function drawMenu() {
  const q = $('menu-query').value.trim().toLowerCase();
  const fits = new Map(menu.all.map((item) => [item, fit(q, item.label.toLowerCase())]));
  menu.items = menu.all.filter((item) => fits.get(item));
  $('menu-list').replaceChildren(...(menu.heading ? [el('h2', '', menu.heading)] : []));
  menu.items.forEach((item, i) => {
    if (i && !q && item.divider) $('menu-list').append(el('hr'));
    const node = el('div', item.destructive ? 'row destructive' : 'row');
    node.setAttribute('role', 'option');
    const keys = el('span', 'keys');
    (item.keys ?? []).forEach((k) => keys.append(el('kbd', '', cap(k))));
    if (item.on) keys.append(drawing('check'));
    if (!item.plain) node.append(drawing(SHAPES[item.symbol] ? item.symbol : 'open'));
    node.append(el('span', 'title', item.label), keys);
    node.onmousemove = (e) => { if ((e.movementX || e.movementY) && menu?.at !== i) pick(i); };
    node.onclick = () => item.run();
    $('menu-list').append(node);
  });
  if (!menu.items.length) $('menu-list').append(el('p', 'empty', 'No Results'));
  const best = Math.max(...menu.items.map((item) => fits.get(item)));
  pick(Math.max(0, menu.items.findIndex((item) => fits.get(item) === best)));
}
/** How well typed letters fit a title: at its start, at a word's start, inside it, or scattered in order. 0 is not at all. */
function fit(q, title) {
  const at = title.indexOf(q);
  if (at >= 0) return at === 0 ? 4 : /\W/.test(title[at - 1]) ? 3 : 2;
  let from = 0;
  for (const c of q.replace(/\s/g, '')) if (!(from = title.indexOf(c, from) + 1)) return 0;
  return 1;
}
function pick(i) {
  menu.at = i;
  $('menu-query').setAttribute('aria-activedescendant', menu.items[i] ? `m${i}` : '');
  $('menu-list').querySelectorAll('.row').forEach((n, j) => {
    n.id = `m${j}`;
    n.setAttribute('aria-selected', String(j === i));
    if (j === i) n.scrollIntoView({ block: 'nearest' });
  });
}

// Esc order ported from Tinycast (AGPL-3.0): Tinycast/Palette/PaletteEscapeAction.swift
function escape() {
  if (menu) {
    if (!$('menu-query').value) return closeMenu();
    $('menu-query').value = '';
    return drawMenu();
  }
  if (inputAt() >= 0) return $('query').focus();
  if (custom && guard(() => custom.view.back?.(custom.ctx))) return;
  // The bar is where compact mode rests, so returning to it also empties the field.
  if (view === 'root' && info.compact && !slim) { $('query').value = ''; setSlim(true); return search(); }
  if ($('query').value && !$('query').hidden) { $('query').value = ''; return search(); }
  if (!info.escapeCloses && trail.length) return back();
  return invoke('hide', { startOver: !!info.escapeCloses });
}

// With Ctrl or Alt, digits go by their place on the keyboard, and so do letters where the layout has other ones.
function letter(e) {
  if (e.key.length !== 1) return e.key;
  if (e.ctrlKey || e.altKey) {
    const [, digit] = /^Digit(\d)$/.exec(e.code) ?? [];
    if (digit) return digit;
    if (!/^[\x20-\x7e]$/.test(e.key)) return /^Key([A-Z])$/.exec(e.code)?.[1] ?? { Comma: ',', Period: '.' }[e.code] ?? e.key;
  }
  return e.key.toUpperCase();
}
const chord = (e) => [e.ctrlKey && 'Ctrl', e.altKey && 'Alt', e.shiftKey && 'Shift', letter(e)].filter(Boolean).join('+');
const cutting = (key) => /^Ctrl\+[XCVAZ]$/.test(key) && document.activeElement.selectionStart !== document.activeElement.selectionEnd;
document.addEventListener('keydown', (e) => {
  // A modifier alone does nothing yet, and must not take the keyboard from a card.
  if (e.isComposing || ['Control', 'Shift', 'Alt', 'Meta'].includes(e.key)) return;
  document.body.classList.remove('pointing');
  pointer = null;
  const key = chord(e), stop = () => e.preventDefault();
  if (key === 'Escape') { stop(); return void escape(); }
  if (key === 'Ctrl+K') { stop(); return toggleMenu('actions'); }
  if (key === 'Ctrl+P' && filters()) { stop(); return toggleMenu('filter'); }
  if (key === 'Ctrl+W') { stop(); return void invoke('hide', { startOver: false }); }
  if (key === 'Ctrl+,') { stop(); return void act('open', 'f:settings/open'); }
  if (menu) {
    const n = menu.items.length;
    if (key === 'ArrowDown' || key === 'Tab') { stop(); if (n) pick(Math.min(menu.at + 1, n - 1)); }
    else if (key === 'ArrowUp' || key === 'Shift+Tab') { stop(); if (n) pick(Math.max(menu.at - 1, 0)); }
    else if (key === 'Enter') { stop(); menu.items[menu.at]?.run(); }
    else if (menu.kind === 'actions' && !cutting(key)) {
      const named = menu.all.find((item) => item.keys?.length > 1 && item.keys.join('+') === key);
      if (named) { stop(); named.run(); }
    }
    return;
  }
  if (inputKey(e, key)) return stop();
  if (stripFocus) {
    if (guard(() => stripFocus.home.key?.(e, stripFocus.ctx))) return stop();
    if (key === 'ArrowDown') { stop(); stripFocus = null; setSlim(false); $('query').focus(); select(selected); return footer(); }
    if (key === 'ArrowUp') return stop();
    stripFocus = null;
    $('query').focus();
  }
  if (custom) {
    if (guard(() => custom.view.key?.(e, custom.ctx))) return stop();
    const mine = custom.actions.find((a, i) => (i === 0 && key === 'Enter') || (a.keys ?? []).join('+') === key);
    // Enter in a feature's own text box types a new line.
    if (mine === custom.actions[0] && mine && askMissing()) return stop();
    if (mine && !(key === 'Enter' && document.activeElement.tagName === 'TEXTAREA')) { stop(); return mine.run(); }
    if (key === 'Backspace' && document.activeElement === $('query') && !$('query').value) {
      stop();
      if (!guard(() => custom.view.back?.(custom.ctx)) && !back()) open('root');
    } else if (key === 'Tab' && view === 'ai/quick' && document.activeElement === $('query')) {
      stop();
      go(info.clipboardHistory ? 'clipboard' : 'root');
    }
    return;
  }
  const above = () => {
    [stripFocus] = strips;
    unselect();
    guard(() => stripFocus.home.focus?.(stripFocus.ctx));
    footer();
  };
  if (key === 'ArrowUp' && selected === 0 && strips.length) {
    stop();
    if (!e.repeat) above(); // A held key stops at the first result.
    return;
  }
  if (slim) {
    if (key === 'ArrowUp') { stop(); if (!slimWidgets()) setSlim(false); $('query').focus(); if (strips.length) above(); return; }
    const slots = [...$('slots').children].filter((b) => !b.hidden), at = slots.indexOf(document.activeElement);
    if (key === 'ArrowDown') { stop(); setSlim(false); return $('query').focus(); }
    // With widgets there are no buttons, and nothing is chosen until the arrows reach a widget.
    if (slimWidgets()) { if (['Enter', 'ArrowLeft', 'ArrowRight'].includes(key)) return stop(); }
    else if (key === 'ArrowRight') { stop(); return (slots[at + 1] ?? slots.at(-1)).focus(); }
    else if (key === 'ArrowLeft') { stop(); return (slots[at - 1] ?? $('query')).focus(); }
    else if (key === 'Enter') { stop(); return at < 0 ? setSlim(false) : slots[at].click(); }
    if (key.length === 1) $('query').focus();
  }
  if (/^Ctrl\+\d$/.test(key)) {
    stop();
    const at = rows.findIndex((_, i) => digitOf(i) === key.at(-1));
    if (at >= 0) { select(at); act(); }
    return;
  }
  const n = rows.length, step = view === 'emoji' ? COLUMNS : 1;
  const to = (at) => { stop(); if (inputAt() >= 0) $('query').focus(); if (n) select(Math.max(0, Math.min(n - 1, at))); };
  if (view === 'emoji' && (key === 'ArrowDown' || key === 'ArrowUp')) to(gridMove(key === 'ArrowDown'));
  else if (key === 'ArrowDown' || key === 'Ctrl+N') to(selected + step);
  else if (key === 'ArrowUp' || key === 'Ctrl+P') to(selected - step);
  else if (view === 'emoji' && key === 'ArrowRight') to(selected + 1);
  else if (view === 'emoji' && key === 'ArrowLeft') to(selected - 1);
  else if (key === 'PageDown') to(selected + step * 8);
  else if (key === 'PageUp') to(selected - step * 8);
  else if (key === 'Tab' && view === 'root' && info.asksAi) { stop(); askAi(); }
  else if (key === 'Tab' && (view !== 'root' || info.clipboardHistory)) { stop(); go(view === 'root' ? 'clipboard' : 'root', $('query').value); }
  else if (key === 'Tab' || key === 'Shift+Tab') stop();
  else if (key === 'Enter') { stop(); enter(); }
  else if (key === 'Backspace' && view !== 'root' && !$('query').value && inputAt() < 0) { stop(); if (!back()) open('root'); }
  else {
    const action = rows[selected]?.actions.find((a) => a.keys.length > 1 && a.keys.join('+') === key);
    if (action && !cutting(key)) { stop(); act(action.id); }
    else if (e.ctrlKey && ['R', 'P', 'F', 'G', 'J', 'U', 'S', 'O', 'H', 'N', 'T', 'W'].includes(e.key.toUpperCase()) || key === 'F5' || key === 'F3') stop(); // Browser shortcuts.
  }
});
// One line of the grid at a time, keeping the column where one section ends and the next begins.
function gridMove(down) {
  const starts = rows.map((_, i) => i).filter((i) => i === 0 || rows[i].section !== rows[i - 1].section);
  const at = starts.findLastIndex((s) => s <= selected), start = starts[at], end = starts[at + 1] ?? rows.length;
  const column = (selected - start) % COLUMNS, line = selected - column;
  if (down) {
    if (line + COLUMNS < end) return Math.min(selected + COLUMNS, end - 1);
    return end < rows.length ? Math.min(end + column, (starts[at + 2] ?? rows.length) - 1) : selected;
  }
  if (line > start) return selected - COLUMNS;
  if (at === 0) return selected;
  const before = starts[at - 1], last = before + Math.floor((start - 1 - before) / COLUMNS) * COLUMNS;
  return Math.min(last + column, start - 1);
}
// Ctrl held for a moment numbers the first rows; any other key hides that again. PaletteState.swift, `noteCommandHeld`
let hold = 0;
function unhold() { clearTimeout(hold); document.body.classList.remove('digits'); }
document.addEventListener('keydown', (e) => {
  if (e.key === 'Control' && e.repeat) return;
  unhold();
  if (e.key === 'Control' && !menu) hold = setTimeout(() => document.body.classList.add('digits'), 400);
}, true);
document.addEventListener('keyup', (e) => { if (e.key === 'Control') unhold(); }, true);
window.addEventListener('blur', unhold);
let pending = null;
async function enter() { await pending; act(); }
$('list').addEventListener('scroll', () => {
  const list = $('list');
  edges();
  if (!custom && drawn < rows.length && list.scrollTop + list.clientHeight * 2 > list.scrollHeight) drawMore();
});
$('query').addEventListener('input', () => { if ($('query').value) setSlim(false); closeMenu(); pointer = null; if (view === 'root') status(); pending = search(); });
$('menu-query').addEventListener('input', drawMenu);
$('back').onclick = () => { if (!(custom && guard(() => custom.view.back?.(custom.ctx)))) leave(); };
$('ask-ai').onclick = askAi;
$('menu-button').onclick = () => toggleMenu('app');
$('actions-button').onclick = () => toggleMenu('actions');
$('filter').onclick = () => toggleMenu('filter');
$('primary').onclick = () => actionsNow()[0]?.run();
// The whole click that closes a menu does nothing else. PalettePanel.swift, `consumeMenuDismissal`
let closing = false;
document.addEventListener('mousedown', (e) => {
  closing = !!menu && !e.target.closest('#menu, #menu-button, #actions-button, #filter') && !menu.field?.contains(e.target);
  if (closing) closeMenu();
}, true);
document.addEventListener('click', (e) => { if (closing) { closing = false; e.stopPropagation(); e.preventDefault(); } }, true);
// A row lights up only once the pointer itself has moved, not when rows slide under it. HoverArming.swift
document.addEventListener('mousemove', (e) => {
  pointer ??= [e.screenX, e.screenY];
  if (Math.hypot(e.screenX - pointer[0], e.screenY - pointer[1]) > 3) document.body.classList.add('pointing');
});
document.addEventListener('wheel', () => { document.body.classList.remove('pointing'); pointer = null; }, { passive: true });
document.addEventListener('mousedown', (e) => {
  if (!custom && !e.target.closest('input, #preview pre, #preview code')) e.preventDefault(); // Typing always goes to the search field.
});
// The empty search bar moves the panel, if the person turned that on. Text in it keeps every press for itself.
// Ported from Tinycast (AGPL-3.0): Tinycast/DesignSystem/Interaction/WindowDragHandle.swift
const header = $('query').closest('header');
header.addEventListener('pointerdown', (e) => {
  const field = e.target === $('query');
  if (!info.dragToMove || e.button || !(e.target === header || e.target === $('glass') || (field && !$('query').value && !composing))) return;
  let held = 'pressed', busy = false, again = false;
  const move = async () => {
    if (busy) { again = true; return; }
    busy = true;
    do { again = false; await invoke('drag', { phase: 'move' }); } while (again && held === 'moving');
    busy = false;
  };
  const onMove = (m) => {
    // A press that hardly moves is still a click.
    if (held === 'pressed' && Math.hypot(m.screenX - e.screenX, m.screenY - e.screenY) > 3) {
      held = 'moving';
      header.setPointerCapture(e.pointerId);
      // How far the pointer has come since the press, so that the panel does not lag behind it.
      invoke('drag', { phase: 'start', by: [m.screenX - e.screenX, m.screenY - e.screenY].map((n) => n * devicePixelRatio) });
    }
    if (held === 'moving') move();
  };
  const done = () => {
    if (held === 'moving') invoke('drag', { phase: 'end' });
    held = '';
    header.removeEventListener('pointermove', onMove);
    for (const name of ['pointerup', 'pointercancel', 'lostpointercapture']) header.removeEventListener(name, done);
  };
  header.addEventListener('pointermove', onMove);
  for (const name of ['pointerup', 'pointercancel', 'lostpointercapture']) header.addEventListener(name, done);
});
let composing = false;
$('query').addEventListener('compositionstart', () => { composing = true; });
$('query').addEventListener('compositionend', () => { composing = false; });

// Files and pictures pasted into the main search go to Quick AI. Text beside a picture, as Office copies it, is text.
$('query').addEventListener('paste', async (e) => {
  const files = [...e.clipboardData.files];
  if (view !== 'root' || !info.asksAi || !files.length || e.clipboardData.getData('text/plain')) return;
  e.preventDefault();
  try {
    const { handOver } = await import('./features/ai/view.js');
    if (!handOver) return;
    handOver(files);
    await act('open', 'f:ai/quick-ai');
  } catch (error) { status(String(error), true); }
});
// In these pages a click only selects a row, so a right click selects it and opens its actions.
const SELECTS = /^(files-system|quicklinks|notes-snippets|extensions)\//;
document.addEventListener('contextmenu', (e) => {
  e.preventDefault();
  closing = false;
  const row = custom && SELECTS.test(view) && e.target.closest('#list.custom .row, #list.custom [role=option]');
  if (!row || row.oncontextmenu) return;
  row.click();
  if (menu) closeMenu();
  toggleMenu('actions');
});
// A view that hides the search field keeps the focus in its own fields.
let inView = null;
document.addEventListener('focusin', (e) => { if (e.target.closest('#list.custom')) inView = e.target; });
function focusField() {
  if (!$('query').hidden) return $('query').focus();
  if (inView?.isConnected) inView.focus();
}
window.addEventListener('focus', () => { menu ? $('menu-query').focus() : focusField(); drawStrips(); });

$('back').append(drawing('back'));
$('glass').append(drawing('search'));
$('menu-button').append(drawing('menu'));
const { listen } = window.__TAURI__.event;
let closed = true; // The panel opens with an animation, but not when it only changes its page.
new ResizeObserver(edges).observe($('list'));

// A page draws its own list. This tells screen readers which row is selected, and fades the list where it hides more.
let soft = null, waiting = 0;
function softEdges() {
  let node = $('list').querySelector('[role=option]');
  while (node && node !== $('list') && !(node.scrollHeight > node.clientHeight + 1 && /auto|scroll/.test(getComputedStyle(node).overflowY))) node = node.parentElement;
  const hidden = custom && node ? node.scrollHeight - node.clientHeight : 0, next = hidden > 1 ? node : null;
  if (soft !== next) soft?.classList.remove('soft');
  soft = next;
  if (!soft) return;
  soft.classList.add('soft');
  soft.style.setProperty('--top-ink', 1 - Math.min(soft.scrollTop / 40, 1));
  soft.style.setProperty('--low-ink', 1 - Math.min((hidden - soft.scrollTop) / 40, 1));
}
function follow() {
  waiting ||= requestAnimationFrame(() => {
    waiting = 0;
    softEdges();
    if (!custom) return;
    const row = $('list').querySelector('[role=option][aria-selected=true]');
    if (row) row.id ||= 'custom-row';
    $('query').setAttribute('aria-activedescendant', row?.id ?? '');
    $('list').querySelectorAll('#custom-row').forEach((other) => { if (other !== row) other.removeAttribute('id'); });
  });
}
new MutationObserver(() => { if (custom || soft) follow(); }).observe($('list'), { childList: true, subtree: true, attributes: true, attributeFilter: ['aria-selected'] });
$('list').addEventListener('scroll', () => { if (custom) softEdges(); }, true);
listen('panel-reset', async ({ payload }) => {
  const { view: next, query, keep, ask: wanted } = typeof payload === 'string' ? { view: payload } : payload; // Page tests send only a name.
  pointer = null;
  if (closed) {
    closed = false;
    $('panel').classList.remove('enter');
    void $('panel').offsetWidth; // Starts the animation again.
    $('panel').classList.add('enter');
  }
  if (!keep) { drawInputs(); given.clear(); asked = null; trail = []; }
  if (wanted) return ask(wanted);
  if (!keep) return open(next, query);
  const at = selected;
  await open(view, $('query').value);
  if (!custom && rows.length) select(Math.min(at, rows.length - 1));
});
listen('look-changed', async () => { info = await invoke('info'); look(); if (!custom && !menu) search(true); });
listen('panel-hidden', () => { closed = true; $('menu').hidden = true; closeCustom(); });
listen('results-changed', ({ payload }) => { if (!menu && !custom && payload === view) search(true); });
invoke('info').then(async (i) => { info = i; look(); await loadPages(i.features); return open('root'); }).then(() => invoke('ui_ready'));
