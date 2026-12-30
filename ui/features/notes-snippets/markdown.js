// Notes' Markdown: lines with ranges, and the spans inside one line. Offsets are UTF-16, as in JavaScript strings.
// Ported from Tinycast (AGPL-3.0): Notes/Model/NoteMarkdown.swift, NoteMarkdownParser.swift, NoteInlineScanner.swift
// and NoteRevealPolicy.swift. Lines end where the editor ends them: at \n, \r\n or \r.

const MAX_LEVEL = 6;
export const isBlank = (c) => c === ' ' || c === '\t';
export const isDigit = (c) => c >= '0' && c <= '9';
export const isWord = (c) => c !== undefined && /[\p{Alphabetic}\p{N}]/u.test(c);
export const isSpace = (c) => /\p{White_Space}/u.test(c);
const isPunctuation = (c) => /[!-/:-@[-`{-~]/.test(c);

export const isList = (line) => line.kind === 'bullet' || line.kind === 'ordered' || line.kind === 'task';
export const isFenced = (line) => line.kind === 'fenceOpen' || line.kind === 'fenceClose' || line.kind === 'code';

/**
 * A line is { kind, from, end, to, content, box, level } plus `depth`, `number`, `checked` or `language`.
 * `to` includes the line break and `end` doesn't. The marker (indentation, syntax and one space) is from..content when
 * `marked`. `box` is where a task's `[ ]` starts.
 */
export function parse(text) {
  const lines = [], indents = [], fences = [];
  let fence = null, at = 0;
  while (at < text.length) {
    let end = at;
    while (end < text.length && text[end] !== '\n' && text[end] !== '\r') end++;
    const to = end === text.length ? end : end + (text[end] === '\r' && text[end + 1] === '\n' ? 2 : 1);
    const source = text.slice(at, end);
    let line, indent = 0;
    if (fence) {
      const close = /^([ \t]*)(`+|~+)[ \t]*$/.exec(source);
      if (close && columns(close[1]) <= 3 && close[2][0] === fence.mark && close[2].length >= fence.length) {
        line = { kind: 'fenceClose', marked: true, content: end };
        fences.push([fence.index, lines.length]);
        fence = null;
      } else line = { kind: 'code', marked: false, content: at };
    } else {
      const open = /^([ \t]*)(`{3,}|~{3,})(.*)$/s.exec(source);
      if (open && columns(open[1]) <= 3 && !(open[2][0] === '`' && open[3].includes('`'))) {
        fence = { mark: open[2][0], length: open[2].length, index: lines.length };
        line = { kind: 'fenceOpen', marked: true, content: end, language: /^[ \t]*([^ \t]*)/.exec(open[3])[1] || null };
      } else {
        line = block(source, at, end);
        indent = columns(/^[ \t]*/.exec(source)[0]);
      }
    }
    lines.push({ level: 0, box: null, ...line, from: at, end, to });
    indents.push(indent);
    at = to;
  }
  if (fence) fences.push([fence.index, lines.length - 1]);
  // A caret after the last line break has to be on a line.
  const last = lines[lines.length - 1];
  if (!last || last.end < last.to) {
    lines.push({ kind: 'blank', marked: false, level: 0, box: null, from: at, content: at, end: at, to: at });
    indents.push(0);
  }
  tables(lines, text);
  levels(lines, indents);
  return { text, lines, fences };
}

const columns = (space) => [...space].reduce((n, c) => n + (c === '\t' ? 4 : 1), 0);

function block(source, at, end) {
  const plain = (kind) => ({ kind, marked: false, content: at });
  const marked = (kind, length, more) => ({ kind, marked: true, content: at + length, ...more });
  if (/^[ \t]*$/.test(source)) return plain('blank');
  if (columns(/^[ \t]*/.exec(source)[0]) <= 3) {
    if (/^[ \t]*([-*_])([ \t]*\1){2,}[ \t]*$/.test(source)) return { kind: 'rule', marked: true, content: end };
    const heading = /^[ \t]*(#{1,6})(?:[ \t]|$)/.exec(source);
    if (heading) return marked('heading', heading[0].length, { depth: heading[1].length });
    const quote = /^[ \t]*((?:> ?)+)/.exec(source);
    if (quote) return marked('quote', quote[0].length, { depth: quote[1].split('>').length - 1 });
  }
  const task = /^([ \t]*[-*+][ \t])\[([ xX])\](?:[ \t]|$)/.exec(source);
  if (task) return marked('task', task[0].length, { checked: task[2] !== ' ', box: at + task[1].length });
  const bullet = /^[ \t]*[-*+][ \t]/.exec(source);
  if (bullet) return marked('bullet', bullet[0].length);
  const ordered = /^[ \t]*(\d{1,9})[.)][ \t]/.exec(source);
  if (ordered) return marked('ordered', ordered[0].length, { number: Number(ordered[1]) });
  return plain('paragraph');
}

/** A header row, a row of dashes with as many cells, then every following row with a pipe. They stay literal. */
function tables(lines, text) {
  const cells = (line) => {
    if (line?.kind !== 'paragraph') return null;
    const row = text.slice(line.from, line.end).replace(/^[ \t]+|[ \t]+$/g, '');
    const found = [];
    let start = 0;
    for (let i = 0; i < row.length; i++) {
      if (row[i] === '\\') i++;
      else if (row[i] === '|') { found.push(row.slice(start, i)); start = i + 1; }
    }
    if (!found.length) return null;
    found.push(row.slice(start));
    if (row[0] === '|') found.shift();
    if (row.endsWith('|') && row.length > 1) found.pop();
    return found;
  };
  for (let i = 0; i + 1 < lines.length; i++) {
    const header = cells(lines[i]);
    const dashes = header && cells(lines[i + 1]);
    if (!dashes || dashes.length !== header.length || !dashes.every((c) => /^[ \t]*:?-+:?[ \t]*$/.test(c))) continue;
    let end = i + 2;
    while (cells(lines[end])) end++;
    for (let row = i; row < end; row++) lines[row].kind = 'table';
    i = end - 1;
  }
}

/** List depth from a stack of indents, so two spaces, four spaces and tabs all nest. */
function levels(lines, indents) {
  let stack = [];
  lines.forEach((line, i) => {
    if (line.kind === 'blank') return;
    if (!isList(line)) { stack = []; return; }
    while (stack.length && stack[stack.length - 1] > indents[i]) stack.pop();
    if (!stack.length || stack[stack.length - 1] < indents[i]) stack.push(indents[i]);
    line.level = Math.min(stack.length - 1, MAX_LEVEL);
  });
}

export function lineAt(markdown, position) {
  const { lines } = markdown;
  if (position < 0 || position > lines[lines.length - 1].to) return null;
  let low = 0, high = lines.length - 1;
  while (low < high) {
    const middle = (low + high + 1) >> 1;
    if (lines[middle].from <= position) low = middle; else high = middle - 1;
  }
  return low;
}

/** The lines a selection touches, as [first, last]. A selection that ends at a line's start doesn't reach that line. */
export function linesIn(markdown, from, to) {
  const first = lineAt(markdown, from);
  if (first === null) return null;
  return [first, to > from ? Math.max(first, lineAt(markdown, to - 1) ?? first) : first];
}

// Spans

const INLINE_KINDS = new Set(['paragraph', 'heading', 'quote', 'bullet', 'ordered', 'task']);

/** Spans as { kind, from, to, inner: [from, to], marks: [[from, to]], url? }, outer ones before inner ones. */
export function inlines(markdown, line) {
  const { text } = markdown;
  if (!INLINE_KINDS.has(line.kind) || !/[*_~`[\\:]/.test(text.slice(line.content, line.end))) return [];
  return scan(text, line.content, line.end, false).sort((a, b) => a.from - b.from || b.to - a.to);
}

