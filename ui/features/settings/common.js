'use strict';
// Pieces shared by the settings, welcome and link pages. Rows and the recorder follow Tinycast (AGPL-3.0):
// Features/Settings/SettingsComponents.swift and Features/Hotkeys (the shortcut recorder).
const ctx = niwcast.feature('settings');

const { tr } = niwcast.language;
/** Someone's own words, such as a file or app name, which are never translated. */
const raw = (text) => document.createTextNode(text);
const SPOKEN = new Set(['aria-label', 'title', 'placeholder']);

/** el('button', { class: 'x', onclick: fn }, 'text', child…). Text is translated, and set as text, never as HTML. */
function el(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  for (const [name, given] of Object.entries(props)) {
    if (given === undefined || given === null || given === false) continue;
    const value = SPOKEN.has(name) ? tr(given) : given;
    if (name.startsWith('on')) node.addEventListener(name.slice(2), value);
    else if (name in node && !name.includes('-') && name !== 'list') node[name === 'class' ? 'className' : name] = value;
    else node.setAttribute(name === 'className' ? 'class' : name, value === true ? '' : value);
  }
  node.append(...children.flat(Infinity).filter((c) => c !== null && c !== undefined && c !== false).map((c) => (typeof c === 'string' ? tr(c) : c)));
  return node;
}
function drawing(name) {
  const ns = 'http://www.w3.org/2000/svg';
  const svg = document.createElementNS(ns, 'svg');
  const path = document.createElementNS(ns, 'path');
  svg.setAttribute('viewBox', '0 0 18 18');
  svg.setAttribute('aria-hidden', 'true');
  path.setAttribute('d', NIWCAST_ICONS[name] || NIWCAST_ICONS.info);
  svg.append(path);
  return svg;
}
const tile = (icon, tint, big) => el('span', { class: `s-tile${big ? ' big' : ''}`, 'data-tint': tint }, drawing(icon));
const message = (e) => (typeof e === 'string' ? e : e?.message || 'Something went wrong.');
const caps = (list) => list.map((c) => el('kbd', {}, raw(c)));

