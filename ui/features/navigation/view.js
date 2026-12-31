// Switch Windows. Ported from Tinycast (AGPL-3.0): Features/WindowSwitcher/UI/{WindowSwitchScreen,WindowSwitchList,WindowSwitchCoordinator}.swift.

import { menus } from './menus.js';

const el = (tag, cls, text) => {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text != null) node.textContent = text;
  return node;
};
const icons = new Map(); // Program to a promise of its icon.

const page = () => {
  let root, ctx, round = null, rows = [], any = true, at = 0, text = '', ticket = 0, ready;
  const icon = (row) => {
    const box = el('span', 'icon');
    box.append(ctx.icon('window'));
    if (!icons.has(row.key)) {
      icons.set(row.key, ctx.call('icon', { key: row.key }).catch(() => null).then((src) => { if (!src) icons.delete(row.key); return src; }));
    }
    icons.get(row.key).then((src) => {
      if (!src) return;
      const img = el('img');
      img.alt = '';
      img.src = src;
      box.replaceChildren(img);
    });
    return box;
  };
  const draw = (keep) => {
    const list = root.firstChild;
    const found = rows.findIndex((r) => r.id === keep);
    at = found >= 0 ? found : Math.max(0, Math.min(at, rows.length - 1));
    list.replaceChildren(...rows.map((row, i) => {
      const node = el('div', row.minimized ? 'row minimized' : 'row');
      node.setAttribute('role', 'option');
      node.append(icon(row), el('span', 'title', row.title), el('span', 'accessory', row.minimized ? `${row.app} · ${tr('Minimized')}` : row.app));
      node.title = row.title;
      node.onclick = () => { select(i); act('open'); };
      node.oncontextmenu = () => { select(i); document.getElementById('actions-button').click(); };
      return node;
    }));
    if (!rows.length) list.append(el('p', 'empty', any ? tr('No windows found') : tr('No open windows')));
    select(at);
  };
  const select = (i) => {
    const nodes = root.querySelectorAll('.row');
    nodes[at]?.removeAttribute('aria-selected');
    at = i;
    const row = rows[at];
    if (!row) return ctx.actions([]);
    nodes[at].setAttribute('aria-selected', 'true');
    if (at === 0) root.firstChild.scrollTop = 0; else nodes[at].scrollIntoView({ block: 'nearest' });
    const action = (id, label, keys, symbol = id) => ({ id: symbol, label, keys, run: () => act(id) }); // The menu draws an action's id.
    ctx.actions([
      action('open', tr('Switch to Window'), ['Enter'], 'window'),
      !row.minimized && action('minimize', tr('Minimize Window'), ['Ctrl', 'Shift', 'M']),
      action('hide', tr('Hide Application'), ['Ctrl', 'Shift', 'H'], 'eye'),
      action('quit', tr('Quit Application'), ['Ctrl', 'Shift', 'Q']),
    ].filter(Boolean));
  };
  // Pressing the shortcut again goes round. The arrow keys stop at the ends, as in Tinycast.
  const step = (by) => { if (rows.length) select((((at + by) % rows.length) + rows.length) % rows.length); };
  const filter = async (keep) => {
    const mine = ++ticket;
    const found = await ctx.call('filter', { query: text });
    if (mine !== ticket || !root) return;
    ({ windows: rows, any } = found);
    draw(keep);
  };
  const act = async (action) => {
    const row = rows[at];
    if (!row) return;
    ctx.status();
    try {
      if ((await ctx.call('act', { id: row.id, action })) === 'refresh' && root) await filter(row.id);
    } catch (e) {
      if (!root) return;
      ctx.status(String(e?.message ?? e), true);
      await filter(row.id);
    }
  };
  return {
    placeholder: tr('Search open windows...'),
    mount(r, c) {
      [root, ctx, round, rows, any, at, text] = [r, c, null, [], true, 0, ''];
      const list = el('div', 'windows');
      list.setAttribute('role', 'listbox');
      root.append(list);
      // The shortcut again moves along the list, and letting go of it switches. Both wait for the rows.
      ctx.on('step', async (by) => { await ready; if (root) step(by); });
      ctx.on('release', async () => { await ready; if (root) act('open'); });
      ctx.on('changed', () => { if (root) filter(rows[at]?.id); });
      const mine = r, asked = ctx.call('show');
      ready = asked.then(async (first) => {
        if (root !== mine) return void c.call('hide', { round: first.round }); // Closed before it was there.
        round = first.round;
        if (text) await filter();
        else { ({ windows: rows, any } = first.rows); draw(); }
        if (first.steps) step(first.steps);
        if (first.released) act('open');
      }).catch((e) => { if (root === mine) ctx.status(String(e?.message ?? e), true); });
    },
    unmount() {
      if (round !== null) ctx.call('hide', { round }).catch(() => {});
      root = null;
      ticket++;
    },
    query(value) {
      if (value === text) return;
      text = value;
      at = 0;
      if (round !== null) filter().catch((e) => ctx.status(String(e?.message ?? e), true));
    },
    key(e) {
      if (e.ctrlKey || e.altKey || e.metaKey) return false;
      if (e.key === 'Tab') return true;
      const by = { ArrowDown: 1, ArrowUp: -1, PageDown: 8, PageUp: -8 }[e.key];
      if (by) { if (rows.length) select(Math.max(0, Math.min(rows.length - 1, at + by))); return true; }
      return false;
    },
  };
};

export default { switch: page(), menus };
