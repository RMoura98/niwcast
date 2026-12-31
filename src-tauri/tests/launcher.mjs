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
    window.sampleRow = pick;
    root.innerHTML = '<div class="list" style="height:100%;overflow-y:auto">' + '<div class="row" role="option"><span class="title">Sample</span></div>'.repeat(30) + '</div>';
    const rows = [...root.querySelectorAll('.row')], choose = (n) => rows.forEach((r) => r.setAttribute('aria-selected', String(r === n)));
    rows.forEach((n) => { n.onclick = () => choose(n); });
    choose(rows[0]);
    pick('one');
  } }, home: {
  mount(root, ctx) {
    if (!window.cards) return false;
    const card = document.createElement('div');
    card.id = 'card'; card.textContent = 'Card'; card.style.height = '60px';
    card.onclick = () => { ctx.focus(); };
    ctx.actions([{ id: 'card', label: 'Open Card', keys: [], run: () => window.done.push(['card']) }]);
    root.append(card);
  }, key() { return false; } } };`;

const types = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml', '.woff2': 'font/woff2' };
const server = createServer((req, res) => {
  const path = decodeURIComponent(req.url.split('?')[0]);
  try {
    res.setHeader('content-type', types[extname(path)] ?? 'text/html');
    if (path === '/features/sample/view.js') return res.end(SAMPLE);
    if (path === '/features/ai/view.js') return res.end('export function handOver(files) { window.done.push(["hand", files.map((f) => f.name)]); } export default {};');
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
    clipboard: [
      row('clip:p', 'Oldest pin', { section: 'Pinned' }), row('clip:n', 'Newest copy', { section: 'Today' }), row('clip:o', 'Older copy', { section: 'Today' }),
    ].map((r) => ({ ...r, actions: [act('paste', 'Paste', 'Enter'), act('copy', 'Copy to Clipboard', 'Ctrl+Enter'), act('pin', 'Pin Entry', 'Ctrl+.')] })),
  };
  const listeners = {};
  window.fire = (name, payload) => (listeners[name] ?? []).forEach((fn) => fn({ payload }));
  window.done = [];
  window.info = { appearance: 'dark', problems: [], features: [{ id: 'sample', view: true, style: false }], compact: false, animations: false, bar: [], version: '1', hotkey: 'Alt+Space' };
  window.__TAURI__ = {
    core: { invoke: async (cmd, a = {}) => {
      if (cmd === 'info') return window.info;
      if (cmd === 'search') return (window.data[a.view] ?? []).filter((r) => r.title.toLowerCase().includes(a.query.toLowerCase().trim()));
      if (cmd === 'row') return window.data.root.find((r) => r.id === a.id) ?? null;
      if (cmd === 'run') { window.done.push(['run', a.id, a.action, a.values]); return window.next?.shift() ?? { kind: 'refresh' }; }
      if (cmd === 'hide') window.done.push(['hide']);
      if (cmd === 'viewing') window.viewing = a.view;
      if (cmd === 'slim') window.barNow = a;
      if (cmd === 'drag') window.done.push(['drag', a.phase]);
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
await page.evaluate(() => window.sampleRow('two'));
assert.equal(await focus(), 'Search');
await page.evaluate(() => window.sampleRow('one'));
assert.deepEqual(await fields(), ['Ada', 'Note']);
await key('Escape', 'Escape');
assert.equal(await query(), '');
step("a feature's own page can use the fields");

// Clicks
const at = (text) => page.locator('#list .row', { hasText: text }).first();
await open('root');
await key('Control+k');
await at('Show Log').click();
await settle();
assert.equal(await page.$eval('#menu', (n) => n.hidden), true);
assert.deepEqual(await done(), []);
await at('Show Log').click();
await settle();
assert.deepEqual((await done())[0].slice(0, 2), ['run', 'cmd:log']);
step('the click that closes a menu does nothing else, and the next one works');
await open('root');
await at('Sample App 1').hover();
await page.mouse.move(300, 210);
await settle();
assert.equal(await selected(), 'Search Google');
step('the pointer does not move the selection');
await open('clipboard');
assert.equal(await selected(), 'Newest copy');
await at('Older copy').click();
await settle();
assert.deepEqual(await done(), []);
assert.equal(await selected(), 'Older copy');
await at('Older copy').dblclick();
await settle();
assert.deepEqual((await done()).map((d) => d.slice(0, 3)), [['run', 'clip:o', 'paste']]);
step('clipboard history starts below the pins; one click selects and two paste');

// Going back
await open('root');
await type('app 1');
await key('ArrowDown', 'ArrowDown');
const before = await selected();
await page.evaluate(() => { window.next = [{ kind: 'view', value: 'sample/list' }]; });
await key('Enter');
assert.equal(await page.evaluate(() => window.viewing), 'sample/list');
await shot('page');
await key('Escape');
assert.equal(await query(), 'app 1');
assert.equal(await selected(), before);
await page.evaluate(() => { window.next = [{ kind: 'view', value: 'clipboard' }]; });
await key('Enter');
await key('Backspace');
assert.equal(await query(), 'app 1');
assert.equal(await selected(), before);
step('Escape and Backspace return to the search as it was left');
await open('sample/list');
await done();
await key('Escape');
assert.deepEqual(await done(), [['hide']]);
await open('clipboard');
await key('Backspace');
assert.equal(await page.evaluate(() => window.viewing), 'root');
step('a screen opened by its hotkey closes on Escape');

// Menus, keys and right clicks
await open('root');
await key('ArrowDown', 'ArrowDown', 'Control+k', 'Control+Shift+c');
assert.deepEqual((await done()).map((d) => d.slice(0, 3)), [['run', 'cmd:log', 'copy']]);
await key('Control+k');
await type('cplk');
assert.deepEqual(await page.$$eval('#menu .row .title', (all) => all.map((n) => n.textContent)), ['Copy Link']);
assert.equal(await page.getAttribute('#menu-query', 'aria-activedescendant'), 'm0');
await type('zzz');
assert.equal(await page.$eval('#menu .empty', (n) => n.textContent), 'No Results');
await key('Escape', 'Escape');
step("a row's keys work in its open menu, and its search forgives missing letters");
await page.evaluate(() => document.dispatchEvent(new KeyboardEvent('keydown', { key: 'л', code: 'KeyK', ctrlKey: true, bubbles: true, cancelable: true })));
await settle();
assert.equal(await page.$eval('#menu', (n) => n.hidden), false);
await key('Escape', 'Control+n');
assert.equal(await selected(), 'Sample App 1');
await key('Control+p');
assert.equal(await selected(), 'Show Log');
await key('Control+w');
assert.deepEqual(await done(), [['hide']]);
step('Ctrl+K works on a Russian keyboard; Ctrl+N, Ctrl+P and Ctrl+W work');
await open('sample/list');
await page.waitForTimeout(60);
const row = await page.getAttribute('#query', 'aria-activedescendant');
assert.equal(await page.getAttribute(`#${row}`, 'aria-selected'), 'true');
step('a page of its own names its selected row');
await page.keyboard.down('Control');
await page.waitForTimeout(150);
assert.equal(await page.evaluate(() => document.body.classList.contains('digits')), false);
await page.waitForTimeout(400);
assert.equal(await page.evaluate(() => document.body.classList.contains('digits')), true);
await page.keyboard.up('Control');
assert.equal(await page.evaluate(() => document.body.classList.contains('digits')), false);
step('numbers show only while Ctrl is held for a moment');

