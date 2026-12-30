// Small helpers for the extension views. Everything an extension sends is put in as text, never as HTML.
import shapes from './shapes.js';

export function el(tag, props = {}, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(props)) {
    if (value === undefined || value === null || value === false) continue;
    if (key === 'class') node.className = value;
    else if (key.startsWith('on')) node.addEventListener(key.slice(2), value);
    else if (key in node && key !== 'list') node[key] = value;
    else node.setAttribute(key, value === true ? '' : value);
  }
  node.append(...children.flat(Infinity).filter((c) => c !== null && c !== undefined && c !== false));
  return node;
}

const NS = 'http://www.w3.org/2000/svg';
export function drawing(name) {
  const svg = document.createElementNS(NS, 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  for (const [tag, attributes] of shapes[name]) {
    const part = document.createElementNS(NS, tag);
    for (const [key, value] of Object.entries(attributes)) part.setAttribute(key, value);
    svg.append(part);
  }
  return svg;
}

const COLOURS = {
  'raycast-blue': '#60a5fa', 'raycast-green': '#4ade80', 'raycast-magenta': '#f472b6', 'raycast-orange': '#fb923c', 'raycast-purple': '#a78bfa',
  'raycast-red': '#f87171', 'raycast-yellow': '#facc15', 'raycast-primary-text': 'var(--text)', 'raycast-secondary-text': 'var(--dim)',
};
/** A colour name, a CSS colour, or `{ light, dark }`. */
export function colour(value) {
  if (value && typeof value === 'object') value = document.documentElement.dataset.theme === 'light' ? value.light : value.dark;
  if (typeof value !== 'string') return undefined;
  if (COLOURS[value]) return COLOURS[value];
  // No `url(..)` or `var(..)`: a colour and nothing else.
  return /^(#[0-9a-f]{3,8}|[a-z]+|(rgb|hsl)a?\([\d\s.,%/a-z-]+\))$/i.test(value) ? value : undefined;
}

/** Draws an icon as the extension describes it. `load(source)` resolves to a data: address or null. */
export function picture(spec, load, fallback) {
  const box = el('span', { class: 'pic' });
  const show = (source, tint, round) => {
    if (source && typeof source === 'object') source = document.documentElement.dataset.theme === 'light' ? source.light : source.dark;
    if (typeof source !== 'string' || !source) return fail();
    if (tint) box.style.color = tint;
    const name = source.replace(/-16$/, '');
    if (source.endsWith('-16') && shapes[name]) return box.append(drawing(name));
    const number = /^number-(\d\d)-16$/.exec(source);
    if (number) return box.append(el('span', { class: 'number', textContent: String(Number(number[1])) }));
    // An emoji or a letter.
    if ([...source].length <= 4 && !/[./\\]/.test(source)) return box.append(el('span', { class: 'glyph', textContent: source }));
    const waiting = typeof fallback === 'string' && shapes[fallback.replace(/-16$/, '')];
    if (waiting) box.append(drawing(fallback.replace(/-16$/, '')));
    load(source).then((data) => {
      box.replaceChildren();
      if (!data) return fail();
      const image = el('img', { src: data, alt: '', draggable: false, onerror: () => { image.remove(); fail(); } });
      if (round === 'circle') image.style.borderRadius = '50%';
      if (round === 'roundedRectangle') image.style.borderRadius = '22%';
      box.append(image);
    });
  };
  let failed = false;
  const fail = () => {
    if (failed) return;
    failed = true;
    if (fallback) show(fallback);
  };
  if (!spec) fail();
  else if (typeof spec === 'string') show(spec);
  else if (spec.fileIcon) { fallback ??= 'blank-document-16'; show(`fileicon:${spec.fileIcon}`); }
  else if (spec.source !== undefined) { fallback = spec.fallback ?? fallback; show(spec.source, colour(spec.tintColor), spec.mask); }
  else show(spec);
  return box;
}

export const shortDate = (value) => {
  const date = new Date(value), seconds = (Date.now() - date) / 1000;
  if (Number.isNaN(date.getTime())) return '';
  const ago = Math.abs(seconds);
  const [amount, unit] = ago < 60 ? [0, 's'] : ago < 3600 ? [ago / 60, 'm'] : ago < 86400 ? [ago / 3600, 'h'] : ago < 86400 * 7 ? [ago / 86400, 'd'] : ago < 86400 * 365 ? [ago / 86400 / 7, 'w'] : [ago / 86400 / 365, 'y'];
  if (unit === 's') return 'now';
  return seconds < 0 ? `in ${Math.floor(amount)}${unit}` : `${Math.floor(amount)}${unit}`;
};
