// The small dialog that asks for a snippet's arguments. After Tinycast (AGPL-3.0):
// Snippets/UI/SnippetArgumentFields.swift and Windows/Dialog/{DialogView,DialogController}.swift

import { glyph } from './glyphs.js';

const ctx = window.niwcast.feature('notes-snippets');
const main = document.querySelector('main');
const el = (tag, props = {}, ...children) => {
  const node = Object.assign(document.createElement(tag), props);
  node.append(...children.filter((c) => c != null));
  return node;
};

/** One of a few options, all in view. Up and Down pick, and so does a click. */
function choices(options, submit) {
  const box = el('div', { className: 'choices', tabIndex: 0, value: options[0] }, ...options.map((o) => el('div', { textContent: o })));
  box.setAttribute('role', 'listbox');
  let at = 0;
  const pick = (i) => {
    at = i;
    box.value = options[i];
    [...box.children].forEach((row, n) => { row.setAttribute('role', 'option'); row.setAttribute('aria-selected', String(n === i)); });
    box.children[i].scrollIntoView({ block: 'nearest' });
  };
  [...box.children].forEach((row, i) => { row.onclick = () => { pick(i); box.focus(); }; row.ondblclick = submit; });
  box.onkeydown = (e) => {
    const by = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (!by) return;
    e.preventDefault();
    pick(Math.max(0, Math.min(options.length - 1, at + by)));
  };
  pick(0);
  return box;
}

let submit = null, over = true, shownAt = 0, fitted = false;
function cancel() {
  if (over) return;
  over = true;
  ctx.call('arguments.cancel').catch(() => ctx.close());
}

async function draw() {
  const asked = await ctx.call('arguments.get');
  if (!asked) return ctx.close();
  const { name, arguments: wanted } = asked;
  // Without a name of its own there is nothing to say about the one thing asked for.
  const named = wanted.length > 1 || wanted[0].name !== 'Argument';
  over = false;
  submit = () => {
    if (over) return;
    over = true;
    // Closes this window first. What goes wrong after that is said on screen.
    ctx.call('arguments.submit', { values: Object.fromEntries(wanted.map((a, i) => [a.name, inputs[i].value])) }).catch(() => ctx.close());
  };
  const inputs = wanted.map((a) => {
    const input = a.options.length ? choices(a.options, () => submit()) : el('input', { placeholder: a.name, autocomplete: 'off', spellcheck: false });
    input.setAttribute('aria-label', a.name);
    return input;
  });
  const title = el('h1', { id: 'name', textContent: name });
  const box = el('div', { className: 'asked' }, el('div', { className: 'tile' }, glyph('braces')), title,
    ...wanted.map((a, i) => el('div', { className: 'field' }, named ? el('span', { textContent: a.name }) : null, inputs[i])),
    el('div', { className: 'buttons' }, el('button', { type: 'button', textContent: tr('Cancel'), onclick: cancel }), el('button', { type: 'button', className: 'main', textContent: tr('Expand'), onclick: () => submit() })));
  box.setAttribute('role', 'dialog');
  box.setAttribute('aria-labelledby', 'name');
  main.replaceChildren(box);
  await document.fonts.ready;
  // Shows the window, just as tall as this.
  if (!fitted) { fitted = true; ctx.fit(main); }
  shownAt = Date.now();
  inputs[0].focus();
}

addEventListener('keydown', (e) => {
  if (e.isComposing) return;
  if (e.key === 'Escape') cancel();
  else if (e.key === 'Enter' && !e.target.matches('button')) { e.preventDefault(); if (!e.repeat) submit?.(); }
});
// Going elsewhere is a no, as in Tinycast. The program behind may take the keyboard back for a moment while this opens.
addEventListener('blur', () => { if (Date.now() - shownAt > 800) cancel(); });
addEventListener('mousedown', (e) => { if (!e.target.closest('.asked')) cancel(); });
ctx.on('arguments', draw);
draw().catch(() => ctx.close());
