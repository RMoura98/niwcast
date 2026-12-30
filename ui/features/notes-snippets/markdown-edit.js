// Markdown-aware edits as plain replacements, so every key can be tested without an editor.
// Ported from Tinycast (AGPL-3.0): Notes/Model/NoteMarkdownEditing.swift.
import { inlines, isBlank, isDigit, isFenced, isList, isSpace, isWord, lineAt, linesIn, parse } from './markdown.js';

const MAX_LEVEL = 6;
const INDENT = '    ';
const DELIMITERS = { bold: '**', italic: '_', strikethrough: '~~', code: '`' };
const STYLES = {
  bold: ['strong', 'strongEmphasis'], italic: ['emphasis', 'strongEmphasis'], strikethrough: ['strikethrough'], code: ['code'],
};

/**
 * What an action replaces, as { from, to, insert, select: [from, to] }, or null for "not mine": then the key does what
 * it usually does. `select` counts in the text after the replacement.
 * Actions: newline, deleteBackward, indent, outdent, inline (bold, italic, strikethrough, code), link, heading (0 to 6),
 * list (bullet, ordered, task), codeBlock, quote, task (line index), typedSpace, pasteUrl (address).
 */
export function plan(action, value, markdown, from, to) {
  return new Edits(markdown)[action](from, to, value) ?? null;
}

/** What the selection already carries. Whatever is on, the same action takes off. */
export function formatting(markdown, from, to) {
  return new Edits(markdown).formatting(from, to);
}

const replace = (from, to, insert, a, b = a) => ({ from, to, insert, select: [a, b] });

class Edits {
  constructor(markdown) {
    this.markdown = markdown;
    this.text = markdown.text;
    this.lines = markdown.lines;
  }

  // Lists and quotes

  newline(from, to) {
    if (from !== to) return null;
    const line = this.lines[lineAt(this.markdown, from)];
    if (!line?.marked || from < line.content) return null;
    const empty = !this.text.slice(line.content, line.end).trim();
    if (isList(line)) {
      if (empty) {
        return line.level ? this.outdent(from, from) : this.renumbered(replace(line.from, line.content, '', line.from));
      }
      const next = '\n' + this.text.slice(line.from, this.indentEnd(line)) + this.nextMarker(line);
      return this.renumbered(replace(from, from, next, from + next.length));
    }
    if (line.kind !== 'quote') return null;
    if (empty) return replace(line.from, line.content, '', line.from);
    const next = '\n' + this.text.slice(line.from, line.content);
    return replace(from, from, next, from + next.length);
  }

  deleteBackward(from, to) {
    if (from !== to) return null;
    const line = this.lines[lineAt(this.markdown, from)];
    if (!line?.marked || from !== line.content || from <= line.from) return null;
    if (isList(line)) {
      return line.level ? this.outdent(from, from) : this.renumbered(replace(line.from, line.content, '', line.from));
    }
    return line.kind === 'quote' ? replace(line.from, line.content, '', line.from) : null;
  }

  indent(from, to) {
    const lines = this.touched(from, to);
    if (!lines.length || !lines.every((l) => isList(l) && l.level < MAX_LEVEL)) return null;
    let above = this.lines.indexOf(lines[0]) - 1;
    while (above >= 0 && this.lines[above].kind === 'blank') above--;
    const parent = this.lines[above];
    if (!parent || !isList(parent) || lines[0].level > parent.level) return null;
    return this.renumbered(this.join(lines.map((l) => [l.from, l.from, INDENT]), from, to));
  }

  outdent(from, to) {
    const lines = this.touched(from, to);
    if (!lines.length || !lines.every(isList)) return null;
    const edits = lines.map((l) => [l.from, l.from + /^(\t| {0,4})/.exec(this.text.slice(l.from, this.indentEnd(l)))[0].length, '']);
    return this.renumbered(this.join(edits, from, to));
  }

