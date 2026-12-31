import { api } from './page.js';
import { el } from './preview.js';

const WORDS = { running: tr('Running'), succeeded: tr('Finished'), failed: tr('Failed'), stopped: tr('Stopped') };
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
const say = (text) => { ended.textContent = tr(text); };
/* Colours, and lines that a program redraws. Rules from Tinycast's Tinycast/Features/CustomCommands/UI/TerminalLogView.swift (AGPL-3.0).
   Rust sends whole colour codes only. `plain` in run.rs reads a log by the same rules. */
let look = { color: 0, bold: false, dim: false }, returned = false;
function paint(codes) {
  const list = codes.split(';').map(Number);
  for (let i = 0; i < list.length; i++) {
    const n = list[i];
    if (n === 0) look = { color: 0, bold: false, dim: false };
    else if (n === 1) look.bold = true;
    else if (n === 2) look.dim = true;
    else if (n === 22) look.bold = look.dim = false;
    else if (n >= 30 && n <= 37) look.color = n - 29;
    else if (n >= 90 && n <= 97) look.color = n - 89;
    else if (n === 39) look.color = 0;
    // These bring numbers of their own, which mean nothing alone.
    else if (n === 38 || n === 48) i += list[i + 1] === 5 ? 2 : 4;
  }
}
/** Back to the start of the last line: a progress bar draws itself again from there. */
function rewind() {
  for (let node = log.lastChild; node; node = log.lastChild) {
    const at = node.textContent.lastIndexOf('\n');
    if (at >= 0) { node.textContent = node.textContent.slice(0, at + 1); return; }
    node.remove();
  }
}
function write(text) {
  for (const part of text.split(/(\x1b\[[\d;]*m|\r+\n?)/)) {
    if (!part) continue;
    if (part[0] === '\x1b') { paint(part.slice(2, -1)); continue; }
    if (part[0] === '\r' && !part.endsWith('\n')) { returned = true; continue; }
    const words = part[0] === '\r' ? '\n' : part;
    // Only what comes next tells a new line from a redrawn one.
    if (returned && words[0] !== '\n') rewind();
    returned = false;
    const style = [look.color && `c${look.color}`, look.bold && 'bold', look.dim && 'faded'].filter(Boolean).join(' ');
    if (style) log.append(el('span', style, words));
    else if (log.lastChild?.nodeType === 3 && log.lastChild.length < 4096) log.lastChild.appendData(words);
    else log.append(words);
  }
}
let waiting = '';
function flush() {
  if (!waiting) return;
  const following = log.scrollTop + log.clientHeight >= log.scrollHeight - 24;
  write(waiting);
  waiting = '';
  if (following) log.scrollTop = log.scrollHeight;
}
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
    name.textContent = tr('No custom command has run yet');
    return tools.replaceChildren();
  }
  now.at = performance.now();
  revision = now.revision;
  document.title = now.name;
  name.textContent = now.name;
  command.textContent = now.command;
  look = { color: 0, bold: false, dim: false };
  returned = false;
  waiting = '';
  log.replaceChildren();
  write(now.log);
  log.scrollTop = log.scrollHeight;
  dot.className = `dot ${now.state}`;
  say('');
  const running = now.state === 'running';
  tools.replaceChildren(copy, running ? stop : rerun);
  if (running) timer = setInterval(tick, 100);
  tick();
}
const copy = button('copy', tr('Copy Output'), async () => {
  flush();
  try { await navigator.clipboard.writeText(log.textContent); } catch (e) { return say(String(e)); }
  copy.replaceChildren(api.icon('check'));
  setTimeout(() => copy.replaceChildren(api.icon('copy')), 1200);
});
const stop = button('stop', tr('Stop'), () => work('stopCommand', { run: now.run }));
const rerun = button('refresh', tr('Run Again'), () => work('rerunCommand'));
function tick() {
  const s = (now.state === 'running' ? now.millis + performance.now() - now.at : now.millis) / 1000;
  const time = s < 10 ? `${s.toFixed(1)} s` : s < 60 ? `${Math.floor(s)} s` : tr`${Math.floor(s / 60)} min ${Math.floor(s % 60)} s`;
  const word = now.state === 'failed' && now.exitCode != null ? tr`Failed with exit code ${now.exitCode}` : WORDS[now.state];
  state.textContent = `${word} · ${time}`;
}
api.on('output', (o) => {
  if (loading) { again = true; return; }
  if (!now || o.run > now.run) return void load();
  if (o.run !== now.run || o.revision <= revision) return;
  // A missed step, or a log whose start was dropped: read it whole.
  if (o.trimmed || o.revision !== revision + 1) return void load();
  revision = o.revision;
  // Drawn once a frame: measuring a long log for every line would fall behind the command.
  if (!waiting) requestAnimationFrame(flush);
  waiting += o.text;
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
