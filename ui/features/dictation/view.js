// The setup view: turn dictation on, and choose, download or remove a model.
const megabytes = (bytes) => `${Math.ceil(bytes / 1e6)} MB`;
const el = (tag, className, text) => {
  const e = document.createElement(tag);
  if (className) e.className = className;
  if (text !== undefined) e.textContent = text;
  return e;
};

let state; // { enabled, models } from the Rust side
let list, filter, selected, off, shape;

const run = (ctx, method, args) => ctx.call(method, args).then(() => refresh(ctx), (e) => ctx.status(String(e), true));
const refresh = (ctx) => ctx.call('models').then((next) => update(ctx, next), (e) => ctx.status(String(e), true));

const actionsFor = (ctx, id) => {
  const turn = { id: 'enable', label: state.enabled ? tr('Turn Off Dictation') : tr('Turn On Dictation'), run: () => { if (!state.enabled) selected = undefined; run(ctx, 'setEnabled', { on: !state.enabled }); } };
  if (id === 'enable') return [turn];
  const m = state.models.find((x) => x.id === id);
  if (!m) return [];
  if (m.progress) return [{ id: 'cancel', label: tr('Cancel Download'), run: () => run(ctx, 'cancelDownload') }];
  if (!m.installed) return [{ id: 'download', label: tr('Download Model'), run: () => run(ctx, 'download', { id }) }];
  return [
    { id: 'choose', label: tr('Use This Model'), run: () => run(ctx, 'choose', { id }) },
    { id: 'remove', label: tr('Remove Model'), keys: ['Ctrl', 'Shift', 'X'], run: () => run(ctx, 'remove', { id }) },
  ];
};

const stateOf = (m) => {
  if (m.progress?.unpacking) return tr('Unpacking...');
  if (m.progress) return tr`${megabytes(m.progress.received)} of ${megabytes(m.downloadBytes)}`;
  if (!m.installed) return tr`Download ${megabytes(m.downloadBytes)}`;
  return m.chosen ? tr('In use') : tr('Installed');
};

const row = (ctx, id, icon, title, subtitle, accessory) => {
  const r = el('div', 'line');
  r.dataset.id = id;
  r.setAttribute('role', 'option');
  const symbol = el('span', 'symbol');
  symbol.append(ctx.icon(icon));
  const words = el('div', 'words');
  words.append(el('div', 'name', title), el('div', 'about', subtitle));
  r.append(symbol, words, el('span', 'state', accessory));
  r.addEventListener('mousemove', () => select(ctx, id));
  r.addEventListener('click', () => { select(ctx, id); actionsFor(ctx, id)[0]?.run(); });
  return r;
};

const select = (ctx, id, force) => {
  if (id === selected && !force) return;
  selected = id;
  for (const r of list.querySelectorAll('.line')) {
    r.setAttribute('aria-selected', r.dataset.id === id);
    if (r.dataset.id === id) r.scrollIntoView({ block: 'nearest' });
  }
  ctx.actions(actionsFor(ctx, id));
};

const update = (ctx, next) => {
  if (!list) return; // The view closed while this was on its way.
  state = next;
  const shown = state.models.filter((m) => m.name.toLowerCase().includes(filter));
  // While a download runs only its numbers change, so the rows stay as they are.
  const nextShape = JSON.stringify([state.enabled, filter, shown.map((m) => [m.id, m.installed, m.chosen, !!m.progress])]);
  if (nextShape !== shape) {
    shape = nextShape;
    const rows = [];
    if (!filter) {
      rows.push(row(ctx, 'enable', 'mic', state.enabled ? tr('Dictation is on') : tr('Turn on Dictation'),
        tr('Uses your microphone. Speech becomes text on this PC, and recordings are never saved or sent.'), state.enabled ? tr('On') : tr('Off')));
      rows.push(el('h2', '', tr('Models')));
    }
    for (const m of shown) {
      const r = row(ctx, m.id, m.installed ? 'check' : 'plus', m.name, `${tr(m.languages)}. ${tr(m.summary)}`, stateOf(m));
      if (m.progress) r.append(el('div', 'bar'));
      rows.push(r);
    }
    if (rows.length) rows.push(el('p', 'credits', state.models.map((m) => `${m.credit} (${m.licence}).`).join(' ')));
    else rows.push(el('div', 'none', tr('No models found')));
    list.replaceChildren(...rows);
    const ids = [...list.querySelectorAll('.line')].map((r) => r.dataset.id);
    const missing = state.models.find((m) => m.chosen && !m.installed);
    const first = state.enabled && missing && ids.includes(missing.id) ? missing.id : ids[0];
    select(ctx, ids.includes(selected) ? selected : first, true);
  }
  for (const m of shown.filter((x) => x.progress)) {
    const r = list.querySelector(`[data-id="${m.id}"]`);
    r.querySelector('.state').textContent = stateOf(m);
    r.querySelector('.bar').style.width = `${Math.min(100, (100 * m.progress.received) / m.downloadBytes)}%`;
  }
};

export default {
  models: {
    placeholder: tr('Search dictation models...'),
    mount(root, ctx) {
      filter = '';
      selected = shape = undefined;
      list = root.appendChild(el('div', 'models'));
      list.setAttribute('role', 'listbox');
      off = ctx.on('models', (next) => update(ctx, next));
    },
    query(text, ctx) {
      filter = text.trim().toLowerCase();
      if (state) update(ctx, state);
      refresh(ctx);
    },
    key(event, ctx) {
      const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
      if (!step || !state) return false;
      const ids = [...list.querySelectorAll('.line')].map((r) => r.dataset.id);
      if (ids.length) select(ctx, ids[(ids.indexOf(selected) + step + ids.length) % ids.length]);
      return true;
    },
    unmount() {
      off?.();
      list = state = undefined;
    },
  },
};
