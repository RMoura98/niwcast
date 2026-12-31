'use strict';
// What the launcher's own pages do beyond listing rows: editing an entry, asking before all are deleted, Quick Look, dragging
// out, pasting several in a row and zooming the emoji grid. After Tinycast (AGPL-3.0): Features/Clipboard/UI/
// {ClipboardScreen,ClipboardEditField,ClipDrag}.swift, Features/Emoji/UI/EmojiScreen.swift and Windows/Dialog.
// Runs after ../../app.js and uses its page: rows, selected, select, search, setFilter, status, closeMenu, menu, view.
// app.js calls `row` for each row it draws, `selected` when the selection moves, and `act` before it runs an action.
(() => {
Object.assign(SHAPES, {
  'paste-keep': SHAPES.window, 'new-window': SHAPES.window, 'delete-all': SHAPES.trash, uninstall: SHAPES.trash, 'quick-look': SHAPES.eye, 'copy-deeplink': SHAPES.link,
  'reset-ranking': 'M3.5 9a5.5 5.5 0 1 0 2-4.2M3.5 2.5V6H7', 'restart-app': SHAPES.refresh, 'quit-app': SHAPES.quit, 'force-quit-app': SHAPES.close,
  hide: 'M1.5 9s3-5 7.5-5 7.5 5 7.5 5-3 5-7.5 5-7.5-5-7.5-5M11 9a2 2 0 1 1-4 0 2 2 0 0 1 4 0M3 15 15 3',
  'move-up': 'M9 15V3.5M4.5 8 9 3.5 13.5 8', 'move-down': 'M9 3v11.5M4.5 10 9 14.5l4.5-4.5',
  'zoom-reset': SHAPES.search, 'zoom-in': SHAPES.search + 'M7.5 5.5v4M5.5 7.5h4', 'zoom-out': SHAPES.search + 'M5.5 7.5h4',
});
const tool = (name, id = '', value = null) => invoke('clip_tool', { id, tool: name, value });
const failed = (e) => status(String(e), true);

// ---- A dialog over the panel. It stays inside the panel, which closes when another window takes the keyboard.
let dialog = null;
function ask({ title, text, content, focus, yes, danger, symbol, run, closed }) {
  closeMenu();
  close();
  const box = el('div'), heading = el('h1', '', title), problem = el('p', 'x-problem'), buttons = el('div', 'x-buttons');
  box.id = 'x-dialog';
  box.setAttribute('role', danger ? 'alertdialog' : 'dialog');
  box.setAttribute('aria-modal', 'true');
  box.setAttribute('aria-labelledby', heading.id = 'x-title');
  problem.setAttribute('role', 'alert');
  const button = (label, cls, fn) => {
    const node = el('button', cls, label);
    node.type = 'button';
    node.onclick = fn;
    buttons.append(node);
    return node;
  };
  const cancel = button(tr('Cancel'), '', () => close());
  let busy = false;
  const accept = async () => {
    if (busy) return;
    busy = true;
    try { await run(); } catch (e) { const said = tr(String(e)); problem.textContent = said[0].toUpperCase() + said.slice(1); busy = false; }
  };
  const ok = button(yes, danger ? 'danger' : 'main', accept);
  const card = el('div', content ? 'x-card wide' : 'x-card');
  if (symbol && SHAPES[symbol]) card.append(drawing(symbol));
  card.append(heading, el('p', '', text), ...(content ? [content] : []), problem, buttons);
  box.append(card);
  box.onmousedown = (e) => { e.stopPropagation(); if (e.target === box) e.preventDefault(); };
  $('panel').append(box);
  // Cancel has the focus before something is lost, so a held Enter deletes nothing.
  dialog = { box, closed, accept, last: focus ?? (danger ? cancel : ok) };
  dialog.last.focus({ focusVisible: true });
}
function close() {
  if (!dialog) return;
  const { box, closed } = dialog;
  box.remove();
  dialog = null;
  focusField();
  closed?.();
}
// First in line, so no key reaches the list behind the dialog.
addEventListener('keydown', (e) => {
  if (!dialog) return page(e);
  e.stopImmediatePropagation();
  if (e.isComposing) return;
  if (e.key === 'Escape') { e.preventDefault(); close(); }
  else if (e.key === 'Enter' && e.ctrlKey) { e.preventDefault(); if (dialog.box.querySelector('textarea')) dialog.accept(); }
  else if (e.key === 'Enter' && e.repeat && document.activeElement.tagName === 'BUTTON') e.preventDefault();
  else if (e.key === 'Tab' || (/^Arrow(Left|Right)$/.test(e.key) && document.activeElement.tagName === 'BUTTON')) {
    e.preventDefault();
    const all = [...dialog.box.querySelectorAll('textarea, button')], back = e.shiftKey || e.key === 'ArrowLeft';
    all[(all.indexOf(document.activeElement) + (back ? all.length - 1 : 1)) % all.length].focus();
  } else if (e.ctrlKey && !/^[acvxyz]$/i.test(e.key) && !/^(Arrow|Home|End|Backspace|Delete)/.test(e.key)) e.preventDefault(); // Browser shortcuts.
}, true);
document.addEventListener('focusin', (e) => { if (dialog?.box.contains(e.target)) dialog.last = e.target; });
addEventListener('focus', () => dialog?.last.focus());

// ---- Clipboard
async function edit(row) {
  const known = await invoke('clip_detail', { id: row.id });
  if (known?.text == null) return status(tr('That entry is gone.'), true);
  const field = el('textarea');
  field.value = known.text;
  field.spellcheck = false;
  field.setAttribute('aria-label', tr('Clipboard entry'));
  ask({ title: tr('Edit Entry'), text: tr('Ctrl+Enter saves.'), content: field, focus: field, yes: tr('Save'), run: async () => {
    await tool('save', row.id, field.value);
    close();
    await show(row.id);
  } });
  field.setSelectionRange(field.value.length, field.value.length);
}
/** Selects a row that may have moved, or that the filter or the search now leaves out. */
async function show(id) {
  const at = () => rows.findIndex((row) => row.id === id);
  await search(true);
  if (at() < 0 && filter !== 'all') await setFilter('all');
  if (at() < 0 && $('query').value) { $('query').value = ''; await search(); }
  previewed = null; // The text beside the list may have changed.
  if (at() >= 0) select(at());
}
const deleteAll = () => ask({
  title: tr('Delete All Entries'), text: tr('Are you sure you want to delete all clipboard history entries? Pinned entries are kept.'),
  yes: tr('Delete All'), danger: true, run: async () => { await tool('clear'); close(); await search(); },
});

let looking = false, looks = Promise.resolve();
const hasLook = (row) => row?.id.startsWith('clip:') && row.actions.some((a) => a.id === 'quick-look');
// One after another, so the last one asked for is the one that shows.
const look = (row, toggle) => { looks = looks.then(() => tool('look', row.id, toggle)).then((on) => { looking = on; }, (e) => { looking = false; failed(e); }); };
function closeLook() {
  if (!looking) return;
  looking = false;
  looks = looks.then(() => tool('close-look')).catch(() => {});
}
niwcast.feature('files-system').on('quick-look-closed', () => { looking = false; });
listen('panel-hidden', () => { close(); closeLook(); $('preview').querySelectorAll('audio, video').forEach((player) => player.pause()); });

// A copied file shows what is in it, as in Search Files: a video, a sound, the pages of a PDF or the start of a text.
const isFile = (row) => row?.id.startsWith('clip:') && row.symbol !== 'image' && row.actions.some((a) => a.id === 'copy-path');
const files = niwcast.feature('files-system');
let drawer = null;
import('../files-system/preview.js').then((all) => { drawer = all; });
const plain = preview;
preview = async () => {
  const row = rows[selected], next = view === 'clipboard' && !custom ? row?.id ?? null : null;
  const file = !!next && isFile(row), isNew = next !== previewed;
  if (isNew) {
    drawer?.release($('preview')); // A sound would play on.
    $('preview').classList.toggle('x-file', file);
  }
  const drawn = plain(), ticket = detailTicket;
  if (!isNew || !file || !drawer) return drawn;
  const [shown] = await Promise.all([tool('preview', row.id).catch(() => null), drawn]); // None when it is gone.
  if (ticket !== detailTicket || !(shown?.media || shown?.pages || shown?.text != null || shown?.image)) return;
  $('preview').querySelector('.stage')?.replaceWith(drawer.stage(shown, shown.path, files));
};

function drag(node, row) {
  node.draggable = true;
  // The page keeps the keyboard in the search field by refusing every press of the mouse, and then nothing can be dragged.
  node.addEventListener('mousedown', (e) => { e.stopPropagation(); setTimeout(focusField); });
  node.addEventListener('dragstart', (e) => {
    e.preventDefault(); // Windows takes over from here, so the entry can land in another program.
    tool('drag', row.id).catch(failed);
  });
}

// ---- Pasting several in a row
let pasting = false, keepUntil = 0;
async function pasteKeeping(row) {
  if (pasting) return;
  pasting = true;
  try {
    const done = await invoke('run', { id: row.id, action: 'paste-keep', query: $('query').value });
    status(done.value ?? '');
  } catch (e) { failed(e); }
  pasting = false;
  keepUntil = Date.now() + 1500;
}
addEventListener('keyup', (e) => { if (e.key === 'Alt') keepUntil = 0; }, true);

function page(e) {
  if (menu || custom || e.isComposing) return;
  const stop = () => { e.preventDefault(); e.stopImmediatePropagation(); };
  const row = rows[selected], keeps = row?.actions.some((a) => a.id === 'paste-keep');
  // Pasting lets go of Alt for the other program. Windows then reports a held Alt as up, and the next Enter would close the panel.
  if (e.key === 'Enter' && keeps && !e.ctrlKey && !e.shiftKey && (e.altKey || pasting || Date.now() < keepUntil)) {
    stop();
    if (!e.repeat) pasteKeeping(row);
    return;
  }
  if (e.key !== 'Alt') keepUntil = 0;
  // The keys for + and - differ between keyboards, and Ctrl with a digit means something else in the lists.
  const zoom = view === 'emoji' && e.ctrlKey && !e.altKey && { '+': 'zoom-in', '=': 'zoom-in', '-': 'zoom-out', _: 'zoom-out', 0: 'zoom-reset' }[e.key];
  if (zoom) { stop(); if (row?.actions.some((a) => a.id === zoom)) act(zoom); }
}

async function movePin(row, action) {
  await invoke('run', { id: row.id, action, query: $('query').value });
  await search(true);
  // The first one is in Pinned. The same emoji may also be under Frequently Used and in its own group.
  const at = rows.findIndex((r) => r.id === row.id);
  if (at >= 0) select(at);
}

/** The selection stays with what was pinned, wherever the list puts it. */
async function pin(row) {
  const at = selected, slot = row.id.startsWith('emoji:') && row.section === 'Pinned';
  await invoke('run', { id: row.id, action: 'pin', query: $('query').value });
  await search(true);
  // Unpinned in Pinned itself, it leaves its place to a neighbour. Elsewhere the grid only shifts.
  const to = slot ? Math.max(0, rows[at]?.section === 'Pinned' ? at : at - 1)
    : rows.findIndex((r) => r.id === row.id && (row.id.startsWith('clip:') || r.section === row.section));
  if (rows[to]) select(to);
}

const style = el('link');
style.rel = 'stylesheet';
style.href = 'features/launcher/extras.css';
document.head.append(style);
niwcast.extras = {
  row(node, row) {
    if (row.id.startsWith('clip:')) drag(node, row);
    if (row.id.startsWith('app:')) drag(node, row);
    if (row.id.startsWith('app:') && row.actions.some((a) => a.id === 'quit-app')) {
      node.querySelector('.icon')?.classList.add('running');
      node.setAttribute('aria-description', tr('Running'));
    }
  },
  /** For `ctx.confirm`. */
  confirm({ title, text = '', yes = 'OK', danger = false, symbol }, answer) {
    ask({ title, text, yes, danger, symbol, closed: () => answer(false), run: async () => { answer(true); close(); } });
  },
  selected(row) {
    if (!looking) return;
    if (hasLook(row)) look(row, false); else closeLook();
  },
  /** True when it is dealt with here. */
  act(row, action) {
    if (action === 'pin' && /^(clip|emoji):/.test(row.id)) { pin(row).catch(failed); return true; }
    const mine = row.id.startsWith('clip:')
      ? { edit: () => edit(row), 'delete-all': deleteAll, 'quick-look': () => look(row, true), 'paste-keep': () => pasteKeeping(row) }[action]
      : row.id.startsWith('emoji:')
      ? { 'paste-keep': () => pasteKeeping(row), 'move-up': () => movePin(row, action), 'move-down': () => movePin(row, action) }[action]
      : null;
    if (!mine) return false;
    Promise.resolve(mine()).catch(failed);
    return true;
  },
};
previewed = null;
if (rows.length && !custom) draw(); // Rows that were quicker than this file.
})();
