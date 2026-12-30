// The widget strip: used above the results and as the preview in Manage Widgets.
// Card layouts follow Tinycast (AGPL-3.0): Tinycast/Features/Widgets/UI
import { OTHERS } from './others.js';

export const h = (tag, cls, ...children) => {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  node.append(...children.filter((c) => c != null && c !== ''));
  return node;
};
export const svg = (tag, attributes, ...children) => {
  const node = document.createElementNS('http://www.w3.org/2000/svg', tag);
  for (const [k, v] of Object.entries(attributes)) node.setAttribute(k, v);
  node.append(...children);
  return node;
};

const CLOUD = 'M5 13.5a3 3 0 0 1 .3-6A4 4 0 0 1 13 8.4a2.6 2.6 0 0 1 0 5.1z';
const LOW = 'M5 11a2.7 2.7 0 0 1 .3-5.4A4 4 0 0 1 13 6.300a2.4 2.4 0 0 1 0 4.700z';
const SHAPES = {
  sun: 'M12 9a3 3 0 1 1-6 0 3 3 0 0 1 6 0M9 2v1.500M9 14.500V16M2 9h1.500M14.5 9H16M4 4l1 1M13 13l1 1M14 4l-1 1M5 13l-1 1',
  moon: 'M14.5 11A6 6 0 0 1 7 3.500a6 6 0 1 0 7.5 7.500z',
  cloud: CLOUD,
  partly: `${CLOUD}M6 5a2.5 2.5 0 0 1 4-1M4 3l.5.700M8 1.500v.8M2.5 6h.8`,
  rain: `${LOW}M6 13l-.8 2M9.5 13l-.8 2M13 13l-.8 2`,
  snow: `${LOW}M6 13.500v.01M9 15v.01M12 13.500v.01`,
  thunder: `${LOW}M10 11.5 8 14h2.500L9 16.5`,
  fog: 'M3 6h12M4.5 9h9M3 12h12',
  plane: 'M9 2c.8 0 1.2.8 1.2 2v3l5.3 3.300v1.500L10.2 10v3.200l1.8 1.300v1.200L9 15l-3 .7v-1.200l1.8-1.300V10l-5.3 1.800v-1.500L7.8 7V4C7.8 2.8 8.2 2 9 2z',
  play: 'M6 4l8 5-8 5z', pause: 'M6.5 4v10M11.5 4v10', next: 'M4 4l7 5-7 5zM13.5 4v10', previous: 'M14 4 7 9l7 5zM4.5 4v10',
  music: 'M7 13V4.500l7-1.500v8.500M7 13a2 2 0 1 1-4 0 2 2 0 0 1 4 0M14 11.500a2 2 0 1 1-4 0 2 2 0 0 1 4 0',
  globe: 'M16 9A7 7 0 1 1 2 9a7 7 0 0 1 14 0M2 9h14M9 2c2.5 2 2.5 12 0 14M9 2c-2.5 2-2.5 12 0 14',
  chip: 'M5 5h8v8H5zM7 2.500V5M11 2.500V5M7 13v2.500M11 13v2.500M2.5 7H5M2.5 11H5M13 7h2.500M13 11h2.5',
  memory: 'M2.5 5.500h13v6h-13zM5.5 8v1.500M9 8v1.500M12.5 8v1.500M5 11.500v2M9 11.500v2M13 11.500v2',
  net: 'M6 3v11M3 11l3 3 3-3M12.5 15V4M9.5 7l3-3 3 3',
  gauge: 'M3.5 13.500a7 7 0 1 1 11 0M9 10.500l3-4M9 10.500v.01', chat: 'M3 4h12v8.500H8L5 15.500v-3H3z', note: 'M4 2.500h10v13H4zM6.5 6h5M6.5 9h5M6.5 12h3',
  typing: 'M3 4h12v8.500H8L5 15.500v-3H3zM6 8.250v.01M9 8.250v.01M12 8.250v.01',
  calendar: 'M3 4.500h12v11H3zM3 8h12M6.5 2.500v3M11.5 2.500v3', pin: 'M9 16s5-4.5 5-8.500a5 5 0 0 0-10 0C4 11.5 9 16 9 16zM9 7.500v.01',
};
export const draw = (name, cls = '') => svg('svg', { viewBox: '0 0 18 18', class: `cw-icon ${cls}`, 'aria-hidden': 'true' }, svg('path', { d: SHAPES[name] }));

