// Walks through the views with real key presses, inside the app's own page, and takes pictures in both themes.
// node tests/ui.mjs <the app's ui folder> <folder for pictures>   (needs Playwright and a Chromium browser)
import { spawn, execFileSync } from 'node:child_process';
import { createInterface } from 'node:readline';
import { createServer } from 'node:http';
import { createRequire } from 'node:module';
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { extname, join } from 'node:path';
import assert from 'node:assert/strict';

const { chromium } = createRequire(import.meta.url)(process.env.PLAYWRIGHT ?? 'playwright');
const [app, shots] = process.argv.slice(2), here = new URL('..', import.meta.url).pathname;
mkdirSync(shots, { recursive: true });
const data = mkdtempSync(join(tmpdir(), 'niwcast-ql-'));
const target = JSON.parse(execFileSync('cargo', ['metadata', '--format-version=1', '--no-deps'], { cwd: here })).target_directory;
execFileSync('cargo', ['build', '-q', '--example', 'quicklinks-preview'], { cwd: here, stdio: 'inherit' });
const back = spawn(join(target, 'debug/examples/quicklinks-preview'), [data], { stdio: ['pipe', 'pipe', 'inherit'] });
const waiting = [];
createInterface({ input: back.stdout }).on('line', (l) => waiting.shift()(JSON.parse(l)));
const ask = (method, args = {}) => new Promise((done) => { waiting.push(done); back.stdin.write(`${JSON.stringify({ method, args })}\n`); });

const types = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml', '.woff2': 'font/woff2' };
const server = createServer(async (req, res) => {
  const path = decodeURIComponent(req.url.split('?')[0]);
  if (path === '/call') {
    let body = '';
    for await (const part of req) body += part;
    const { method, args } = JSON.parse(body);
    return res.end(JSON.stringify(await ask(method, args)));
  }
  try {
    const own = path.match(/^\/features\/quicklinks\/([\w.]+)$/);
    const file = own ? join(app, 'features/quicklinks', own[1]) : join(app, path === '/' ? 'index.html' : path);
    res.setHeader('content-type', types[extname(file)] ?? 'application/octet-stream');
    res.end(readFileSync(file));
  } catch { res.statusCode = 404; res.end(); }
}).listen(0);
await new Promise((r) => server.once('listening', r));

const browser = await chromium.launch({ executablePath: process.env.CHROME });
const page = await browser.newPage({ viewport: { width: 750, height: 474 }, deviceScaleFactor: 2 });
const errors = [];
page.on('pageerror', (e) => errors.push(e.message));
await page.addInitScript(() => {
  const listeners = {};
  window.fire = (name, payload) => (listeners[name] ?? []).forEach((fn) => fn({ payload }));
  window.done = [];
  window.__TAURI__ = {
    core: { invoke: async (cmd, a = {}) => {
      if (cmd === 'info') return { appearance: window.theme ?? 'dark', problems: [], features: [{ id: 'quicklinks', view: true, style: true }], compact: false, glass: false, bar: [] };
      if (cmd === 'search') return [];
      if (cmd === 'hide') { window.done.push('hide'); return null; }
      if (cmd !== 'feature_call') return null;
      const r = await (await fetch('/call', { method: 'POST', body: JSON.stringify({ method: a.method, args: a.args }) })).json();
      if (['save', 'act', 'import.add'].includes(a.method)) window.fire('feature', { area: 'quicklinks', event: 'changed' });
      if (r.error) throw r.error;
      return r.ok;
    } },
    event: { listen: async (n, fn) => { (listeners[n] ??= []).push(fn); return () => { listeners[n] = listeners[n].filter((f) => f !== fn); }; } },
    window: { getCurrentWindow: () => ({ label: 'panel', close() {} }) },
  };
});
await page.goto(`http://127.0.0.1:${server.address().port}/`);
const key = async (...keys) => { for (const k of keys) await page.keyboard.press(k); await page.waitForTimeout(120); };
const show = async (view) => { await page.evaluate((v) => window.fire('panel-reset', `quicklinks/${v}`), view); await page.waitForTimeout(250); };
const names = () => page.$$eval('.f-quicklinks .list .names > span', (all) => all.map((n) => n.textContent));
const selected = () => page.$eval('.f-quicklinks [aria-selected=true] .names > span', (n) => n.textContent);
const focus = () => page.evaluate(() => document.activeElement.getAttribute('aria-label') ?? document.activeElement.id);
const status = () => page.$eval('#status', (n) => n.textContent);
const opened = async () => (await ask('test.opened')).ok;
async function shot(name) {
  for (const theme of ['dark', 'light']) {
    await page.evaluate((t) => { window.theme = t; window.fire('look-changed'); }, theme);
    await page.waitForTimeout(120);
    await page.screenshot({ path: join(shots, `${name}-${theme}.png`) });
  }
}
const step = (text) => console.log(`ok  ${text}`);

await page.waitForTimeout(400);
await show('search');
assert.deepEqual(await names(), ['Search GitHub', 'Search Google', 'Search Wikipedia', 'Search YouTube']);
await shot('list');
await key('ArrowDown');
assert.equal(await selected(), 'Search Google');
await key('ArrowUp', 'ArrowUp');
assert.equal(await selected(), 'Search GitHub');
await key('PageDown', 'ArrowDown');
assert.equal(await selected(), 'Search YouTube');
step('the arrows move and stop at the ends');