function scan(text, start, end, inLabel) {
  const found = [], blocked = new Set();
  const block = (from, to) => { for (let i = from; i < to; i++) blocked.add(i); };
  let i = start;
  while (i < end) {
    const c = text[i];
    let link, url;
    if (c === '\\' && i + 1 < end && isPunctuation(text[i + 1])) {
      block(i, i + 2);
      i += 2;
    } else if (c === '`') {
      const open = run(text, i, end);
      const close = closingTicks(text, open, end, open - i);
      const to = close === null ? open : close + open - i;
      if (close !== null) found.push({ kind: 'code', from: i, to, inner: [open, close], marks: [[i, open], [close, to]] });
      block(i, to);
      i = to;
    } else if (c === '[' && !inLabel && (link = linkAt(text, i, end))) {
      if (i > start && text[i - 1] === '!') block(i - 1, link.to);
      else {
        found.push({ kind: 'link', from: i, to: link.to, inner: [i + 1, link.label], marks: [[i, i + 1], [link.label, link.to]], url: link.url });
        found.push(...scan(text, i + 1, link.label, true));
        block(i, link.to);
      }
      i = link.to;
    } else if (!inLabel && (url = bareUrl(text, i, start, end))) {
      found.push({ kind: 'autolink', from: i, to: url, inner: [i, url], marks: [], url: text.slice(i, url) });
      block(i, url);
      i = url;
    } else i++;
  }
  return [...found, ...emphasis(text, start, end, blocked)];
}

function run(text, from, end) {
  let i = from;
  while (i < end && text[i] === text[from]) i++;
  return i;
}

function closingTicks(text, from, end, length) {
  for (let i = from; i < end;) {
    if (text[i] !== '`') { i++; continue; }
    const to = run(text, i, end);
    if (to - i === length) return i;
    i = to;
  }
  return null;
}

