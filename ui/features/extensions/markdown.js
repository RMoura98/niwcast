// The part of Markdown that extensions use, drawn as elements. HTML in it is shown as text.
import { el } from './dom.js';

const INLINE = /(`+)([\s\S]+?)\1|!\[([^\]]*)\]\(\s*<?([^\s)>]+)>?[^)]*\)|\[([^\]]+)\]\(\s*<?([^\s)>]+)>?[^)]*\)|\*\*([\s\S]+?)\*\*|__([\s\S]+?)__|~~([\s\S]+?)~~|\*([^\s*][\s\S]*?)\*|(?<![\w])_([^\s_][\s\S]*?)_(?!\w)|<?(https?:\/\/[^\s<>)]+)>?|\\([\\`*_{}[\]()#+.!~>|-])/;

function inline(text, tools) {
  const out = [];
  for (let guard = 0; text && guard < 2000; guard++) {
    const m = INLINE.exec(text);
    if (!m) break;
    if (m.index) out.push(text.slice(0, m.index));
    const link = (url, children) => el('a', { href: '#', title: url, onclick: (e) => { e.preventDefault(); tools.link(url); } }, children);
    if (m[1]) out.push(el('code', { textContent: m[2].trim() }));
    else if (m[4]) out.push(tools.image(m[4], m[3]));
    else if (m[6]) out.push(link(m[6], inline(m[5], tools)));
    else if (m[7] ?? m[8]) out.push(el('strong', {}, inline(m[7] ?? m[8], tools)));
    else if (m[9]) out.push(el('s', {}, inline(m[9], tools)));
    else if (m[10] ?? m[11]) out.push(el('em', {}, inline(m[10] ?? m[11], tools)));
    else if (m[12]) out.push(link(m[12], [m[12]]));
    else out.push(m[13]);
    text = text.slice(m.index + m[0].length);
  }
  if (text) out.push(text);
  return out;
}

const ITEM = /^(\s*)([-*+]|\d{1,9}[.)])\s+(.*)$/;
const RULE = /^ {0,3}([-*_])(\s*\1){2,}\s*$/;
const cells = (line) => line.trim().replace(/^\||\|$/g, '').split(/(?<!\\)\|/).map((c) => c.trim());

/** `tools` has `link(url)` and `image(source, alt)`. */
export function markdown(text, tools, depth = 0) {
  const lines = String(text ?? '').slice(0, 400_000).replace(/\r\n?/g, '\n').replace(/<!--[\s\S]*?-->/g, '').split('\n');
  const out = document.createDocumentFragment();
  let i = 0;
  while (i < lines.length) {
    const line = lines[i];
    const fence = /^ {0,3}(```+|~~~+)/.exec(line);
    if (fence) {
      const body = [];
      for (i++; i < lines.length && !lines[i].trim().startsWith(fence[1]); i++) body.push(lines[i]);
      i++;
      out.append(el('pre', {}, el('code', { textContent: body.join('\n') })));
    } else if (!line.trim()) i++;
    else if (/^ {0,3}#{1,6}\s/.test(line)) {
      const [, marks, title] = /^ {0,3}(#{1,6})\s+(.*?)\s*#*$/.exec(line) ?? [, '#', line];
      out.append(el(`h${Math.min(marks.length + 2, 6)}`, { class: `h${marks.length}` }, inline(title, tools)));
      i++;
    } else if (RULE.test(line)) { out.append(el('hr')); i++; }
    else if (/^ {0,3}>/.test(line) && depth < 8) {
      const body = [];
      for (; i < lines.length && /^ {0,3}>/.test(lines[i]); i++) body.push(lines[i].replace(/^ {0,3}> ?/, ''));
      out.append(el('blockquote', {}, markdown(body.join('\n'), tools, depth + 1)));
    } else if (ITEM.test(line)) {
      const [, indent, mark] = ITEM.exec(line);
      const list = el(/\d/.test(mark) ? 'ol' : 'ul', /\d/.test(mark) ? { start: parseInt(mark, 10) } : {});
      while (i < lines.length) {
        const item = ITEM.exec(lines[i]);
        if (!item || item[1].length > indent.length + 1) break;
        const body = [];
        for (i++; i < lines.length; i++) {
          const next = ITEM.exec(lines[i]);
          if (next ? next[1].length <= indent.length + 1 : !/^\s{2,}\S/.test(lines[i])) break;
          body.push(lines[i].slice(Math.min(/^\s*/.exec(lines[i])[0].length, indent.length + 2)));
        }
        const task = /^\[([ xX])\]\s+(.*)$/.exec(item[3]);
        list.append(el('li', { class: task ? 'task' : undefined }, task ? (task[1] === ' ' ? '☐ ' : '☑ ') : null, inline(task ? task[2] : item[3], tools),
          body.length && depth < 8 ? markdown(body.join('\n'), tools, depth + 1) : null));
        if (i < lines.length && !lines[i].trim() && ITEM.test(lines[i + 1] ?? '')) i++;
      }
      out.append(list);
    } else if (line.includes('|') && /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/.test(lines[i + 1] ?? '')) {
      const table = el('table', {}, el('tr', {}, cells(line).map((c) => el('th', {}, inline(c, tools)))));
      for (i += 2; i < lines.length && lines[i].includes('|'); i++) table.append(el('tr', {}, cells(lines[i]).map((c) => el('td', {}, inline(c, tools)))));
      out.append(table);
    } else {
      const body = [];
      do body.push(lines[i++].trim()); while (i < lines.length && lines[i].trim() && !/^ {0,3}(#{1,6}\s|>|```|~~~)/.test(lines[i]) && !ITEM.test(lines[i]) && !RULE.test(lines[i]));
      out.append(el('p', {}, inline(body.join('\n'), tools)));
    }
  }
  return out;
}
