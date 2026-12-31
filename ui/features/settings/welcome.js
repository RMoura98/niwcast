'use strict';
// After Tinycast (AGPL-3.0): Features/Onboarding/{OnboardingView,OnboardingSetupPages,OnboardingShortcutView}.swift.
// Its page about macOS permission to paste is gone: Windows has no such permission.
const $ = (id) => document.getElementById(id);
const PANEL = 'niwcast:panel';
const STEPS = ['welcome', 'import', 'shortcut'];
const FEATURES = [['apps', 'cyan', 'Open anything', 'Apps, files and Windows settings.'], ['clipboard', 'indigo', 'Find what you copied', 'Clipboard history, kept on this PC.'], ['sliders', 'orange', 'Get answers', 'Sums, units, emoji and more.'],
  ['link', 'blue', 'Jump to a page', 'Quicklinks for the sites you use.'], ['braces', 'brown', 'Type less', 'Snippets for what you write often.'], ['note', 'yellow', 'Write it down', 'Notes that float over your work.'],
  ['sparkle', 'purple', 'Ask AI', 'With your own account or key.'], ['calendar', 'red', 'Join in time', 'Your next meeting, one key away.']];
const KINDS = [['snippets', 'Snippets'], ['quicklinks', 'Quicklinks'], ['clipboard', 'Clipboard History'], ['shortcuts', 'Shortcuts'], ['aliases', 'App aliases'], ['favorites', 'Favorites'], ['settings', 'Settings']];
let at = 0;
let state = null;
let note = ['', false];
let busy = false;
let sure = false; // the person pressed the shortcut that opens the launcher
let done = false;
const ray = { file: null, passphrase: '', on: new Set(['snippets', 'quicklinks', 'shortcuts', 'aliases', 'favorites', 'settings']), report: null };

const head = (title, text) => el('div', {}, el('h1', {}, title), el('p', {}, text));
const line = (title, help, end) => el('div', { class: 's-row' }, el('div', { class: 's-text' }, el('span', {}, title), help ? el('small', {}, help) : null), el('div', { class: 's-end' }, end));