  list(from, to, style) {
    const lines = this.touched(from, to);
    const marker = (bullet) => ({ bullet: `${bullet} `, ordered: '1. ', task: `${bullet} [ ] ` })[style];
    const edits = [];
    for (const line of lines) {
      const start = this.indentEnd(line);
      if (line.kind === 'paragraph' || (line.kind === 'blank' && lines.length === 1)) edits.push([start, start, marker('-')]);
      else if (isList(line)) {
        const bullet = line.kind === 'ordered' ? '-' : this.text[start];
        edits.push([start, line.content, line.kind === style ? '' : marker(bullet)]);
      }
    }
    return this.renumbered(this.join(edits, from, to));
  }

  task(from, to, index) {
    const line = this.lines[index];
    return line?.kind === 'task' ? replace(line.box + 1, line.box + 2, line.checked ? ' ' : 'x', from, to) : null;
  }

  /** `[] ` at the start of a paragraph becomes a task. */
  typedSpace(from, to) {
    const line = this.lines[lineAt(this.markdown, from)];
    if (from !== to || line?.kind !== 'paragraph') return null;
    const start = this.indentEnd(line);
    if (!['[]', '[ ]'].includes(this.text.slice(start, from))) return null;
    return replace(start, from, '- [ ] ', start + 6);
  }

  // Headings, styles and links

  heading(from, to, level) {
    const marker = (n) => (n ? '#'.repeat(n) + ' ' : '');
    const edits = [];
    for (const line of this.touched(from, to)) {
      if (line.kind === 'heading') edits.push([line.from, line.content, marker(line.depth === level ? 0 : level)]);
      else if (line.kind === 'paragraph' && level) edits.push([line.from, this.indentEnd(line), marker(level)]);
    }
    return this.join(edits, from, to);
  }

  inline(from, to, style) {
    const place = this.styled(from, to);
    if (!place) return null;
    const { line, end } = place;
    const span = this.removable(style, from, end, line);
    if (from === end) {
      if (span) return this.unwrap(span, style, from, from);
      let a = from, b = from;
      while (a > line.content && isWord(this.text[a - 1])) a--;
      while (b < line.end && isWord(this.text[b])) b++;
      return this.wrap(a, b, style, from);
    }
    const [a, b] = this.trim(from, end);
    if (a === b) return null;
    return span ? this.unwrap(span, style, a, b) : this.wrap(a, b, style, null);
  }

  link(from, to) {
    const place = this.styled(from, to);
    if (!place) return null;
    const { line, end } = place;
    const link = this.removableLink(from, end, line);
    if (link) return this.join(link.marks.map(([a, b]) => [a, b, '']), from, end);
    const selected = this.text.slice(from, end);
    if (selected && !isWebUrl(selected)) {
      const url = from + 1 + selected.length + 2;
      return replace(from, end, `[${selected}](url)`, url, url + 3);
    }
    return replace(from, end, `[](${selected || 'url'})`, from + 1);
  }

  pasteUrl(from, to, pasted) {
    const url = pasted.trim();
    const place = from < to && isWebUrl(url) && this.styled(from, to);
    if (!place || place.end !== to) return null;
    const overlaps = (s) => (s.kind === 'link' || s.kind === 'code') && s.from < to && s.to > from;
    if (inlines(this.markdown, place.line).some(overlaps)) return null;
    const insert = `[${this.text.slice(from, to)}](${url})`;
    return replace(from, to, insert, from + insert.length);
  }

  /** The span that a style's button takes off: exact for a selection, around it for a caret. */
  removable(style, from, to, line) {
    const spans = inlines(this.markdown, line).filter((s) => STYLES[style].includes(s.kind));
    if (from === to) return spans.findLast((s) => s.inner[0] <= from && from <= s.inner[1]);
    const [a, b] = this.trim(from, to);
    if (a === b) return undefined;
    return spans.findLast((s) => (s.inner[0] === a && s.inner[1] === b) || (s.from === a && s.to === b));
  }