// A question over the panel
const answer = page.evaluate(() => ctx.confirm({ title: 'Delete “Sample”?', text: 'It is gone for good.', yes: 'Delete', danger: true, symbol: 'trash' }));
await settle();
await shot('confirm');
await key('Escape');
assert.equal(await answer, false);
const again = page.evaluate(() => ctx.confirm({ title: 'Go on?' }));
await settle();
await key('Enter');
assert.equal(await again, true);
step('ctx.confirm asks and answers');

// Cards, meetings, Quick AI and the compact bar
await page.evaluate(() => {
  window.cards = true;
  window.info.asksAi = true;
  window.info.problems = ['Alt+Space is held by another program, probably another launcher. Alt+Shift+Space opens Niwcast for now, until the other one lets go of it.'];
  window.data.root = [{ ...window.data.root[2], id: 'f:calendar-widgets/meeting-card:1', title: 'Weekly planning', subtitle: '14:00 – 14:30 · Google Meet', accessory: 'in 4 min', section: 'Next Meeting', symbol: 'camera', color: '#4285f4' },
    ...window.data.root.slice(2).map((r, i) => ({ ...r, section: i < 3 ? 'Favorites' : 'Suggestions' }))];
  window.fire('look-changed');
});
await settle();
await open('root');
await shot('meeting');
assert.equal(await selected(), 'Weekly planning');
await key('ArrowUp');
assert.equal(await page.$('#list [aria-selected=true]'), null);
await key('Control');
await key('Control+k');
assert.deepEqual(await page.$$eval('#menu .row .title', (all) => all.map((n) => n.textContent)), ['Open Card']);
await key('Escape', 'ArrowDown');
assert.equal(await selected(), 'Weekly planning');
await page.click('#card');
await settle();
assert.equal(await page.$('#list [aria-selected=true]'), null);
await key('ArrowDown', 'ArrowDown');
await page.keyboard.down('ArrowUp');
await page.keyboard.down('ArrowUp');
await page.keyboard.up('ArrowUp');
await settle();
assert.equal(await selected(), 'Weekly planning');
step('cards take the keyboard by arrow or click, and a held arrow stops at the first result');
await page.evaluate(() => { window.info.compact = true; window.info.problems = []; window.fire('look-changed'); });
await settle();
await open('root');
assert.equal(await page.$('#card'), null);
await key('ArrowUp');
assert.ok(await page.$('#card'));
assert.equal(await page.$('#list [aria-selected=true]'), null);
await type('log');
await key('Escape');
assert.equal(await query(), '');
assert.equal(await page.evaluate(() => document.body.classList.contains('slim')), true);
step('the compact bar hides the cards, and one Escape returns to it');

