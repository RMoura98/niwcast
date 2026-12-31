// Small helpers every page of this feature uses. Text always goes in as text, never as HTML.
export const el = (tag, props = {}, ...children) => {
  const { data, aria, ...rest } = props;
  const node = Object.assign(document.createElement(tag), rest);
  if (data) Object.assign(node.dataset, data);
  if (aria) Object.entries(aria).forEach(([k, v]) => node.setAttribute(k === 'role' ? k : `aria-${k}`, v));
  node.append(...children.flat().filter((c) => c != null && c !== false));
  return node;
};
export const message = (e) => tr(String(e?.message ?? e));

/** A button that asks once more before it runs. */
export function sure(label, again, run, props = {}) {
  const b = el('button', { type: 'button', className: 'danger', ...props }, label);
  let armed;
  const rest = () => { clearTimeout(armed); armed = 0; b.textContent = label; };
  b.onclick = () => {
    if (armed) { rest(); run(); return; }
    b.textContent = again;
    armed = setTimeout(rest, 4000);
  };
  b.onblur = rest;
  return b;
}

/** Asks in a box of its own. The answer that changes nothing has the keyboard. */
export function confirm(root, text, label, run) {
  const back = document.activeElement;
  const shade = el('div', { className: 'shade' });
  const close = () => { shade.remove(); back?.focus?.(); };
  const no = el('button', { type: 'button', onclick: close }, tr('Cancel'));
  shade.append(el('div', { className: 'pick notice', aria: { role: 'alertdialog', label: text } }, el('p', {}, text),
    el('div', { className: 'buttons' }, no, el('button', { type: 'button', className: 'danger', onclick: () => { close(); run(); } }, label))));
  shade.onkeydown = (e) => { e.stopPropagation(); if (e.key === 'Escape') { e.preventDefault(); close(); } };
  root.append(shade);
  no.focus();
}

export const timeOf = (at) => new Date(at).toLocaleTimeString(niwcast.language.locale, { hour: 'numeric', minute: '2-digit' });
/** The heading a day's chats stand under. */
export function day(at) {
  const start = (d) => new Date(d.getFullYear(), d.getMonth(), d.getDate());
  const then = new Date(at), now = new Date();
  const days = Math.round((start(now) - start(then)) / 86_400_000);
  if (days <= 0) return tr('Today');
  if (days === 1) return tr('Yesterday');
  // A week starts on Monday here, as Windows' own calendar does in most countries.
  if (days <= (now.getDay() + 6) % 7) return tr('This Week');
  return then.getMonth() === now.getMonth() && then.getFullYear() === now.getFullYear() ? tr('This Month') : tr('Earlier');
}

/**
 * A list to pick from, above everything in `root`. Type to filter; Up, Down, Enter and Esc work.
 * Items are { id, title, note, section, checked, icon }; `icon(name)` draws the last. `stay` keeps it open, for ticking several; it may be a function of the item.
 */
export function pick(root, { title, items, onPick, onClose, stay = false, icon }) {
  const back = document.activeElement;
  const filter = el('input', { placeholder: title, spellcheck: false, aria: { label: title } });
  const list = el('div', { className: 'pick-list', aria: { role: 'listbox' } });
  const box = el('div', { className: 'pick', aria: { role: 'dialog', label: title } }, filter, list);
  const shade = el('div', { className: 'shade' }, box);
  let shown = [], at = Math.max(0, items.findIndex((i) => i.checked));
  const close = () => { shade.remove(); onClose?.(); back?.focus?.(); };
  const choose = (item) => {
    if (!item) return;
    const keep = typeof stay === 'function' ? stay(item) : stay;
    if (!keep) close();
    onPick(item);
    if (keep) { item.checked = !item.checked; draw(); }
  };
  const mark = () => {
    [...list.querySelectorAll('.pick-row')].forEach((r, i) => {
      r.setAttribute('aria-selected', i === at);
      if (i === at) r.scrollIntoView({ block: 'nearest' });
    });
  };
  const draw = () => {
    const q = filter.value.trim().toLowerCase();
    shown = items.filter((i) => `${i.title} ${i.section ?? ''}`.toLowerCase().includes(q));
    at = Math.min(at, Math.max(0, shown.length - 1));
    let section;
    list.replaceChildren(...shown.flatMap((item) => {
      const row = el('div', { className: 'pick-row', aria: { role: 'option' }, onclick: () => choose(item) },
        el('span', { className: 'tick' }, item.checked ? '✓' : ''), icon && item.icon && icon(item.icon), el('span', { className: 'name' }, item.title), el('span', { className: 'note' }, item.note ?? ''));
      const head = item.section && item.section !== section ? el('h3', {}, item.section) : null;
      section = item.section;
      return head ? [head, row] : [row];
    }));
    if (!shown.length) list.append(el('p', { className: 'none' }, items.length ? tr('Nothing matches.') : tr('Nothing to choose yet.')));
    mark();
  };
  filter.oninput = () => { at = 0; draw(); };
  shade.onmousedown = (e) => { e.stopPropagation(); if (e.target === shade) { e.preventDefault(); close(); } };
  shade.onkeydown = (e) => {
    e.stopPropagation();
    if (e.isComposing) return;
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (step && shown.length) { at = (at + step + shown.length) % shown.length; mark(); }
    else if (e.key === 'Enter') choose(shown[at]);
    else if (e.key === 'Escape' || e.key === 'Tab') close();
    else return;
    e.preventDefault();
  };
  root.append(shade);
  draw();
  filter.focus();
  return close;
}

/** Whether a key press is `Ctrl+Shift+C`, written as the app writes keys. */
export function matches(e, keys) {
  const want = keys.map((k) => k.toLowerCase());
  const mod = (name, on) => want.includes(name) === on;
  return mod('ctrl', e.ctrlKey) && mod('shift', e.shiftKey) && mod('alt', e.altKey) && e.key.toLowerCase() === want.at(-1);
}
