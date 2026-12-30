// The AI Chat window: saved chats on the left, one chat on the right.
// Layout follows Tinycast (AGPL-3.0): Features/AI/Chat/UI/{AIChatSplitViewController,AIChatSidebarView,AIChatDetailView}.swift
import { Chat } from './chat.js';
import { el, matches, message, pick } from './dom.js';

const ctx = window.niwcast.feature('ai');
const root = document.body;
const status = el('div', { className: 'said', aria: { role: 'status' } });
let quiet;
const say = (text, bad) => {
  status.textContent = text;
  status.classList.toggle('error', Boolean(bad));
  clearTimeout(quiet);
  quiet = setTimeout(() => { status.textContent = ''; }, bad ? 8000 : 2500);
};
const button = (icon, title, onclick) => el('button', { type: 'button', title, aria: { label: title }, onclick }, ctx.icon(icon));

const filter = el('input', { type: 'search', placeholder: 'Search chats', spellcheck: false, aria: { label: 'Search chats' } });
const saved = el('div', { className: 'saved' });
const title = el('h1');
const model = el('button', { type: 'button', className: 'model', title: 'Choose a model (Ctrl+P)', onclick: () => chat.pickModel() });
const effort = el('button', { type: 'button', className: 'model', title: 'Reasoning effort (Ctrl+E)', onclick: () => chat.pickEffort() });
const preset = el('button', { type: 'button', className: 'model', title: 'Chat preset', onclick: () => chat.pickPreset() });
const tools = el('button', { type: 'button', className: 'model', title: 'Tools', onclick: () => chat.pickTools() }, 'Tools');
const line = el('textarea', { rows: 1, placeholder: 'Message', aria: { label: 'Message' } });
const mic = button('mic', 'Dictate', () => dictate());
const go = el('button', { type: 'button', className: 'go', onclick: () => send() });
const files = el('input', { type: 'file', multiple: true, hidden: true, onchange: () => { chat.attach([...files.files]); files.value = ''; } });
const chat = new Chat(ctx, 'window', { say, changed: draw, top: root });
const find = el('input', { type: 'search', placeholder: 'Find in chat', spellcheck: false, aria: { label: 'Find in chat' } });
const findCount = el('span');
const findBar = el('div', { className: 'find', hidden: true }, find, findCount, button('close', 'Close', () => closeFind()));

const side = el('aside', {}, el('div', { className: 'side-top' }, filter, button('plus', 'New chat (Ctrl+N)', () => fresh())), saved);
const pane = el('main', {},
  el('div', { className: 'top' }, button('window', 'Show or hide the list (Ctrl+B)', () => fold()), title, button('menu', 'Actions (Ctrl+K)', () => actions())),
  findBar, chat.log, chat.ask, chat.staged,
  el('div', { className: 'composer' }, line, el('div', { className: 'under-line' }, button('plus', 'Attach files', () => files.click()), files, model, effort, preset, tools, status, mic, go)));
root.append(side, pane);

function fit() { line.style.height = 'auto'; line.style.height = `${Math.min(160, line.scrollHeight)}px`; }
line.oninput = fit;

async function send() {
  if (chat.now?.streaming) { chat.stop(); return; }
  const text = line.value;
  if (await chat.send(text) && line.value === text) { line.value = ''; fit(); }
  line.focus();
}
/** The dictation feature records and types it out. Here it only fills the message field. */
let listening = false;
async function dictate() {
  if (listening) { ctx.call('dictateEnd').catch(() => {}); return; }
  listening = true;
  mic.classList.add('listening');
  mic.title = 'Finish dictating';
  const text = await chat.run(() => ctx.call('dictate'));
  listening = false;
  mic.classList.remove('listening');
  mic.title = 'Dictate';
  if (text) line.setRangeText(line.selectionStart > 0 && !/\s$/.test(line.value.slice(0, line.selectionStart)) ? ` ${text}` : text, line.selectionStart, line.selectionEnd, 'end');
  fit();
  line.focus();
}
async function fresh() { await chat.load({ new: true }); line.focus(); }
async function show(id) {
  const c = await chat.load({ id });
  if (c?.draft) { line.value = c.draft; fit(); }
  line.focus();
}
function fold() {
  root.classList.toggle('folded');
  line.focus();
}

