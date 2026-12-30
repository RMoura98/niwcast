import { api } from './page.js';
import { el } from './preview.js';

const WORDS = { running: 'Running', succeeded: 'Finished', failed: 'Failed', stopped: 'Stopped' };
const button = (name, label, run) => {
  const node = el('button');
  node.type = 'button';
  node.title = label;
  node.setAttribute('aria-label', label);
  node.append(api.icon(name));
  node.onclick = run;
  return node;
};
const head = el('header'), titles = el('div'), name = el('strong'), command = el('code'), tools = el('nav');
const log = el('pre', 'log'), foot = el('footer'), dot = el('span', 'dot'), state = el('span', 'state'), ended = el('span', 'ended');
titles.append(name, command);
head.append(titles, tools);
log.tabIndex = 0;
foot.append(dot, state, ended);
document.body.append(head, log, foot);

let now = null, revision = 0, timer = 0, loading = false, again = false;
const say = (text) => { ended.textContent = text; };
const work = (method, args) => api.call(method, args).catch((e) => say(String(e)));

async function load() {
  // Something changed while the last answer was on its way.
  if (loading) { again = true; return; }
  loading = true;
  do {
    again = false;
    now = await api.call('output').catch(() => null);
  } while (again);
  loading = false;
  clearInterval(timer);
  if (!now) {
    name.textContent = 'No custom command has run yet';
    return tools.replaceChildren();
  }
  now.at = performance.now();
  revision = now.revision;
  document.title = now.name;
  name.textContent = now.name;
  command.textContent = now.command;
  log.textContent = now.log;
  log.scrollTop = log.scrollHeight;
  dot.className = `dot ${now.state}`;
  say('');
  const running = now.state === 'running';
  tools.replaceChildren(copy, running ? stop : rerun);
  if (running) timer = setInterval(tick, 100);
  tick();
}
const copy = button('copy', 'Copy Output', async () => {
  try { await navigator.clipboard.writeText(log.textContent); } catch (e) { return say(String(e)); }
  copy.replaceChildren(api.icon('check'));
  setTimeout(() => copy.replaceChildren(api.icon('copy')), 1200);
});
const stop = button('stop', 'Stop', () => work('stopCommand', { run: now.run }));
const rerun = button('refresh', 'Run Again', () => work('rerunCommand'));
function tick() {
  const s = (now.state === 'running' ? now.millis + performance.now() - now.at : now.millis) / 1000;
  const time = s < 10 ? `${s.toFixed(1)} s` : s < 60 ? `${Math.floor(s)} s` : `${Math.floor(s / 60)} min ${Math.floor(s % 60)} s`;
  const code = now.state === 'failed' && now.exitCode != null ? ` with exit code ${now.exitCode}` : '';
  state.textContent = `${WORDS[now.state]}${code} · ${time}`;
}
api.on('output', (o) => {
  if (loading) { again = true; return; }
  if (!now || o.run > now.run) return void load();
  if (o.run !== now.run || o.revision <= revision) return;
  // A missed step, or a log whose start was dropped: read it whole.
  if (o.trimmed || o.revision !== revision + 1) return void load();
  const following = log.scrollTop + log.clientHeight >= log.scrollHeight - 24;
  log.append(o.text);
  revision = o.revision;
  if (following) log.scrollTop = log.scrollHeight;
});
api.on('command-started', load);
api.on('command-done', (o) => { if (!now || o.run >= now.run) load(); });
document.addEventListener('keydown', (e) => {
  const key = e.key.toLowerCase();
  if (key === 'escape') api.close();
  else if (e.ctrlKey && key === 'r') { e.preventDefault(); if (now && now.state !== 'running') rerun.click(); }
  else if (key === 'f5') e.preventDefault();
});
load();
