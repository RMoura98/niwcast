// The views of files-system. Lists the app can draw itself (volume, custom commands, applications) have no entry here.
const el = (tag, cls, text) => {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text != null) node.textContent = text;
  return node;
};
const button = (cls, text, run) => {
  const node = el('button', cls, text);
  node.type = 'button';
  node.onclick = run;
  return node;
};
const size = (n) => {
  const units = ['bytes', 'KB', 'MB', 'GB', 'TB'];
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

/* Search Files */

const FILTERS = [['all', 'All Types'], ['folders', 'Folders'], ['documents', 'Documents'], ['images', 'Images'],
  ['audio', 'Audio'], ['videos', 'Videos'], ['archives', 'Archives']];
const EMPTY = { all: 'No files found', folders: 'No folders found', documents: 'No documents found', images: 'No images found',
  audio: 'No audio found', videos: 'No videos found', archives: 'No archives found' };

const files = () => {
  let root, ctx, list, pane, chips, rows = [], at = 0, text = '', filter = 'all', ticket = 0, look = 0, icons = new Map(), was = null, shown = null;

  const search = async (keep) => {
    const mine = ++ticket;
    const answer = await attempt(ctx, () => ctx.call('files', { query: text, filter }));
    if (!answer || mine !== ticket) return;
    const path = keep && rows[at]?.path;
    rows = answer.rows;
    at = Math.max(0, rows.findIndex((r) => r.path === path));
    draw(answer.status);
  };
  const status = (s) => {
    if (!s.on) return ctx.status('File Search is turned off in Settings.', true);
    if (s.building) return ctx.status(`Indexing… ${s.count.toLocaleString()} items`);
    if (s.failed) return ctx.status('None of the folders in Search Scopes can be read.', true);
    ctx.status(`${s.count.toLocaleString()} items`);
  };
  const name = (row) => {
    const node = el('span', 'title');
    let from = 0;
    if (row.isDir && row.parent) node.append(el('i', '', `${row.parent} › `));
    for (const [a, b] of row.highlights) { node.append(row.name.slice(from, a), el('b', '', row.name.slice(a, b))); from = b; }
    node.append(row.name.slice(from));
    return node;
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
      img.src = url;
      box.replaceChildren(img);
    });
  };
  const seen = typeof IntersectionObserver === 'undefined' ? null : new IntersectionObserver((entries) => {
    for (const e of entries) if (e.isIntersecting) { seen.unobserve(e.target); icon(e.target.row, e.target.firstChild); }
  });
  const draw = (s) => {
    list.replaceChildren(el('h2', '', text.trim() ? 'Results' : 'Recent'));
    rows.forEach((row, i) => {
      const node = el('div', 'row');
      node.setAttribute('role', 'option');
      node.append(el('span', 'icon'), name(row));
      node.title = row.path;
      node.row = row;
      node.onclick = () => select(i);
      node.ondblclick = () => act('open');
      list.append(node);
      if (seen) seen.observe(node); else icon(row, node.firstChild);
    });
    if (!rows.length) list.append(el('p', 'empty', text.trim() || !s.on || s.building ? (s.building || !s.on ? '' : EMPTY[filter]) : 'Type to search files and folders'));
    status(s);
    select(at);
  };
  const select = (i) => {
    const nodes = list.querySelectorAll('.row');
    nodes[at]?.removeAttribute('aria-selected');
    at = i;
    const row = rows[at];
    if (!row) { ctx.actions([]); pane.replaceChildren(); shown = null; return; }
    nodes[at].setAttribute('aria-selected', 'true');
    if (at === 0) list.scrollTop = 0; else nodes[at].scrollIntoView({ block: 'nearest' });
    ctx.actions(row.actions.map((a) => ({ ...a, run: () => act(a.id) })));
    if (shown !== row.path) preview(row);
  };
  const act = (action) => attempt(ctx, async () => {
    const row = rows[at];
    if (!row) return;
    const done = await ctx.call('fileAction', { path: row.path, action });
    if (done.kind === 'refresh') search(true); else follow(ctx, done);
  });
  const preview = async (row) => {
    const mine = ++look;
    shown = row.path;
    const p = await ctx.call('preview', { path: row.path }).catch(() => null);
    if (mine !== look || !root) return;
    const stage = el('div', 'stage');
    if (p?.image) {
      const img = el('img');
      img.alt = '';
      img.src = p.image;
      stage.append(img);
    } else if (p?.text) stage.append(el('pre', '', p.text));
    else stage.append(ctx.icon(row.isDir ? 'folder' : 'file'));
    const info = el('dl');
    const date = (ms) => ms && new Date(ms).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' });
    for (const [label, value] of [['Name', p?.name], ['Where', p?.where], ['Type', p?.type], ['Size', p?.size],
      ['Created', date(p?.created)], ['Modified', date(p?.modified)], ['Stored', p?.online && 'Online only']]) {
      if (value) { const v = el('dd', '', value); v.title = value; info.append(el('dt', '', label), v); }
    }
    pane.replaceChildren(stage, info);
  };
  const choose = (next) => {
    filter = next;
    [...chips.children].forEach((c, i) => c.setAttribute('aria-pressed', String(FILTERS[i][0] === filter)));
    at = 0;
    search();
  };
  return {
    placeholder: 'Search files and folders...',
    mount(r, c) {
      [root, ctx, rows, at, text, filter, shown] = [r, c, [], 0, '', 'all', null];
      icons = new Map();
      chips = el('nav');
      chips.title = 'Tab and Shift+Tab change the type';
      for (const [id, label] of FILTERS) chips.append(button('chip', label, () => choose(id)));
      chips.firstChild.setAttribute('aria-pressed', 'true');
      list = el('div', 'found');
      list.setAttribute('role', 'listbox');
      pane = el('aside');
      const both = el('div', 'files');
      both.append(list, pane);
      root.append(chips, both);
      was = null;
      ctx.on('files', (s) => {
        status(s);
        // The first index has just arrived, or files changed while the person was only looking.
        const now = `${s.building} ${s.count}`;
        if (was !== null && now !== was && (!s.building || !rows.length) && at === 0) search(true);
        was = now;
      });
    },
    query(t) { text = t; at = 0; search(); },
    key(e) {
      const n = rows.length, plain = !e.ctrlKey && !e.altKey;
      const go = (i) => { if (n) select(Math.max(0, Math.min(n - 1, i))); return true; };
      if (!plain) return false;
      if (e.key === 'Tab') {
        const i = FILTERS.findIndex((f) => f[0] === filter);
        choose(FILTERS[(i + (e.shiftKey ? FILTERS.length - 1 : 1)) % FILTERS.length][0]);
        return true;
      }
      if (e.shiftKey) return false;
      if (e.key === 'ArrowDown') return go(at === n - 1 ? 0 : at + 1);
      if (e.key === 'ArrowUp') return go(at === 0 ? n - 1 : at - 1);
      if (e.key === 'PageDown') return go(at + 7);
      if (e.key === 'PageUp') return go(at - 7);
      return false;
    },
    unmount() { ticket++; look++; root = null; seen?.disconnect(); },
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
      if (!q) { root.append(el('p', 'empty', 'Nothing to confirm')); ctx.actions([{ id: 'back', label: 'Back', keys: [], run: () => ctx.back() }]); return; }
      question = q;
      const box = el('div', 'ask');
      box.setAttribute('role', 'alertdialog');
      box.append(el('h1', '', q.title));
      if (q.message) box.append(el('p', '', q.message));
      if (q.detail) box.append(el('pre', '', q.detail));
      const buttons = el('div', 'buttons');
      buttons.append(button('', 'Cancel', () => answer(false)), button(q.danger ? 'danger' : 'main', q.confirm, () => answer(true)));
      box.append(buttons);
      root.append(box);
      ctx.actions([
        { id: 'yes', label: q.confirm, keys: [], run: () => answer(true) },
        { id: 'no', label: 'Cancel', keys: [], run: () => answer(false) },
      ]);
    },
    query() {},
    // A held Enter picked the command and must not answer the question too. Rust checks this as well.
    key: (e) => e.key === 'Enter' && e.repeat,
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
  let root, ctx, draft, onKey = () => false;
  const save = () => attempt(ctx, async () => {
    if (!draft) return;
    const saved = await ctx.call('saveCommand', draft());
    ctx.status(`Saved ${saved.name}`);
    ctx.open('commands');
  });
  return {
    placeholder: '',
    async mount(r, c) {
      [root, ctx, draft] = [r, c, null];
      ctx.searchVisible(false);
      const old = await attempt(ctx, () => ctx.call('chosenCommand'));
      if (!r.isConnected) return;
      const start = old ?? { id: '', name: '', command: '', shell: 'powerShell', isEnabled: true, showsInRootSearch: true,
        loadsShellEnvironment: false, requiresConfirmation: false, showsConfirmation: false, showsOutput: false, arguments: [],
        workingDirectory: '', symbol: 'code' };
      const form = el('div', 'form');
      const name = input(start.name, 'Command name');
      let symbol = start.symbol;
      const pick = button('symbol', null, () => { grid.hidden = !grid.hidden; });
      pick.setAttribute('aria-label', 'Command icon');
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
      text.setAttribute('aria-label', 'Shell command');
      const shell = el('select');
      for (const [id, label] of [['powerShell', 'PowerShell'], ['pwsh', 'PowerShell 7 (if installed)'], ['cmd', 'Command Prompt']]) {
        const o = el('option', '', label);
        o.value = id;
        shell.append(o);
      }
      shell.value = start.shell;
      const folder = input(start.workingDirectory, 'Home folder');

      const args = el('div', 'arguments');
      const add = button('', 'Add Argument', () => { addArgument({ name: '', isOptional: false }).focus(); });
      const refresh = () => {
        add.disabled = args.children.length >= 3 || shell.value === 'cmd';
        [...args.children].forEach((a, i) => { a.firstChild.textContent = `$args[${i}]`; });
      };
      const addArgument = (a) => {
        const line = el('div', 'line');
        const [optional, box] = check('Optional', '', a.isOptional);
        const n = input(a.name, 'Argument name');
        const gone = button('', 'Remove', () => { line.remove(); refresh(); add.focus(); });
        gone.setAttribute('aria-label', 'Remove argument');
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
        ['showsInRootSearch', 'Show in root search', 'List this command alongside apps and other commands.'],
        ['loadsShellEnvironment', 'Load shell environment', 'Runs your PowerShell profile first, for its aliases and functions. Slower to start.'],
        ['requiresConfirmation', 'Needs confirmation', 'Ask before running this command.'],
        ['showsConfirmation', 'Show confirmation', 'Confirm on screen after the command succeeds.'],
        ['showsOutput', 'Show output', 'Show everything the command prints while it runs.'],
      ].map(([key, label, help]) => [key, ...check(label, help, start[key])]);

      form.append(
        field('Name & Icon', nameBox), field('Command', text, 'Example: Get-Date | Set-Clipboard'), field('Shell', shell),
        field('Run In', folder, 'The folder the command starts in. Leave empty for your home folder.'),
        field('Arguments', argBox, 'Asked for before the command runs. PowerShell reads them as $args[0], $args[1] and so on.'));
      // Clicking a word in these rows must not press the first button in them.
      form.querySelectorAll('.field').forEach((f) => { if (f.querySelector('button')) f.onclick = (e) => { if (!e.target.closest('button, input, .check')) e.preventDefault(); }; });
      boxes.forEach((b) => form.append(b[1]));
      root.append(form);
      draft = () => ({ ...start, name: name.value, command: text.value, shell: shell.value, workingDirectory: folder.value, symbol,
        arguments: [...args.children].map((a) => a.read()), ...Object.fromEntries(boxes.map(([key, , box]) => [key, box.checked])) });
      onKey = formKey(root, save);
      ctx.actions([{ id: 'save', label: old ? 'Save Command' : 'Create Command', keys: ['Ctrl', 'Enter'], run: save }]);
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
      if (!command) { root.append(el('p', 'empty', 'That command was deleted')); return; }
      const form = el('div', 'form');
      form.append(el('h1', '', command.name));
      const inputs = command.arguments.map((a) => input('', a.isOptional ? 'Optional' : 'Required'));
      command.arguments.forEach((a, i) => form.append(field(a.name, inputs[i])));
      root.append(form);
      run = () => attempt(ctx, async () => {
        const missing = inputs.find((n, i) => !n.value && !command.arguments[i].isOptional);
        if (missing) { missing.focus(); return; }
        follow(ctx, await ctx.call('runCommand', { id: command.id, values: inputs.map((n) => n.value) }));
      });
      onKey = formKey(root, () => run());
      ctx.actions([{ id: 'run', label: 'Run Command', keys: [], run: () => run() }]);
      inputs[0]?.focus();
    },
    query() {},
    key: (e) => onKey(e),
    unmount() { onKey = () => false; run = () => {}; },
  };
};

