// The strip on the empty search, and the views that need more than a list of rows.
import { Strip, KINDS, share, h, svg, draw, clock, progressBar } from './cards.js';
import { samples } from './samples.js';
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

const failed = (root, icon, error) => root.replaceChildren(h('div', 'cw-empty', draw(icon, 'large'), h('p', '', tr(String(error)))));

// Manage Widgets: the strip itself over a gallery with a sample of each card.
// Follows Tinycast (AGPL-3.0): Tinycast/Features/Widgets/Settings/WidgetsSettingsView.swift
const manage = (() => {
  const COLUMNS = 3, LIMIT = 4;
  // `joining` is the card that waits for the person to choose which one it replaces, and `leaving` that one's place.
  let preview, gallery, hint, sample, ctx, at = 0, shown = [], joining = null, leaving = 0;
  const cards = () => preview.home?.cards ?? [];
  const placed = (id) => cards().findIndex((c) => c.id === id);
  const title = (id) => KINDS[id].title;
  const change = (work) => preview.act(async () => { joining = null; await work(); render(); });
  const replace = (i) => {
    const args = [cards()[i].id, { with: joining }]; // Before `change` forgets who was waiting.
    return change(() => preview.layout('replace', ...args));
  };
  const undo = () => change(() => preview.layout('undo', ''));
  function toggle(id) {
    if (placed(id) >= 0) return change(() => preview.layout('remove', id));
    if (cards().length < LIMIT) return change(() => preview.layout('add', id));
    joining = id;
    leaving = 0;
    render();
  }
  function tile(id, i) {
    const on = placed(id), picture = h('div', 'cw-card', sample.content({ id, span: 3 }));
    const node = h('div', 'cw-tile', picture,
      h('div', 'cw-tile-title', h('b', '', title(id)), on < 0 ? null : h('small', '', `✓ ${share(cards()[on].span)}`)), h('p', '', KINDS[id].about));
    picture.setAttribute('aria-hidden', 'true');
    picture.querySelectorAll('[title]').forEach((n) => n.removeAttribute('title'));
    node.setAttribute('role', 'option');
    node.setAttribute('aria-selected', String(i === at));
    node.setAttribute('aria-label', `${title(id)}. ${KINDS[id].about}${on < 0 ? '' : ` ${tr('Added.')}`}`);
    node.onclick = () => { at = i; toggle(id); };
    return node;
  }
  function render() {
    if (!preview.home) return;
    sample.data.home = { ...sample.data.home, h24: preview.home.h24, fahrenheit: preview.home.fahrenheit };
    if (joining && placed(joining) >= 0) joining = null;
    preview.row.hidden = !cards().length;
    preview.row.classList.toggle('choosing', Boolean(joining));
    preview.select(joining ? leaving : placed(shown[at]));
    gallery.classList.toggle('waiting', Boolean(joining));
    const top = gallery.scrollTop;
    gallery.replaceChildren(...shown.map(tile));
    if (!shown.length) gallery.append(h('p', 'cw-none', tr('No widget by that name')));
    gallery.scrollTop = top;
    gallery.children[at]?.scrollIntoView({ block: 'nearest' });
    for (const n of gallery.children) n.querySelector('.cw-card')?.firstChild.fit?.();
    hint.textContent = joining ? tr`Which widget should ${title(joining)} replace? Pick it above with ← and →, then press Enter. Esc keeps them all.`
      : tr('Choose up to four widgets. With the search empty, press ↑ for widgets.');
    offer();
  }
  function offer() {
    const act = (id, label, symbol, keys, run, divider = false) => ({ id, label, symbol, divider, keys: keys ? keys.split('+') : [], run });
    const id = shown[at], card = cards()[placed(id)], first = [];
    if (joining) {
      const others = cards().map((_, i) => i).filter((i) => i !== leaving);
      return ctx.actions([leaving, ...others].map((i, n) => act(`replace${i}`, tr`Replace ${title(cards()[i].id)}`, 'refresh', n ? '' : 'Enter', () => replace(i))), { title: title(joining) });
    }
    if (id) first.push(card ? act('remove', tr('Remove Widget'), 'delete', 'Enter', () => toggle(id)) : act('add', cards().length < LIMIT ? tr('Add Widget') : tr('Replace a Widget…'), 'plus', 'Enter', () => toggle(id)));
    const more = card ? preview.arrange(card).map((a, i) => act(`arrange${i}`, a.label, a.symbol, a.keys, () => change(a.run))) : [];
    ctx.actions([...first, ...more, ...(preview.home.undo ? [act('undo', tr('Undo Last Change'), 'back', 'Ctrl+Z', undo)] : []),
      act('city', tr('Set Weather City'), 'search', '', () => ctx.open('weather-city'), true), act('clocks', tr('World Clocks'), 'clock', '', () => ctx.open('clocks')),
      act('flight', tr('Track Flight'), 'plane', '', () => ctx.open('flight-number'))], id ? { title: title(id) } : {});
  }
  return {
    placeholder: tr('Search widgets...'),
    mount(root, c) {
      ctx = c;
      joining = null;
      root.classList.add('cw-manage');
      preview = new Strip(root, ctx, { interactive: false });
      sample = new Strip(h('div'), { on() {} }, { interactive: false, data: samples(true, false) });
      gallery = h('div', 'cw-gallery');
      gallery.setAttribute('role', 'listbox');
      gallery.setAttribute('aria-label', tr('Widgets to choose from'));
      hint = h('p', 'cw-hint');
      root.append(gallery, hint);
      preview.picked = (id) => {
        if (joining) return void replace(placed(id));
        if (shown.includes(id)) { at = shown.indexOf(id); render(); }
      };
      const draws = preview.use;
      preview.use = function (data) { draws.call(this, data); render(); };
      preview.start();
    },
    query(text) {
      const q = text.trim().toLowerCase();
      shown = Object.keys(KINDS).filter((id) => title(id).toLowerCase().includes(q));
      at = 0;
      joining = null;
      render();
    },
    back() {
      if (!joining) return false;
      joining = null;
      render();
      return true;
    },
    key(e) {
      if (e.altKey) return false;
      const pressed = [e.ctrlKey && 'Ctrl', e.shiftKey && 'Shift', e.key === '+' ? '=' : e.key.length === 1 ? e.key.toLowerCase() : e.key].filter(Boolean).join('+').replace('Ctrl+Shift+=', 'Ctrl+=');
      const step = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -COLUMNS, ArrowDown: COLUMNS }[pressed];
      if (joining && step) {
        leaving = Math.max(0, Math.min(cards().length - 1, leaving + Math.sign(step)));
        render();
        return true;
      }
      if (step) {
        // From a full row into a shorter last one, the end of it is near enough.
        const last = shown.length - 1, to = at + step;
        if (to >= 0 && to <= last) at = to;
        else if (step === COLUMNS && Math.floor(at / COLUMNS) < Math.floor(last / COLUMNS)) at = last;
        render();
        return true;
      }
      if (pressed === 'Ctrl+z' && preview.home?.undo) { undo(); return true; }
      const card = cards()[placed(shown[at])], found = card && !joining && preview.arrange(card).find((a) => a.keys === pressed);
      if (found) change(found.run);
      return Boolean(found);
    },
    unmount() { preview.stop(); sample.stop(); },
  };
})();

