// The AI Chat window: saved chats on the left, one chat on the right.
// Layout follows Tinycast (AGPL-3.0): Features/AI/Chat/UI/{AIChatSplitViewController,AIChatSidebarView,AIChatDetailView}.swift
import { Chat } from './chat.js';
import { Gauge } from './gauge.js';
import { confirm, day, el, matches, message, pick } from './dom.js';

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

const filter = el('input', { type: 'search', placeholder: tr('Search chats'), spellcheck: false, aria: { label: tr('Search chats') } });
const saved = el('div', { className: 'saved' });
const title = el('h1');
const model = el('button', { type: 'button', className: 'model', title: tr('Choose a model (Ctrl+P)'), onclick: () => chat.pickModel() });
const effort = el('button', { type: 'button', className: 'model', title: tr('Reasoning effort (Ctrl+E)'), onclick: () => chat.pickEffort() });
const preset = el('button', { type: 'button', className: 'model', onclick: () => chat.pickPreset() });
const searching = el('button', { type: 'button', className: 'pill-on', title: tr('Web search is on. Press to turn it off.'), onclick: () => webSearch(false) }, ctx.icon('globe'), tr('Search'));
const server = el('span', { className: 'file server' });
const choices = el('div', { className: 'choices' });
const gauge = new Gauge();
const line = el('textarea', { rows: 1, placeholder: tr('Message'), aria: { label: tr('Message') } });
const mic = button('mic', tr('Dictate'), () => dictate());
const go = el('button', { type: 'button', className: 'go', onclick: () => send() });
const files = el('input', { type: 'file', multiple: true, hidden: true, onchange: () => { chat.attach([...files.files]); files.value = ''; } });
const chat = new Chat(ctx, 'window', { say, changed: draw, top: root });
const find = el('input', { type: 'search', placeholder: tr('Find in chat'), spellcheck: false, aria: { label: tr('Find in chat') } });
const findCount = el('span');
const findBar = el('div', { className: 'find', hidden: true }, find, findCount, button('close', tr('Close'), () => closeFind()));

const side = el('aside', {}, el('div', { className: 'side-top' }, filter, button('plus', tr('New chat (Ctrl+N)'), () => fresh())), saved);
const pane = el('main', {},
  el('div', { className: 'top' }, button('window', tr('Show or hide the list (Ctrl+B)'), () => fold()), title, button('menu', tr('Actions (Ctrl+K)'), () => actions())),
  findBar, el('div', { className: 'middle' }, chat.box, gauge.card), chat.ask, choices,
  el('div', { className: 'composer' }, el('div', { className: 'waiting' }, server, chat.staged), line,
    el('div', { className: 'under-line' }, button('plus', tr('Attach files, search the web, choose tools'), () => add()), files, searching, model, effort, preset, status, mic, gauge.ring, go)));
root.append(side, pane);

function fit() { line.style.height = 'auto'; line.style.height = `${Math.min(160, line.scrollHeight)}px`; }
let saving;
/** The line waits with its chat, so closing the window loses nothing. */
function keepLine(now) {
  clearTimeout(saving);
  const { id } = chat.now ?? {}, text = line.value;
  const save = () => id && ctx.call('keepUnsent', { id, text }).catch(() => {});
  if (now) save(); else saving = setTimeout(save, 300);
}
function typed() {
  const name = /^ *@(\S+)/.exec(line.value)?.[1].toLowerCase();
  const known = chat.setup?.servers.find((s) => s.server.enabled && s.server.slug === name);
  server.hidden = !known || !chat.setup.prefs.mcpEnabled;
  server.replaceChildren(ctx.icon('puzzle'), known ? `@${known.server.slug}` : '');
  const offered = line.value || chat.files.length ? [] : chat.choices;
  choices.replaceChildren(...offered.map((c) => el('button', { type: 'button', onclick: () => { chat.send(c); line.focus(); } }, c)));
}
line.oninput = () => { fit(); typed(); keepLine(); };
function put(text) { line.value = text; fit(); typed(); }

/** Files, web search and tools are set now and then, so one button holds them all. */
function add() {
  const can = chat.now?.model?.can ?? {}, { servers = [], prefs } = chat.setup ?? {};
  const on = servers.filter((s) => s.server.enabled), scope = chat.now?.scope;
  const within = on.filter((s) => !scope?.excluded.includes(s.server.slug)).length;
  const kinds = can.images && can.documents ? tr('Images, PDFs or text') : can.images ? tr('Images or text') : can.documents ? tr('PDFs or text') : tr('Text files');
  pick(root, {
    title: tr('Add to this chat…'), icon: ctx.icon, onPick: (i) => i.run(), items: [
      { title: tr('Attach Files…'), icon: 'file', note: kinds, run: () => files.click() },
      can.webSearch && { title: tr('Web Search'), icon: 'globe', checked: prefs?.webSearch, run: () => webSearch(!prefs.webSearch) },
      { title: tr('Tools'), icon: 'puzzle', note: !can.tools ? tr('Not with this model') : !prefs?.mcpEnabled || !on.length || !scope?.enabled ? tr('Off') : tr`${within} of ${on.length}`, run: () => chat.pickTools() },
    ].filter(Boolean),
  });
}
async function webSearch(on) {
  await chat.run(() => ctx.call('setPref', { key: 'webSearch', value: on }));
  if (chat.setup) chat.setup.prefs.webSearch = on;
  draw();
  line.focus();
}

