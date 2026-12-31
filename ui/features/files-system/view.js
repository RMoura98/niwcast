// The views of files-system. The app draws the list of applications itself.
import { el, release, stage } from './preview.js';

const button = (cls, text, run) => {
  const node = el('button', cls, text);
  node.type = 'button';
  node.onclick = run;
  return node;
};
const size = (n) => {
  const units = [tr('bytes'), 'KB', 'MB', 'GB', 'TB'];
  let i = 0;
  while (n >= 1024 && i < 4) { n /= 1024; i++; }
  return `${i && n < 100 ? n.toFixed(1) : Math.round(n)} ${units[i]}`;
};
/** Does what the app does after a row was run. */
const follow = (ctx, outcome) => {
  if (!outcome) return;
  if (outcome.kind === 'view') ctx.open(outcome.value);
  else if (outcome.kind === 'close') ctx.close();
  else if (outcome.kind === 'status') ctx.status(outcome.value);
};
const attempt = async (ctx, work) => {
  try { return await work(); } catch (e) { ctx.status(String(e), true); }
};

/** The name with the matched letters in bold. */
const marked = (node, text, highlights) => {
  let from = 0;
  for (const [a, b] of highlights) { node.append(text.slice(from, a), el('b', '', text.slice(a, b))); from = b; }
  node.append(text.slice(from));
  return node;
};
const information = (facts) => {
  const table = el('dl');
  for (const [label, value] of facts) {
    if (!value) continue;
    const line = el('div'), out = el('dd', '', value);
    out.title = value;
    line.append(el('dt', '', tr(label)), out);
    table.append(line);
  }
  return [el('h2', '', tr('Information')), table];
};
const empty = (symbol, title, detail) => {
  const box = el('div', 'nothing');
  if (symbol) box.append(symbol);
  box.append(el('strong', '', title));
  if (detail) box.append(el('p', '', detail));
  return box;
};
/** The same keys in every list here. */
/** Stops at the ends, as every list in Tinycast. */
const move = (e, at, n) => {
  if (e.ctrlKey || e.altKey || e.shiftKey || !n) return null;
  switch (e.key) {
    case 'ArrowDown': return Math.min(n - 1, at + 1);
    case 'ArrowUp': return Math.max(0, at - 1);
    case 'PageDown': return Math.min(n - 1, at + 7);
    case 'PageUp': return Math.max(0, at - 7);
    default: return null;
  }
};
/** Enter on a button that Tab reached presses that one, such as Cancel, and not the view's first action. */
const presses = (e) => {
  if (e.key !== 'Enter' || e.repeat || document.activeElement?.tagName !== 'BUTTON') return false;
  document.activeElement.click();
  return true;
};
/** Ctrl+X deletes the row, but still cuts text that is selected in the search field. */
const cuts = (e) => {
  const box = document.activeElement;
  if (!e.ctrlKey || e.shiftKey || e.altKey || e.key.toLowerCase() !== 'x' || box?.tagName !== 'INPUT' || box.selectionStart === box.selectionEnd) return false;
  document.execCommand('cut');
  return true;
};

/* Search Files */

// Titles and order from Tinycast (AGPL-3.0): Tinycast/Features/FileSearch/Model/FileSearchFilter.swift
const FILTERS = [['all', tr('All Types'), 'types', tr('No files found')], ['folders', tr('Folders'), 'folder', tr('No folders found')],
  ['documents', tr('Documents'), 'document', tr('No documents found')], ['images', tr('Images'), 'image', tr('No images found')],
  ['audio', tr('Audio'), 'wave', tr('No audio found')], ['videos', tr('Videos'), 'film', tr('No videos found')],
  ['archives', tr('Archives'), 'archive', tr('No archives found')]];

