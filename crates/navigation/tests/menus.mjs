// Walks through Search Menu Bar Items with real key presses, inside the app's own panel, and takes pictures in both themes.
// node tests/menus.mjs <the app's ui folder> <folder for pictures>   (needs Playwright and a Chromium browser)
import { spawn, execFileSync } from 'node:child_process';
import { createInterface } from 'node:readline';
import { createServer } from 'node:http';
import { createRequire } from 'node:module';
import { mkdirSync, readFileSync } from 'node:fs';
import { extname, join } from 'node:path';
import assert from 'node:assert/strict';

const { chromium } = createRequire(import.meta.url)(process.env.PLAYWRIGHT ?? 'playwright');
const [app, shots] = process.argv.slice(2), here = new URL('..', import.meta.url).pathname;
mkdirSync(shots, { recursive: true });
const back = spawn('cargo', ['run', '-q', '--example', 'menus-preview'], { cwd: here, stdio: ['pipe', 'pipe', 'inherit'] });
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
    res.setHeader('content-type', types[extname(path) || '.html'] ?? 'application/octet-stream');
    res.end(readFileSync(join(app, path === '/' ? 'index.html' : path)));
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
  window.__TAURI__ = {
    core: { invoke: async (cmd, a = {}) => {
      if (cmd === 'info') return { appearance: window.theme ?? 'dark', problems: [], features: [{ id: 'navigation', view: true, style: true }], compact: false, glass: false, bar: [] };
      if (cmd === 'search') return [];
      if (cmd !== 'feature_call') return null;
      const r = await (await fetch('/call', { method: 'POST', body: JSON.stringify({ method: a.method, args: a.args }) })).json();
      if (r.error) throw r.error;
      return r.ok;
    } },
    event: { listen: async (n, fn) => { (listeners[n] ??= []).push(fn); return () => { listeners[n] = listeners[n].filter((f) => f !== fn); }; } },
    window: { getCurrentWindow: () => ({ label: 'panel', close() {} }) },
  };
});
await page.goto(`http://127.0.0.1:${server.address().port}/`);
await page.waitForTimeout(400);
const key = async (...keys) => { for (const k of keys) await page.keyboard.press(k); await page.waitForTimeout(120); };
const type = async (text) => { await page.keyboard.type(text); await page.waitForTimeout(150); };
const show = async () => { await page.evaluate(() => window.fire('panel-reset', 'navigation/menus')); await page.waitForTimeout(300); };
const titles = () => page.$$eval('.f-navigation .row .title', (all) => all.map((n) => n.textContent));
const headings = () => page.$$eval('.f-navigation h2', (all) => all.map((n) => n.textContent));
const selected = () => page.$eval('.f-navigation [aria-selected=true] .title', (n) => n.textContent);
const empty = () => page.$eval('.f-navigation .empty', (n) => n.innerText.split('\n').filter(Boolean));
const did = async () => (await ask('test.did')).ok.filter((d) => d !== 'read');
async function shot(name) {
  for (const theme of ['dark', 'light']) {
    await page.evaluate((t) => { window.theme = t; window.fire('look-changed'); }, theme);
    await page.waitForTimeout(120);
    await page.screenshot({ path: join(shots, `${name}-${theme}.png`) });
  }
}
const step = (text) => console.log(`ok  ${text}`);

await show();
assert.deepEqual(await headings(), ['File5', 'Edit3', 'View3']);
assert.equal(await selected(), 'New');
assert.equal(await page.$$eval('.f-navigation .row img', (all) => all.length), 0);
await shot('menus');
await key('ArrowUp');
assert.equal(await selected(), 'Export Panel');
await key('ArrowDown', 'ArrowDown');
assert.equal(await selected(), 'Open...');
await key('Enter');
assert.deepEqual(await did(), ['press File → Open...']);
step('lists the menus in order, and Enter presses the selected entry');

await show();
await type('export');
assert.deepEqual(await titles(), ['Export Panel', 'PDF', 'Web Page']);
assert.deepEqual(await headings(), ['Results3']);
await shot('menus-search');
await key('ArrowDown', 'Enter');
assert.equal((await did()).at(-1), 'press File → Export As → PDF');
await page.fill('#query', 'zzz');
await page.waitForTimeout(150);
assert.deepEqual(await empty(), ['No menu items found in Text Editor']);
await page.fill('#query', '');
await page.waitForTimeout(150);
assert.equal((await titles()).length, 11);
step('search ranks titles above paths, and clearing it brings everything back');

await ask('test.app', { kind: 'closed' });
await show();
assert.deepEqual(await titles(), ['File', 'Edit', 'View']);
await shot('menus-closed');
await key('Enter');
assert.equal((await did()).at(-1), 'open File');
step('menus that can only be opened say so');

await ask('test.app', { kind: 'none' });
await show();
assert.equal((await empty())[0], 'Text Editor has no menu bar to search');
await shot('menus-none');
await key('Enter', 'ArrowDown');
step('an app without menus gets a sentence, and keys do nothing');

await ask('test.app', { kind: 'huge' });
await show();
assert.equal((await titles()).length, 4000);
const slow = await page.evaluate(async () => {
  const start = performance.now();
  for (let i = 0; i < 20; i++) document.dispatchEvent(new KeyboardEvent('keydown', { key: 'PageDown', bubbles: true }));
  await new Promise((r) => requestAnimationFrame(() => setTimeout(r)));
  return performance.now() - start;
});
console.log(`    20 jumps through 4000 entries: ${Math.round(slow)} ms`);
await key('ArrowUp', 'End');
step('4000 entries');

assert.deepEqual(errors, []);
console.log('all passed');
await browser.close();
server.close();
back.stdin.end();
