// Works the launcher's page with real key presses and clicks, over sample rows, and takes pictures.
// node src-tauri/tests/launcher.mjs <folder for pictures>   (needs Playwright and a Chromium browser)
import { createServer } from 'node:http';
import { createRequire } from 'node:module';
import { mkdirSync, readFileSync } from 'node:fs';
import { extname, join } from 'node:path';
import assert from 'node:assert/strict';

const { chromium } = createRequire(import.meta.url)(process.env.PLAYWRIGHT ?? 'playwright');
const ui = new URL('../../ui', import.meta.url).pathname, shots = process.argv[2] ?? '/tmp/launcher-shots';
mkdirSync(shots, { recursive: true });

// A feature's page that uses the fields, as Search Quicklinks and the custom commands do.
const SAMPLE = `export default { list: {
  placeholder: 'Search samples…',
  mount(root, ctx) {
    window.ctx = ctx;
    const pick = (key) => {
      ctx.inputs(key, key === 'two' ? [] : [{ id: 'who', label: 'Name' }, { id: 'how', label: 'Note', isOptional: true }]);
      ctx.actions([{ id: 'go', label: 'Go', keys: '', run: () => window.done.push(['go', key, ctx.values()]) },
        { id: 'also', label: 'Also', keys: 'Ctrl+E', run: () => { if (!ctx.missing()) window.done.push(['also', key, ctx.values()]); } }]);
    };
    window.pick = pick;
    pick('one');
  } } };`;

const types = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml', '.woff2': 'font/woff2' };
const server = createServer((req, res) => {
  const path = decodeURIComponent(req.url.split('?')[0]);
  try {
    res.setHeader('content-type', types[extname(path)] ?? 'text/html');
    if (path === '/features/sample/view.js') return res.end(SAMPLE);
    res.end(readFileSync(join(ui, path === '/' ? 'index.html' : path)));
  } catch { res.statusCode = 404; res.end(); }
}).listen(0);
await new Promise((r) => server.once('listening', r));

const browser = await chromium.launch({ executablePath: process.env.CHROME });
const page = await browser.newPage({ viewport: { width: 750, height: 474 }, deviceScaleFactor: 2 });
const errors = [];
page.on('pageerror', (e) => errors.push(e.message));
await page.addInitScript(() => {
  const act = (id, label, keys = '') => ({ id, label, keys: keys.split('+').filter(Boolean) });
  const row = (id, title, more = {}) => ({ id, title, subtitle: '', accessory: 'Command', section: 'Results', symbol: 'link', highlights: [], hasIcon: false, actions: [act('open', 'Open', 'Enter'), act('copy', 'Copy Link', 'Ctrl+Shift+C')], ...more });
  window.data = {
    root: [
      row('link:g', 'Search Google', { accessory: 'Quicklink', inputs: [{ id: 'q', label: 'Query' }] }),
      row('f:x/deploy', 'Deploy Site', { symbol: 'code', inputs: [{ id: 'where', label: 'Target', options: [['test', 'Testing'], ['live', 'Live']] }, { id: 'pw', label: 'Password', isSecret: true, isOptional: true }] }),
      row('cmd:log', 'Show Log', { symbol: 'log' }),
      ...Array.from({ length: 20 }, (_, i) => row(`app:${i}`, `Sample App ${i + 1}`, { accessory: 'Application', symbol: 'app' })),
    ],
  };
  const listeners = {};
  window.fire = (name, payload) => (listeners[name] ?? []).forEach((fn) => fn({ payload }));
  window.done = [];
  window.info = { appearance: 'dark', problems: [], features: [{ id: 'sample', view: true, style: false }], compact: false, glass: false, animations: false, bar: [], version: '1', hotkey: 'Alt+Space' };
  window.__TAURI__ = {
    core: { invoke: async (cmd, a = {}) => {
      if (cmd === 'info') return window.info;
      if (cmd === 'search') return (window.data[a.view] ?? []).filter((r) => r.title.toLowerCase().includes(a.query.toLowerCase().trim()));
      if (cmd === 'row') return window.data.root.find((r) => r.id === a.id) ?? null;
      if (cmd === 'run') { window.done.push(['run', a.id, a.action, a.values]); return window.next?.shift() ?? { kind: 'refresh' }; }
      if (cmd === 'hide') window.done.push(['hide']);
      return null;
    } },
    event: { listen: async (n, fn) => { (listeners[n] ??= []).push(fn); return () => {}; } },
    window: { getCurrentWindow: () => ({ label: 'panel', close() {} }) },
  };
});
await page.goto(`http://127.0.0.1:${server.address().port}/`);
await page.waitForTimeout(200);
const settle = () => page.waitForTimeout(80);
const key = async (...keys) => { for (const k of keys) await page.keyboard.press(k); await settle(); };
const type = async (text) => { await page.keyboard.type(text); await settle(); };
const open = async (payload) => { await page.evaluate((p) => { window.done = []; window.fire('panel-reset', p); }, payload); await settle(); };
const done = () => page.evaluate(() => window.done.splice(0));
const focus = () => page.evaluate(() => document.activeElement.getAttribute('aria-label') ?? document.activeElement.id);
const selected = () => page.$eval('#list [aria-selected=true] .title', (n) => n.textContent);
const query = () => page.$eval('#query', (n) => n.value);
const fields = () => page.$$eval('#inputs :is(input, button)', (all) => all.map((n) => n.value || n.textContent || n.placeholder));
const shot = (name) => page.screenshot({ path: join(shots, `${name}.png`) });
const step = (text) => console.log(`ok  ${text}`);