function draw() {
  const c = chat.now;
  title.textContent = c?.entries.length ? c.title : 'New Chat';
  document.title = title.textContent;
  const m = c?.model;
  model.textContent = m ? `${m.name} · ${m.route}` : 'No model';
  effort.hidden = !m?.efforts.length;
  effort.textContent = m?.efforts.find((e) => e.id === m.effort)?.title ?? 'Default';
  preset.hidden = !chat.setup?.presets.length && !c?.preset;
  preset.disabled = Boolean(c?.entries.length);
  preset.textContent = c?.preset?.name ?? 'No Preset';
  tools.hidden = !chat.setup?.prefs.mcpEnabled || !chat.setup.servers.length || !m?.can.tools;
  tools.classList.toggle('off', !c?.scope.enabled);
  go.textContent = c?.streaming ? 'Stop' : 'Send';
  go.disabled = !c;
  mark();
}

// The list

let items = [];
async function list() {
  try { items = await ctx.call('chats', { query: filter.value }); } catch { items = []; }
  let section;
  saved.replaceChildren(...items.flatMap((i) => {
    const b = el('button', { type: 'button', className: 'saved-row', onclick: () => show(i.id), oncontextmenu: (e) => { e.preventDefault(); actions(i); } },
      el('span', { className: 'name' }, i.title), el('span', { className: 'note' }, i.streaming ? 'Answering…' : i.preview));
    b.dataset.id = i.id;
    const head = i.pinned ? 'Pinned' : 'Chats';
    const h = head !== section && el('h2', {}, head);
    section = head;
    return h ? [h, b] : [b];
  }));
  if (!items.length) saved.append(el('p', { className: 'dim' }, filter.value ? 'Nothing matches.' : 'No saved chats yet.'));
  mark();
}
const mark = () => saved.querySelectorAll('button').forEach((b) => b.setAttribute('aria-current', b.dataset.id === chat.now?.id));
let typing;
filter.oninput = () => { clearTimeout(typing); typing = setTimeout(list, 150); };

// Actions

function dialog(label, value, done) {
  const field = el('input', { value, spellcheck: false, aria: { label } });
  const shade = el('div', { className: 'shade' }, el('div', { className: 'pick' }, field));
  const close = () => { shade.remove(); line.focus(); };
  shade.onmousedown = (e) => { if (e.target === shade) close(); };
  shade.onkeydown = (e) => {
    e.stopPropagation();
    if (e.isComposing) return;
    if (e.key === 'Enter') { e.preventDefault(); close(); done(field.value); }
    if (e.key === 'Escape') { e.preventDefault(); close(); }
  };
  root.append(shade);
  field.select();
}
function confirm(text, label, run) {
  const shade = el('div', { className: 'shade' });
  const close = () => { shade.remove(); line.focus(); };
  const no = el('button', { type: 'button', onclick: close }, 'Cancel');
  shade.append(el('div', { className: 'pick notice' }, el('p', {}, text), el('div', { className: 'buttons' }, no, el('button', { type: 'button', className: 'danger', onclick: () => { close(); run(); } }, label))));
  shade.onkeydown = (e) => { e.stopPropagation(); if (e.key === 'Escape') { e.preventDefault(); close(); } };
  root.append(shade);
  no.focus();
}

const commands = () => {
  const c = chat.now;
  const some = Boolean(c?.entries.length);
  const act = (title, keys, run) => ({ id: title, title, note: keys, keys: keys ? keys.split('+') : [], run });
  return [
    c?.streaming && act('Stop Response', 'Ctrl+.', () => chat.stop()),
    act('New Chat', 'Ctrl+N', fresh),
    some && !c.streaming && act('Regenerate', 'Ctrl+R', () => chat.regenerate()),
    some && act('Copy Last Response', 'Ctrl+Shift+C', () => chat.copyLast()),
    some && act('Find in Chat', 'Ctrl+F', openFind),
    act('Choose Model', 'Ctrl+P', () => chat.pickModel()),
    c?.model?.efforts.length && act('Reasoning Effort', 'Ctrl+E', () => chat.pickEffort()),
    act('Attach Files…', 'Ctrl+O', () => files.click()),
    chat.files.length > 0 && act('Remove Attachments', '', () => { chat.files = []; chat.drawFiles(); }),
    act('Show or Hide the List', 'Ctrl+B', fold),
    act('AI Settings', 'Ctrl+Alt+,', () => ctx.call('openSettings')),
  ].filter(Boolean);
};
/** For the open chat, or for one in the list. */
function actions(item) {
  const c = item ?? (chat.now?.saved || chat.now?.entries.length ? chat.now : null);
  const run = (method, args, done) => chat.run(async () => { const out = await ctx.call(method, { id: c.id, ...args }); if (done) say(typeof done === 'function' ? done(out) : done); });
  const own = c ? [
    (item || c.saved) && { title: 'Copy Deeplink', run: () => chat.run(() => ctx.call('copyLink', { id: c.id })) },
    { title: 'Rename…', run: () => dialog('Name of the chat', c.title, (name) => run('rename', { name })) },
    { title: c.pinned ? 'Unpin' : 'Pin', run: () => run('pin', { pinned: !c.pinned }) },
    { title: 'Copy Chat', run: () => run('copy', {}, 'Chat copied') },
    { title: 'Export to Downloads', run: () => run('export', {}, (name) => `Saved as ${name}`) },
    { title: 'Delete…', run: () => confirm(`Delete “${c.title}”? It can't be undone.`, 'Delete', () => run('delete')) },
  ].filter(Boolean) : [];
  const all = { title: 'Delete All Chats…', run: () => confirm("Delete every chat that isn't pinned? It can't be undone.", 'Delete All', () => chat.run(async () => say(`${await ctx.call('deleteAll')} chats deleted`))) };
  pick(root, { title: item ? item.title : 'Search actions…', items: item ? own : [...commands(), ...own, all], onPick: (a) => a.run() });
}