const files = () => {
  let root, ctx, list, pane, state = {}, rows = [], at = 0, text = '', filter = 'all', ticket = 0, look = 0, icons = new Map(), shown = null, large = false, plain = new Set();

  const search = async (keep) => {
    const mine = ++ticket;
    const answer = await attempt(ctx, () => ctx.call('files', { query: text, filter }));
    if (!answer || mine !== ticket || !root) return;
    const path = keep && rows[at]?.path;
    rows = answer.rows;
    at = Math.max(0, rows.findIndex((r) => r.path === path));
    state = answer.status;
    draw();
  };
  const status = () => ctx.status(!state.on ? '' : state.building ? tr`Indexing… ${state.count.toLocaleString(niwcast.language.locale)} items` : tr`${state.count.toLocaleString(niwcast.language.locale)} items`);
  /** Why there is no row, or null while a first answer is on its way. */
  const reason = () => {
    const blank = !text.trim();
    if (!state.on) return ['search', tr('File Search is turned off'), tr('Turn on “Enable File Search” in Settings.')];
    if (state.building) return ['archive', tr('Indexing your files…'), tr`${state.count.toLocaleString(niwcast.language.locale)} items so far. Results appear when it finishes.`];
    if (state.failed) return ['warning', tr('Couldn’t build the file index'), tr('None of the folders in Search Scopes can be read. Check them in Settings, then run Rebuild File Index.')];
    return [null, blank && filter === 'all' ? tr('Type to search files and folders') : FILTERS.find((f) => f[0] === filter)[3]];
  };
  /** One icon per kind of file, except where each file has its own. */
  const icon = (row, box) => {
    box.append(ctx.icon(row.isDir ? 'folder' : 'file'));
    const ext = row.name.includes('.') ? row.name.split('.').pop().toLowerCase() : '';
    const key = !row.isDir && ext && !['exe', 'lnk', 'ico', 'url', 'appref-ms'].includes(ext) ? '.' + ext : row.path;
    if (!icons.has(key)) icons.set(key, ctx.call('fileIcon', { path: row.path }).catch(() => null));
    icons.get(key).then((url) => {
      if (!url || !box.isConnected) return;
      const img = el('img');
      img.alt = '';
      img.draggable = false;
      img.src = url;
      box.replaceChildren(img);
    });
  };
  const seen = new IntersectionObserver((entries) => {
    for (const e of entries) if (e.isIntersecting) { seen.unobserve(e.target); icon(e.target.row, e.target.firstChild); }
  });
  const draw = () => {
    status();
    root.classList.toggle('none', !rows.length);
    if (!rows.length) {
      const [symbol, title, detail] = reason();
      list.replaceChildren(empty(symbol && ctx.icon(symbol), title, detail));
      return select(0);
    }
    list.replaceChildren(el('h2', '', text.trim() ? tr('Results') : tr('Recent')));
    rows.forEach((row, i) => {
      const node = el('div', 'row'), title = el('span', 'title');
      node.setAttribute('role', 'option');
      // Half the hits are some `src`, so a folder is named by where it sits.
      if (row.isDir && row.parent) title.append(el('i', '', `${row.parent}/`));
      node.append(el('span', 'icon'), marked(title, row.name, row.highlights));
      node.title = row.path;
      node.row = row;
      node.onclick = () => select(i);
      node.ondblclick = () => act('open');
      node.draggable = true;
      node.ondragstart = (e) => {
        // Windows takes over from here, so the file itself can land in another program.
        e.preventDefault();
        select(i);
        attempt(ctx, () => ctx.call('dragFile', { path: row.path }));
      };
      list.append(node);
      seen.observe(node);
    });
    select(at);
  };
  const select = (i) => {
    const nodes = list.querySelectorAll('.row');
    nodes[at]?.removeAttribute('aria-selected');
    at = i;
    const row = rows[at];
    if (!row) {
      look++;
      release(pane);
      pane.replaceChildren();
      shown = null;
      return ctx.actions([]);
    }
    nodes[at].setAttribute('aria-selected', 'true');
    if (at === 0) list.scrollTop = 0; else nodes[at].scrollIntoView({ block: 'nearest' });
    offer(row);
    if (shown === row.path) return;
    preview(row);
    if (large) attempt(ctx, () => ctx.call('quickLook', { path: row.path }));
  };
  /** Quick Look only where there is something to see, which the preview finds out. */
  const offer = (row) => ctx.actions(row.actions.filter((a) => a.id !== 'quick-look' || !plain.has(row.path)).map((a) => ({ ...a, run: () => act(a.id) })));
  const act = (action) => attempt(ctx, async () => {
    const row = rows[at];
    if (!row) return;
    if (action === 'quick-look') {
      large = await ctx.call('quickLook', { path: row.path, toggle: true });
      if (large) release(pane); // One of them playing is enough.
      return;
    }
    const done = await ctx.call('fileAction', { path: row.path, action });
    if (done.kind === 'refresh') search(true); else follow(ctx, done);
  });
  const preview = async (row) => {
    const mine = ++look;
    shown = row.path;
    release(pane);
    const p = await ctx.call('preview', { path: row.path }).catch(() => null);
    if (mine !== look || !root) return;
    // While the large window is open its key has to stay, to close it.
    if (p && !large && !p.isDir && !p.media && !p.pages && p.text == null && !p.image) plain.add(row.path); else plain.delete(row.path);
    if (rows[at]?.path === row.path) offer(rows[at]);
    const date = (ms) => ms && new Date(ms).toLocaleString(niwcast.language.locale, { dateStyle: 'medium', timeStyle: 'short' });
    pane.replaceChildren(stage(p, row.path, ctx), ...information([[tr('Name'), p?.name], [tr('Where'), p?.where], [tr('Type'), p?.type], [tr('Size'), p?.size],
      [tr('Created'), date(p?.created)], [tr('Modified'), date(p?.modified)], [tr('Stored'), p?.online && tr('Online only')]]));
  };
  const closeLarge = () => {
    if (!large) return false;
    ctx.call('closeQuickLook').catch(() => {});
    return true;
  };
  return {
    placeholder: tr('Search files and folders...'),
    mount(r, c) {
      [root, ctx, rows, at, text, filter, shown, large, state] = [r, c, [], 0, '', 'all', null, false, {}];
      icons = new Map();
      plain = new Set();
      list = el('div', 'found');
      list.setAttribute('role', 'listbox');
      pane = el('aside');
      // A click on play must not take typing away from the search field.
      pane.addEventListener('mouseup', () => { if (!String(getSelection())) ctx.searchVisible(true); });
      root.classList.add('split');
      root.append(list, pane);
      ctx.filter?.(FILTERS, filter, (id) => { filter = id; at = 0; });
      ctx.on('quick-look-closed', () => {
        large = false;
        if (root && rows[at]) preview(rows[at]); // It may have been playing.
      });
      ctx.on('files', (s) => {
        const before = state;
        state = s;
        if (!rows.length && s.building) return draw();
        status();
        // The first index has just arrived, or files changed while the person was only looking.
        if ((s.count !== before.count || s.building !== before.building) && !s.building && at === 0) search(true);
      });
    },
    query(t) { text = t; at = 0; search(); },
    key(e) {
      if (cuts(e)) return true;
      if (e.key === 'Tab') return true;
      const to = move(e, at, rows.length);
      if (to === null) return false;
      select(to);
      return true;
    },
    back: closeLarge,
    unmount() {
      ticket++;
      look++;
      release(pane);
      closeLarge();
      root = null;
      seen.disconnect();
    },
  };
};

