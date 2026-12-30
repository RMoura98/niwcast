// The floating notes window. Follows Tinycast (AGPL-3.0): Notes/UI/NotesCoordinator.swift, NotesView.swift,
// NoteFormattingBar.swift and NoteSwitcherView.swift.
import { ask } from './ask.js';
import { createEditor } from './editor.js';

const ctx = window.niwcast.feature('notes-snippets');
const $ = (id) => document.getElementById(id);
const SAVE_AFTER = 300;

let note = null;       // { id, title, text }: the note as last read or saved
let settings = { rendersMarkdown: true, showsFormattingBar: true, fits: true };
let timer = 0, work = Promise.resolve();

const fail = (e) => { $('error').textContent = e ? String(e.message ?? e) : ''; $('error').hidden = !e; };
/** One thing at a time, so a save can't land on a note that was just renamed or swapped. */
const queue = (task) => (work = work.then(task).then(() => fail(null), fail));

const editor = createEditor($('editor'), {
  changed() { clearTimeout(timer); timer = setTimeout(() => queue(save), SAVE_AFTER); count(); },
  moved: (now) => drawBar(now),
  sized: () => fitSoon(),
  open: (url) => ctx.call('notes.link', { url }).catch(fail),
});

async function save() {
  clearTimeout(timer);
  if (!note) return;
  const text = editor.text();
  if (text === note.text) return;
  const { title } = await ctx.call('notes.save', { id: note.id, text });
  Object.assign(note, { text, title });
  drawTitle();
}

function show(next) {
  note = next;
  $('editor').hidden = !note;
  $('none').hidden = Boolean(note);
  editor.load(note?.text ?? '');
  clearTimeout(timer);
  closeRename();
  drawTitle();
  count.now();
  drawSettings();
  (note ? editor : $('create-first')).focus();
  fitSoon();
}

const open = (id) => queue(async () => { await save(); show(await ctx.call('notes.open', { id })); });
const create = () => { closeSwitcher(); return queue(async () => { await save(); show(await ctx.call('notes.create')); }); };
const folder = () => queue(async () => { await save(); await ctx.call('notes.folder'); });
const close = () => queue(save).then(remember).then(() => { if ($('error').hidden) ctx.close(); });

function drawTitle() {
  $('title').textContent = note?.title ?? '';
  $('title').hidden = !note;
}

// The window grows and shrinks with the note, until someone gives it a height of their own.
// The limits are kept in src/win/note_window.rs too.

const LEAST = 180, MOST = 860, BROWSING = 330;
let given = null, fitting = false, asking = false, soon = 0, wished = 0;

function fitSoon() { if (!soon) soon = requestAnimationFrame(() => { soon = 0; fit(); }); }
async function fit() {
  if (!settings.fits || fitting) return;
  let height = note ? innerHeight + editor.lacks() : LEAST;
  if (!$('switcher').hidden || asking) height = Math.max(height, BROWSING);
  height = Math.min(MOST, Math.max(LEAST, Math.ceil(height)));
  // The same wish again would get the same answer, such as on a small screen.
  if (Math.abs(height - innerHeight) <= 1 || (height === wished && given === innerHeight)) return;
  fitting = true;
  wished = height;
  try { given = await ctx.call('notes.fit', { height }); } catch { given = null; }
  fitting = false;
  if (given !== null) { given = Math.round(given); fitSoon(); }
}
addEventListener('resize', () => {
  if (settings.fits && !fitting && given !== null && Math.abs(innerHeight - given) > 2) keepHeight(false);
  else fitSoon();
});
function keepHeight(fits) {
  settings.fits = fits;
  $('fit').hidden = fits;
  given = null;
  wished = 0;
  ctx.call('notes.remember', { fits }).catch(fail);
  if (fits) fitSoon();
}
const remember = () => ctx.call('notes.remember', { fits: null }).catch(() => {});

// Words and characters

const words = new Intl.Segmenter(undefined, { granularity: 'word' });
const letters = new Intl.Segmenter(undefined, { granularity: 'grapheme' });
let counting = 0;
function count() { clearTimeout(counting); counting = setTimeout(count.now, 150); }
count.now = () => {
  clearTimeout(counting);
  const text = note ? editor.text() : '';
  let w = 0, c = 0;
  for (const s of words.segment(text)) if (s.isWordLike) w++;
  for (const _ of letters.segment(text)) c++;
  const parts = note ? [`${w.toLocaleString()} ${w === 1 ? 'word' : 'words'}`, ` · ${c.toLocaleString()} ${c === 1 ? 'character' : 'characters'}`] : [];
  // A narrow window has room for the first one only.
  $('count').replaceChildren(...parts.map((textContent) => Object.assign(document.createElement('span'), { textContent })));
  $('count').title = parts.join('');
};