/* Output of a custom command */

const WORDS = { running: 'Running', succeeded: 'Finished', failed: 'Failed', stopped: 'Stopped' };
const output = () => {
  let root, ctx, log, head, now, revision, timer, loading;
  const load = async () => {
    if (loading) return;
    loading = true;
    now = await attempt(ctx, () => ctx.call('output'));
    loading = false;
    if (!root) return;
    if (!now) { root.replaceChildren(el('p', 'empty', 'No custom command has run yet')); return ctx.actions([]); }
    revision = now.revision;
    log.textContent = now.log;
    log.scrollTop = log.scrollHeight;
    draw();
  };
  const seconds = () => {
    const s = (now.state === 'running' ? now.millis + performance.now() - now.at : now.millis) / 1000;
    return s < 60 ? `${s.toFixed(1)} s` : `${Math.floor(s / 60)} min ${Math.floor(s % 60)} s`;
  };
  const draw = () => {
    now.at = performance.now();
    const code = now.state === 'failed' && now.exitCode != null ? ` with exit code ${now.exitCode}` : '';
    const dot = el('span', `dot ${now.state}`);
    const state = el('span', 'state');
    head.replaceChildren(dot, el('strong', '', now.name), el('code', '', now.command), state);
    const tick = () => { state.textContent = `${WORDS[now.state]}${code} · ${seconds()}`; };
    clearInterval(timer);
    if (now.state === 'running') timer = setInterval(tick, 100);
    tick();
    const copy = { id: 'copy', label: 'Copy Output', keys: ['Ctrl', 'Shift', 'C'], run: () => attempt(ctx, async () => {
      await navigator.clipboard.writeText(log.textContent);
      ctx.status('Output copied');
    }) };
    const stop = { id: 'stop', label: 'Stop', keys: [], run: () => attempt(ctx, () => ctx.call('stopCommand', { run: now.run })) };
    const again = { id: 'again', label: 'Run Again', keys: ['Ctrl', 'R'], run: () => attempt(ctx, async () => {
      const done = await ctx.call('rerunCommand');
      if (done.value === 'output') load(); else follow(ctx, done);
    }) };
    ctx.actions(now.state === 'running' ? [stop, copy] : [copy, again]);
  };
  return {
    placeholder: '',
    mount(r, c) {
      [root, ctx, now, loading] = [r, c, null, false];
      ctx.searchVisible(false);
      head = el('div', 'head');
      log = el('pre', 'log');
      log.tabIndex = 0;
      root.append(head, log);
      ctx.on('output', (o) => {
        if (!now || loading || o.run !== now.run || o.revision <= revision) return;
        // A missed step, or a log whose start was dropped: read it whole.
        if (o.trimmed || o.revision !== revision + 1) return void load();
        const following = log.scrollTop + log.clientHeight >= log.scrollHeight - 24;
        log.append(o.text);
        revision = o.revision;
        if (following) log.scrollTop = log.scrollHeight;
      });
      ctx.on('command-done', (o) => { if (o.run === now?.run || !now) load(); });
      load();
    },
    query() {},
    key(e) {
      const step = { ArrowDown: 40, ArrowUp: -40, PageDown: 260, PageUp: -260, Home: -1e9, End: 1e9 }[e.key];
      if (step) log.scrollTop += step;
      // Enter that started the command must not stop it.
      return !!step || (e.key === 'Enter' && e.repeat);
    },
    unmount() { root = null; clearInterval(timer); },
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
    root.replaceChildren(el('h2', '', `Left behind by ${app}`));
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
    if (!shown.length) root.append(el('p', 'empty', items.length ? 'No matching folders' : 'Nothing left to remove'));
    const on = items.filter((i) => i.on);
    ctx.status(items.length ? `${on.length} of ${items.length} selected · ${size(on.reduce((n, i) => n + (i.size ?? 0), 0))}` : '');
    const current = shown[at];
    ctx.actions(!items.length ? [] : [
      { id: 'remove', label: 'Move to Recycle Bin', keys: [], run: remove },
      ...(current ? [
        { id: 'toggle', label: current.on ? 'Unselect Folder' : 'Select Folder', keys: ['Ctrl', 'Enter'], run: toggle },
        { id: 'folder', label: 'Show in File Explorer', keys: ['Ctrl', 'Shift', 'O'], run: () => attempt(ctx, async () => {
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
    placeholder: 'Filter folders...',
    async mount(r, c) {
      [root, ctx, items, at, text] = [r, c, [], 0, ''];
      const answer = await attempt(ctx, () => ctx.call('leftovers'));
      if (!root) return;
      app = answer?.app ?? 'the application';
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
      if (e.key === 'ArrowDown') at = (at + 1) % n;
      else if (e.key === 'ArrowUp') at = (at + n - 1) % n;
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
  output: output(),
  leftovers: leftovers(),
};