/* Set Volume */

const volume = () => {
  let ctx, bar, read, picture;
  const draw = () => {
    const n = Number(bar.value);
    read.textContent = `${n}%`;
    bar.style.setProperty('--level', `${n}%`);
    picture.replaceChildren(ctx.icon(n === 0 ? 'mute' : 'volume'));
  };
  return {
    placeholder: '',
    async mount(root, c) {
      ctx = c;
      ctx.searchVisible(false);
      const now = await attempt(ctx, () => ctx.call('volume'));
      if (!root.isConnected || !now) return;
      const box = el('div', 'ask');
      const line = el('div', 'slider');
      bar = el('input');
      bar.type = 'range';
      [bar.min, bar.max, bar.step, bar.value] = [0, 100, 1, now.percent];
      bar.setAttribute('aria-label', tr('Output volume'));
      bar.oninput = draw;
      read = el('span');
      picture = el('div');
      line.append(picture, bar, read);
      const set = () => attempt(ctx, async () => follow(ctx, await ctx.call('setVolume', { percent: Number(bar.value) })));
      const buttons = el('div', 'buttons');
      buttons.append(button('', tr('Cancel'), () => ctx.back()), button('main', tr('Set Volume'), set));
      box.append(el('h1', '', tr('Set Volume')), el('p', '', tr('Choose the output volume.')), line, buttons);
      root.append(box);
      draw();
      ctx.actions([{ id: 'set', label: tr('Set Volume'), keys: [], run: set }]);
      bar.focus();
    },
    query() {},
    key(e) {
      if (!bar || e.ctrlKey || e.altKey) return false;
      const by = { ArrowRight: 5, ArrowUp: 5, ArrowLeft: -5, ArrowDown: -5, PageUp: 10, PageDown: -10, Home: -100, End: 100 }[e.key];
      if (by) {
        const n = Number(bar.value) + by;
        bar.value = Math.abs(by) === 5 ? Math.round(n / 5) * 5 : n;
        draw();
      }
      return !!by || (e.key === 'Enter' && e.repeat) || presses(e);
    },
    unmount() { bar = null; },
  };
};