async function send() {
  if (chat.now?.streaming) { chat.stop(); return; }
  const text = line.value;
  if (await chat.send(text) && line.value === text) { clearTimeout(saving); put(''); }
  line.focus();
}
/** The dictation feature records and types it out. Here it only fills the message field. */
let listening = false;
async function dictate() {
  if (listening) { ctx.call('dictateEnd').catch(() => {}); return; }
  listening = true;
  mic.classList.add('listening');
  mic.title = tr('Finish dictating');
  const text = await chat.run(() => ctx.call('dictate'));
  listening = false;
  mic.classList.remove('listening');
  mic.title = tr('Dictate');
  if (text) line.setRangeText(line.selectionStart > 0 && !/\s$/.test(line.value.slice(0, line.selectionStart)) ? ` ${text}` : text, line.selectionStart, line.selectionEnd, 'end');
  fit();
  typed();
  keepLine();
  line.focus();
}
/** What was typed goes along to the next chat, unless a line waits there already. */
async function goTo(args) {
  const text = line.value;
  if (text) { line.value = ''; keepLine(true); line.value = text; }
  const c = await chat.load(args);
  if (c) put(c.draft ?? text);
  keepLine(true);
  line.focus();
}
const fresh = () => goTo({ new: true });
const show = (id) => (id === chat.now?.id ? line.focus() : goTo({ id }));
function fold() {
  root.classList.toggle('folded');
  line.focus();
}

function draw() {
  const c = chat.now;
  title.textContent = c?.entries.length ? c.title : tr('New Chat');
  document.title = title.textContent;
  const m = c?.model;
  model.textContent = m ? `${m.name} · ${m.route}` : tr('No model');
  effort.disabled = !m?.efforts.length;
  effort.title = m?.efforts.length ? tr('Reasoning effort (Ctrl+E)') : tr('This model has no reasoning setting');
  effort.textContent = m?.efforts.length ? tr(m.efforts.find((e) => e.id === m.effort)?.title) ?? tr('Default') : tr('Reasoning');
  preset.hidden = Boolean(c?.entries.length) && !c.preset;
  preset.disabled = !c || Boolean(c.entries.length);
  preset.title = c?.entries.length ? tr("This chat's preset") : tr('Start this chat from a preset');
  preset.textContent = c?.preset?.name ?? tr('Preset');
  searching.hidden = !chat.setup?.prefs.webSearch || !m?.can.webSearch;
  gauge.show(chat);
  typed();
  go.textContent = c?.streaming ? tr('Stop') : tr('Send');
  go.disabled = !c;
  mark();
}

// The list

let items = [], renaming = null;
async function list() {
  if (renaming) return;
  let problem = '';
  try { items = await ctx.call('chats', { query: filter.value }); } catch (e) { items = []; problem = message(e); }
  let section;
  saved.replaceChildren(...items.flatMap((i) => {
    const b = el('button', { type: 'button', className: 'saved-row', onclick: () => show(i.id), oncontextmenu: (e) => { e.preventDefault(); actions(i); }, ondblclick: () => rename(i) },
      el('span', { className: 'name' }, i.title), el('span', { className: 'note' }, i.streaming ? tr('Answering…') : i.preview));
    b.dataset.id = i.id;
    b.onkeydown = (e) => {
      if (e.key === 'F2') { e.preventDefault(); rename(i); }
      if (e.key === 'Delete') { e.preventDefault(); remove(i); }
    };
    const head = i.pinned ? tr('Pinned') : day(i.updated);
    const h = head !== section && el('h2', {}, head);
    section = head;
    return h ? [h, b] : [b];
  }));
  if (!items.length) {
    const [head, more] = problem ? [tr('History Unavailable'), tr("Chats can't be saved on this PC right now.")] : filter.value ? [tr('No Results'), tr`Nothing matches “${filter.value}”.`] : [tr('No Chats Yet'), tr('Conversations stay on this PC.')];
    saved.append(el('div', { className: 'blank', title: problem }, el('b', {}, head), el('p', {}, more)));
  }
  mark();
}
/** In place, in the list. An empty name goes back to the one it had by itself. */
function rename(i) {
  if (root.classList.contains('folded')) fold();
  const row = [...saved.querySelectorAll('.saved-row')].find((b) => b.dataset.id === i.id);
  if (!row) return;
  const field = el('input', { className: 'renames', value: i.title, spellcheck: false, aria: { label: tr('Name of the chat') } });
  const end = async (keep) => {
    if (renaming !== field) return;
    renaming = null;
    if (keep && field.value.trim() !== i.title) await chat.run(() => ctx.call('rename', { id: i.id, name: field.value.trim() }));
    await list();
    line.focus();
  };
  renaming = field;
  field.onkeydown = (e) => {
    e.stopPropagation();
    if (e.isComposing) return;
    if (e.key === 'Enter') { e.preventDefault(); end(true); }
    if (e.key === 'Escape') { e.preventDefault(); end(false); }
  };
  field.onblur = () => end(true);
  row.replaceWith(field);
  field.select();
  field.focus();
}
const remove = (i) => confirm(root, tr`Delete “${i.title}”? It can't be undone.`, tr('Delete'), () => chat.run(() => ctx.call('delete', { id: i.id })));
const mark = () => saved.querySelectorAll('button').forEach((b) => b.setAttribute('aria-current', b.dataset.id === chat.now?.id));
let typing;
filter.oninput = () => { clearTimeout(typing); typing = setTimeout(list, 150); };