const DRAW = {
  welcome: () => [
    el('img', { src: '../../logo.svg', alt: '' }),
    head('Welcome to Niwcast', 'Everything on your PC, one keystroke away.'),
    // Twice, so the strip can start over without a jump. The copy isn't read out.
    el('div', { class: 'w-strip' }, [false, true].map((copy) => el('div', { class: 'w-cards', 'aria-hidden': copy ? 'true' : null }, FEATURES.map(([icon, tint, title, text]) => el('div', {}, tile(icon, tint, true), el('strong', {}, title), el('small', {}, text)))))),
  ],
  shortcut() {
    const now = state.shortcuts[PANEL];
    const keys = now?.now || now?.caps || [];
    const box = recorder({ command: PANEL, shortcut: now, label: 'Show Launcher', key: 'panel', clearable: false, done: recorded });
    return [
      head(sure ? 'You’re all set' : 'Set Up Your Launcher', sure ? 'Niwcast is opening.' : 'Press these keys to open Niwcast, or type a new shortcut.'),
      el('div', { class: `w-keys${sure ? ' sure' : ''}` }, keys.map((k) => el('kbd', { 'data-cap': k.toUpperCase() }, raw(k)))),
      now?.problem ? el('p', { class: now.now ? 's-warn' : 'bad' }, now.problem) : null,
      el('div', { class: 's-card w-box' }, line('Show Launcher', '', box),
        line('Launch at login', '', toggle(state.launchAtLogin, async (on) => {
          note = ['', false];
          try { await ctx.call('setLaunchAtLogin', { on }); } catch (e) { note = [message(e), true]; }
          await load();
        }, { label: 'Launch at login', key: 'login' }))),
    ];
  },
  import() {
    const pass = el('input', { type: 'password', 'aria-label': 'Passphrase', 'data-key': 'pass', autocomplete: 'off', disabled: busy });
    pass.value = ray.passphrase;
    pass.addEventListener('input', () => { ray.passphrase = pass.value; foot(); });
    const title = head('Import from Raycast', 'Bring your shortcuts, snippets and quicklinks along.');
    if (ray.report) {
      const setup = setupRows(state, ray.report.applied.filter(([, n]) => n).map(([t]) => t), async (field) => { try { await ctx.call('setField', field); } catch (e) { note = [message(e), true]; } await load(); });
      return [title, el('div', { class: 's-card w-box' }, el('div', { class: 's-row' }, reportOf(ray.report))),
        setup.length ? el('div', { class: 's-card w-box' }, el('div', { class: 's-row' }, el('strong', {}, 'Finish setup on this PC')), setup.map((r) => line(...r))) : null];
    }
    return [title,
      el('div', { class: 's-card w-box' },
        line(ray.file ? raw(ray.file.name) : 'Raycast export', !ray.file ? 'A .rayconfig file from Raycast 2.0 or later.' : ray.file.valid ? '' : 'This doesn’t look like a Raycast export (.rayconfig).', [button(ray.file ? 'Choose Another File…' : 'Choose File…', choose, { key: 'file', disabled: busy }), ray.file ? el('button', { type: 'button', class: 's-remove', 'aria-label': 'Remove the file', disabled: busy, onclick: () => { ray.file = null; ray.passphrase = ''; draw(); } }, drawing('close')) : null]),
        ray.file?.valid ? [line('Passphrase', 'Set during export.', pass),
          line('What to import', '', button(ray.on.size === KINDS.length ? 'Deselect All' : 'Select All', () => { ray.on = new Set(ray.on.size === KINDS.length ? [] : KINDS.map(([id]) => id)); draw(); }, { key: 'all', disabled: busy })), KINDS.map(([id, name]) => el('label', { class: 's-row' }, check(ray.on.has(id), (on) => { if (on) ray.on.add(id); else ray.on.delete(id); foot(); }, { key: id, disabled: busy }), name))] : null),
      el('p', {}, 'Optional. You can import later in Settings › Backup.')];
  },
};
async function choose() {
  note = ['', false];
  try { const file = await ctx.call('chooseRaycast'); if (file) { ray.file = file; ray.passphrase = ''; } } catch (e) { note = [message(e), true]; }
  draw();
}
async function next() {
  note = ['', false];
  const step = STEPS[at];
  if (step === 'shortcut') { await finish(); return; }
  if (step === 'import' && ray.file?.valid && !ray.report) {
    busy = true; draw();
    try { ray.report = await importRaycast(ray.passphrase, [...ray.on]); if (ray.report) ray.passphrase = ''; } catch (e) { note = [message(e), true]; }
    busy = false; await load();
    return;
  }
  go(at + 1);
}
async function finish() {
  done = true;
  try { await ctx.call('finishWelcome'); } catch (e) { done = false; note = [message(e), true]; draw(); }
}
/** Pressing the keys that are set already shows they work, so the guide is done. */
async function recorded(text, bad) {
  const before = state.shortcuts[PANEL]?.text;
  note = [text, bad];
  state = await ctx.call('state');
  sure = !text && state.shortcuts[PANEL]?.text === before;
  draw();
  if (sure) setTimeout(finish, 900);
}
function go(to) {
  const back = to < at;
  at = to; note = ['', false]; draw();
  $('step').classList.remove('slide', 'back');
  void $('step').offsetWidth; // so the same movement can start again
  $('step').classList.add('slide', ...(back ? ['back'] : []));
}
function foot() {
  const importing = STEPS[at] === 'import' && ray.file?.valid && !ray.report;
  const optional = STEPS[at] === 'import' && !ray.report;
  $('w-back').hidden = at === 0;
  $('skip').hidden = !optional;
  $('next').hidden = optional && !importing;
  $('w-back').disabled = $('skip').disabled = busy;
  $('next').disabled = busy || sure || (importing && (!ray.passphrase || !ray.on.size));
  $('next').textContent = tr(busy ? 'Importing…' : importing ? 'Import' : STEPS[at] === 'shortcut' ? 'Get Started' : 'Next');
  $('w-back').textContent = tr('Back');
  $('skip').textContent = tr('Skip');
  $('dots').replaceChildren(...STEPS.map((_, i) => el('i', { class: i === at ? 'on' : '' })));
}
function draw() {
  const focus = document.activeElement?.dataset.key;
  stopRecording.now?.();
  $('step').replaceChildren(...DRAW[STEPS[at]]().filter(Boolean), ...(note[0] ? [el('p', { class: note[1] ? 'bad' : '', role: 'alert' }, note[0])] : []));
  foot();
  const target = focus && $('step').querySelector(`[data-key="${focus}"]`);
  if (target) target.focus(); else ($('next').hidden ? $('skip') : $('next')).focus();
  listen();
}
/** The shortcut page listens at once, and again when its window comes back. */
function listen() {
  if (STEPS[at] === 'shortcut' && !sure && !note[1] && document.hasFocus() && !stopRecording.now) $('step').querySelector('[data-key=panel]').click();
}
async function load() {
  state = await ctx.call('state');
  useTheme(state);
  await niwcast.language.use(state.shownLanguage);
  draw();
}
$('w-back').addEventListener('click', () => go(at - 1));
$('skip').addEventListener('click', () => go(at + 1));
$('next').addEventListener('click', next);
addEventListener('keydown', (e) => {
  if (e.key === 'Enter' && e.target.matches('input') && !$('next').hidden && !$('next').disabled) { e.preventDefault(); next(); }
});
addEventListener('focus', listen);
// Before the recorder, which keeps the keys to itself.
const CAPS = { Control: 'CTRL', Meta: 'WIN', ' ': 'SPACE', Escape: 'ESC' };
for (const kind of ['keydown', 'keyup']) {
  addEventListener(kind, (e) => {
    const name = CAPS[e.key] || e.key.toUpperCase();
    for (const cap of document.querySelectorAll('.w-keys kbd')) if (cap.dataset.cap === name) cap.classList.toggle('down', kind === 'keydown');
  }, true);
}
addEventListener('pagehide', () => {
  ctx.call('record', { on: false }).catch(() => {});
  // Closed with X: the launcher opens all the same, as in Tinycast.
  if (!done) ctx.call('finishWelcome').catch(() => {});
});
load().then(() => ctx.call('welcomeSeen')).catch((e) => { $('step').textContent = tr(message(e)); });