// Formatting bar. [name, what it looks like, key, action, is it on]

const BUTTONS = [
  ['Bold', 'B', 'Ctrl+B', ['inline', 'bold'], (f) => f.inline.includes('bold')],
  ['Italic', 'I', 'Ctrl+I', ['inline', 'italic'], (f) => f.inline.includes('italic')],
  ['Strikethrough', 'S', 'Ctrl+Shift+X', ['inline', 'strikethrough'], (f) => f.inline.includes('strikethrough')],
  ['Inline Code', 'code', 'Ctrl+E', ['inline', 'code'], (f) => f.inline.includes('code')],
  ['Link', 'link', 'Ctrl+K', ['link'], (f) => f.link],
  ['Code Block', '{ }', 'Ctrl+Shift+C', ['codeBlock'], (f) => f.codeBlock],
  ['Quote', '❞', 'Ctrl+Shift+B', ['quote'], (f) => f.quote],
  ['Numbered List', '1.', 'Ctrl+Shift+7', ['list', 'ordered'], (f) => f.list === 'ordered'],
  ['Bullet List', '•', 'Ctrl+Shift+8', ['list', 'bullet'], (f) => f.list === 'bullet'],
  ['Task List', '☑', 'Ctrl+Shift+9', ['list', 'task'], (f) => f.list === 'task'],
];
const HEADINGS = [['Text', 0], ['Heading 1', 1], ['Heading 2', 2], ['Heading 3', 3]];

const button = (name, look, title, run) => {
  const b = document.createElement('button');
  b.type = 'button';
  if (window.niwcast.SHAPES[look]) b.append(ctx.icon(look)); else b.textContent = look;
  b.setAttribute('aria-label', name);
  b.title = title;
  b.dataset.name = name;
  b.onmousedown = (e) => e.preventDefault(); // The note keeps the caret.
  b.onclick = run;
  return b;
};
const format = (...action) => { editor.act(...action); editor.focus(); };
const heading = button('Heading', 'H', 'Heading', () => toggleHeadings());
const buttons = BUTTONS.map(([name, look, key, action]) => button(name, look, `${name} (${key})`, () => format(...action)));
const pen = button('Formatting', 'edit', 'Formatting (Ctrl+Shift+T)', () => toggleBar());
heading.setAttribute('aria-haspopup', 'menu');
$('format').append(heading, ...buttons, pen);
$('headings').append(...HEADINGS.map(([name, level]) => {
  const b = button(name, name, level ? `Ctrl+Shift+${level}` : 'Ctrl+Shift+0', () => { toggleHeadings(false); format('heading', level); });
  b.setAttribute('role', 'menuitemradio');
  return b;
}));

let current = null;
function drawBar(now) {
  current = now;
  BUTTONS.forEach(([, , , , isOn], i) => buttons[i].setAttribute('aria-pressed', String(isOn(now))));
  heading.setAttribute('aria-pressed', String(now.heading > 0));
}
function toggleBar() {
  const open = $('format').classList.toggle('closed') === false;
  pen.setAttribute('aria-expanded', String(open));
  if (!open) toggleHeadings(false);
}
function toggleHeadings(open = $('headings').hidden) {
  $('headings').hidden = !open;
  heading.setAttribute('aria-expanded', String(open));
  if (!open) return;
  $('headings').style.left = `${heading.getBoundingClientRect().left}px`;
  [...$('headings').children].forEach((b, i) => b.setAttribute('aria-checked', String(current?.heading === HEADINGS[i][1])));
}

function drawSettings() {
  editor.renderMarkdown(settings.rendersMarkdown);
  $('fit').hidden = settings.fits;
  $('format').hidden = !note || !settings.showsFormattingBar || !settings.rendersMarkdown;
  if ($('format').hidden) toggleHeadings(false);
}

// Title