await page.evaluate(() => { window.info.compactWidgets = true; window.fire('look-changed'); });
await settle();
await open('root');
await page.waitForTimeout(100);
assert.deepEqual(await page.evaluate(() => window.barNow), { on: true, widgets: 68 });
assert.equal(await page.$eval('#slots', (n) => getComputedStyle(n).display), 'none');
assert.equal(await page.$eval('#card', (n) => getComputedStyle(n).visibility), 'visible');
assert.equal(await page.$eval('#list', (n) => getComputedStyle(n).visibility), 'hidden');
await page.screenshot({ path: join(shots, 'compact-widgets.png'), clip: { x: 0, y: 0, width: 750, height: 132 } });
await done();
await key('Enter', 'ArrowUp');
const slimNow = () => page.evaluate(() => document.body.classList.contains('slim'));
assert.equal(await slimNow(), true);
assert.deepEqual(await done(), []);
await key('ArrowDown');
assert.equal(await slimNow(), false);
assert.equal((await page.evaluate(() => window.barNow)).on, false);
await key('Escape');
assert.deepEqual(await page.evaluate(() => window.barNow), { on: true, widgets: 68 });
await type('log');
assert.equal(await slimNow(), false);
await page.evaluate(() => { window.cards = false; });
await open('root');
await page.waitForTimeout(500);
assert.deepEqual(await page.evaluate(() => window.barNow), { on: true, widgets: 0 });
step('the compact bar can show the widgets, and shrinks when there are none');
await page.evaluate(() => { window.info.compact = false; window.fire('look-changed'); });
await settle();
await open('root');