await page.keyboard.type('goo');
await key('Enter');
assert.equal(await focus(), 'Argument (required)');
await page.keyboard.type('rust & traits');
await shot('argument');
await key('Escape');
assert.equal(await focus(), 'Search');
await key('Tab');
assert.equal(await focus(), 'Argument (required)');
await key('Enter');
assert.deepEqual(await opened(), ['https://www.google.com/search?q=rust%20%26%20traits|-|web']);
assert.deepEqual(await page.evaluate(() => window.done), ['hide']);
step('Enter asks for the value, then opens and closes the panel');

await show('search');
await key('Control+n');
await page.waitForTimeout(200);
await page.keyboard.type('nothing');
await page.waitForTimeout(150);
assert.match(await page.$eval('.side small', (n) => n.textContent), /doesn't look like/);
await key('Enter');
assert.match(await page.$eval('p.problem', (n) => n.textContent), /Enter a name/);
await page.fill('#ql-link', 'https://maps.example.com/{argument name="From"}/{argument name="To"}/{argument name="By" options="car, train" default="car"}');
await page.fill('input[placeholder="Search GitHub"]', 'Directions with a rather long name');
await shot('editor');
await key('Escape');
assert.match(await status(), /Not saved yet/);
await key('Control+Enter');
await page.waitForTimeout(250);
assert.equal(await status(), 'Quicklink created');
assert.equal(await selected(), 'Directions with a rather long name');
step('the editor warns, saves and selects the new one');

await key('Enter');
assert.equal(await focus(), 'From (required)');
await page.keyboard.type('Lisbon');
await key('Enter');
assert.equal(await focus(), 'To (required)');
await key('Tab');
assert.equal(await focus(), 'By (optional)');
assert.equal(await page.$$eval('.missing', (all) => all.length), 1);
await shot('three-values');
await key('Shift+Tab');
await page.keyboard.type('Porto');
await key('Enter');
assert.equal((await opened()).at(-1), 'https://maps.example.com/Lisbon/Porto/car|-|web');
step('several values, one after the other');

await show('search');
await key('Control+.');
await page.waitForTimeout(200);
assert.equal((await names())[0], await selected());
await key('Control+d');
await page.waitForTimeout(200);
assert.ok((await names()).includes('Directions with a rather long name Copy'));
await key('Control+Shift+Delete');
await shot('delete');
await key('Escape');
assert.equal((await names()).length, 6);
await key('Control+Shift+Delete', 'Tab', 'Enter');
await page.waitForTimeout(250);
assert.equal((await names()).length, 5);
step('pin, duplicate and delete, which asks first');

await key('Control+e');
await page.waitForTimeout(250);
assert.ok((await page.$eval('#ql-link', (n) => n.value)).startsWith('http'));
await key('Escape');
await page.waitForTimeout(200);
assert.equal((await names()).length, 5);
step('Esc without changes goes back to the list');

assert.deepEqual((await ask('test.run', { id: 'link.search-wikipedia' })).ok, { kind: 'ask', value: { id: 'quicklink:search-wikipedia', values: {} } });
step('a hotkey for a link that needs a value makes the main search ask for it');

await ask('save', { id: null, name: 'Docs', link: 'https://docs.example.com/{argument}', openWith: 'C:\\Apps\\Gone.exe', showsInRootSearch: true, pinned: false });
await ask('test.gone', { path: 'C:\\Apps\\Gone.exe' });
await show('search');
await page.keyboard.type('docs');
await key('Enter');
await page.keyboard.type('a b');
await key('Enter');
await page.waitForTimeout(250);
assert.match(await page.evaluate(() => document.body.innerText), /Couldn’t open “Docs”\s+Gone isn’t installed any more/);
await shot('missing-app');
await key('Enter');
assert.equal((await opened()).at(-1), 'https://docs.example.com/a%20b|-|web');
await ask('act', { id: 'quicklink:docs', action: 'delete' });
step('a program that is gone: the default one takes over when asked');

const file = join(data, 'incoming.json');
writeFileSync(file, JSON.stringify([
  { name: 'Company wiki', link: 'https://wiki.example.com/?q={Query}' }, { name: 'Backup script', link: 'C:\\Tools\\backup.bat' },
  { name: 'Mail to me', link: 'mailto:me@example.com', icon: '📮' }, { name: 'Search Google', link: 'https://google.com' },
  { name: '<img src=x onerror=alert(1)>', link: 'https://example.com/<b>', openWith: 'C:\\Apps\\Code.exe' }]));
await ask('test.file', { path: file });
await ask('test.run', { id: 'import' });
await show('import');
assert.equal((await names()).length, 4);
await shot('import');
await key('Enter');
await page.waitForTimeout(250);
assert.equal(await status(), 'Imported 4 quicklinks. Skipped 1 already in your library.');
assert.equal((await names()).length, 9);
assert.equal(await page.$$eval('.f-quicklinks img, .f-quicklinks b', (all) => all.length), 0);
step('import shows what it would add, and names stay plain text');

await page.keyboard.type('zzz');
await page.waitForTimeout(150);
await shot('none');
assert.deepEqual(errors, []);
console.log('all passed');
await browser.close();
server.close();
back.stdin.end();