/** Follows the app's Appearance setting. */
function useTheme(state) {
  const general = state.areas.find((a) => a.id === 'general')?.settings || {};
  const wanted = general.appearance === 'system'
    ? (matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark') : general.appearance;
  document.documentElement.dataset.theme = wanted === 'light' ? 'light' : 'dark';
}

function button(text, onclick, more = {}) {
  return el('button', { class: `s-button${more.main ? ' main' : ''}${more.danger ? ' danger' : ''}`, type: 'button', onclick, disabled: more.disabled, 'data-key': more.key, 'aria-label': more.label }, text);
}
function toggle(on, change, more = {}) {
  const box = el('input', { type: 'checkbox', role: 'switch', class: 's-switch', checked: on, disabled: more.disabled, 'aria-label': more.label, 'data-key': more.key });
  box.addEventListener('change', () => change(box.checked));
  return box;
}
function check(on, change, more = {}) {
  const box = el('input', { type: 'checkbox', class: 's-check', checked: on, disabled: more.disabled, 'aria-label': more.label, 'data-key': more.key, title: more.title || '' });
  box.addEventListener('change', () => change(box.checked));
  return box;
}

const SIDED = { ShiftLeft: 'Left Shift', ShiftRight: 'Right Shift', ControlLeft: 'Left Ctrl', ControlRight: 'Right Ctrl', AltLeft: 'Left Alt', AltRight: 'Right Alt' };
const stopRecording = { now: null };

/**
 * A shortcut field. Click it (or press Enter on it), then press the keys. Pressing one modifier twice records a double
 * press; holding nothing else and tapping a right-hand modifier once records a tap. Escape cancels, Backspace clears.
 */
/** Opens a one-entry menu where the person right-clicked. The Menu key and Shift+F10 open it beside the field. */
function popMenu(e, icon, label, run) {
  e.preventDefault();
  stopRecording.now?.();
  popMenu.close?.();
  const back = e.currentTarget;
  const item = el('button', { type: 'button', role: 'menuitem' }, drawing(icon), el('span', {}, label));
  const menu = el('div', { class: 's-menu', role: 'menu' }, item);
  const outside = (ev) => { if (!menu.contains(ev.target)) close(); };
  const keys = (ev) => {
    if (ev.key === 'Escape' || ev.key === 'Tab') { ev.preventDefault(); ev.stopImmediatePropagation(); close(); back.focus(); }
  };
  const close = popMenu.close = () => {
    popMenu.close = null;
    menu.remove();
    removeEventListener('pointerdown', outside, true); removeEventListener('scroll', close, true);
    removeEventListener('keydown', keys, true); removeEventListener('blur', close); removeEventListener('resize', close);
  };
  item.addEventListener('click', () => { close(); back.focus(); run(); });
  document.body.append(menu);
  const at = back.getBoundingClientRect();
  const [x, y] = e.clientX || e.clientY ? [e.clientX, e.clientY] : [at.left, at.bottom + 4];
  menu.style.left = `${Math.max(8, Math.min(x, innerWidth - menu.offsetWidth - 8))}px`;
  menu.style.top = `${Math.max(8, Math.min(y, innerHeight - menu.offsetHeight - 8))}px`;
  item.focus({ preventScroll: true });
  addEventListener('pointerdown', outside, true); addEventListener('scroll', close, true);
  addEventListener('keydown', keys, true); addEventListener('blur', close); addEventListener('resize', close);
}
/** `copyLink` is only given in Settings, so the welcome guide's field has no menu. */
function recorder({ command, shortcut, label, key, disabled, clearable = true, done, copyLink }) {
  const box = el('button', { type: 'button', class: 's-keys', 'data-key': key, disabled, 'aria-label': `Shortcut for ${label}: ${shortcut ? shortcut.caps.join(' ') : 'none'}` });
  const idle = () => box.replaceChildren(...(shortcut ? caps(shortcut.caps) : [el('span', { class: 's-hint' }, 'Record Shortcut')]));
  if (shortcut?.problem) box.classList.add(shortcut.now ? 'warn' : 'bad');
  idle();
  const wrap = el('span', { class: 's-recorder' }, box);
  if (shortcut && clearable && !disabled) {
    wrap.append(el('button', { type: 'button', class: 's-clear', 'aria-label': `Clear the shortcut for ${label}`, onclick: () => save(null) }, drawing('close')));
  }
  async function save(text) {
    stopRecording.now?.();
    try {
      const answer = await ctx.call('setShortcut', { command, text });
      await done(answer?.warning || '', false);
    } catch (e) { await done(message(e), true); }
  }
  function start() {
    stopRecording.now?.();
    let lone = null; let last = null; let timer = 0;
    const held = new Set();
    const say = (text) => box.replaceChildren(el('span', { class: 's-hint' }, text));
    const stop = () => {
      if (stopRecording.now !== stop) return;
      stopRecording.now = null;
      clearTimeout(timer);
      removeEventListener('keydown', down, true);
      removeEventListener('keyup', up, true);
      removeEventListener('blur', stop);
      box.removeEventListener('blur', stop);
      box.classList.remove('live');
      idle();
      ctx.call('record', { on: false }).catch(() => {});
    };
    const mods = (e) => [e.ctrlKey && 'Ctrl', e.altKey && 'Alt', e.shiftKey && 'Shift', e.metaKey && 'Win'].filter(Boolean);
    function down(e) {
      e.preventDefault(); e.stopImmediatePropagation();
      if (e.repeat) return;
      held.add(e.code);
      clearTimeout(timer);
      if (e.key === 'Meta') { lone = null; say('Press another key'); return; }
      if (SIDED[e.code]) {
        lone = held.size === 1 ? { code: e.code, at: e.timeStamp } : null;
        say(lone ? 'Press another key' : `${mods(e).join(' + ')} + …`);
        return;
      }
      lone = null;
      const pressed = mods(e);
      if (!pressed.length && e.key === 'Escape') { stop(); return; }
      if (!pressed.length && (e.key === 'Backspace' || e.key === 'Delete')) { if (clearable) save(null); else stop(); return; }
      save([...pressed, `Key${e.keyCode}`].join('+'));
    }
    function up(e) {
      e.preventDefault(); e.stopImmediatePropagation();
      held.delete(e.code);
      if (!lone || lone.code !== e.code) return;
      const tapped = e.timeStamp - lone.at <= 250;
      lone = null;
      if (!tapped) { last = null; say('Type a shortcut'); return; }
      if (last?.code === e.code && e.timeStamp - last.at <= 600) { save(`Double-tap ${SIDED[e.code]}`); return; }
      last = { code: e.code, at: e.timeStamp };
      say('Press again for a double press');
      // One press alone is only offered for keys on the right, which nobody needs for typing.
      timer = setTimeout(() => { if (SIDED[e.code].startsWith('Right')) save(SIDED[e.code]); else { last = null; say('Type a shortcut'); } }, 700);
    }
    stopRecording.now = stop;
    box.classList.add('live');
    say('Type a shortcut');
    addEventListener('keydown', down, true);
    addEventListener('keyup', up, true);
    addEventListener('blur', stop);
    box.addEventListener('blur', stop);
    // Niwcast's own shortcuts wait meanwhile, so pressing one records it instead of running it.
    ctx.call('record', { on: true }).catch(() => {});
  }
  if (copyLink) box.addEventListener('contextmenu', (e) => popMenu(e, 'link', 'Copy Deeplink', copyLink));
  box.addEventListener('click', () => { if (!box.classList.contains('live')) { box.focus(); start(); } });
  return wrap;
}

/**
 * What Tinycast's dialogs show (Windows/Dialog/DialogView.swift): an icon, what is asked, then the buttons.
 * Two buttons share a row. Three are stacked.
 */
function dialogParts({ icon, title, text, extra, buttons }) {
  return [icon ? el('div', { class: 'd-icon' }, icon) : null, el('h1', { id: 'box-title' }, title), text ? el('p', { id: 'box-text' }, text) : null, extra,
    el('div', { class: `d-buttons${buttons.length > 2 ? ' stack' : ''}` }, buttons)].filter(Boolean);
}
/** Asks over the page. True for yes. Before something is lost, Cancel is the button Enter presses. */
function ask(title, text, yes, { icon, danger = false, extra } = {}) {
  const box = el('dialog', { id: 'ask', class: 'd-box', 'aria-labelledby': 'box-title', 'aria-describedby': 'box-text' });
  const no = button('Cancel', () => box.close('no'));
  const ok = button(yes, () => box.close('yes'), { main: !danger, danger });
  box.append(...dialogParts({ icon: icon && drawing(icon), title, text, extra, buttons: [no, ok] }));
  document.body.append(box);
  return new Promise((resolve) => {
    box.addEventListener('close', () => { box.remove(); resolve(box.returnValue === 'yes'); });
    box.showModal();
    (danger ? no : ok).focus();
  });
}

/**
 * How a Raycast export numbers its keys isn't documented, so the person picks the reading that shows their shortcuts right.
 * Resolves to its id, `none`, or null when they back out.
 */
function chooseReading(readings) {
  const box = el('dialog', { class: 'd-box s-readings', 'aria-labelledby': 'box-title', 'aria-describedby': 'box-text' });
  const choice = (id, content, first) => el('label', { class: 's-row' }, el('input', { type: 'radio', name: 'reading', value: id, checked: first }), content);
  box.append(...dialogParts({
    title: 'Which of these are your Raycast shortcuts?',
    text: "Raycast doesn't say how it writes them, so Niwcast shows each way they can be read.",
    extra: el('div', { class: 's-card' }, readings.map((r, i) => choice(r.id, el('span', { class: 's-text' }, r.examples.map(([name, keys]) => el('span', {}, el('b', {}, name), raw(` · ${keys.split('+').join(' + ')}`)))), i === 0)), choice('none', el('span', { class: 's-text' }, 'None of these'), false)),
    buttons: [button('Cancel', () => box.close('')), button('Import', () => box.close(box.querySelector('input:checked').value), { main: true })],
  }));
  document.body.append(box);
  return new Promise((resolve) => {
    box.addEventListener('close', () => { box.remove(); resolve(box.returnValue || null); });
    box.showModal();
  });
}
async function importRaycast(passphrase, categories) {
  const answer = await ctx.call('importRaycast', { passphrase, categories });
  if (!answer.readings) return answer;
  const reading = await chooseReading(answer.readings);
  return reading ? ctx.call('importRaycast', { passphrase, categories, reading }) : null;
}

/** What an import did. */
function reportOf({ applied, skipped }) {
  const lines = applied.filter(([, count], _, all) => count || all.every(([, n]) => !n)).map(([title, count]) => el('li', {}, drawing('check'), `${title}: ${count}`));
  const notes = skipped.map((text) => el('li', { class: 'warn' }, drawing('warn'), text));
  return el('ul', { class: 's-report' }, lines, notes.length ? el('li', { class: 'head' }, 'Skipped') : null, notes);
}

/** What an imported thing needs switched on: its name in a report, the area, the switch's title, and which commands belong to it. */
const SETUP = [
  ['Snippets', 'notes-snippets', 'Enable snippets', /^snippet/], ['Notes', 'notes-snippets', 'Enable Notes', /^note/], ['Quicklinks', 'quicklinks', 'Enable quicklinks', /./],
  ['Custom Commands', 'files-system', 'Enable custom commands', /^cmd\./], ['System Actions', 'files-system', 'Enable System Actions', /^(?!cmd\.|search-files)/],
  ['File Search', 'files-system', 'Enable File Search', /^search-files/], ['Clipboard History', 'general', 'Enable Clipboard History', /^(clipboard|paste-next)$/],
  ['Quick Actions', 'ai', 'Enable Quick Actions', /^act\./], ['AI', 'ai', 'Enable AI', /^(?!act\.)/], ['Dictation', 'dictation', 'Enable Dictation', /./],
  ['Calendar', 'calendar-widgets', 'Join meetings from Niwcast', /schedule|event|meeting|calendar|camera/], ['Extensions', 'extensions', 'Enable Extensions', /./],
];
const askSnippets = () => ask('Enable snippets?', 'To expand keywords, Niwcast watches what you type in other apps. Keystrokes stay on this PC.', 'Continue', { icon: 'braces' });
/** After an import: what came in but does nothing yet, because its feature is off. Turning it on stays the person's choice. */
function setupRows(state, titles, turnOn) {
  const has = new Set(titles.map((t) => t.toLowerCase()));
  const keys = Object.keys(state.shortcuts).map((k) => k.split(/:(.*)/s));
  return SETUP.flatMap(([name, id, label, owns]) => {
    const area = state.areas.find((a) => a.id === id);
    const field = area?.schema.find((f) => f.label === label);
    const wanted = has.has(name.toLowerCase()) || keys.some(([a, command]) => (id === 'general' ? a === 'niwcast' : a === id) && owns.test(command));
    if (!field || area.settings[field.key] !== false || !wanted) return [];
    const asks = field.key === 'snippetsEnabled';
    return [[name, asks ? 'Review keystroke access before using snippet keywords.' : '', button(asks ? 'Set Up…' : 'Turn On', async () => {
      if (asks && !await askSnippets()) return;
      turnOn({ area: id, key: field.key, value: true });
    }, { key: `setup/${id}/${field.key}`, label: `Turn on ${name}` })]];
  });
}
