'use strict';
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);
const el = (tag, cls, text) => {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text != null) node.textContent = text;
  return node;
};

const SHAPES = {
  back: 'M11 4 6 9l5 5', menu: 'M3 7h12M3 11h7',
  clipboard: 'M6 4H4.5v11h9V4H12M6 2.5h6v3H6z',
  emoji: 'M16 9A7 7 0 1 1 2 9a7 7 0 0 1 14 0M6 11c1.5 2 4.5 2 6 0M6.5 7v.01M11.5 7v.01',
  settings: 'M3 5h6m3 0h3M3 13h3m3 0h6M9 3v4M6 11v4', log: 'M5 2.5h5l3 3v10H5zM7.5 8.5h3M7.5 11.5h3',
  quit: 'M9 2.5v6M5 5a6 6 0 1 0 8 0', about: 'M16 9A7 7 0 1 1 2 9a7 7 0 0 1 14 0M9 8.5v4M9 5.5v.01',
  link: 'M7.5 10.5l3-3M8 5.5l1.5-1.5a3 3 0 0 1 4.5 4.5L12.5 10M10 12.5 8.5 14A3 3 0 0 1 4 9.5L5.5 8',
  text: 'M4 5h10M4 9h10M4 13h6', app: 'M3 3h5v5H3zM10 3h5v5h-5zM3 10h5v5H3zM10 10h5v5h-5z',
  open: 'M7 4H4v10h10v-3M10 3.5h4.5V8M14 4 8 10', copy: 'M6.5 6.5h8v8h-8zM4 11.5h-.5v-8h8V4',
  folder: 'M2.5 5h5l1.5 2h6.5v7.5h-13z', shield: 'M9 2.5 14.5 5v4c0 3.5-2.5 5.5-5.5 6.5C6 14.5 3.5 12.5 3.5 9V5z',
  image: 'M2.5 3.5h13v11h-13zM3 12.5l3.5-4 3 3 2-2 3.5 3.5M11.5 6.5v.01', trash: 'M3.5 5h11M7 5V3h4v2M5 5l.7 10h6.6L13 5',
};
Object.assign(SHAPES, { admin: SHAPES.shield, paste: SHAPES.clipboard, 'copy-path': SHAPES.copy, delete: SHAPES.trash, pin: 'M9 11v4.5M6 3h6l-1 4 2 4H5l2-4z', quicklinks: SHAPES.link });
const drawing = (name) => {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('viewBox', '0 0 18 18');
  const path = document.createElementNS('http://www.w3.org/2000/svg', 'path');
  path.setAttribute('d', SHAPES[name]);
  svg.append(path);
  return svg;
};

const VIEWS = {
  root: 'Search for apps or commands...',
  clipboard: 'Search clipboard history...',
  emoji: 'Search emoji and symbols...',
};
const COLUMNS = 10;
let view = 'root', rows = [], selected = 0, ticket = 0, menu = null, info = { version: '', hotkey: '', problems: [] };
let pointer = null; // Ignore hover until the mouse really moves, so rows appearing under it are not picked.

const status = (text = '', error = false) => {
  $('status').textContent = text;
  $('status').classList.toggle('error', error);
};

const icons = new Map(); // id to a data URL, or null when there is none
const loading = new Map();
function loadIcon(id) {
  if (!loading.has(id)) {
    loading.set(id, invoke('icon', { id }).catch(() => null).then((src) => {
      if (icons.size > 400) icons.clear();
      icons.set(id, src);
      loading.delete(id);
      return src;
    }));
  }
  return loading.get(id);
}
function picture(src) {
  const img = el('img');
  img.src = src;
  img.alt = '';
  return img;
}

