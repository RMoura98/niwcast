'use strict';
// After Tinycast (AGPL-3.0): Features/Onboarding/{OnboardingView,OnboardingSetupPages,OnboardingShortcutView}.swift.
// Its page about macOS permission to paste is gone: Windows has no such permission.
const $ = (id) => document.getElementById(id);
const PANEL = 'niwcast:panel';
const STEPS = ['welcome', 'shortcut', 'import', 'ready'];
const KINDS = [['snippets', 'Snippets'], ['quicklinks', 'Quicklinks'], ['clipboard', 'Clipboard History'], ['shortcuts', 'Shortcuts'], ['aliases', 'App aliases'], ['settings', 'Settings']];
let at = 0;
let state = null;
let note = ['', false];
let busy = false;
const ray = { file: null, passphrase: '', on: new Set(['snippets', 'quicklinks', 'shortcuts', 'aliases', 'settings']), report: null };

const head = (title, text) => el('div', {}, el('h1', {}, title), el('p', {}, text));
const line = (title, help, end) => el('div', { class: 's-row' }, el('div', { class: 's-text' }, el('span', {}, title), help ? el('small', {}, help) : null), el('div', { class: 's-end' }, end));

const DRAW = {
  welcome: () => [
    el('img', { src: '../../logo.svg', alt: '' }),
    head('Welcome to Niwcast', 'Everything on your PC, one keystroke away.'),
    el('div', { class: 'w-cards' }, [['apps', 'cyan', 'Open anything', 'Apps, files and Windows settings.'], ['clipboard', 'indigo', 'Find what you copied', 'Clipboard history, kept on this PC.'], ['sliders', 'orange', 'Get answers', 'Sums, units, emoji and more.']]
      .map(([icon, tint, title, text]) => el('div', {}, tile(icon, tint, true), el('strong', {}, title), el('small', {}, text)))),
  ],
  shortcut: () => [
    head('Set Up Your Launcher', 'Choose the keys that open Niwcast from anywhere.'),
    el('div', { class: 's-card w-box' },
      line('Show Launcher', state.shortcuts[PANEL]?.problem ? el('span', { class: state.shortcuts[PANEL].now ? 's-warn' : 's-bad' }, state.shortcuts[PANEL].problem) : '', recorder({ command: PANEL, shortcut: state.shortcuts[PANEL], label: 'Show Launcher', key: 'panel', clearable: false, done: async (text, bad) => { note = [text, bad]; await load(); } })),
      line('Launch at login', '', toggle(state.launchAtLogin, async (on) => {
        note = ['', false];
        try { await ctx.call('setLaunchAtLogin', { on }); } catch (e) { note = [message(e), true]; }
        await load();
      }, { label: 'Launch at login', key: 'login' }))),
  ],
  import() {
    const pass = el('input', { type: 'password', 'aria-label': 'Passphrase', 'data-key': 'pass', autocomplete: 'off', disabled: busy });
    pass.value = ray.passphrase;
    pass.addEventListener('input', () => { ray.passphrase = pass.value; foot(); });
    const title = head('Import from Raycast', 'Bring your shortcuts, snippets and quicklinks along.');
    if (ray.report) return [title, el('div', { class: 's-card w-box' }, el('div', { class: 's-row' }, reportOf(ray.report)))];
    return [title,
      el('div', { class: 's-card w-box' },
        line(ray.file ? raw(ray.file.name) : 'Raycast export', !ray.file ? 'A .rayconfig file from Raycast 2.0 or later.' : ray.file.valid ? '' : 'This doesn’t look like a Raycast export (.rayconfig).', button(ray.file ? 'Choose Another File…' : 'Choose File…', choose, { key: 'file', disabled: busy })),
        ray.file?.valid ? [line('Passphrase', 'Set during export.', pass), KINDS.map(([id, name]) => el('label', { class: 's-row' }, check(ray.on.has(id), (on) => { if (on) ray.on.add(id); else ray.on.delete(id); foot(); }, { key: id, disabled: busy }), name))] : null),
      el('p', {}, 'Optional. You can import later in Settings › Backup.')];
  },
  ready: () => [
    el('img', { src: '../../logo.svg', alt: '' }),
    head('Try Your Shortcut', 'Press it now, or any time, in any app.'),
    el('div', { class: 'w-keys' }, caps(state.shortcuts[PANEL]?.now || state.shortcuts[PANEL]?.caps || [])),
  ],
};
async function choose() {
  note = ['', false];
  try { const file = await ctx.call('chooseRaycast'); if (file) { ray.file = file; ray.passphrase = ''; } } catch (e) { note = [message(e), true]; }
  draw();
}
async function next() {
  note = ['', false];
  const step = STEPS[at];
  if (step === 'ready') { try { await ctx.call('finishWelcome'); } catch (e) { note = [message(e), true]; draw(); } return; }
  if (step === 'import' && ray.file?.valid && !ray.report) {
    busy = true; draw();
    try { ray.report = await importRaycast(ray.passphrase, [...ray.on]); if (ray.report) ray.passphrase = ''; } catch (e) { note = [message(e), true]; }
    busy = false; await load();
    return;
  }
  go(at + 1);
}
function go(to) { at = to; note = ['', false]; draw(); }
function foot() {
  const importing = STEPS[at] === 'import' && ray.file?.valid && !ray.report;
  const optional = STEPS[at] === 'import' && !ray.report;
  $('w-back').hidden = at === 0;
  $('skip').hidden = !optional;
  $('next').hidden = optional && !importing;
  $('w-back').disabled = $('skip').disabled = busy;
  $('next').disabled = busy || (importing && (!ray.passphrase || !ray.on.size));
  $('next').textContent = tr(busy ? 'Importing…' : importing ? 'Import' : STEPS[at] === 'ready' ? 'Get Started' : 'Next');
  $('w-back').textContent = tr('Back');
  $('skip').textContent = tr('Skip');
  $('dots').replaceChildren(...STEPS.map((_, i) => el('i', { class: i === at ? 'on' : '' })));
}
function draw() {
  const focus = document.activeElement?.dataset.key;
  stopRecording.now?.();
  $('step').replaceChildren(...DRAW[STEPS[at]](), ...(note[0] ? [el('p', { class: note[1] ? 'bad' : '', role: 'alert' }, note[0])] : []));
  foot();
  const target = focus && $('step').querySelector(`[data-key="${focus}"]`);
  if (target) target.focus(); else ($('next').hidden ? $('skip') : $('next')).focus();
}
async function load() {
  state = await ctx.call('state');
  useTheme(state);
  await niwcast.language.use(state.language);
  draw();
}
$('w-back').addEventListener('click', () => go(at - 1));
$('skip').addEventListener('click', () => go(at + 1));
$('next').addEventListener('click', next);
addEventListener('keydown', (e) => {
  if (e.key === 'Enter' && e.target.matches('input') && !$('next').hidden && !$('next').disabled) { e.preventDefault(); next(); }
});
addEventListener('pagehide', () => { ctx.call('record', { on: false }).catch(() => {}); });
load().then(() => ctx.call('welcomeSeen')).catch((e) => { $('step').textContent = tr(message(e)); });