/* Search Custom Commands */

// Whether the form was opened from the list.
let fromList = false;
// The form as it was, while the folder dialog is open: the panel hides behind that.
let kept = null;

const commands = () => {
  let root, ctx, list, pane, rows = [], any = false, at = 0, text = '', ticket = 0;
  const create = { id: 'create', label: tr('Create Custom Command'), keys: ['Ctrl', 'N'], run: () => act('create') };
  const act = (action) => attempt(ctx, async () => {
    if (action === 'run') {
      if (ctx.missing()) return;
      const typed = ctx.values();
      return follow(ctx, await ctx.call('runCommand', { id: rows[at].id, values: rows[at].inputs.map((i) => typed[i.id] ?? '') }));
    }
    const done = await ctx.call('commandAction', { id: rows[at]?.id ?? '', action });
    fromList = done.kind === 'view' && done.value === 'command-editor';
    if (done.kind === 'refresh') search(true); else follow(ctx, done);
  });
  const search = async (keep) => {
    const mine = ++ticket;
    const found = await attempt(ctx, () => ctx.call('commands', { query: text }));
    if (!found || mine !== ticket || !root) return;
    const id = keep && rows[at]?.id;
    ({ rows, any } = found);
    at = Math.max(0, rows.findIndex((r) => r.id === id));
    root.classList.toggle('none', !rows.length);
    list.replaceChildren(...rows.map((row, i) => {
      const node = el('div', 'row'), icon = el('span', 'icon');
      node.setAttribute('role', 'option');
      icon.append(ctx.icon(SYMBOLS.includes(row.symbol) ? row.symbol : 'code'));
      node.append(icon, marked(el('span', 'title'), row.name, row.highlights), el('span', 'accessory', row.isEnabled ? '' : tr('Disabled')));
      node.onclick = () => select(i);
      node.ondblclick = () => act(row.actions[0].id);
      return node;
    }));
    if (!rows.length) list.append(empty(null, any ? tr('No matching commands') : tr('No custom commands yet')));
    select(at);
  };
  const select = (i) => {
    const nodes = list.querySelectorAll('.row');
    nodes[at]?.removeAttribute('aria-selected');
    at = i;
    const row = rows[at];
    ctx.inputs(row?.id ?? '', row?.inputs ?? []);
    if (!row) {
      pane.replaceChildren();
      return ctx.actions([create]);
    }
    nodes[at].setAttribute('aria-selected', 'true');
    nodes[at].scrollIntoView({ block: 'nearest' });
    ctx.actions(row.actions.map((a) => ({ ...a, run: () => act(a.id) })));
    const box = el('div', 'stage');
    box.append(el('pre', '', row.command));
    pane.replaceChildren(box, ...information(row.info));
  };
  return {
    placeholder: tr('Search custom commands...'),
    mount(r, c) {
      [root, ctx, rows, at, text] = [r, c, [], 0, ''];
      list = el('div', 'found');
      list.setAttribute('role', 'listbox');
      pane = el('aside', 'script');
      root.classList.add('split');
      root.append(list, pane);
    },
    query(t) { text = t; at = 0; search(); },
    key(e) {
      if (cuts(e)) return true;
      const to = move(e, at, rows.length);
      if (to === null) return false;
      select(to);
      return true;
    },
    unmount() { ticket++; root = null; },
  };
};