function linkAt(text, open, end) {
  let depth = 0, label = null;
  for (let i = open; i < end && label === null; i++) {
    if (text[i] === '\\') i++;
    else if (text[i] === '[') depth++;
    else if (text[i] === ']' && --depth === 0) label = i;
  }
  if (label === null || label + 1 >= end || text[label + 1] !== '(') return null;
  let parentheses = 0;
  for (let i = label + 2; i < end; i++) {
    if (isSpace(text[i])) return null;
    if (text[i] === '\\') i++;
    else if (text[i] === '(') parentheses++;
    else if (text[i] === ')' && parentheses-- === 0) return { label, to: i + 1, url: text.slice(label + 2, i) };
  }
  return null;
}

/** The end of a web address that states its scheme, without the punctuation that follows it. */
function bareUrl(text, at, start, end) {
  if (!/^h/i.test(text[at]) || (at > start && isWord(text[at - 1]))) return null;
  const scheme = /^https?:\/\//i.exec(text.slice(at, Math.min(end, at + 8)));
  if (!scheme) return null;
  const first = at + scheme[0].length;
  let to = first;
  while (to < end && !isSpace(text[to])) to++;
  while (to > first) {
    const url = text.slice(at, to);
    if (/[.,;:!?*_~]$/.test(url) || (url.endsWith(')') && url.split(')').length > url.split('(').length)) to--;
    else break;
  }
  return to > first ? to : null;
}

/** Runs of delimiters pair with the nearest open run of the same character, as in CommonMark. */
function emphasis(text, start, end, blocked) {
  const found = [];
  const open = [];
  for (let i = start; i < end;) {
    const mark = text[i];
    if (blocked.has(i) || !'*_~'.includes(mark)) { i++; continue; }
    let to = i + 1;
    while (to < end && text[to] === mark && !blocked.has(to)) to++;
    const from = i;
    i = to;
    if (mark === '~' && to - from !== 2) continue;
    const before = from > start ? text[from - 1] : null, after = to < end ? text[to] : null;
    let canOpen = after !== null && !isSpace(after), canClose = before !== null && !isSpace(before);
    if (mark === '_') {
      canOpen = canOpen && !(before !== null && isWord(before));
      canClose = canClose && !(after !== null && isWord(after));
    }
    const current = { mark, from, to };
    if (to - from > 3 && canOpen !== canClose) {
      if (canOpen) current.from = to - 3; else current.to = from + 3;
    }
    while (canClose && current.to > current.from) {
      const at = open.findLastIndex((o) => o.mark === mark);
      if (at < 0) break;
      const opener = open[at];
      const use = mark === '~' ? 2 : Math.min(opener.to - opener.from, current.to - current.from, 3);
      const left = [opener.to - use, opener.to], right = [current.from, current.from + use];
      const kind = mark === '~' ? 'strikethrough' : ['emphasis', 'strong', 'strongEmphasis'][use - 1];
      found.push({ kind, from: left[0], to: right[1], inner: [left[1], right[0]], marks: [left, right] });
      opener.to -= use;
      current.from += use;
      open.length = at + (opener.to > opener.from ? 1 : 0);
    }
    if (canOpen && current.to > current.from) open.push(current);
  }
  return found;
}

// Which lines show their raw Markdown

/** The lines under the selection, plus both fences of a code block it touches. */
export function revealed(markdown, from, to, focused) {
  const touched = focused && linesIn(markdown, from, to);
  if (!touched) return new Set();
  const shown = new Set();
  for (let i = touched[0]; i <= touched[1]; i++) shown.add(i);
  for (const [first, last] of markdown.fences) {
    if (first <= touched[1] && last >= touched[0]) shown.add(first).add(last);
  }
  return shown;
}

/** Bullets keep their dot under the caret, so their marker stays hidden on a revealed line too. */
export const hidesMarker = (line, isRevealed) => line.marked && (!isRevealed || line.kind === 'bullet');

/** Where the caret rests: never inside syntax that its line hides, since every spot there looks the same. */
export function restingCaret(markdown, proposed, previous, stepping, shown) {
  const index = lineAt(markdown, proposed);
  if (index === null) return proposed;
  const line = markdown.lines[index], isRevealed = shown.has(index);
  if (hidesMarker(line, isRevealed) && proposed >= line.from && proposed < line.content) {
    // Only a step left from the start of the text crosses to the line above.
    return stepping && previous === line.content && index > 0 ? markdown.lines[index - 1].end : line.content;
  }
  if (isRevealed) return proposed;
  for (const span of inlines(markdown, line)) {
    for (const [from, to] of span.marks) {
      if (from < proposed && proposed < to) return from < span.inner[0] ? to : from;
    }
  }
  return proposed;
}