function icon(row) {
  const box = el('span', 'icon');
  if (SHAPES[row.symbol]) box.append(drawing(row.symbol));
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

function draw() {
  const list = $('list');
  list.replaceChildren();
  let section = null, home = list;
  rows.forEach((row, i) => {
    if (row.section !== section) {
      section = row.section;
      if (section) list.append(el('h2', '', section));
      home = list;
      if (view === 'emoji') list.append(home = el('div', 'grid'));
    }
    let node;
    if (row.id.startsWith('calc:')) {
      node = el('div', 'card');
      node.append(el('div', '', row.subtitle), el('i'), el('div', '', row.title));
    } else if (view === 'emoji') {
      node = el('div', 'cell', row.symbol);
      node.title = row.title;
    } else {
      node = el('div', 'row');
      node.append(icon(row), title(row), el('span', 'subtitle', row.subtitle), el('span', 'accessory', row.accessory));
    }
    node.id = 'r' + i;
    node.setAttribute('role', 'option');
    node.onmousemove = (e) => { if (moved(e) && i !== selected) select(i, false); };
    node.onclick = () => { select(i, false); act(); };
    home.append(node);
  });
  if (!rows.length) {
    list.append(el('p', 'empty', view === 'clipboard' && !$('query').value ? 'Copy something and it appears here.' : 'No results'));
  }
  select(Math.min(selected, Math.max(rows.length - 1, 0)));
}

function moved(e) {
  const was = pointer;
  pointer = [e.screenX, e.screenY];
  return was && (was[0] !== pointer[0] || was[1] !== pointer[1]);
}

function select(i, scroll = true) {
  document.querySelector('#list [aria-selected=true]')?.removeAttribute('aria-selected');
  selected = i;
  const node = $('r' + i), row = rows[i];
  $('primary').hidden = $('actions-button').hidden = !row;
  $('query').setAttribute('aria-activedescendant', node ? node.id : '');
  if (!row) return;
  node.setAttribute('aria-selected', 'true');
  if (scroll) i === 0 ? ($('list').scrollTop = 0) : node.scrollIntoView({ block: 'nearest' });
  $('primary').firstElementChild.textContent = row.actions[0].label;
  if (view === 'emoji') status(row.title);
}

async function search(keep = false) {
  const mine = ++ticket;
  try {
    const found = await invoke('search', { view, query: $('query').value });
    if (mine !== ticket) return; // A newer keystroke already asked again.
    rows = found;
    if (!keep) selected = 0;
    draw();
  } catch (e) { status(String(e), true); }
}

function open(next, query = '') {
  view = next;
  $('back').hidden = view === 'root';
  $('logo').hidden = view !== 'root';
  $('query').placeholder = VIEWS[view];
  $('query').value = query;
  status(view === 'root' ? info.problems[0] : '', view === 'root' && info.problems.length > 0);
  closeMenu();
  $('query').focus();
  return search();
}

async function act(action, id) {
  const row = id ? { id } : rows[selected];
  if (!row) return;
  // Enter pressed before the newest results arrived must not run an older row.
  const wanted = action ?? row.actions?.[0].id ?? 'open';
  closeMenu();
  try {
    const done = await invoke('run', { id: row.id, action: wanted, query: $('query').value });
    if (done.kind === 'view') await open(done.value);
    else if (done.kind === 'fill') { $('query').value = done.value; await search(); }
    else if (done.kind === 'refresh') await search(true);
  } catch (e) { status(String(e), true); }
}

// Menus: the Niwcast menu at the bottom left, and the actions for the selected row.
const APP_MENU = () => [
  { label: 'Clipboard History', symbol: 'clipboard', run: () => open('clipboard') },
  { label: 'Search Emoji', symbol: 'emoji', run: () => open('emoji') },
  { label: 'Edit Quicklinks', symbol: 'link', run: () => act('open', 'cmd:quicklinks') },
  { label: 'Show Log', symbol: 'log', run: () => act('open', 'cmd:log') },
  { label: 'About Niwcast', symbol: 'about', run: about },
  { label: 'Settings', symbol: 'settings', keys: ['Ctrl', ','], run: () => act('open', 'cmd:settings') },
  { label: 'Quit Niwcast', symbol: 'quit', run: () => act('open', 'cmd:quit') },
];
function about() {
  closeMenu();
  status(`Niwcast ${info.version}. AGPL-3.0, based in part on Tinycast.`);
}
function toggleMenu(kind) {
  if (menu?.kind === kind) return closeMenu();
  const row = rows[selected];
  if (kind === 'actions' && !row) return;
  closeMenu();
  menu = kind === 'app'
    ? { kind, heading: `Niwcast v${info.version}`, all: APP_MENU() }
    : { kind, heading: row.title, all: row.actions.map((a) => ({ label: a.label, symbol: a.id, keys: a.keys, run: () => act(a.id) })) };
  $('menu').className = kind === 'app' ? 'left' : 'right';
  $(kind === 'app' ? 'menu-button' : 'actions-button').setAttribute('aria-expanded', 'true');
  $('menu').hidden = false;
  drawMenu();
  $('menu-query').focus();
}
function closeMenu() {
  if (!menu) return;
  menu = null;
  $('menu').hidden = true;
  $('menu-query').value = '';
  $('menu-button').removeAttribute('aria-expanded');
  $('actions-button').removeAttribute('aria-expanded');
  $('query').focus();
}
function drawMenu() {
  const q = $('menu-query').value.trim().toLowerCase();
  menu.items = menu.all.filter((item) => item.label.toLowerCase().includes(q));
  $('menu-list').replaceChildren(el('h2', '', menu.heading));
  menu.items.forEach((item, i) => {
    const node = el('div', 'row');
    node.setAttribute('role', 'option');
    const keys = el('span', 'keys');
    (item.keys ?? []).forEach((k) => keys.append(el('kbd', '', k === 'Enter' ? '↵' : k)));
    node.append(drawing(SHAPES[item.symbol] ? item.symbol : 'open'), el('span', 'title', item.label), keys);
    node.onmousemove = (e) => { if (moved(e)) pick(i); };
    node.onclick = () => item.run();
    $('menu-list').append(node);
  });
  if (!menu.items.length) $('menu-list').append(el('p', 'empty', 'No actions'));
  pick(0);
}
function pick(i) {
  menu.at = i;
  $('menu-list').querySelectorAll('.row').forEach((n, j) => {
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
  if ($('query').value) { $('query').value = ''; return search(); }
  if (view !== 'root') return open('root');
  return invoke('hide');
}

const chord = (e) => [e.ctrlKey && 'Ctrl', e.altKey && 'Alt', e.shiftKey && 'Shift', e.key.length === 1 ? e.key.toUpperCase() : e.key].filter(Boolean).join('+');
document.addEventListener('keydown', (e) => {
  if (e.isComposing) return;
  const key = chord(e), stop = () => e.preventDefault();
  if (key === 'Escape') { stop(); return void escape(); }
  if (key === 'Ctrl+K') { stop(); return toggleMenu('actions'); }
  if (key === 'Ctrl+,') { stop(); return void act('open', 'cmd:settings'); }
  if (menu) {
    const n = menu.items.length;
    if (key === 'ArrowDown' || key === 'Tab') { stop(); if (n) pick((menu.at + 1) % n); }
    else if (key === 'ArrowUp' || key === 'Shift+Tab') { stop(); if (n) pick((menu.at + n - 1) % n); }
    else if (key === 'Enter') { stop(); menu.items[menu.at]?.run(); }
    return;
  }
  const n = rows.length, step = view === 'emoji' ? COLUMNS : 1;
  const go = (to) => { stop(); if (n) select(Math.max(0, Math.min(n - 1, to))); };
  if (key === 'ArrowDown') go(step === 1 && selected === n - 1 ? 0 : selected + step);
  else if (key === 'ArrowUp') go(step === 1 && selected === 0 ? n - 1 : selected - step);
  else if (view === 'emoji' && key === 'ArrowRight') go(selected + 1);
  else if (view === 'emoji' && key === 'ArrowLeft') go(selected - 1);
  else if (key === 'PageDown') go(selected + step * 8);
  else if (key === 'PageUp') go(selected - step * 8);
  else if (key === 'Tab' || key === 'Shift+Tab') stop();
  else if (key === 'Enter') { stop(); enter(); }
  else if (key === 'Backspace' && view !== 'root' && !$('query').value) { stop(); open('root'); }
  else {
    const action = rows[selected]?.actions.find((a) => a.keys.length > 1 && a.keys.join('+') === key);
    if (action) { stop(); act(action.id); }
    else if (e.ctrlKey && ['R', 'P', 'F', 'G', 'J', 'U', 'S', 'O'].includes(e.key.toUpperCase()) || key === 'F5' || key === 'F3') stop(); // Browser shortcuts.
  }
});
let pending = null;
async function enter() { await pending; act(); }
$('query').addEventListener('input', () => { closeMenu(); pointer = null; if (view === 'root') status(); pending = search(); });
$('menu-query').addEventListener('input', drawMenu);
$('back').onclick = () => open('root');
$('menu-button').onclick = () => toggleMenu('app');
$('actions-button').onclick = () => toggleMenu('actions');
$('primary').onclick = () => act();
document.addEventListener('mousedown', (e) => {
  if (menu && !e.target.closest('#menu, #menu-button, #actions-button')) closeMenu();
  if (!e.target.closest('input')) e.preventDefault(); // Typing always goes to the search field.
});
document.addEventListener('contextmenu', (e) => e.preventDefault());
window.addEventListener('focus', () => (menu ? $('menu-query') : $('query')).focus());

$('back').append(drawing('back'));
$('menu-button').append(drawing('menu'));
listen('panel-reset', () => { pointer = null; open('root'); });
listen('results-changed', ({ payload }) => { if (!menu && payload === view) search(true); });
invoke('info').then((i) => { info = i; return open('root'); }).then(() => invoke('ui_ready'));