/* The question before anything destructive */

const confirm = () => {
  let ctx, question, busy;
  const answer = (yes) => attempt(ctx, async () => {
    if (busy || !question) return;
    busy = true;
    try {
      const done = await ctx.call('answer', { token: question.token, yes });
      if (done.kind === 'cancelled') { question = null; ctx.back(); } else follow(ctx, done);
    } finally { busy = false; }
  });
  return {
    placeholder: '',
    async mount(root, c) {
      [ctx, question, busy] = [c, null, false];
      ctx.searchVisible(false);
      const mine = root;
      const q = await attempt(ctx, () => ctx.call('question'));
      if (!mine.isConnected) return;
      if (!q) { root.append(el('p', 'empty', tr('Nothing to confirm'))); ctx.actions([{ id: 'back', label: tr('Back'), keys: [], run: () => ctx.back() }]); return; }
      question = q;
      const box = el('div', 'ask');
      box.setAttribute('role', 'alertdialog');
      box.append(el('h1', '', tr(q.title)));
      if (q.message) box.append(el('p', '', tr(q.message)));
      if (q.detail) box.append(el('pre', '', q.detail));
      const buttons = el('div', 'buttons');
      if (q.cancel) buttons.append(button('', tr('Cancel'), () => answer(false)));
      buttons.append(button(q.danger ? 'danger' : 'main', tr(q.confirm), () => answer(true)));
      box.append(buttons);
      root.append(box);
      ctx.actions([
        { id: 'yes', label: q.confirm, keys: [], run: () => answer(true) },
        ...(q.cancel ? [{ id: 'no', label: tr('Cancel'), keys: [], run: () => answer(false) }] : []),
      ]);
    },
    query() {},
    // A held Enter picked the command and must not answer the question too. Rust checks this as well.
    key: (e) => (e.key === 'Enter' && e.repeat) || presses(e),
    back() { if (question) { answer(false); return true; } return false; },
    unmount() { question = null; },
  };
};

/* Forms */

const field = (label, control, help) => {
  const row = el('label', 'field');
  const side = el('div');
  side.append(control);
  if (help) side.append(el('small', '', help));
  row.append(el('span', '', label), side);
  return row;
};
const input = (value, placeholder) => {
  const node = el('input');
  node.type = 'text';
  node.value = value ?? '';
  node.placeholder = placeholder ?? '';
  node.spellcheck = false;
  node.autocomplete = 'off';
  return node;
};
const check = (label, help, value) => {
  const row = el('label', 'check');
  const box = el('input');
  box.type = 'checkbox';
  box.checked = value;
  const words = el('span');
  words.append(el('span', '', label), el('small', '', help));
  row.append(box, words);
  return [row, box];
};
/** Tab stays inside the form, and the form's own keys are left to its fields. */
const formKey = (root, save) => (e) => {
  if (e.key === 'Tab' && !e.ctrlKey && !e.altKey) {
    const all = [...root.querySelectorAll('input, textarea, select, button')].filter((n) => !n.disabled && n.offsetParent);
    const i = all.indexOf(document.activeElement);
    const next = all[(i + (e.shiftKey ? all.length - 1 : 1) + (i < 0 && e.shiftKey ? 1 : 0)) % all.length];
    next?.focus();
    next?.scrollIntoView({ block: 'nearest' });
    e.preventDefault();
    return true;
  }
  if (e.key !== 'Enter') return !e.ctrlKey && !e.altKey && e.key !== 'Escape';
  if (e.ctrlKey) { e.preventDefault(); save(); return true; }
  if (['TEXTAREA', 'BUTTON'].includes(document.activeElement?.tagName)) return true;
  return false;
};

