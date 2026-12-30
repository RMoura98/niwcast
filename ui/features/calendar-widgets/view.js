// The strip on the empty search, and the views that need more than a list of rows.
import { Strip, KINDS, h, svg, draw, clock, progressBar } from './cards.js';
import land from './land.js';

const AREA = 'calendar-widgets';
let strip = null;

const home = {
  mount(root, ctx) {
    root.classList.add('cw-home');
    strip = new Strip(root, ctx);
    strip.start();
  },
  focus() {
    if (!strip?.home?.shown || !strip.home.cards.length) return false;
    strip.select(Math.max(0, strip.selected));
    return true;
  },
  key(e) {
    if (strip?.key(e)) return true;
    if (e.key === 'ArrowDown') strip?.select(-1);
    return false;
  },
  unmount() { strip?.stop(); strip = null; },
};
// An empty or hidden layout takes no space.
const use = Strip.prototype.use;
Strip.prototype.use = function (data) {
  if (this.root.classList.contains('cw-home')) this.root.classList.toggle('cw-shown', data.shown && data.cards.length > 0);
  use.call(this, this.root.classList.contains('cw-home') && !data.shown ? { ...data, cards: [] } : data);
};

const failed = (root, icon, error) => root.replaceChildren(h('div', 'cw-empty', draw(icon, 'large'), h('p', '', String(error))));

// Manage Widgets: a live preview over the gallery.
const manage = (() => {
  let preview, list, ctx, at = 0, shown = [];
  const added = (id) => preview.home.cards.findIndex((c) => c.id === id);
  const change = (what, id, by) => preview.act(async () => { await preview.layout(what, id, by); render(); });
  const toggle = (id) => change(added(id) < 0 ? 'add' : 'remove', id);
  function render() {
    if (!preview.home) return;
    preview.row.hidden = !preview.home.cards.length;
    list.replaceChildren(...shown.map((id, i) => {
      const on = added(id) >= 0;
      const node = h('div', 'cw-row', draw(KINDS[id].icon), h('span', '', KINDS[id].title), h('small', '', KINDS[id].about),
        h('small', 'right', on ? `${Math.round((preview.home.cards[added(id)].span / 12) * 100)}%  ✓` : ''));
      node.setAttribute('role', 'option');
      node.setAttribute('aria-selected', String(i === at));
      node.onclick = () => { at = i; toggle(id); };
      return node;
    }));
    if (!shown.length) list.append(h('p', 'cw-none', 'No widget by that name'));
    list.children[at]?.scrollIntoView({ block: 'nearest' });
    offer();
  }
  function offer() {
    const id = shown[at];
    if (!id) return ctx.actions([]);
    const on = added(id) >= 0, card = preview.home.cards[added(id)];
    const act = (label, keys, run) => ({ id: label.toLowerCase().replace(/ /g, '-'), label, keys: keys ? keys.split('+') : [], run });
    ctx.actions([act(on ? 'Remove Widget' : 'Add Widget', 'Enter', () => toggle(id)),
      ...(on ? preview.arrange(card).map(([label, keys, run]) => act(label, keys, () => preview.act(async () => { await run(); render(); }))) : []),
      act('Set Weather City', '', () => ctx.open('weather-city')), act('Change Clocks', '', () => ctx.open('clocks')),
      act('Track Flight', '', () => ctx.open('flight-number'))]);
  }
  return {
    placeholder: 'Search widgets...',
    mount(root, c) {
      ctx = c;
      root.classList.add('cw-manage');
      preview = new Strip(root, ctx, { interactive: false });
      list = h('div', 'cw-list');
      list.setAttribute('role', 'listbox');
      root.append(list, h('p', 'cw-hint', 'Choose up to four widgets. With the search empty, press ↑ for widgets.'));
      const draws = preview.use;
      preview.use = function (data) { draws.call(this, data); render(); };
      preview.start();
    },
    query(text) {
      const q = text.trim().toLowerCase();
      shown = Object.keys(KINDS).filter((id) => KINDS[id].title.toLowerCase().includes(q));
      at = 0;
      render();
    },
    key(e) {
      const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
      if (step && !e.ctrlKey) { if (shown.length) at = (at + step + shown.length) % shown.length; render(); return true; }
      if (!e.ctrlKey || !shown[at] || added(shown[at]) < 0) return false;
      const pressed = ['Ctrl', e.shiftKey && 'Shift', e.key === '+' ? '=' : e.key].filter(Boolean).join('+').replace('Ctrl+Shift+=', 'Ctrl+=');
      const found = preview.arrange(preview.home.cards[added(shown[at])]).find(([, keys]) => keys === pressed);
      if (found) preview.act(async () => { await found[2](); render(); });
      return Boolean(found);
    },
    unmount() { preview.stop(); },
  };
})();