// Actions

const commands = () => {
  const c = chat.now;
  const some = Boolean(c?.entries.length);
  const act = (title, keys, run) => ({ id: title, title, note: keys, keys: keys ? keys.split('+') : [], run });
  return [
    c?.streaming && act(tr('Stop Response'), 'Ctrl+.', () => chat.stop()),
    act(tr('New Chat'), 'Ctrl+N', fresh),
    some && !c.streaming && act(tr('Regenerate'), 'Ctrl+R', () => chat.regenerate()),
    some && act(tr('Copy Last Response'), 'Ctrl+Shift+C', () => chat.copyLast()),
    some && act(tr('Find in Chat'), 'Ctrl+F', openFind),
    act(tr('Choose Model'), 'Ctrl+P', () => chat.pickModel()),
    c?.model?.efforts.length && act(tr('Reasoning Effort'), 'Ctrl+E', () => chat.pickEffort()),
    act(tr('Attach Files…'), 'Ctrl+O', () => files.click()),
    chat.files.length > 0 && act(tr('Remove Attachments'), '', () => chat.setFiles([])),
    act(tr('Show or Hide the List'), 'Ctrl+B', fold),
    act(tr('AI Settings'), 'Ctrl+Alt+,', () => ctx.call('openSettings')),
  ].filter(Boolean);
};
/** For the open chat, or for one in the list. */
function actions(item) {
  const c = item ?? (chat.now?.saved || chat.now?.entries.length ? chat.now : null);
  const run = (method, args, done) => chat.run(async () => { const out = await ctx.call(method, { id: c.id, ...args }); if (done) say(typeof done === 'function' ? done(out) : done); });
  const own = c ? [
    (item || c.saved) && { title: tr('Copy Deeplink'), run: () => chat.run(() => ctx.call('copyLink', { id: c.id })) },
    { title: tr('Rename'), run: () => rename(c) },
    { title: c.pinned ? tr('Unpin') : tr('Pin'), run: () => run('pin', { pinned: !c.pinned }) },
    { title: tr('Copy Chat'), run: () => run('copy', {}, tr('Chat copied')) },
    { title: tr('Export as Markdown…'), run: () => run('export', {}, (name) => (name ? tr`Saved as ${name}` : '')) },
    { title: tr('Delete…'), run: () => remove(c) },
  ].filter(Boolean) : [];
  const all = { title: tr('Delete All Chats…'), run: () => confirm(root, tr("Delete every chat that isn't pinned? It can't be undone."), tr('Delete All'), () => chat.run(async () => say(tr`${await ctx.call('deleteAll')} chats deleted`))) };
  pick(root, { title: item ? item.title : tr('Search actions…'), items: item ? own : [...commands(), ...own, all], onPick: (a) => a.run() });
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
  findCount.textContent = q ? (hits.length ? tr`${at + 1} of ${hits.length}` : tr('Nothing')) : '';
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
  if (matches(e, ['ctrl', 'g']) || matches(e, ['ctrl', 'shift', 'g'])) { e.preventDefault(); if (findBar.hidden) openFind(); else search(e.shiftKey ? -1 : 1); return; }
  // Menus and Find keep their own Escape.
  if (e.key === 'Escape') { e.preventDefault(); if (filter.value) { filter.value = ''; list(); line.focus(); } else ctx.close(); return; }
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
  if (more) { put(line.value ? `${line.value}\n${more}` : more); keepLine(); }
  line.focus();
});
ctx.on('continue', () => goTo({}));
window.addEventListener('pagehide', () => { if (listening) ctx.call('dictateEnd', { drop: true }); keepLine(true); ctx.call('leave', { surface: 'window' }); });
chat.load().then((c) => { put(c?.draft ?? ''); keepLine(); line.focus(); }).catch((e) => say(message(e), true));
list();
ctx.call('canDictate').then((yes) => { mic.hidden = !yes; });
// So that a second press of its hotkey can close the window.
const front = () => ctx.call('front', { on: document.hasFocus() }).catch(() => {});
addEventListener('focus', front);
addEventListener('blur', front);
ctx.on('dismiss', async () => { if (!document.hasFocus()) return; await ctx.call('closing'); ctx.close(); });
front();
