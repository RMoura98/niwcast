'use strict';
// Pieces shared by the settings, welcome and link pages. Rows and the recorder follow Tinycast (AGPL-3.0):
// Features/Settings/SettingsComponents.swift and Features/Hotkeys (the shortcut recorder).
const ctx = niwcast.feature('settings');

/** el('button', { class: 'x', onclick: fn }, 'text', child…). Text is always set as text, never as HTML. */
function el(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  for (const [name, value] of Object.entries(props)) {
    if (value === undefined || value === null || value === false) continue;
    if (name.startsWith('on')) node.addEventListener(name.slice(2), value);
    else if (name in node && !name.includes('-') && name !== 'list') node[name === 'class' ? 'className' : name] = value;
    else node.setAttribute(name === 'className' ? 'class' : name, value === true ? '' : value);
  }
  node.append(...children.flat(Infinity).filter((c) => c !== null && c !== undefined && c !== false));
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
const caps = (list) => list.map((c) => el('kbd', {}, c));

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
function recorder({ command, shortcut, label, key, disabled, clearable = true, done }) {
  const box = el('button', { type: 'button', class: 's-keys', 'data-key': key, disabled, 'aria-label': `Shortcut for ${label}: ${shortcut ? shortcut.caps.join(' ') : 'none'}` });
  const idle = () => box.replaceChildren(...(shortcut ? caps(shortcut.caps) : [el('span', { class: 's-hint' }, 'Record Shortcut')]));
  if (shortcut?.problem) box.classList.add('bad');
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
  box.addEventListener('click', () => { if (!box.classList.contains('live')) { box.focus(); start(); } });
  return wrap;
}

/** What an import did. */
function reportOf({ applied, skipped }) {
  const lines = applied.map(([title, count]) => el('li', {}, drawing('check'), `${title}: ${count}`));
  const notes = skipped.map((text) => el('li', { class: 'warn' }, drawing('warn'), text));
  return el('ul', { class: 's-report' }, lines, notes.length ? el('li', { class: 'head' }, 'Skipped') : null, notes);
}