const SYMBOLS = ['code', 'play', 'settings', 'refresh', 'trash', 'folder', 'file', 'search', 'link', 'lock', 'window', 'volume', 'moon',
  'clock', 'calendar', 'chart', 'chat', 'star', 'text', 'clipboard', 'image', 'mic', 'camera', 'puzzle', 'shield', 'check'];

const editor = () => {
  let root, ctx, draft, listed, reopened, onKey = () => false;
  const save = () => attempt(ctx, async () => {
    if (!draft) return;
    const saved = await ctx.call('saveCommand', draft());
    // The folder dialog closed the panel, so there may be no list to go back to.
    if (listed && reopened) await ctx.open('commands'); else await ctx.back();
    ctx.status(tr`Saved ${saved.name}`);
  });
  return {
    placeholder: '',
    async mount(r, c) {
      [root, ctx, draft] = [r, c, null];
      ctx.searchVisible(false);
      const back = kept;
      listed = back ? back.listed : fromList;
      reopened = Boolean(back);
      kept = null;
      fromList = false;
      const old = back ? back.draft : await attempt(ctx, () => ctx.call('chosenCommand'));
      if (!r.isConnected) return;
      const start = old ?? { id: '', name: '', command: '', shell: 'powerShell', isEnabled: true, showsInRootSearch: true,
        loadsShellEnvironment: false, requiresConfirmation: false, showsConfirmation: false, showsOutput: false, arguments: [],
        workingDirectory: '', symbol: 'code' };
      const form = el('div', 'form');
      const name = input(start.name, tr('Command name'));
      let symbol = start.symbol;
      const pick = button('symbol', null, () => { grid.hidden = !grid.hidden; });
      pick.setAttribute('aria-label', tr('Command icon'));
      const show = () => pick.replaceChildren(ctx.icon(SYMBOLS.includes(symbol) ? symbol : 'code'));
      const grid = el('div', 'symbols');
      grid.hidden = true;
      for (const s of SYMBOLS) {
        const b = button('symbol', null, () => { symbol = s; show(); grid.hidden = true; pick.focus(); });
        b.setAttribute('aria-label', s);
        b.append(ctx.icon(s));
        grid.append(b);
      }
      show();
      const top = el('div', 'line');
      top.append(pick, name);
      const nameBox = el('div');
      nameBox.append(top, grid);

      const text = el('textarea');
      text.value = start.command;
      text.rows = 5;
      text.spellcheck = false;
      text.setAttribute('aria-label', tr('Shell command'));
      const shell = el('select');
      for (const [id, label] of [['powerShell', 'PowerShell'], ['pwsh', tr('PowerShell 7 (if installed)')], ['cmd', tr('Command Prompt')]]) {
        const o = el('option', '', label);
        o.value = id;
        shell.append(o);
      }
      shell.value = start.shell;
      const folder = input(start.workingDirectory, tr('Home folder'));
      const choose = button('', tr('Choose…'), () => attempt(ctx, async () => {
        const mine = { draft: draft(), listed };
        const picked = await ctx.call('chooseFolder');
        if (picked) mine.draft.workingDirectory = picked;
        kept = mine;
        await ctx.call('showEditor');
      }));
      choose.setAttribute('aria-label', tr('Choose the folder to run in'));
      const place = el('div', 'line');
      place.append(folder, choose);

      const args = el('div', 'arguments');
      const add = button('', tr('Add Argument'), () => { addArgument({ name: '', isOptional: false }).focus(); });
      const refresh = () => {
        add.disabled = args.children.length >= 3 || shell.value === 'cmd';
        [...args.children].forEach((a, i) => { a.firstChild.textContent = `$args[${i}]`; });
      };
      const addArgument = (a) => {
        const line = el('div', 'line');
        const [optional, box] = check(tr('Optional'), '', a.isOptional);
        const n = input(a.name, tr('Argument name'));
        const gone = button('', tr('Remove'), () => { line.remove(); refresh(); add.focus(); });
        gone.setAttribute('aria-label', tr('Remove argument'));
        line.append(el('code'), n, optional, gone);
        line.read = () => ({ name: n.value, isOptional: box.checked });
        args.append(line);
        refresh();
        return n;
      };
      start.arguments.forEach(addArgument);
      shell.onchange = refresh;
      refresh();
      const argBox = el('div');
      argBox.append(args, add);

      const boxes = [
        ['showsInRootSearch', tr('Show in root search'), tr('List this command alongside apps and other commands.')],
        ['loadsShellEnvironment', tr('Load shell environment'), tr('Runs your PowerShell profile first, for its aliases and functions. Slower to start.')],
        ['requiresConfirmation', tr('Needs confirmation'), tr('Ask before running this command.')],
        ['showsConfirmation', tr('Show confirmation'), tr('Confirm on screen after the command succeeds.')],
        ['showsOutput', tr('Show output'), tr('Show everything the command prints while it runs.')],
      ].map(([key, label, help]) => [key, ...check(label, help, start[key])]);

      form.append(
        field(tr('Name & Icon'), nameBox), field(tr('Command'), text, tr('Example: Get-Date | Set-Clipboard')), field(tr('Shell'), shell),
        field(tr('Run In'), place, tr('The folder the command starts in. Leave empty for your home folder.')),
        field(tr('Arguments'), argBox, tr('Asked for before the command runs. PowerShell reads them as $args[0], $args[1] and so on.')));
      // Clicking a word in these rows must not press the first button in them.
      form.querySelectorAll('.field').forEach((f) => { if (f.querySelector('button')) f.onclick = (e) => { if (!e.target.closest('button, input, .check')) e.preventDefault(); }; });
      boxes.forEach((b) => form.append(b[1]));
      root.append(form);
      draft = () => ({ ...start, name: name.value, command: text.value, shell: shell.value, workingDirectory: folder.value, symbol,
        arguments: [...args.children].map((a) => a.read()), ...Object.fromEntries(boxes.map(([key, , box]) => [key, box.checked])) });
      onKey = formKey(root, save);
      ctx.actions([{ id: 'save', label: start.id ? tr('Save Command') : tr('Create Command'), keys: ['Ctrl', 'Enter'], run: save }]);
      name.focus();
    },
    query() {},
    key: (e) => onKey(e),
    unmount() { onKey = () => false; draft = null; },
  };
};