export const KINDS = {
  weather: { title: 'Weather', icon: 'partly', about: 'Hourly forecast for a city you choose.' },
  flightTracker: { title: 'Flight Tracker', icon: 'plane', about: 'Track a flight’s status, gate and arrival time.' },
  agenda: { title: 'Agenda', icon: 'calendar', about: 'See upcoming meetings and open their details.' },
  worldClocks: { title: 'World Clocks', icon: 'globe', about: 'Compare cities and copy the local time.' },
  notes: { title: 'Notes', icon: 'note', about: 'Open recently edited notes.' },
  aiUsage: { title: 'AI Usage', icon: 'gauge', about: 'Check plan limits and reset times.' },
  chatSessions: { title: 'AI Chat Sessions', icon: 'chat', about: 'Resume a conversation or see who’s replying.' },
  nowPlaying: { title: 'Now Playing', icon: 'music', about: 'See and control what’s playing on your PC.' },
  network: { title: 'Network', icon: 'net', about: 'Track download and upload speeds.' },
  memory: { title: 'Memory Usage', icon: 'memory', about: 'See how much physical memory is in use.' },
  cpu: { title: 'CPU Usage', icon: 'chip', about: 'Follow CPU activity across all cores.' },
};
const GRAPHS = { cpu: 'cpu', memory: 'memory', network: 'network' };