// One meeting.
const details = {
  placeholder: 'Meeting details',
  mount(root, ctx) {
    root.classList.add('cw-page');
    const show = async () => {
      let m;
      try { m = await ctx.call('details'); } catch (e) { ctx.actions([]); return failed(root, 'calendar', e); }
      const dot = h('i', 'cw-dot');
      dot.style.background = m.color || 'var(--accent)';
      const section = (title, ...body) => [h('h3', '', title), ...body];
      const says = { accepted: 'Accepted', tentative: 'Maybe', declined: 'Declined', pending: 'No response' };
      const { location, attendees, notes } = m.details;
      root.replaceChildren(
        h('div', 'cw-head', draw('calendar', 'large'), h('div', '', h('h2', '', m.title), h('p', '', dot, [m.when, m.calendar, m.provider].filter(Boolean).join(' · ')))),
        ...(location ? [h('p', 'cw-place', draw('pin'), location)] : []),
        ...(attendees.length ? section('Attendees', ...attendees.map((a) =>
          h('div', 'cw-person', h('i', a.response), h('span', '', a.name), a.organizer ? h('small', '', 'Organizer') : null, h('small', 'right', says[a.response])))) : []),
        ...(notes ? section('Description', h('p', 'cw-notes', notes)) : []));
      const act = (id, label, keys) => ({ id, label, keys: keys.split('+'), run: async () => {
        try { await ctx.call('meeting', { id: m.id, action: id }); } catch (e) { ctx.status(String(e), true); }
      } });
      ctx.actions([m.provider && act('join', 'Join Meeting', 'Enter'), m.provider && act('copy', 'Copy Meeting Link', 'Ctrl+Enter'),
        m.page && act('calendar', 'Open in Calendar', m.provider ? 'Ctrl+O' : 'Enter')].filter(Boolean));
    };
    ctx.on('agenda', show);
    this.root = root;
    show();
  },
  key(e) { return scroll(this.root, e); },
  unmount() {},
};
function scroll(root, e) {
  const by = { ArrowDown: 40, ArrowUp: -40, PageDown: 300, PageUp: -300 }[e.key];
  if (by) root.scrollBy({ top: by });
  return Boolean(by);
}

// The flight, with its route over the outlines of the land.
function map({ arc, plane, estimated }) {
  // Follow the route's own direction past the date line, so it stays in one piece.
  const xs = [];
  for (const p of arc) {
    let x = p.lon;
    if (xs.length) x += Math.round((xs.at(-1) - x) / 360) * 360;
    xs.push(x);
  }
  const ys = arc.map((p) => -p.lat), W = 1.15;
  const mid = (v) => (Math.min(...v) + Math.max(...v)) / 2, size = (v) => Math.max(...v) - Math.min(...v);
  const height = Math.max(size(ys) * 1.5, (size(xs) * 1.25) / W, 14), width = height * W;
  const [left, top] = [mid(xs) - width / 2, mid(ys) - height / 2], unit = height / 330;
  const node = svg('svg', { class: 'cw-map', viewBox: `${left} ${top} ${width} ${height}`, role: 'img', 'aria-label': 'Route map' });
  const outline = land.map((ring) => {
    let d = 'M';
    for (let i = 0; i < ring.length; i += 2) d += `${ring[i]} ${-ring[i + 1]}${i + 2 < ring.length ? 'L' : 'z'}`;
    return d;
  }).join('');
  for (const turn of [-360, 0, 360]) node.append(svg('path', { class: 'land', d: outline, transform: `translate(${turn})` }));
  node.append(svg('path', { class: 'route', d: 'M' + xs.map((x, i) => `${x} ${ys[i]}`).join('L') }));
  for (const i of [0, xs.length - 1]) node.append(svg('circle', { class: 'stop', cx: xs[i], cy: ys[i], r: 4 * unit }));
  if (plane) {
    const x = plane.lon + Math.round((mid(xs) - plane.lon) / 360) * 360;
    const mark = draw('plane').firstChild;
    mark.setAttribute('class', 'plane');
    mark.setAttribute('transform', `translate(${x} ${-plane.lat}) rotate(${plane.heading}) scale(${1.3 * unit}) translate(-9 -9)`);
    const about = svg('title', {});
    about.textContent = estimated ? 'Estimated position' : 'Reported position';
    mark.append(about);
    node.append(mark);
  }
  return node;
}
const flight = {
  placeholder: 'Flight details',
  mount(root, ctx) {
    this.root = root;
    root.classList.add('cw-page', 'cw-flight-page');
    const change = { id: 'change', label: 'Change Flight', keys: [], run: () => ctx.open('flight-number') };
    const load = async (refresh) => {
      clearTimeout(this.timer);
      let answer;
      try { answer = await ctx.call('flight', { refresh }); } catch (e) { return failed(root, 'plane', e); }
      if (this.gone) return;
      const again = { id: 'refresh', label: 'Refresh', keys: ['Ctrl', 'R'], run: () => load(true) };
      if (answer.state !== 'found') {
        failed(root, 'plane', { none: 'No flight added', key: 'Add your flight data key in Settings', missing: `${answer.number} was not found. Check the flight number.`,
          limited: 'The flight service asked to wait. Try again later.', error: answer.error }[answer.state]);
        return ctx.actions(answer.state === 'none' || answer.state === 'missing' ? [change] : [again, change]);
      }
      const x = answer.flight;
      const end = (s, side) => h('div', `cw-stop ${side}`, h('b', '', s.code), h('span', '', s.name ?? ''), h('small', '', s.facilities ?? ''));
      const field = (label, value) => (value ? h('div', 'cw-field', h('small', '', label), h('span', '', value)) : null);
      const late = ['cancelled', 'delayed'].includes(x.phase);
      const info = h('div', 'cw-info',
        h('div', 'cw-line', h('b', 'cw-big', x.number), h('span', `cw-badge ${late ? 'alert' : ''}`, x.phaseTitle), x.delay ? h('span', 'cw-badge alert', x.delay) : null),
        h('div', 'cw-stops', end(x.from, ''), draw('plane', 'turn'), end(x.to, 'right')),
        x.progress == null ? null : h('div', 'cw-line', progressBar(x.progress), h('span', '', x.remaining ?? '')),
        field('Departure', x.from.stamp), field('Arrival', x.to.stamp),
        h('div', 'cw-pair', field('Duration', x.duration), field('Distance', x.distance)), field('Aircraft', x.aircraft),
        h('small', '', x.updated ? `Updated ${clock(x.updated, undefined, true)}. ` : '', 'Flight data: AeroDataBox'));
      root.replaceChildren(...[x.path && map(x.path), info].filter(Boolean));
      const copy = (id, label, keys, text) => ({ id, label, keys, run: async () => { await ctx.call('copy', { text }); ctx.status('Copied'); } });
      ctx.actions([copy('copy', 'Copy Flight Code', ['Enter'], x.number), x.to.stamp && copy('arrival', 'Copy Arrival Time', ['Ctrl', 'Shift', 'C'], x.to.stamp), again, change].filter(Boolean));
      if (x.phase === 'inFlight') this.timer = setTimeout(load, 60_000);
    };
    this.gone = false;
    load(false);
  },
  key(e) { return scroll(this.root.querySelector('.cw-info') ?? this.root, e); },
  unmount() { this.gone = true; clearTimeout(this.timer); },
};