// Dragging
const header = async (x, y, dx, dy) => { await page.mouse.move(x, y); await page.mouse.down(); await page.mouse.move(x + dx, y + dy, { steps: 4 }); await page.mouse.up(); await settle(); };
await done();
await header(300, 28, 60, 40);
assert.deepEqual(await done(), []);
await page.evaluate(() => { window.info.dragToMove = true; window.fire('look-changed'); });
await settle();
for (const x of [300, 28, 6]) {
  await header(x, 28, 60, 40);
  const phases = (await done()).map((d) => d[1]);
  assert.deepEqual([phases[0], phases[1], phases.at(-1)], ['start', 'move', 'end']);
}
await header(300, 28, 1, 1);
assert.deepEqual(await done(), []);
assert.equal(await focus(), 'Search');
await type('log');
await header(300, 28, 60, 40);
assert.deepEqual(await done(), []);
step('the empty search bar drags the panel only when that is on, and a press alone is a click');

// Icon style
const tile = () => page.$eval('.icon.tile svg', (n) => getComputedStyle(n).backgroundImage);
const dark = await tile();
await page.evaluate(() => { window.info.iconStyle = 'colorful'; window.fire('look-changed'); });
await settle();
await open('root');
assert.notEqual(await tile(), dark);
await shot('icons-colorful');
step('the icon tiles can be colourful in the dark look');

// Pasting files
const paste = (text) => page.evaluate((text) => {
  const data = new DataTransfer();
  data.items.add(new File(['x'], 'plan.pdf'));
  if (text) data.setData('text/plain', text);
  document.querySelector('#query').dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }));
}, text);
await done();
await paste('cells');
await settle();
assert.deepEqual(await done(), []);
await paste('');
await settle();
assert.deepEqual((await done()).map((d) => d.slice(0, 3)), [['hand', ['plan.pdf']], ['run', 'f:ai/quick-ai', 'open']]);
step('a pasted file goes to Quick AI, and text beside a picture stays text');

// The message at the bottom of the screen
const note = await browser.newPage({ viewport: { width: 460, height: 56 }, deviceScaleFactor: 2 });
note.on('pageerror', (e) => errors.push(e.message));
await note.addInitScript(() => {
  const all = {};
  window.fire = (n, payload) => all[n]?.forEach((fn) => fn({ payload }));
  window.__TAURI__ = { core: { invoke: async () => ({ appearance: 'light', animations: true }) }, event: { listen: async (n, fn) => { (all[n] ??= []).push(fn); return () => {}; } }, window: { getCurrentWindow: () => ({ label: 'toast' }) } };
});
await note.goto(`http://127.0.0.1:${server.address().port}/toast.html`);
for (const [tone, message] of [['success', 'Link copied'], ['danger', 'That file is no longer there']]) {
  await note.evaluate((payload) => window.fire('toast', payload), { tone, message });
  await note.waitForTimeout(250);
  assert.equal(await note.$eval('#toast', (n) => n.className + n.textContent), tone + message);
  await note.screenshot({ path: join(shots, `toast-${tone}.png`) });
}
assert.equal(await note.evaluate(() => document.documentElement.dataset.theme), 'light');
await note.evaluate(() => window.fire('toast', null));
assert.ok(await note.$('#toast.leave'));
step('the message has a mark for what happened, follows the theme and fades');

// Another language
const german = await browser.newPage();
german.on('pageerror', (e) => errors.push(e.message));
await german.addInitScript(() => localStorage.setItem('language', 'de'));
await german.route('**/check', (r) => r.fulfill({ contentType: 'text/html', body: '<!doctype html><meta charset="utf-8"><script src="language.js"></script>' }));
await german.goto(`http://127.0.0.1:${server.address().port}/check`);
await german.waitForFunction(() => window.niwcast?.language.code === 'de');
assert.deepEqual(await german.evaluate(() => [tr('Settings'), tr('Use “Settings” with…'), tr`Moved ${'Settings'} up`.includes('Settings'), tr('Not in the list'), tr('Alias for Search Quicklinks')]),
  ['Einstellungen', '„Settings“ verwenden mit…', true, 'Not in the list', 'Alias für Quicklinks durchsuchen']);
step('the app speaks German, and leaves what the person typed as it is');

assert.deepEqual(errors, []);
await browser.close();
server.close();