// One meeting.
const details = {
  placeholder: tr('Meeting details'),
  mount(root, ctx) {
    root.classList.add('cw-page');
    const show = async () => {
      let m;
      try { m = await ctx.call('details'); } catch (e) { ctx.actions([]); return failed(root, 'calendar', e); }
      const dot = h('i', 'cw-dot');
      dot.style.background = m.color || 'var(--accent)';
      const section = (title, ...body) => [h('h3', '', title), ...body];
      const says = { accepted: tr('Accepted'), tentative: tr('Maybe'), declined: tr('Declined'), pending: tr('No response') };
      const { location, attendees, notes } = m.details;
      root.replaceChildren(
        h('div', 'cw-head', draw('calendar', 'large'), h('div', '', h('h2', '', m.title), h('p', '', dot, [m.when, m.calendar, m.provider].filter(Boolean).join(' · ')))),
        ...(location ? [h('p', 'cw-place', draw('pin'), location)] : []),
        ...(attendees.length ? section(tr('Attendees'), ...attendees.map((a) =>
          h('div', 'cw-person', h('i', a.response), h('span', '', a.name), a.organizer ? h('small', '', tr('Organizer')) : null, h('small', 'right', says[a.response])))) : []),
        ...(notes ? section(tr('Description'), h('p', 'cw-notes', notes)) : []));
      const act = (id, label, keys) => ({ id, label, keys: keys.split('+'), run: async () => {
        try { await ctx.call('meeting', { id: m.id, action: id }); } catch (e) { ctx.status(String(e), true); }
      } });
      ctx.actions([m.provider && act('join', tr('Join Meeting'), 'Enter'), m.provider && act('copy', tr('Copy Meeting Link'), 'Ctrl+Enter'),
        m.page && act('calendar', tr('Open in Calendar'), m.provider ? 'Ctrl+O' : 'Enter')].filter(Boolean));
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
  const node = svg('svg', { class: 'cw-map', viewBox: `${left} ${top} ${width} ${height}`, role: 'img', 'aria-label': tr('Route map') });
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
    about.textContent = estimated ? tr('Estimated position') : tr('Reported position');
    mark.append(about);
    node.append(mark);
  }
  return node;
}
const flight = {
  placeholder: tr('Flight details'),
  mount(root, ctx) {
    this.root = root;
    root.classList.add('cw-page', 'cw-flight-page');
    ctx.searchVisible(false);
    failed(root, 'plane', tr('Looking up flight…'));
    const settings = { id: 'settings', label: tr('Flight Settings'), symbol: 'settings', keys: [], run: async () => {
      try { await ctx.call('settings', { tab: 'widgets' }); } catch (e) { ctx.status(String(e), true); }
    } };
    const change = { id: 'change', label: tr('Change Flight'), symbol: 'edit', keys: [], run: () => ctx.open('flight-number') };
    const load = async (refresh) => {
      clearTimeout(this.timer);
      let answer;
      try { answer = await ctx.call('flight', { refresh }); } catch (e) { return failed(root, 'plane', e); }
      if (this.gone) return;
      const again = { id: 'refresh', label: tr('Refresh'), symbol: 'refresh', keys: ['Ctrl', 'R'], run: () => load(true) };
      if (answer.state !== 'found') {
        failed(root, 'plane', { none: tr('No flight added'), key: tr('Add your flight data key in Settings'), missing: tr`${answer.number} was not found. Check the flight number.`,
          limited: tr('The flight service asked to wait. Try again later.'), error: answer.error }[answer.state]);
        return ctx.actions({ none: [change], missing: [change], key: [settings, change] }[answer.state] ?? [again, change, settings]);
      }
      const x = answer.flight;
      const end = (s, side) => h('div', `cw-stop ${side}`, h('b', '', s.code), h('span', '', s.name ?? ''), h('small', '', s.facilities ?? ''));
      const field = (label, value) => (value ? h('div', 'cw-field', h('small', '', label), h('span', '', value)) : null);
      const info = h('div', 'cw-info',
        h('div', 'cw-line', h('b', 'cw-big', x.number), h('span', `cw-badge phase ${x.phase}`, x.phaseTitle), x.delay ? h('span', 'cw-badge alert', x.delay) : null),
        h('div', 'cw-stops', end(x.from, ''), draw('plane', 'turn'), end(x.to, 'right')),
        x.progress == null ? null : h('div', 'cw-line', progressBar(x.progress), h('span', '', x.remaining ?? '')),
        field(tr('Departure'), x.from.stamp), field(tr('Arrival'), x.to.stamp),
        h('div', 'cw-pair', field(tr('Duration'), x.duration), field(tr('Distance'), x.distance)), field(tr('Aircraft'), x.aircraft),
        h('small', '', x.updated ? `${tr`Updated ${clock(x.updated, undefined, true)}.`} ` : '', tr('Flight data: AeroDataBox')));
      root.replaceChildren(...[x.path && map(x.path), info].filter(Boolean));
      const copy = (id, label, keys, text) => ({ id, label, symbol: 'copy', keys, run: async () => { try { await ctx.call('copy', { text }); } catch (e) { ctx.status(String(e), true); } } });
      ctx.actions([copy('copy', tr('Copy Flight Code'), ['Enter'], x.number), x.to.stamp && copy('arrival', tr('Copy Arrival Time'), ['Ctrl', 'Shift', 'C'], x.to.stamp), again, change, settings].filter(Boolean));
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
    { name: tr('Starts'), key: 'offset', values: [0, 15, 30, 60], label: (m) => (m ? tr`In ${m === 60 ? tr('1 hr') : tr`${m} min`}` : tr('Now')) },
    { name: tr('Lasts'), key: 'length', values: [15, 30, 45, 60], label: (m) => (m === 60 ? tr('1 hr') : tr`${m} min`) },
  ];
  const EMPTY = { title: '', offset: 0, length: 30 };
  // An unfinished event outlives the launcher closing. Esc and Back drop it.
  let ctx, body, at, draft = { ...EMPTY }, how = {}, saving = false;
  const save = async () => {
    if (!draft.title.trim()) return ctx.status(tr('Type a title for the event first.'), true);
    if (saving) return;
    saving = true;
    try { await ctx.call('create', draft); draft = { ...EMPTY }; } catch (e) { ctx.status(String(e), true); }
    saving = false;
  };
  const signIn = async () => { try { await ctx.call('signIn'); } catch (e) { ctx.status(String(e), true); } };
  function render() {
    body.replaceChildren(
      h('div', `cw-field-row ${at < 0 ? 'on' : ''}`, h('span', '', tr('Title')), h('b', draft.title.trim() ? '' : 'faint', draft.title.trim() || tr('Type it in the field above'))),
      ...FIELDS.map((f, i) => h('div', `cw-field-row ${at === i ? 'on' : ''}`, h('span', '', f.name), h('div', 'cw-options', ...f.values.map((v) => {
        const b = h('button', '', f.label(v));
        b.type = 'button'; b.tabIndex = -1;
        b.setAttribute('aria-pressed', String(draft[f.key] === v));
        b.onclick = () => { at = i; draft[f.key] = v; render(); };
        return b;
      })))),
      h('p', 'cw-hint', how.adds
        ? tr('Tab moves between the fields, ← and → change the choice. The event goes straight into your Google calendar.')
        : tr('Tab moves between the fields, ← and → change the choice. Your calendar opens with the event filled in, and you save it there.')));
    ctx.actions([{ id: 'create', label: tr('Create Event'), keys: ['Enter'], run: save },
      ...(how.signIn ? [{ id: 'sign-in', label: tr('Sign In to Google Calendar'), keys: [], run: signIn }] : [])]);
  }
  return {
    placeholder: tr('Event title'),
    mount(root, c) {
      ctx = c; body = root; at = -1;
      root.classList.add('cw-page', 'cw-create');
      render();
      if (draft.title) ctx.setQuery(draft.title);
      ctx.call('createHow').then((h) => { how = h; if (body === root && root.isConnected) render(); }, () => {});
    },
    query(text) { draft.title = text; at = -1; render(); },
    back() { draft = { ...EMPTY }; return false; },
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