// Create Event: the search field is the title, Tab goes to the start and the length.
const create = (() => {
  const FIELDS = [
    { name: 'Starts', key: 'offset', values: [0, 15, 30, 60], label: (m) => (m ? `In ${m === 60 ? '1 hr' : `${m} min`}` : 'Now') },
    { name: 'Lasts', key: 'length', values: [15, 30, 45, 60], label: (m) => (m === 60 ? '1 hr' : `${m} min`) },
  ];
  let ctx, body, title, at, draft;
  const save = async () => {
    if (!title.trim()) return ctx.status('Type a title for the event first.', true);
    try { await ctx.call('create', { title, ...draft }); } catch (e) { ctx.status(String(e), true); }
  };
  function render() {
    body.replaceChildren(
      h('div', `cw-field-row ${at < 0 ? 'on' : ''}`, h('span', '', 'Title'), h('b', title.trim() ? '' : 'faint', title.trim() || 'Type it in the field above')),
      ...FIELDS.map((f, i) => h('div', `cw-field-row ${at === i ? 'on' : ''}`, h('span', '', f.name), h('div', 'cw-options', ...f.values.map((v) => {
        const b = h('button', '', f.label(v));
        b.type = 'button'; b.tabIndex = -1;
        b.setAttribute('aria-pressed', String(draft[f.key] === v));
        b.onclick = () => { at = i; draft[f.key] = v; render(); };
        return b;
      })))),
      h('p', 'cw-hint', 'Tab moves between the fields, ← and → change the choice. Your calendar opens with the event filled in, and you save it there.'));
    ctx.actions([{ id: 'create', label: 'Create Event', keys: ['Enter'], run: save }]);
  }
  return {
    placeholder: 'Event title',
    mount(root, c) {
      ctx = c; body = root; title = ''; at = -1; draft = { offset: 0, length: 30 };
      root.classList.add('cw-page', 'cw-create');
      render();
    },
    query(text) { title = text; at = -1; render(); },
    key(e) {
      const step = e.key === 'Tab' ? (e.shiftKey ? -1 : 1) : { ArrowDown: 1, ArrowUp: -1 }[e.key];
      if (step) { at = ((at + 1 + step + 3) % 3) - 1; render(); return true; }
      const turn = { ArrowLeft: -1, ArrowRight: 1 }[e.key], f = FIELDS[at];
      if (!turn || !f) return false;
      draft[f.key] = f.values[Math.max(0, Math.min(3, f.values.indexOf(draft[f.key]) + turn))];
      render();
      return true;
    },
    unmount() {},
  };
})();

export default { home, widgets: manage, details, flight, create };
export { home, AREA };
