// What a quick action wrote, before it replaces the selected text.
// Layout and keys follow Tinycast (AGPL-3.0): Features/QuickActions/UI/{QuickActionResultView,QuickActionPanelController}.swift
import { el, matches, message } from './dom.js';
import { render } from './markdown.js';

const ctx = window.niwcast.feature('ai');
const drag = { data: { tauriDragRegion: '' } };
const icon = el('span', { className: 'sheet-icon', ...drag });
const title = el('h1', drag);
const said = el('span', { className: 'said', aria: { role: 'status' } });
const text = el('div', { className: 'answer', tabIndex: 0 });
const language = el('select', { hidden: true, aria: { label: 'Translate to' }, onchange: () => { run('quickRetry', { language: language.value }); text.focus(); } });
const button = (label, key, onclick, className = '') => el('button', { type: 'button', className, onclick }, label, key && el('kbd', {}, key));
const retry = button('Try Again', 'Ctrl+R', () => run('quickRetry'));
const copy = button('Copy', 'Ctrl+C', () => run('quickCopy', {}, 'Copied'));
const replace = button('Replace', '↵', () => run('quickReplace'), 'main');
let now = null, closing = false;

async function run(method, args = {}, done = '') {
  try { await ctx.call(method, args); said.textContent = done; said.classList.remove('error'); } catch (e) { said.textContent = message(e); said.classList.add('error'); }
}
async function close() {
  if (closing) return;
  closing = true;
  await ctx.call('quickStop').catch(() => {});
  ctx.close();
}

function draw(q) {
  if (!q) return;
  if (now?.symbol !== q.symbol) icon.replaceChildren(ctx.icon(q.symbol));
  now = q;
  title.textContent = q.title;
  document.title = q.title;
  said.textContent = q.busy && q.text ? q.progress : q.same ? 'Nothing to change' : '';
  said.classList.remove('error');
  const ready = !q.busy && !q.error;
  replace.disabled = !ready;
  copy.disabled = !ready;
  retry.hidden = q.busy;
  language.hidden = q.language == null;
  if (q.language != null) language.value = q.language;
  const parts = q.error ? [el('p', { className: 'error' }, q.error)]
    : q.busy && !q.text ? [el('p', { className: 'working' }, el('i', { className: 'spin' }), 'Working…')]
      : q.diff ? [el('p', { className: 'diff' }, ...q.diff.map(([kind, t]) => el({ '=': 'span', '-': 'del', '+': 'ins' }[kind], {}, t)))]
        : q.markdown ? render(q.text, { open: (url) => run('openLink', { url }), copy: (t) => run('copyText', { text: t }, 'Copied') })
          : [el('p', { className: 'plain' }, q.text)];
  text.className = `answer ${q.markdown && !q.error ? 'md' : ''}`;
  text.replaceChildren(...parts);
  fade();
}
/** Text fades out under the title and the buttons, but only where there is more of it. */
function fade() {
  text.classList.toggle('more-above', text.scrollTop > 1);
  text.classList.toggle('more-below', text.scrollHeight - text.scrollTop - text.clientHeight > 1);
}
text.onscroll = fade;

const sheet = el('div', { className: 'sheet' },
  el('div', { className: 'sheet-top', ...drag }, icon, title, language),
  text, el('div', { className: 'bottom' }, said, button('Dismiss', 'Esc', close), retry, copy, replace));
document.body.append(sheet);
// The window grows with the text, from its top left corner.
ctx.fit?.(sheet);

document.addEventListener('keydown', (e) => {
  if (e.isComposing) return;
  const own = e.target.closest('button, select, a');
  if (e.key === 'Escape') close();
  else if (e.key === 'Enter' && !own) { if (!replace.disabled && !e.repeat) replace.click(); }
  else if (matches(e, ['ctrl', 'r'])) { if (!retry.hidden) retry.click(); }
  // A selected part copies as usual.
  else if (matches(e, ['ctrl', 'c']) && getSelection().isCollapsed) { if (!copy.disabled) copy.click(); }
  else if (/^F\d+$/.test(e.key) || (e.ctrlKey && 'pfgjuos'.includes(e.key.toLowerCase()))) { /* the browser's own */ }
  else return;
  e.preventDefault();
});
// A click elsewhere dismisses it. The open language list may take the focus for itself, and a drag for a moment.
addEventListener('blur', () => setTimeout(() => { if (!document.hasFocus() && document.activeElement !== language) close(); }, 250));

ctx.on('quick', draw);
ctx.call('setup').then((s) => {
  language.append(el('option', { value: '' }, 'Same as this PC'), ...s.languages.map(([id, name]) => el('option', { value: id }, name)));
  if (now?.language != null) language.value = now.language;
}).catch(() => {});
ctx.call('quick').then(draw).then(() => text.focus());