const ask = () => {
  let ctx, run = () => {}, onKey = () => false;
  return {
    placeholder: '',
    async mount(root, c) {
      ctx = c;
      ctx.searchVisible(false);
      const command = await attempt(ctx, () => ctx.call('chosenCommand'));
      if (!root.isConnected) return;
      if (!command) { root.append(el('p', 'empty', tr('That command was deleted'))); return; }
      const form = el('div', 'form');
      form.append(el('h1', '', command.name));
      const inputs = command.arguments.map((a) => input('', a.isOptional ? tr('Optional') : tr('Required')));
      command.arguments.forEach((a, i) => form.append(field(a.name, inputs[i])));
      root.append(form);
      run = () => attempt(ctx, async () => {
        const missing = inputs.find((n, i) => !n.value && !command.arguments[i].isOptional);
        if (missing) { missing.focus(); return; }
        follow(ctx, await ctx.call('runCommand', { id: command.id, values: inputs.map((n) => n.value) }));
      });
      onKey = formKey(root, () => run());
      ctx.actions([{ id: 'run', label: tr('Run Command'), keys: [], run: () => run() }]);
      inputs[0]?.focus();
    },
    query() {},
    key: (e) => onKey(e),
    unmount() { onKey = () => false; run = () => {}; },
  };
};