const sky = (code) => {
  const night = code.endsWith('_night');
  if (code.includes('thunder')) return 'thunder';
  if (code.includes('snow') || code.includes('sleet')) return 'snow';
  if (code.includes('rain')) return 'rain';
  if (code.includes('fog')) return 'fog';
  if (code.startsWith('clearsky')) return night ? 'moon' : 'sun';
  return code === 'cloudy' ? 'cloud' : 'partly';
};
export const clock = (at, zone, h24) => new Intl.DateTimeFormat('en-US', {
  timeZone: zone, hour: h24 ? '2-digit' : 'numeric', minute: '2-digit', hourCycle: h24 ? 'h23' : 'h12',
}).format(at);
const weekday = (at, zone) => new Intl.DateTimeFormat('en-US', { timeZone: zone, weekday: 'short' }).format(at);
const percent = (n) => `${Math.round(n * 100)}%`;
const bytes = (n, step = 1000) => {
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let i = 0;
  while (n >= step && i < units.length - 1) { n /= step; i++; }
  return `${n >= 100 || i === 0 ? Math.round(n) : n.toFixed(1)} ${units[i]}`;
};
const minutes = (s) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, '0')}`;
export const same = (a, b) => a && b && a.title === b.title && a.artist === b.artist && a.app === b.app;

export class Strip {
  constructor(root, ctx, { interactive = true } = {}) {
    Object.assign(this, { root, ctx, interactive, selected: -1, pages: {}, others: {}, history: [], timers: new Map(), home: null, stopped: false });
    this.row = h('div', 'cw-strip');
    this.row.setAttribute('role', 'listbox');
    this.row.setAttribute('aria-label', 'Widgets');
    root.append(this.row);
    ctx.on('agenda', () => this.reload());
    ctx.on('layout', () => this.reload());
  }

  /** Runs `work` now and again after the milliseconds it returns, until the strip is gone. */
  loop(name, work) {
    if (this.timers.has(name)) return;
    const turn = async () => {
      let wait = 5000;
      try { wait = await work(); } catch { /* The next turn tries again. */ }
      if (this.timers.has(name) && !this.stopped) this.timers.set(name, setTimeout(turn, wait));
    };
    this.timers.set(name, 0);
    turn();
  }
  endLoop(name) { clearTimeout(this.timers.get(name)); this.timers.delete(name); }

  async start() {
    // Once a minute, on the minute, for countdowns and clocks.
    this.loop('minute', async () => { await this.reload(); return 60_050 - (Date.now() % 60_000); });
  }
  async reload() {
    const home = await this.ctx.call('home');
    if (!this.stopped) this.use(home);
  }
  stop() {
    this.stopped = true;
    for (const name of [...this.timers.keys()]) this.endLoop(name);
  }

  use(home) {
    this.home = home;
    const has = (id) => home.cards.some((c) => c.id === id);
    const run = (name, on, work) => (on ? this.loop(name, work) : this.endLoop(name));
    run('weather', has('weather') && home.city, () => this.loadWeather());
    run('flight', has('flightTracker'), () => this.loadFlight());
    run('media', has('nowPlaying'), () => this.loadMedia());
    for (const id of Object.keys(OTHERS)) run(id, has(id), () => this.loadOther(id));
    const graphs = Object.keys(GRAPHS).filter(has);
    if (graphs.join() !== this.graphs) { this.endLoop('metrics'); this.graphs = graphs.join(); }
    run('metrics', graphs.length > 0, () => this.sample(graphs));
    this.selected = Math.min(this.selected, home.cards.length - 1);
    this.drawAll();
  }
  async loadWeather(retry = false) {
    this.weather = await this.ctx.call('weather', { retry });
    this.redraw('weather');
    return 5 * 60_000;
  }
  async loadFlight(refresh = false) {
    this.flight = await this.ctx.call('flight', { refresh });
    this.redraw('flightTracker');
    return 30_000;
  }
  async loadMedia() {
    const track = await this.ctx.call('media');
    const old = this.track;
    this.track = track && { ...track, read: Date.now() };
    if (!same(old, track)) { this.cover = null; this.coverTries = 0; }
    this.redraw('nowPlaying');
    // Players often publish the title first and the cover a moment later.
    if (track && !this.cover && this.coverTries++ < 2) {
      const cover = await this.ctx.call('artwork', track);
      if (cover && same(this.track, track)) { this.cover = cover; this.redraw('nowPlaying'); }
    }
    return 3000;
  }
  /** A card with another area's things. Returns when to ask again. */
  async loadOther(id) {
    try { this.others[id] = await this.ctx.call('other', { card: id }); } catch (e) { this.others[id] = { error: String(e) }; }
    this.redraw(id);
    return OTHERS[id].again(this.others[id]);
  }
  /** Asks now instead of waiting for the next turn. */
  refreshOther(id) { this.endLoop(id); this.loop(id, () => this.loadOther(id)); }
  async sample(graphs) {
    const point = await this.ctx.call('metrics', Object.fromEntries(graphs.map((g) => [g, true])));
    point.at = performance.now();
    this.history = [...this.history.filter((p) => p.at > point.at - 60_000), point];
    graphs.forEach((g) => this.redraw(g));
    return this.history.length === 1 || point.starts ? 350 : 1000;
  }

  // Pages: what fits on a card, by its width in twelfths.
  capacity(card) {
    const { id, span } = card, columns = Math.max(1, Math.floor(span / 3));
    if (OTHERS[id]) return OTHERS[id].capacity(this, card, columns);
    if (id === 'weather') return span <= 4 ? 1 : Math.min(9, span - 2);
    if (id === 'agenda') return span === 3 ? 1 : columns * 2;
    return id === 'worldClocks' ? columns * 3 : 1;
  }
  items(card) {
    if (OTHERS[card.id]) return OTHERS[card.id].items(this);
    return { weather: this.weather?.hours, agenda: this.home.agenda, worldClocks: this.home.clocks }[card.id] ?? [];
  }
  pageCount(card) { return Math.min(4, Math.max(1, Math.ceil(this.items(card).length / this.capacity(card)))); }
  visible(card) {
    const size = this.capacity(card), page = Math.min(this.pages[card.id] ?? 0, this.pageCount(card) - 1);
    return this.items(card).slice(page * size, (page + 1) * size);
  }
  page(card, by) {
    const count = this.pageCount(card);
    this.pages[card.id] = ((this.pages[card.id] ?? 0) + by + count) % count;
    this.redraw(card.id);
  }

  drawAll() {
    this.row.replaceChildren(...this.home.cards.map((card, i) => {
      const node = h('div', 'cw-card');
      node.style.gridColumn = `span ${card.span}`;
      node.dataset.id = card.id;
      node.setAttribute('role', 'option');
      node.setAttribute('aria-label', KINDS[card.id].title);
      if (this.interactive) node.onclick = () => { this.select(i); this.act(() => this.activate(card)); };
      return node;
    }));
    this.home.cards.forEach((card) => this.redraw(card.id));
    this.select(this.selected);
  }
  redraw(id) {
    const card = this.home?.cards.find((c) => c.id === id);
    const node = this.row.querySelector(`[data-id="${id}"]`);
    if (!card || !node || this.stopped) return;
    node.replaceChildren(this.content(card));
    const count = this.pageCount(card);
    if (count > 1) {
      const dots = h('div', 'cw-dots');
      for (let i = 0; i < count; i++) dots.append(h('i', i === Math.min(this.pages[id] ?? 0, count - 1) ? 'on' : ''));
      node.append(dots);
    }
    if (this.selected >= 0 && this.home.cards[this.selected] === card) this.actions();
  }
  select(i) {
    this.selected = i;
    [...this.row.children].forEach((n, j) => n.setAttribute('aria-selected', String(i === j)));
    if (i >= 0) this.actions();
  }

  note(card, title, detail) {
    return h('div', 'cw-note', draw(KINDS[card.id].icon, 'corner'), h('b', '', title), h('span', '', detail));
  }
  content(card) {
    if (OTHERS[card.id]) return OTHERS[card.id].draw(this, card);
    const draws = { weather: 'drawWeather', flightTracker: 'drawFlight', agenda: 'drawAgenda', worldClocks: 'drawClocks', nowPlaying: 'drawMedia' };
    return this[draws[card.id] ?? 'drawGraph'](card);
  }

  drawWeather(card) {
    const w = this.weather;
    if (!this.home.city) return this.note(card, 'Weather unavailable', 'Choose City');
    if (!w) return this.note(card, 'Weather', 'Loading…');
    const hours = this.visible(card);
    if (!hours.length) return this.note(card, 'Weather unavailable', 'Refresh to try again');
    const warm = (c) => `${Math.round(this.home.fahrenheit ? c * 1.8 + 32 : c)}°`;
    const time = (hour) => clock(hour.at, w.zone, this.home.h24);
    const [first, ...rest] = hours;
    const box = h('div', 'cw-weather',
      draw(sky(first.condition), `large ${sky(first.condition)}`),
      h('div', 'cw-now', h('span', 'cw-city', w.city, w.error ? ' ⚠' : ''),
        h('span', '', h('b', 'cw-big', warm(first.celsius)), first.at > Date.now() ? h('small', '', ` ${time(first)}`) : null)));
    for (const hour of rest) box.append(h('div', 'cw-hour', h('small', '', time(hour)), draw(sky(hour.condition)), h('span', '', warm(hour.celsius))));
    // The forecast's licence asks for the credit to be near the data.
    box.title = `${w.error ? `${w.error}\n` : ''}Weather data: MET Norway, CC BY 4.0. Updated ${clock(w.fetched, undefined, this.home.h24)}`;
    return box;
  }

  drawFlight(card) {
    const f = this.flight;
    if (!f) return this.note(card, 'Flight Tracker', 'Loading…');
    if (f.state !== 'found') {
      return this.note(card, ...{
        none: ['No flight added', 'Add a Flight'], key: [f.number, 'Add a flight data key in Settings'],
        missing: ['Flight not found', 'Check the flight number'], limited: ['Try again later', f.number],
        error: ['Flight updates unavailable', f.error],
      }[f.state]);
    }
    const x = f.flight, alert = ['cancelled', 'delayed'].includes(x.phase) ? 'alert' : '';
    const delay = x.delay ? h('span', 'alert', ` ${x.delay}`) : null;
    if (card.span < 8) {
      return h('div', 'cw-flight', h('div', 'cw-route', x.from.code, draw('plane', 'turn'), x.to.code, h('small', '', x.number)),
        h('div', 'cw-line', h('b', alert, x.status), x.detail ? ` · ${x.detail}` : '', delay));
    }
    const end = (stop, time, side) => h('div', `cw-end ${side}`, h('b', '', stop.code), h('small', '', time ?? ''));
    const middle = x.progress == null ? h('b', alert, x.status) : progressBar(x.progress);
    return h('div', 'cw-flight wide', end(x.from, x.departure, ''),
      h('div', 'cw-middle', middle, h('small', '', x.number, ` · ${x.remaining ?? x.detail ?? x.phaseTitle}`, delay)), end(x.to, x.arrival, 'right'));
  }

  columns(items, rows, make) {
    const box = h('div', 'cw-columns');
    for (let i = 0; i < items.length; i += rows) box.append(h('div', '', ...items.slice(i, i + rows).map(make)));
    return box;
  }
  drawAgenda(card) {
    const { calendar } = this.home;
    if (calendar === 'off') return this.note(card, 'Calendar is off', 'Turn it on in Settings');
    if (calendar === 'none') return this.note(card, 'No calendar added', 'Add Calendar');
    const list = this.visible(card);
    if (!list.length) return this.note(card, 'Nothing on your calendar', 'Enjoy the free time');
    return this.columns(list, card.span === 3 ? 1 : 2, (m) => {
      const bar = h('i', 'cw-bar');
      bar.style.background = m.color || 'var(--accent)';
      const node = h('div', `cw-event ${card.span === 3 ? 'tall' : ''}`, bar, h('small', '', m.time, m.pill ? h('span', m.soon ? 'soon' : '', ` ${m.pill}`) : null), h('span', 'cw-title', m.title));
      node.title = m.title;
      if (this.interactive) node.onclick = (e) => { e.stopPropagation(); this.act(() => this.open('meeting', { id: m.id, action: 'details' })); };
      return node;
    });
  }
  drawClocks(card) {
    const now = Date.now();
    return this.columns(this.visible(card), 3, (c) => {
      const day = weekday(now, c.zone), node = h('div', 'cw-clock', h('span', 'cw-title', c.label),
        day === weekday(now) ? null : h('small', '', day), h('b', '', clock(now, c.zone, this.home.h24)));
      if (this.interactive) node.onclick = (e) => { e.stopPropagation(); this.act(() => this.ctx.call('copyTime', { index: this.home.clocks.indexOf(c) })); };
      return node;
    });
  }

  drawMedia(card) {
    const t = this.track, { span } = card;
    if (t === undefined) return this.note(card, 'Now Playing', 'Loading…');
    if (!t) return this.note(card, 'Nothing playing', 'Play something in any app');
    const elapsed = Math.min(t.duration, t.position + (t.playing ? ((Date.now() - t.read) / 1000) * t.rate : 0));
    const button = (command, icon, label) => {
      const b = h('button', '', draw(icon));
      b.type = 'button'; b.title = label; b.tabIndex = -1; b.setAttribute('aria-label', label);
      if (this.interactive) b.onclick = (e) => { e.stopPropagation(); this.act(() => this.media(command)); };
      return b;
    };
    const buttons = span > 3 ? h('div', 'cw-transport',
      span >= 6 && t.canPrevious ? button('previous', 'previous', 'Previous Track') : null,
      t.canToggle ? button('toggle', t.playing ? 'pause' : 'play', t.playing ? 'Pause' : 'Play') : null,
      span >= 6 && t.canNext ? button('next', 'next', 'Next Track') : null) : null;
    let line = null;
    if (span >= 6 && t.duration > 0) {
      const done = h('i');
      done.style.width = `${(elapsed / t.duration) * 100}%`;
      line = h('div', 'cw-progress', h('span', '', done), span > 6 ? h('small', '', minutes(t.duration - elapsed)) : null);
    }
    let cover = h('div', 'cw-cover', draw('music'));
    if (this.cover) { cover = h('img', 'cw-cover'); cover.src = this.cover; cover.alt = ''; }
    const box = h('div', 'cw-media', buttons, h('div', 'cw-track', h('small', '', t.artist), h('b', 'cw-title', t.title), line), cover);
    box.title = `${t.title} · ${t.artist}`;
    return box;
  }

  drawGraph(card) {
    const { id, span } = card, last = this.history.at(-1), wide = span > 4;
    const head = h('div', 'cw-reading');
    if (id === 'network') {
      const rate = (n, cls, arrow, label) => h('span', '', h('i', cls, arrow), wide ? h('small', '', label) : null, n == null ? '—' : `${bytes(n)}/s`);
      head.append(rate(last?.rates?.down, 'down', '↓', 'Download '), rate(last?.rates?.up, 'up', '↑', 'Upload '));
    } else {
      head.append(h('small', 'cw-name', draw(KINDS[id].icon), id === 'cpu' ? 'CPU' : 'Memory'));
      const cpu = last?.cpu, mem = last?.memory;
      if (id === 'cpu') head.append(wide && cpu ? h('small', '', `User ${percent(cpu.user)}  System ${percent(cpu.system)}`) : '', h('b', '', cpu ? percent(cpu.user + cpu.system) : '—'));
      else head.append(wide && mem ? h('small', '', percent(mem.used / mem.total)) : '', h('b', '', mem ? bytes(mem.used, 1024) + (wide ? ` / ${bytes(mem.total, 1024)}` : '') : '—'));
    }
    return h('div', `cw-graph ${id}`, head, this.chart(id));
  }
  chart(id) {
    const H = 30, end = this.history.at(-1)?.at ?? 0;
    const chart = svg('svg', { viewBox: `0 0 60 ${H}`, preserveAspectRatio: 'none', 'aria-hidden': 'true' });
    const trace = (read, base, height, cls) => {
      let runs = [[]];
      for (const p of this.history) {
        const v = read(p);
        if (v == null || p.starts) runs.push([]);
        if (v != null) runs.at(-1).push([60 - (end - p.at) / 1000, base - v * height]);
      }
      for (const run of runs.filter((r) => r.length > 1)) {
        const line = run.map(([x, y]) => `${x.toFixed(2)} ${y.toFixed(2)}`).join('L');
        chart.append(svg('path', { class: `area ${cls}`, d: `M${run[0][0]} ${base}L${line}L${run.at(-1)[0]} ${base}z` }), svg('path', { class: `line ${cls}`, d: `M${line}` }));
      }
    };
    if (id === 'network') {
      const top = Math.max(1024, ...this.history.flatMap((p) => (p.rates ? [p.rates.down, p.rates.up] : [])));
      trace((p) => p.rates && p.rates.down / top, H / 2, H / 2 - 1, 'down');
      trace((p) => p.rates && p.rates.up / top, H / 2, 1 - H / 2, 'up');
    } else trace((p) => (id === 'cpu' ? p.cpu && p.cpu.user + p.cpu.system : p.memory && p.memory.used / p.memory.total), H - 1, H - 2, id);
    return chart;
  }

  // Doing things.
  async act(work) {
    try { await work(); } catch (e) { this.ctx.status(String(e), true); }
  }
  async open(method, args) {
    const answer = await this.ctx.call(method, args);
    if (answer?.view) this.ctx.open(answer.view);
  }
  async media(command) {
    await this.ctx.call('mediaCommand', { ...this.track, command });
    // The player publishes its new state a moment later.
    this.endLoop('media');
    setTimeout(() => { if (!this.stopped) this.loop('media', () => this.loadMedia()); }, 250);
  }

  /** The first is what Enter does. */
  choices(card) {
    const { ctx } = this, go = (view) => () => ctx.open(view);
    if (OTHERS[card.id]) return OTHERS[card.id].choices(this, card);
    switch (card.id) {
      case 'weather':
        if (!this.home.city) return [['Choose City', go('weather-city')]];
        return [this.weather?.error || !this.visible(card).length ? ['Retry', () => this.loadWeather(true)]
          : [this.capacity(card) === 1 ? 'Next Hour' : 'Next Page', () => this.page(card, 1)], ['Change City', go('weather-city')]];
      case 'flightTracker': {
        const refresh = ['Refresh', () => this.loadFlight(true)], change = ['Change Flight', go('flight-number')];
        if (this.flight?.state === 'found') return [['Open Flight Tracker', go('flight')], refresh, change];
        return this.flight?.state === 'error' ? [refresh, change] : [change];
      }
      case 'agenda': {
        if (this.home.calendar === 'none') return [['Add Calendar', go('add-calendar')]];
        const shown = this.visible(card), details = (m) => () => this.open('meeting', { id: m.id, action: 'details' });
        const schedule = ['My Schedule', go('schedule')];
        return card.span === 3 && shown.length ? [['Show Details', details(shown[0])], schedule] : [schedule, ...shown.map((m) => [m.title, details(m)])];
      }
      case 'worldClocks':
        return [...this.visible(card).map((c) => [`Copy Time · ${c.label}`, () => ctx.call('copyTime', { index: this.home.clocks.indexOf(c) })]), ['Change Clocks', go('clocks')]];
      case 'nowPlaying': {
        const t = this.track;
        if (!t) return [['Check Again', async () => { this.track = undefined; await this.loadMedia(); }]];
        return [t.canToggle && [t.playing ? 'Pause' : 'Play', () => this.media('toggle')], t.canNext && ['Next Track', () => this.media('next')],
          t.canPrevious && ['Previous Track', () => this.media('previous')]].filter(Boolean);
      }
      default: return [['Open Task Manager', () => ctx.call('taskManager')]];
    }
  }
  activate(card) { return this.choices(card)[0]?.[1](); }

  async layout(what, id, by = 0) {
    const home = await this.ctx.call('layout', { do: what, id, by });
    if (!this.stopped) {
      this.use(home);
      if (this.selected >= 0 && what === 'move') this.select(home.cards.findIndex((c) => c.id === id));
    }
  }
  arrange(card) {
    const i = this.home.cards.indexOf(card), n = this.home.cards.length, more = [];
    if (i > 0) more.push(['Move Left', 'Ctrl+Shift+ArrowLeft', () => this.layout('move', card.id, -1)]);
    if (i < n - 1) more.push(['Move Right', 'Ctrl+Shift+ArrowRight', () => this.layout('move', card.id, 1)]);
    if (n === 2 || n === 3) {
      more.push(['Wider', 'Ctrl+=', () => this.layout('resize', card.id, 1)], ['Narrower', 'Ctrl+-', () => this.layout('resize', card.id, -1)]);
    }
    return more;
  }
  actions() {
    const card = this.home?.cards[this.selected];
    if (!card || !this.interactive) return;
    const list = this.choices(card).map(([label, run], i) => ({ id: `do${i}`, label, keys: i ? [] : ['Enter'], run: () => this.act(run) }));
    if (this.pageCount(card) > 1) {
      list.push({ id: 'next', label: 'Next Page', keys: ['Ctrl', 'Shift', 'ArrowDown'], run: () => this.page(card, 1) },
        { id: 'previous', label: 'Previous Page', keys: ['Ctrl', 'Shift', 'ArrowUp'], run: () => this.page(card, -1) });
    }
    list.push({ id: 'manage', label: 'Manage Widgets', keys: [], run: () => this.ctx.open('widgets') });
    this.arrange(card).forEach(([label, keys, run], i) => list.push({ id: `arrange${i}`, label, keys: keys.split('+'), run: () => this.act(run) }));
    list.push({ id: 'remove', label: 'Remove Widget', keys: [], run: () => this.act(() => this.layout('remove', card.id)) });
    this.ctx.actions(list);
  }
  /** Returns true if the key was for a card. */
  key(e) {
    const cards = this.home?.cards ?? [], card = cards[this.selected];
    if (!card || e.altKey) return false;
    const pressed = [e.ctrlKey && 'Ctrl', e.shiftKey && 'Shift', e.key === '+' ? '=' : e.key].filter(Boolean).join('+');
    const move = { ArrowLeft: -1, ArrowRight: 1 }[pressed];
    if (move) { this.select(Math.max(0, Math.min(cards.length - 1, this.selected + move))); return true; }
    if (pressed === 'ArrowUp') return true;
    if (pressed === 'Enter') { this.act(() => this.activate(card)); return true; }
    if (pressed === 'Ctrl+Shift+ArrowDown' || pressed === 'Ctrl+Shift+ArrowUp') { this.page(card, pressed.endsWith('Down') ? 1 : -1); return true; }
    const found = this.arrange(card).find(([, keys]) => keys === pressed.replace('Ctrl+Shift+=', 'Ctrl+='));
    if (found) this.act(found[2]);
    return Boolean(found);
  }
}

export function progressBar(value) {
  const before = h('i', 'done'), box = h('div', 'cw-bar-line', before, draw('plane', 'turn'), h('i', ''));
  before.style.width = `calc((100% - 16px) * ${value})`;
  return box;
}
