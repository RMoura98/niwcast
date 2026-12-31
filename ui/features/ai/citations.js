// Puts the number of each source after the sentence that names it, as a paper does.
// Ported from Tinycast (AGPL-3.0): Features/AI/Chat/Model/ChatCitations.swift
import { el } from './dom.js';

const key = (url) => url.toLowerCase().replace(/\/+$/, '');

/** Where the sentence that holds `from` ends: after its full stop, or at the end of the line or text. */
export function sentenceEnd(text, from) {
  for (let i = from; i < text.length; i++) {
    if (text[i] === '\n') return i;
    if ('.!?'.includes(text[i]) && (i + 1 === text.length || /\s/.test(text[i + 1]))) return i + 1;
  }
  return text.length;
}

/** `parts` are drawn replies, `sources` are in the order they are numbered. */
export function cite(parts, sources, open) {
  const numbers = new Map(sources.map((s, i) => [key(s.url), i + 1]));
  for (const part of parts) {
    const blocks = new Set([...part.querySelectorAll('a')].map((a) => a.closest('p, li, td, th, h3, h4, h5, h6')).filter(Boolean));
    blocks.forEach((block) => inBlock(block, numbers, open));
  }
}
function inBlock(block, numbers, open) {
  // A nested list is a block of its own, and code and formulas are no sentences.
  const own = (n) => n.parentElement.closest('p, li, td, th, h3, h4, h5, h6') === block;
  const walk = document.createTreeWalker(block, NodeFilter.SHOW_TEXT), nodes = [];
  let text = '';
  for (let n = walk.nextNode(); n; n = walk.nextNode()) if (own(n)) { nodes.push({ n, from: text.length }); text += n.data; }
  const marks = new Map();
  for (const a of block.querySelectorAll('a')) {
    const number = numbers.get(key(a.href)) ?? numbers.get(key(a.title));
    const inside = nodes.filter(({ n }) => a.contains(n)).at(-1);
    if (!number || !inside) continue;
    const at = sentenceEnd(text, inside.from + inside.n.data.length);
    if (!marks.has(at)) marks.set(at, new Map());
    marks.get(at).set(number, a.title);
  }
  // From the end, so that earlier places stay where they are.
  for (const [at, found] of [...marks].sort((a, b) => b[0] - a[0])) {
    const { n, from } = nodes.findLast((x) => x.from < at);
    const sup = el('sup', { className: 'cited' }, ...[...found].sort((a, b) => a[0] - b[0]).map(([number, url]) => el('a', { href: url, title: url, aria: { label: tr`Source ${number}` }, onclick: (e) => { e.preventDefault(); open(url); } }, number)));
    const link = n.parentElement.closest('a, code');
    if (at - from < n.data.length) n.splitText(at - from);
    (link ?? n).after(sup);
  }
}