function closeRename() { $('rename').hidden = true; $('title').hidden = !note; }
function startRename() {
  if (!note) return;
  $('rename').value = note.title;
  $('rename').hidden = false;
  $('title').hidden = true;
  $('rename').select();
  $('rename').focus();
}
function rename(id, title) {
  return queue(async () => {
    await save();
    const renamed = await ctx.call('notes.rename', { id, title });
    if (note?.id === id) { note.id = renamed; note.title = renamed.replace(/\.md$/i, ''); drawTitle(); }
  });
}
function finishRename() {
  if ($('rename').hidden) return;
  const title = $('rename').value.trim();
  closeRename();
  if (note && title && title !== note.title) rename(note.id, title);
}

// Browsing

let found = [], picked = 0, asked = 0, renaming = null;
function openSwitcher() {
  $('switcher').hidden = false;
  $('find').value = '';
  $('find').focus();
  fitSoon();
  queue(save).then(() => find(note?.id));
}
function closeSwitcher() { if (!$('switcher').hidden) { $('switcher').hidden = true; renaming = null; editor.focus(); fitSoon(); } }
async function find(keep) {
  const mine = ++asked;
  let list;
  try { list = await ctx.call('notes.list', { query: $('find').value }); } catch (e) { return fail(e); }
  if (mine !== asked) return;
  found = list;
  picked = Math.max(0, found.findIndex((n) => n.id === keep));
  drawFound();
}
function drawFound() {
  $('found').replaceChildren(...found.map((n, i) => {
    const row = document.createElement('div');
    row.className = 'row';
    row.id = `found-${i}`;
    row.setAttribute('role', 'option');
    row.setAttribute('aria-selected', String(i === picked));
    if (renaming === n.id) {
      const input = Object.assign(document.createElement('input'), { value: n.title });
      input.setAttribute('aria-label', 'Note title');
      const done = (keep) => {
        if (renaming === null) return;
        renaming = null;
        const title = input.value.trim();
        $('find').focus();
        if (keep && title && title !== n.title) rename(n.id, title).then(() => find()); else drawFound();
      };
      input.onkeydown = (e) => {
        e.stopPropagation();
        if (e.key === 'Enter' || e.key === 'Escape') { e.preventDefault(); done(e.key === 'Enter'); }
      };
      input.onblur = () => done(true);
      row.append(ctx.icon('file'), input);
      queueMicrotask(() => { input.focus(); input.select(); });
      return row;
    }
    const title = Object.assign(document.createElement('span'), { className: 'title', textContent: n.title });
    const tool = (name, icon, key, run) => {
      const b = button(name, icon, `${name} (${key})`, (e) => { e.stopPropagation(); run(n); });
      b.tabIndex = -1;
      return b;
    };
    const tools = document.createElement('span');
    tools.className = 'tools';
    tools.append(tool('Rename', 'edit', 'F2', startRowRename), tool('Move to Recycle Bin', 'trash', 'Ctrl+Shift+Delete', remove));
    row.append(ctx.icon('file'), title, tools);
    row.onmousedown = (e) => e.preventDefault();
    row.onclick = () => { closeSwitcher(); open(n.id); };
    return row;
  }));
  if (!found.length) $('found').append(Object.assign(document.createElement('p'), { className: 'empty', textContent: 'No notes found' }));
  $('found').children[picked]?.scrollIntoView({ block: 'nearest' });
  $('find').setAttribute('aria-activedescendant', found.length ? `found-${picked}` : '');
}
function startRowRename(n) { renaming = n.id; picked = found.indexOf(n); drawFound(); }
async function remove(n) {
  asking = true;
  fitSoon();
  const yes = await ask(document.body, { title: `Move “${n.title}” to the Recycle Bin?`, message: 'You can get it back from there.', confirm: 'Move to Recycle Bin' });
  asking = false;
  fitSoon();
  if (!yes) return;
  queue(async () => {
    await save();
    await ctx.call('notes.delete', { id: n.id });
    if (note?.id === n.id) { note = null; show(await ctx.call('notes.open', { id: null })); }
  }).then(() => { if (!$('switcher').hidden) { $('find').focus(); find(); } });
}
$('find').oninput = () => find();

// Keys and buttons