// Find

let hits = [], at = 0;
function openFind() { findBar.hidden = false; find.select(); find.focus(); search(); }
function closeFind() { findBar.hidden = true; CSS.highlights?.clear(); line.focus(); }
function search(step = 0) {
  const q = find.value.toLowerCase();
  hits = [];
  if (q) {
    const walk = document.createTreeWalker(chat.log, NodeFilter.SHOW_TEXT);
    for (let n = walk.nextNode(); n; n = walk.nextNode()) {
      const text = n.data.toLowerCase();
      if (text.length !== n.data.length) continue;
      for (let i = text.indexOf(q); i >= 0; i = text.indexOf(q, i + q.length)) {
        const r = new Range();
        r.setStart(n, i);
        r.setEnd(n, i + q.length);
        hits.push(r);
      }
    }
  }
  at = hits.length ? (at + step + hits.length) % hits.length : 0;
  findCount.textContent = q ? (hits.length ? `${at + 1} of ${hits.length}` : 'Nothing') : '';
  if (!CSS.highlights) return;
  CSS.highlights.set('ai-found', new Highlight(...hits));
  CSS.highlights.set('ai-now', new Highlight(...hits.slice(at, at + 1)));
  const fold = hits[at]?.startContainer.parentElement.closest('details');
  if (fold) fold.open = true;
  hits[at]?.startContainer.parentElement.scrollIntoView({ block: 'nearest' });
}
find.oninput = () => { at = 0; search(); };
find.onkeydown = (e) => {
  if (e.key === 'Enter') { e.preventDefault(); search(e.shiftKey ? -1 : 1); }
  if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); closeFind(); }
};

line.onkeydown = (e) => {
  if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) { e.preventDefault(); if (!e.repeat && !(chat.now?.streaming && line.value.trim())) send(); }
};
document.addEventListener('keydown', (e) => {
  if (e.isComposing || e.defaultPrevented) return;
  const hit = commands().find((c) => c.keys.length && matches(e, c.keys));
  if (hit) { e.preventDefault(); hit.run(); return; }
  if (matches(e, ['ctrl', 'k'])) { e.preventDefault(); actions(); return; }
  if (e.ctrlKey && e.key === 'Tab' && items.length) {
    e.preventDefault();
    const now = items.findIndex((i) => i.id === chat.now?.id);
    show(items[(now + (e.shiftKey ? -1 : 1) + items.length) % items.length].id);
    return;
  }
  // The browser's own keys.
  if ((e.ctrlKey && 'rpfgjuos'.includes(e.key.toLowerCase())) || e.key === 'F5' || e.key === 'F3') e.preventDefault();
});

pane.ondragover = (e) => { e.preventDefault(); pane.classList.add('drop'); };
pane.ondragleave = () => pane.classList.remove('drop');
pane.ondrop = (e) => { e.preventDefault(); pane.classList.remove('drop'); if (e.dataTransfer.files.length) chat.attach([...e.dataTransfer.files]); };
root.ondragover = (e) => e.preventDefault();
root.ondrop = (e) => e.preventDefault();

ctx.on('chats', list);
// Text from a link joins what is typed already.
ctx.on('draft', async () => {
  const more = await ctx.call('takeDraft').catch(() => null);
  if (more) { line.value = line.value ? `${line.value}\n${more}` : more; fit(); }
  line.focus();
});
ctx.on('continue', async () => { const c = await chat.load(); if (c?.draft) { line.value = c.draft; fit(); } line.focus(); });
window.addEventListener('pagehide', () => { if (listening) ctx.call('dictateEnd', { drop: true }); ctx.call('leave', { surface: 'window' }); });
chat.load().then((c) => { if (c?.draft) { line.value = c.draft; fit(); } line.focus(); }).catch((e) => say(message(e), true));
list();
ctx.call('canDictate').then((yes) => { mic.hidden = !yes; });