/* What an uninstalled program left behind */

const leftovers = () => {
  let root, ctx, items = [], at = 0, text = '', app = '';
  const visible = () => items.filter((i) => `${i.name} ${i.folder}`.toLowerCase().includes(text));
  const draw = () => {
    if (!root) return;
    const shown = visible();
    at = Math.max(0, Math.min(at, shown.length - 1));
    root.replaceChildren(el('h2', '', tr`Left behind by ${app}`));
    shown.forEach((item, i) => {
      const row = el('div', 'row');
      row.setAttribute('role', 'option');
      row.setAttribute('aria-checked', String(item.on));
      if (i === at) row.setAttribute('aria-selected', 'true');
      const box = el('span', `box ${item.on ? 'on' : ''}`);
      if (item.on) box.append(ctx.icon('check'));
      box.onclick = (e) => { e.stopPropagation(); at = i; toggle(); };
      row.append(box, el('span', 'title', item.name), el('span', 'subtitle', item.folder),
        el('span', 'accessory', item.size == null ? '' : `${item.more ? '≥ ' : ''}${size(item.size)}`));
      row.onclick = () => { at = i; draw(); };
      row.ondblclick = () => toggle();
      root.append(row);
      if (i === at) row.scrollIntoView({ block: 'nearest' });
    });
    if (!shown.length) root.append(el('p', 'empty', items.length ? tr('No matching folders') : tr('Nothing left to remove')));
    const on = items.filter((i) => i.on);
    ctx.status(items.length ? tr`${on.length} of ${items.length} selected · ${size(on.reduce((n, i) => n + (i.size ?? 0), 0))}` : '');
    const current = shown[at];
    ctx.actions(!items.length ? [] : [
      { id: 'remove', label: tr('Move to Recycle Bin'), keys: [], run: remove },
      ...(current ? [
        { id: 'toggle', label: current.on ? tr('Unselect Folder') : tr('Select Folder'), keys: ['Ctrl', 'Enter'], run: toggle },
        { id: 'folder', label: tr('Show in File Explorer'), keys: ['Ctrl', 'Shift', 'O'], run: () => attempt(ctx, async () => {
          await ctx.call('showLeftover', { path: current.path });
          ctx.close();
        }) }] : []),
    ]);
  };
  const toggle = () => { const item = visible()[at]; if (item) { item.on = !item.on; draw(); } };
  const remove = () => attempt(ctx, async () => {
    follow(ctx, await ctx.call('removeLeftovers', { paths: items.filter((i) => i.on).map((i) => i.path) }));
  });
  return {
    placeholder: tr('Filter folders...'),
    async mount(r, c) {
      [root, ctx, items, at, text] = [r, c, [], 0, ''];
      const answer = await attempt(ctx, () => ctx.call('leftovers'));
      if (!root) return;
      app = answer?.app ?? tr('the application');
      items = (answer?.items ?? []).map((i) => ({ ...i, on: true }));
      draw();
      for (const item of items) {
        const s = await ctx.call('leftoverSize', { path: item.path }).catch(() => null);
        if (!root) return;
        if (s) { item.size = s.bytes; item.more = s.more; draw(); }
      }
    },
    query(t) { text = t.trim().toLowerCase(); at = 0; draw(); },
    key(e) {
      const n = visible().length;
      if (e.ctrlKey || e.altKey || !n) return false;
      if (e.key === 'ArrowDown') at = Math.min(n - 1, at + 1);
      else if (e.key === 'ArrowUp') at = Math.max(0, at - 1);
      else return false;
      draw();
      return true;
    },
    unmount() { root = null; },
  };
};

export default {
  files: files(),
  confirm: confirm(),
  'command-editor': editor(),
  'command-arguments': ask(),
  volume: volume(),
  commands: commands(),
  leftovers: leftovers(),
};