function switcherKey(key, event) {
  const n = found.length;
  if (key === 'ArrowDown' && n) picked = (picked + 1) % n;
  else if (key === 'ArrowUp' && n) picked = (picked + n - 1) % n;
  else if (key === 'Enter' && found[picked]) { event.preventDefault(); const { id } = found[picked]; closeSwitcher(); return void open(id); }
  else if (key === 'F2' && found[picked]) { event.preventDefault(); return startRowRename(found[picked]); }
  else if (key === 'Ctrl+Shift+Delete' && found[picked]) { event.preventDefault(); return remove(found[picked]); }
  else return;
  event.preventDefault();
  drawFound();
}
document.addEventListener('keydown', (e) => {
  if (e.isComposing) return;
  const letter = /^[a-z]$/i.test(e.key) ? e.key.toUpperCase() : e.key;
  const key = (e.ctrlKey ? 'Ctrl+' : '') + (e.altKey ? 'Alt+' : '') + (e.shiftKey ? 'Shift+' : '') + letter;
  const run = {
    'Ctrl+N': create, 'Ctrl+P': () => ($('switcher').hidden ? openSwitcher() : closeSwitcher()), 'Ctrl+O': folder, 'Ctrl+W': close,
    'Ctrl+S': () => queue(save), 'Ctrl+Shift+T': () => { if (!$('format').hidden) toggleBar(); },
    'Ctrl+F': () => { if (note && $('switcher').hidden) editor.find(); },
    // The browser's own keys.
    'Ctrl+R': () => {}, 'Ctrl+Shift+R': () => {}, 'F5': () => {}, 'Ctrl+J': () => {}, 'Ctrl+U': () => {}, 'F7': () => {},
  }[key];
  if (run) { e.preventDefault(); if (!e.repeat) run(); return; }
  if (key === 'Escape') {
    if (e.defaultPrevented) return;
    e.preventDefault();
    if (!$('switcher').hidden) closeSwitcher();
    else if (!$('headings').hidden) toggleHeadings(false);
    else if (!$('rename').hidden) { closeRename(); editor.focus(); }
    else if (!editor.closeFind()) close();
  } else if (!$('switcher').hidden) switcherKey(key, e);
  else if (key === 'F2') { e.preventDefault(); startRename(); }
});
$('rename').onkeydown = (e) => { if (e.key === 'Enter') { e.preventDefault(); finishRename(); editor.focus(); } };
$('rename').onblur = finishRename;
$('title').onclick = startRename;
for (const [id, icon, run] of [['fit', 'window', () => keepHeight(true)], ['create', 'plus', create], ['browse', 'search', () => ($('switcher').hidden ? openSwitcher() : closeSwitcher())], ['folder', 'folder', folder], ['close', 'close', close]]) {
  $(id).append(ctx.icon(icon));
  $(id).setAttribute('aria-label', $(id).title);
  $(id).onmousedown = (e) => e.preventDefault();
  $(id).onclick = run;
}
$('create-first').onclick = create;
document.addEventListener('mousedown', (e) => {
  if (!e.target.closest('#switcher, #browse, .shade')) closeSwitcher();
  if (!e.target.closest('#headings, [data-name=Heading]')) toggleHeadings(false);
});
// Before the drag region sees it, since that would maximise the window.
$('bar').addEventListener('mousedown', (e) => {
  if (e.detail !== 2 || e.button || e.target.closest('button, input')) return;
  e.stopPropagation();
  ctx.call('notes.corner').then(remember, fail);
});
document.addEventListener('contextmenu', (e) => { if (!e.target.closest('.cm-content, input')) e.preventDefault(); });

// Another window took over, or this one is closing: nothing typed may wait for the timer.
addEventListener('blur', () => { queue(save); remember(); });
addEventListener('pagehide', () => { save().catch(() => {}); });
const reread = () => queue(async () => {
  // Another program, or a sync, may have changed the file.
  if (!note || editor.text() !== note.text) return;
  const { id } = note, fresh = await ctx.call('notes.open', { id });
  if (note?.id !== id || editor.text() !== note.text) return;
  if (fresh?.id !== id) show(fresh);
  else if (fresh.text !== note.text) { note = fresh; editor.refresh(fresh.text); clearTimeout(timer); drawTitle(); }
});
addEventListener('focus', reread);
ctx.on('notes-changed', reread);

ctx.on('note-selected', ({ id }) => { closeSwitcher(); if (id && id !== note?.id) open(id); else editor.focus(); });
ctx.on('note-deleted', ({ id }) => queue(async () => {
  if (note?.id !== id) return;
  note = null;
  show(await ctx.call('notes.open', { id: null }));
}));
const readSettings = () => queue(async () => { settings = await ctx.call('notes.settings'); drawSettings(); });
ctx.on('settings-changed', readSettings);
readSettings();
queue(async () => show(await ctx.call('notes.open', { id: null })));