// Fields beside the search field
await open('root');
assert.deepEqual(await fields(), ['Query']);
await key('Enter');
assert.equal(await focus(), 'Query (required)');
assert.deepEqual(await done(), []);
step('Enter goes to the empty field and runs nothing');
await type('rust traits');
await shot('fields');
await key('Escape');
assert.equal(await focus(), 'Search');
await key('Tab', 'Tab');
assert.equal(await focus(), 'Search');
await key('Enter');
assert.deepEqual(await done(), [['run', 'link:g', 'open', { q: 'rust traits' }]]);
step('Tab goes round, Escape leaves the field, Enter runs with the value');
await key('Tab', 'ArrowDown');
assert.equal(await selected(), 'Deploy Site');
assert.equal(await focus(), 'Search');
assert.deepEqual(await fields(), ['Target', 'Password']);
await key('ArrowUp');
assert.deepEqual(await fields(), ['rust traits']);
step('another row brings its own fields, and what was typed stays with its row');
await key('ArrowDown', 'Tab', 'Tab', 'Shift+Tab');
assert.ok(!(await page.$('#inputs input.missing')), 'optional fields are never red');
await key('Escape');
assert.ok(await page.$('#inputs button.missing'), 'red after it was left empty');
await key('Enter', 'Enter');
await shot('field-menu');
assert.equal(await page.$eval('#menu', (n) => n.hidden), false);
await key('ArrowDown', 'Enter');
assert.deepEqual(await fields(), ['Live', 'Password']);
assert.equal(await focus(), 'Target (required)');
await key('Enter');
assert.deepEqual(await done(), [['run', 'f:x/deploy', 'open', { where: 'live', pw: '' }]]);
step('a field with choices opens a menu');
await page.click('#inputs button');
await settle();
assert.equal(await page.$eval('#menu', (n) => n.hidden), false);
await page.click('#inputs button');
await settle();
assert.equal(await page.$eval('#menu', (n) => n.hidden), true);
await key('Escape', 'ArrowDown');
assert.deepEqual(await fields(), []);
assert.equal(await page.getAttribute('#query', 'placeholder'), 'Search for apps and commands…');
step('a row without fields has none');
await open({ view: 'root', ask: { id: 'f:x/deploy', values: { where: 'test' } } });
assert.equal(await query(), 'Deploy Site');
assert.deepEqual(await fields(), ['Testing', 'Password']);
assert.equal(await page.$$eval('#list .row', (all) => all.length), 1);
await open({ view: 'root', ask: { id: 'link:g', values: {} } });
assert.equal(await focus(), 'Query (required)');
step('a hotkey can open one row with its fields');
await open('sample/list');
await type('ab');
await shot('fields-page');
await key('Enter');
assert.equal(await focus(), 'Name (required)');
await key('Escape', 'Control+e');
assert.equal(await focus(), 'Name (required)');
await type('Ada');
await key('Enter');
assert.deepEqual(await done(), [['go', 'one', { who: 'Ada', how: '' }]]);
await page.evaluate(() => window.pick('two'));
assert.equal(await focus(), 'Search');
await page.evaluate(() => window.pick('one'));
assert.deepEqual(await fields(), ['Ada', 'Note']);
await key('Escape', 'Escape');
assert.equal(await query(), '');
step("a feature's own page can use the fields");

assert.deepEqual(errors, []);
await browser.close();
server.close();
