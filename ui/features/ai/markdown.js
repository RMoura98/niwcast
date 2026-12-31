// Draws a model's Markdown as elements. The text is untrusted: it only ever becomes text nodes, and only web links work.
import { el } from './dom.js';
import { highlight } from './highlight.js';
import { math } from './math.js';

// Prices are not formulas: a `$` opens one only next to its text, and closes one only before something that isn't a digit.
const INLINE = /(`+)([\s\S]*?[^`])\1(?!`)|\[((?:[^[\]\\]|\\.|\[[^\]]*\])+)\]\((<[^>\n]+>|[^\s()]*(?:\([^\s()]*\)[^\s()]*)*)(?:\s+["'(][^\n]*?["')])?\)|(https?:\/\/[^\s<>"'`]+)|(\*\*|__)(?=\S)([\s\S]*?\S)\6|(~~)(?=\S)([\s\S]*?\S)~~|(\*|_)(?=[^\s*_])([\s\S]*?[^\s*_])\10(?![\p{L}\p{N}])|\\([\\`*_{}#+\-.!|~<>$]|[[\]()](?![\s\S]*\\[\])]))|(\$\$[^$]+\$\$|\\\([\s\S]+?\\\)|\\\[[\s\S]+?\\\]|\$(?=[^\s$])(?:[^$\n\\]|\\.)*?(?<!\s)\$(?!\d))|<br\s*\/?>/gu;

const isWeb = (url) => /^https?:\/\/[^\s/]/i.test(url);
const wordBefore = (text, at) => at > 0 && /[\p{L}\p{N}_]/u.test(text[at - 1]);

export function inline(text, open, depth = 0) {
  const out = [];
  let last = 0;
  const push = (from, to) => { if (to > from) out.push(text.slice(from, to)); };
  const link = (url, ...inside) => el('a', { href: url, title: url, onclick: (e) => { e.preventDefault(); open(url); } }, ...inside);
  if (depth > 6) return [text];
  for (const m of text.matchAll(INLINE)) {
    if (m.index < last) continue;
    // snake_case is not emphasis.
    if ((m[6] === '__' || m[10] === '_') && wordBefore(text, m.index)) continue;
    push(last, m.index);
    last = m.index + m[0].length;
    if (m[1]) out.push(el('code', {}, m[2].replace(/^ (.*[^ ].*) $/s, '$1')));
    else if (m[3]) {
      const url = m[4].replace(/^<|>$/g, '');
      out.push(...(isWeb(url) ? [link(url, ...inline(m[3], open, depth + 1))] : inline(m[3], open, depth + 1)));
    } else if (m[5]) {
      // What ends a sentence isn't part of its address.
      let url = m[5].replace(/[.,;:!?*_~]+$/, '');
      while (url.endsWith(')') && url.split(')').length > url.split('(').length) url = url.slice(0, -1);
      last = m.index + url.length;
      out.push(link(url, url));
    } else if (m[6]) out.push(el('strong', {}, ...inline(m[7], open, depth + 1)));
    else if (m[8]) out.push(el('del', {}, ...inline(m[9], open, depth + 1)));
    else if (m[10]) out.push(el('em', {}, ...inline(m[11], open, depth + 1)));
    else if (m[12]) out.push(m[12]);
    else if (m[13]) { const cut = m[13].startsWith('$') && m[13][1] !== '$' ? 1 : 2; out.push(math(m[13].slice(cut, -cut), false, m[13])); }
    else out.push(el('br'));
  }
  push(last, text.length);
  return out;
}

const ITEM = /^(\s*)(?:([-*+])|(\d{1,9})[.)])\s+(.*)$/;
const FENCE = /^(\s*)(`{3,}|~{3,})\s*([^`]*)$/;
const cells = (line) => line.trim().replace(/^\||\|$/g, '').split(/(?<!\\)\|/).map((c) => c.trim().replace(/\\\|/g, '|'));
const isRule = (line) => /^\s{0,3}([-*_])(\s*\1){2,}\s*$/.test(line);
const isDivider = (line) => line.includes('-') && /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/.test(line);

/** `copy` puts a code block on the clipboard, `open` follows a link. */
export function render(text, { open, copy }, depth = 0) {
  const lines = text.replace(/\r\n?/g, '\n').split('\n');
  const out = [];
  const nested = (inside) => (depth > 8 ? [el('p', {}, inside)] : render(inside, { open, copy }, depth + 1));
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    if (!line.trim()) { i++; continue; }
    const fence = FENCE.exec(line);
    if (fence) {
      const body = [];
      const end = new RegExp(`^\\s*${fence[2][0]}{${fence[2].length},}\\s*$`);
      for (i++; i < lines.length && !end.test(lines[i]); i++) body.push(lines[i].startsWith(fence[1]) ? lines[i].slice(fence[1].length) : lines[i]);
      i++;
      const code = body.join('\n');
      const language = fence[3].trim().split(/\s/)[0];
      out.push(el('div', { className: 'code' },
        el('div', { className: 'code-top' }, el('span', {}, language || 'text'), el('button', { type: 'button', onclick: () => copy(code) }, tr('Copy'))),
        el('pre', { tabIndex: 0 }, el('code', {}, highlight(code, language).map(([kind, t]) => (kind ? el('span', { className: `c-${kind}` }, t) : t))))));
      continue;
    }
    const formula = /^\s*(\$\$|\\\[)(.*)$/.exec(line);
    if (formula) {
      // A display formula may run over lines. While it still arrives, a mark holds its place.
      const end = formula[1] === '$$' ? '$$' : '\\]';
      const rest = [formula[2], ...lines.slice(i + 1)];
      const last = rest.findIndex((l) => l.trimEnd().endsWith(end));
      const text = last < 0 ? '' : [...rest.slice(0, last), rest[last].trimEnd().slice(0, -2)].join('\n');
      if (last >= 0 && !text.includes(end)) { out.push(math(text, true, `${formula[1]}${text}${end}`)); i += last + 1; continue; }
      if (last < 0 && !rest.join('\n').includes(end)) { out.push(el('div', { className: 'math block' }, '…')); break; }
    }
    const heading = /^\s{0,3}(#{1,6})\s+(.*?)\s*#*$/.exec(line);
    if (heading) { out.push(el(`h${Math.min(6, heading[1].length + 2)}`, { className: `h${heading[1].length}` }, ...inline(heading[2], open))); i++; continue; }
    if (isRule(line)) { out.push(el('hr')); i++; continue; }
    if (/^\s{0,3}>/.test(line)) {
      const body = [];
      for (; i < lines.length && lines[i].trim() && (/^\s{0,3}>/.test(lines[i]) || body.length); i++) body.push(lines[i].replace(/^\s{0,3}>\s?/, ''));
      out.push(el('blockquote', {}, ...nested(body.join('\n'))));
      continue;
    }
    if (line.includes('|') && i + 1 < lines.length && isDivider(lines[i + 1]) && cells(line).length === cells(lines[i + 1]).length) {
      const align = cells(lines[i + 1]).map((c) => (c.endsWith(':') ? (c.startsWith(':') ? 'center' : 'right') : 'left'));
      const row = (l, tag) => {
        const c = cells(l);
        return el('tr', {}, ...align.map((a, n) => { const cell = el(tag, {}, ...inline(c[n] ?? '', open)); cell.style.textAlign = a; return cell; }));
      };
      const head = el('thead', {}, row(line, 'th'));
      const body = el('tbody');
      for (i += 2; i < lines.length && lines[i].includes('|') && lines[i].trim(); i++) body.append(row(lines[i], 'td'));
      out.push(el('div', { className: 'table', tabIndex: 0 }, el('table', {}, head, body)));
      continue;
    }
    const first = ITEM.exec(line);
    if (first) {
      const list = el(first[2] ? 'ul' : 'ol');
      if (first[3]) list.start = Number(first[3]);
      const base = first[1].length;
      while (i < lines.length) {
        const m = ITEM.exec(lines[i]);
        if (!m || m[1].length > base + 1 || Boolean(m[2]) !== Boolean(first[2])) break;
        const body = [m[4]];
        const inner = lines[i].length - m[4].length;
        for (i++; i < lines.length; i++) {
          const next = lines[i];
          const indent = next.length - next.trimStart().length;
          if (!next.trim()) {
            const after = lines.slice(i + 1).find((l) => l.trim());
            if (!after || after.length - after.trimStart().length <= base) break;
            body.push('');
          } else if (indent > base) body.push(next.slice(Math.min(indent, inner)));
          else break;
        }
        const task = /^\[([ xX])\]\s+/.exec(body[0]);
        if (task) body[0] = body[0].slice(task[0].length);
        const inside = nested(body.join('\n'));
        // One plain line needs no paragraph around it.
        if (inside[0]?.tagName === 'P') inside.splice(0, 1, ...inside[0].childNodes);
        list.append(el('li', { className: task ? 'task' : '' }, task && el('span', { className: 'box' }, task[1] === ' ' ? '☐ ' : '☑ '), ...inside));
        while (i < lines.length && !lines[i].trim() && ITEM.test(lines[i + 1] ?? '')) i++;
      }
      out.push(list);
      continue;
    }
    const body = [];
    for (; i < lines.length && lines[i].trim(); i++) {
      if (body.length && (FENCE.test(lines[i]) || /^\s{0,3}(#{1,6}\s|>)/.test(lines[i]) || ITEM.test(lines[i]) || /^\s*(\$\$|\\\[)/.test(lines[i]) || isRule(lines[i]))) break;
      body.push(lines[i].trimStart());
    }
    out.push(el('p', {}, ...inline(body.join('\n').replace(/ {2,}\n/g, '\n'), open)));
  }
  return out;
}