  removableLink(from, to, line) {
    return inlines(this.markdown, line).findLast((s) => s.kind === 'link' && s.from <= from && to <= s.to);
  }

  unwrap(span, style, from, to) {
    const length = span.kind === 'strongEmphasis' ? (style === 'bold' ? 2 : 1) : null;
    return this.join(span.marks.map(([a, b]) => [a, a + (length ?? b - a), '']), from, to);
  }

  wrap(from, to, style, caret) {
    const inner = this.text.slice(from, to);
    const ticks = style === 'code' && inner.includes('`');
    const open = ticks ? '`` ' : DELIMITERS[style], close = ticks ? ' ``' : open;
    const [a, b] = caret === null ? [from, to] : [caret, caret];
    return replace(from, to, open + inner + close, a + open.length, b + open.length);
  }

  /** The one line that a style acts on, and the end of the selection in it. */
  styled(from, to) {
    const lines = this.touched(from, to);
    if (lines.length !== 1) return null;
    const [line] = lines;
    if (isFenced(line) || line.kind === 'rule' || line.kind === 'table') return null;
    const end = Math.min(to, line.end);
    return from <= end ? { line, end } : null;
  }

  trim(from, to) {
    while (from < to && isSpace(this.text[from])) from++;
    while (to > from && isSpace(this.text[to - 1])) to--;
    return [from, to];
  }

  // Quotes and code blocks

  quote(from, to) {
    const lines = this.quotable(from, to);
    const remove = lines.every((l) => l.kind === 'quote');
    const edits = [];
    for (const line of lines) {
      const start = this.indentEnd(line);
      if (remove) edits.push([start, start + (this.text[start + 1] === ' ' ? 2 : 1), '']);
      else if (line.kind !== 'quote') edits.push([start, start, '> ']);
    }
    return this.join(edits, from, to);
  }

  codeBlock(from, to) {
    const range = linesIn(this.markdown, from, to);
    if (!range) return null;
    const block = this.fenceAround(range);
    if (block) return this.unfence(block, from, to);
    const lines = this.touched(from, to);
    if (lines.some(isFenced)) return null;
    const start = lines[0].from, end = lines[lines.length - 1].end;
    if (lines.length === 1 && lines[0].kind === 'blank') return replace(start, start, '```\n\n```', start + 4);
    const insert = '```\n' + this.text.slice(start, end) + '\n```';
    return from === to ? replace(start, end, insert, from + 4) : replace(start, end, insert, start + 4, end + 4);
  }

  /** A closing fence on the last line has no line break, so it takes the one before it. */
  unfence([first, last], from, to) {
    const open = this.lines[first], close = this.lines[last];
    if (last === first || close.kind !== 'fenceClose') return this.join([[open.from, open.to, '']], from, to);
    const start = close.end < close.to ? close.from : close.from - 1;
    if (start < open.to) return this.join([[open.from, close.to, '']], from, to);
    return this.join([[open.from, open.to, ''], [start, close.to, '']], from, to);
  }

  fenceAround([first, last]) {
    return this.markdown.fences.find(([a, b]) => a <= first && last <= b);
  }

  quotable(from, to) {
    const lines = this.touched(from, to);
    return lines.filter((l) => (l.kind === 'blank' ? lines.length === 1 : !isFenced(l) && l.kind !== 'rule' && l.kind !== 'table'));
  }

  formatting(from, to) {
    const range = linesIn(this.markdown, from, to);
    const lines = this.touched(from, to);
    const shared = (values) => (values.length && values.every((v) => v === values[0]) ? values[0] : null);
    const listed = lines.length > 1 ? lines.filter((l) => l.kind !== 'blank') : lines;
    const quotable = this.quotable(from, to);
    const place = this.styled(from, to);
    return {
      heading: shared(lines.filter((l) => l.kind === 'heading' || l.kind === 'paragraph').map((l) => l.depth ?? 0)),
      list: shared(listed.map((l) => (isList(l) ? l.kind : null))),
      quote: quotable.length > 0 && quotable.every((l) => l.kind === 'quote'),
      codeBlock: Boolean(range && this.fenceAround(range)),
      inline: place ? Object.keys(STYLES).filter((s) => this.removable(s, from, place.end, place.line)) : [],
      link: Boolean(place && this.removableLink(from, place.end, place.line)),
    };
  }

