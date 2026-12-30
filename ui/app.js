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
  root: 'Search for apps or commands...',
  clipboard: 'Search clipboard history...',
  emoji: 'Search emoji and symbols...',
};
const COLUMNS = 10;
let view = 'root', rows = [], selected = 0, ticket = 0, menu = null, info = { version: '', hotkey: '', problems: [] };
let slim = false; // Compact mode's bar, before it grows into the full panel.
let custom = null, strips = []; // A feature's own view, and what features show above an empty search.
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

// Rows are drawn a screenful or two at a time: the emoji view has over 2,000.
const CHUNK = 120;
let drawn = 0, section = null, home = null;
function drawMore(upTo = drawn + CHUNK) {
  const list = $('list');
  for (; drawn < Math.min(upTo, rows.length); drawn++) {
    const row = rows[drawn];
    if (row.section !== section) {
      section = row.section;
      if (section) list.append(el('h2', '', section));
      home = list;
      if (view === 'emoji') list.append(home = el('div', 'grid'));
    }
    home.append(drawRow(row, drawn));
  }
}
function drawRow(row, i) {
  let node;
  if (row.id.startsWith('calc')) {
    node = el('div', 'card');
    node.append(el('div', '', row.subtitle), el('i'), el('div', '', row.title));
    if (row.id === 'calc-error:') node.classList.add('error');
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
  return node;
}

function draw() {
  const list = $('list');
  list.replaceChildren();
  drawn = 0;
  section = null;
  home = list;
  drawMore();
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
  if (i >= drawn) drawMore(i + CHUNK);
  const node = $('r' + i), row = rows[i];
  footer();
  $('query').setAttribute('aria-activedescendant', node ? node.id : '');
  if (!row) return;
  node.setAttribute('aria-selected', 'true');
  if (scroll) i === 0 ? ($('list').scrollTop = 0) : node.scrollIntoView({ block: 'nearest' });
  if (view === 'emoji') status(row.title);
}

function setSlim(on) {
  if (on === slim) return;
  slim = on;
  document.body.classList.toggle('slim', on);
  invoke('slim', { on });
}
const light = matchMedia('(prefers-color-scheme: light)');
function look() {
  const theme = info.appearance === 'system' ? (light.matches ? 'light' : 'dark') : info.appearance;
  document.documentElement.dataset.theme = theme;
  document.documentElement.toggleAttribute('data-glass', !!info.glass);
}
light.addEventListener('change', look);

const actionsNow = () => custom
  ? custom.actions
  : (rows[selected]?.actions ?? []).map((a) => ({ ...a, run: () => act(a.id) }));
function footer() {
  const [first] = actionsNow();
  $('primary').hidden = $('actions-button').hidden = !first;
  $('primary').firstElementChild.textContent = first?.label ?? '';
}

async function search(keep = false) {
  const mine = ++ticket;
  drawStrips();
  if (custom) return void guard(() => custom.view.query?.($('query').value, custom.ctx));
  try {
    const found = await invoke('search', { view, query: $('query').value });
    if (mine !== ticket) return; // A newer keystroke already asked again.
    rows = found;
    if (!keep) selected = 0;
    draw();
  } catch (e) { status(String(e), true); }
}

function open(next, query = '') {
  closeCustom();
  view = next;
  const small = !!info.compact && next === 'root' && !query;
  slim = small; // The window already has this size when the panel opens.
  document.body.classList.toggle('slim', small);
  invoke('slim', { on: small });
  $('back').hidden = view === 'root';
  $('glass').hidden = view !== 'root';
  $('query').placeholder = VIEWS[view] ?? pages.get(view)?.placeholder ?? 'Search...';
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
  return {
    ...base,
    on(event, fn) { stops.push(base.on(event, fn)); },
    close: () => invoke('hide'),
    back: () => open('root'),
    open: (name) => open(`${area}/${name}`),
    setQuery(text) { $('query').value = text; return search(); },
    status,
    actions: onActions,
    searchVisible(show) { $('query').hidden = !show; if (show) $('query').focus(); },
    release() { stops.forEach((stop) => stop()); },
  };
}
function openCustom(name) {
  const area = name.split('/')[0], root = el('div', `f-${area}`);
  const view = pages.get(name);
  rows = [];
  $('list').replaceChildren(root);
  $('list').classList.add('custom');
  const ctx = context(area, (actions) => { if (custom?.ctx === ctx) { custom.actions = actions; footer(); } });
  custom = { view, ctx, actions: [] };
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
  $('list').classList.remove('custom');
  $('list').replaceChildren();
}
function drawStrips() {
  const wanted = view === 'root' && !$('query').value && document.hasFocus();
  if (!wanted) return dropStrips();
  if (strips.length) return;
  for (const [area, home] of homes) {
    const root = el('div', `f-${area}`), ctx = context(area, () => {});
    const strip = { home, ctx, root };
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
  try {
    const done = await invoke('run', { id: row.id, action: wanted, query: $('query').value });
    if (done.kind === 'view') await open(done.value);
    else if (done.kind === 'fill') { $('query').value = done.value; await search(); }
    else if (done.kind === 'refresh') await search(true);
    else if (done.kind === 'status') status(done.value);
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
  if (slim) setSlim(false);
  if (menu?.kind === kind) return closeMenu();
  const actions = actionsNow();
  if (kind === 'actions' && !actions.length) return;
  closeMenu();
  menu = kind === 'app'
    ? { kind, heading: `Niwcast v${info.version}`, all: APP_MENU() }
    : { kind, heading: custom ? 'Actions' : rows[selected].title, all: actions.map((a) => ({ label: a.label, symbol: a.id, keys: a.keys, run: () => { closeMenu(); a.run(); } })) };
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
  if (custom && guard(() => custom.view.back?.(custom.ctx))) return;
  if ($('query').value && !$('query').hidden) { $('query').value = ''; return search(); }
  if (view !== 'root') return open('root');
  if (info.compact && !slim) return setSlim(true);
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
  if (stripFocus) {
    if (guard(() => stripFocus.home.key?.(e, stripFocus.ctx))) return stop();
    if (key === 'ArrowDown') { stop(); stripFocus = null; $('query').focus(); return select(selected); }
    if (key === 'ArrowUp') return stop();
    stripFocus = null;
    $('query').focus();
  }
  if (custom) {
    if (guard(() => custom.view.key?.(e, custom.ctx))) return stop();
    const mine = custom.actions.find((a, i) => (i === 0 && key === 'Enter') || (a.keys ?? []).join('+') === key);
    // Enter in a feature's own text box types a new line.
    if (mine && !(key === 'Enter' && document.activeElement.tagName === 'TEXTAREA')) { stop(); return mine.run(); }
    if (key === 'Backspace' && document.activeElement === $('query') && !$('query').value) { stop(); escape(); }
    return;
  }
  if (key === 'ArrowUp' && selected === 0 && strips.length) {
    stop();
    [stripFocus] = strips;
    document.querySelector('#list [aria-selected=true]')?.removeAttribute('aria-selected');
    return guard(() => stripFocus.home.focus?.(stripFocus.ctx));
  }
  if (slim) {
    const slots = [...$('slots').children], at = slots.indexOf(document.activeElement);
    if (key === 'ArrowDown') { stop(); setSlim(false); return $('query').focus(); }
    if (key === 'ArrowRight') { stop(); return (slots[at + 1] ?? slots.at(-1)).focus(); }
    if (key === 'ArrowLeft') { stop(); return (slots[at - 1] ?? $('query')).focus(); }
    if (key === 'Enter') { stop(); return at < 0 ? setSlim(false) : slots[at].click(); }
    if (key.length === 1) $('query').focus();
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
$('list').addEventListener('scroll', () => {
  const list = $('list');
  if (!custom && drawn < rows.length && list.scrollTop + list.clientHeight * 2 > list.scrollHeight) drawMore();
});
$('query').addEventListener('input', () => { if ($('query').value) setSlim(false); closeMenu(); pointer = null; if (view === 'root') status(); pending = search(); });
$('menu-query').addEventListener('input', drawMenu);
$('back').onclick = () => { if (!(custom && guard(() => custom.view.back?.(custom.ctx)))) open('root'); };
$('menu-button').onclick = () => toggleMenu('app');
$('actions-button').onclick = () => toggleMenu('actions');
$('primary').onclick = () => actionsNow()[0]?.run();
document.addEventListener('mousedown', (e) => {
  if (menu && !e.target.closest('#menu, #menu-button, #actions-button')) closeMenu();
  if (!custom && !e.target.closest('input')) e.preventDefault(); // Typing always goes to the search field.
});
document.addEventListener('contextmenu', (e) => e.preventDefault());
window.addEventListener('focus', () => { (menu ? $('menu-query') : $('query')).focus(); drawStrips(); });

$('back').append(drawing('back'));
$('glass').append(drawing('search'));
$('menu-button').append(drawing('menu'));
const { listen } = window.__TAURI__.event;
listen('panel-reset', ({ payload }) => { pointer = null; open(payload || 'root'); });
for (const [name, label] of [['clipboard', 'Clipboard History'], ['emoji', 'Search Emoji']]) {
  const button = el('button');
  button.type = 'button';
  button.title = label;
  button.setAttribute('aria-label', label);
  button.append(drawing(name));
  button.onclick = () => open(name);
  $('slots').append(button);
}
listen('look-changed', async () => { info = await invoke('info'); look(); });
listen('panel-hidden', closeCustom);
listen('results-changed', ({ payload }) => { if (!menu && !custom && payload === view) search(true); });
invoke('info').then(async (i) => { info = i; look(); await loadPages(i.features); return open('root'); }).then(() => invoke('ui_ready'));