  // Lines

  touched(from, to) {
    const range = linesIn(this.markdown, from, to);
    return range ? this.lines.slice(range[0], range[1] + 1) : [];
  }

  indentEnd(line) {
    let i = line.from;
    while (i < line.end && isBlank(this.text[i])) i++;
    return i;
  }

  digitsEnd(i) {
    while (i < this.text.length && isDigit(this.text[i])) i++;
    return i;
  }

  nextMarker(line) {
    const start = this.indentEnd(line);
    if (line.kind === 'ordered') return `${line.number + 1}${this.text[this.digitsEnd(start)]} `;
    return this.text[start] + (line.kind === 'task' ? ' [ ] ' : ' ');
  }

  /** Folds the new numbers of the ordered lists it touched into the same replacement, so one undo takes both back. */
  renumbered(edit) {
    if (!edit) return null;
    const edited = this.text.slice(0, edit.from) + edit.insert + this.text.slice(edit.to);
    const after = new Edits(parse(edited));
    const written = edit.from + edit.insert.length;
    const fix = after.join(after.numbers(edit.from, written), ...edit.select);
    if (!fix) return edit;
    const delta = edit.insert.length - (edit.to - edit.from);
    const from = Math.min(edit.from, fix.from);
    const to = fix.to > written ? fix.to - delta : edit.to;
    const final = edited.slice(0, fix.from) + fix.insert + edited.slice(fix.to);
    const fixDelta = fix.insert.length - (fix.to - fix.from);
    return { from, to, insert: final.slice(from, to + delta + fixDelta), select: fix.select };
  }

  /** Each level counts up from its first number, and a shallower line restarts the deeper ones. */
  numbers(from, to) {
    const range = linesIn(this.markdown, from, to);
    if (!range) return [];
    let [first, last] = range;
    const continues = (line) => line && (isList(line) || line.kind === 'blank');
    while (continues(this.lines[first - 1])) first--;
    while (continues(this.lines[last + 1])) last++;
    let next = [];
    const edits = [];
    for (const line of this.lines.slice(first, last + 1)) {
      if (line.kind === 'blank') continue;
      if (line.kind === 'ordered') {
        next.length = Math.min(next.length, line.level + 1);
        const expected = next[line.level] ?? line.number;
        next[line.level] = expected + 1;
        if (expected === line.number) continue;
        const start = this.indentEnd(line);
        edits.push([start, this.digitsEnd(start), String(expected)]);
      } else if (isList(line)) next.length = Math.min(next.length, line.level);
      else next = [];
    }
    return edits;
  }

  /** Sorted edits that don't overlap, as one. The selection follows the text it covered. */
  join(edits, from, to) {
    edits = edits.filter(([a, b, insert]) => b > a || insert);
    if (!edits.length) return null;
    let insert = '', cursor = edits[0][0];
    for (const [a, b, text] of edits) {
      insert += this.text.slice(cursor, a) + text;
      cursor = b;
    }
    const map = (position) => {
      let offset = 0;
      for (const [a, b, text] of edits) {
        if (position >= b) offset += text.length - (b - a);
        else return position > a ? a + offset + Math.min(position - a, text.length) : position + offset;
      }
      return position + offset;
    };
    const start = map(from);
    return replace(edits[0][0], cursor, insert, start, Math.max(start, map(to)));
  }
}

function isWebUrl(text) {
  if (!/^https?:\/\/\S+$/i.test(text)) return false;
  try { return Boolean(new URL(text)); } catch { return false; }
}
