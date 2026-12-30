// node --test tests-ui/   The cases are Tinycast's own (AGPL-3.0): NotesTests+Parsing, +Reveal and +Editing.swift.
import assert from 'node:assert/strict';
import test from 'node:test';
import { hidesMarker, inlines, lineAt, linesIn, parse, restingCaret, revealed } from '../../../ui/features/notes-snippets/markdown.js';
import { formatting, plan } from '../../../ui/features/notes-snippets/markdown-edit.js';

const kind = (l) => l.kind + (l.depth ?? l.number ?? (l.kind === 'task' ? (l.checked ? 'x' : '') : l.language ? `:${l.language}` : ''));
const kinds = (source) => parse(source).lines.map(kind).join(' ');
const each = (name, cases, check) => test(name, () => { for (const c of cases) assert.doesNotThrow(() => check(...c), JSON.stringify(c)); });
each('line ranges tile the source', ['a\nb\n', 'a\r\nb', '\n\n', 'x', 'a\rb'].map((s) => [s]), (source) => {
  let at = 0;
  for (const line of parse(source).lines) { assert.equal(line.from, at); at = line.to; }
  assert.equal(at, source.length);
  assert.equal(parse(source).lines.length, source.split(/\r\n|\r|\n/).length);
});
each('block syntax', [
  ['', 'blank'], ['a\n', 'paragraph blank'],
  ['para\n\n# One\n###### Six\n- a\n* b\n+ c\n1. d\n12) e\n- [ ] f\n- [x] g\n> q\n>> r\n---',
    'paragraph blank heading1 heading6 bullet bullet bullet ordered1 ordered12 task taskx quote1 quote2 rule'],
  ['- - -\n***\n___\n#hashtag\n####### seven\n3.14 pi\n-\n#', 'rule rule rule paragraph paragraph paragraph paragraph heading1'],
  ['-\n- \n*\n* \n+\n+ \n1.\n1. \n12)\n12) ',
    'paragraph bullet paragraph bullet paragraph bullet paragraph ordered1 paragraph ordered12'],
  ['   ---\n    ---\n    # not a heading\n    > not a quote', 'rule paragraph paragraph paragraph'], ['> > nested', 'quote2'],
  ['````\n~~~~\n```\n````', 'fenceOpen code code fenceClose'], ['``` a`b', 'paragraph'], ['~~~ a`b', 'fenceOpen:a`b'],
  ['a | b\n:-- | --:\nc | d', 'table table table'], ['| a | b |\n| c | d |', 'paragraph paragraph'],
  ['| a | b |\n| --- |', 'paragraph paragraph'], ['```\n| a |\n| --- |\n```', 'fenceOpen code code fenceClose'],
  ['- | a |\n| --- |', 'bullet paragraph'],
  ['| Folder | Holds |\n| --- | :---: |\n| `App/` | **root** |\nnot | a row\n\n| after |', 'table table table table blank paragraph'],
], (source, expected) => assert.equal(kinds(source), expected));
test('markers and boxes', () => {
  const at = (source, i = 0) => { const l = parse(source).lines[i]; return [l.from, l.content, l.end, l.to, l.box]; };
  assert.deepEqual(at('# Hi\r\nnext'), [0, 2, 4, 6, null]);
  assert.deepEqual(at('## Title ##'), [0, 3, 11, 11, null]);
  const source = '- [ ] a\n- [x] b\n- [X] c\n-[ ] d\n- [y] e\n  - [ ]';
  assert.deepEqual(parse(source).lines.map((l) => l.box), [2, 10, 18, null, null, 43]);
  assert.equal(kinds(source), 'task taskx taskx paragraph bullet task');
});
each('list levels', [
  ['- a\n  - b\n    - c\n- d', [0, 1, 2, 0]], ['1. a\n    1. b\n\t- c', [0, 1, 1]],
  ['- a\n  - b\n\n  - c', [0, 1, 0, 1]], ['- a\n  - b\npara\n  - c', [0, 1, 0, 0]],
], (source, levels) => assert.deepEqual(parse(source).lines.map((l) => l.level), levels));
test('fences', () => {
  const m = parse('```swift\n# not heading\n**x**\n````\nafter\n~~~\ncode');
  assert.equal(m.lines.map(kind).join(' '), 'fenceOpen:swift code code fenceClose paragraph fenceOpen code');
  assert.deepEqual(m.fences, [[0, 3], [5, 6]]);
  assert.deepEqual(inlines(m, m.lines[2]), []);
});
each('spans', [
  ['**a** _b_ ***c*** ~~d~~', 'strong:a emphasis:b strongEmphasis:c strikethrough:d'],
  ['**bold _both_**', 'strong:bold _both_ emphasis:both'], ['**open and * alone ~~no', ''], ['snake_case_name', ''], ['a * b * c', ''],
  ['\\*not\\* *yes*', 'emphasis:yes'], ['``a ` **b**`` `c`', 'code:a ` **b** code:c'], ['`open **b**', 'strong:b'],
  ['see [**a** b](https://x.com/(y)) now', 'link:**a** b strong:a'], ['![alt **x**](a.png)', ''], ['[a](b c)', ''],
  ['go https://a.com/x. or (http://b.org/p_(1)), ok', 'autolink:https://a.com/x autolink:http://b.org/p_(1)'],
  ['`https://a.com` [https://b.com](https://c.com) xhttps://d.com', 'code:https://a.com link:https://b.com'],
  ['🧑🏽‍💻 **e\u0301** 👍🏻', 'strong:e\u0301'],
], (source, expected) => {
  const m = parse(source);
  assert.equal(inlines(m, m.lines[0]).map((s) => `${s.kind}:${source.slice(...s.inner)}`).join(' '), expected);
});
test('span markers', () => {
  let m = parse('x **a** y');
  assert.deepEqual(inlines(m, m.lines[0])[0].marks, [[2, 4], [5, 7]]);
  m = parse('see [**a** b](https://x.com/(y)) now');
  const [link] = inlines(m, m.lines[0]);
  assert.deepEqual(link.marks.map((r) => m.text.slice(...r)), ['[', '](https://x.com/(y))']);
  assert.equal(link.url, 'https://x.com/(y)');
});
test('finding lines', () => {
  const m = parse('ab\ncd\n');
  assert.deepEqual([0, 2, 3, 6, 7].map((p) => lineAt(m, p)), [0, 0, 1, 2, null]);
  assert.deepEqual([linesIn(m, 2, 2), linesIn(m, 0, 3), linesIn(m, 1, 4)], [[0, 0], [0, 0], [0, 1]]);
});
test('revealed lines', () => {
  const m = parse('# a\nb **c**\n```\ncode\n```\nd\n');
  const lines = (a, length, focus = true) => [...revealed(m, a, a + length, focus)].sort();
  assert.deepEqual(lines(5, 0), [1]);
  assert.deepEqual(lines(3, 0), [0]);
  assert.deepEqual(lines(1, 5), [0, 1]);
  assert.deepEqual(lines(17, 0), [2, 3, 4]);
  assert.deepEqual(lines(m.text.length, 0), [6]);
  assert.deepEqual(lines(5, 0, false), []);
});
each('caret skips hidden syntax', [
  ...[[2, 0, false, [], 4], [3, 0, false, [], 4], [2, 5, false, [1], 4], [3, 4, true, [1], 1], [3, 4, false, [1], 4], [2, 1, true, [], 4],
    [6, 9, false, [2], 6], [7, 0, false, [], 9], [11, 0, false, [], 13], [5, 0, false, [], 5]].map((c) => ['a\n- b\n1. c\n# d\n', ...c]),
  ['a\r\n- b', 4, 5, true, [1], 1], ['- x', 1, 2, true, [0], 2],
  ...[[7, [], 8], [13, [], 12], [6, [], 6], [7, [1], 7]].map(([p, r, o]) => ['a\nTry **bold** text\n', p, 0, false, r, o]),
], (source, proposed, previous, stepping, shown, expected) =>
  assert.equal(restingCaret(parse(source), proposed, previous, stepping, new Set(shown)), expected));
test('revealed bullets keep their marker hidden', () => {
  const { lines } = parse('a\n- b\n1. c\n# d\n');
  assert.deepEqual([[1, true], [2, true], [0, false]].map(([i, r]) => hidesMarker(lines[i], r)), [true, false, false]);
});

const unmark = (marked) => {
  const caret = marked.indexOf('|');
  if (caret >= 0) return [marked.replace('|', ''), caret, caret];
  const from = marked.indexOf('«');
  return [marked.replace(/[«»]/g, ''), from, marked.lastIndexOf('»') - 1];
};
const draft = (marked) => { const [text, from, to] = unmark(marked); return [parse(text), from, to]; };
const apply = (marked, action, value) => {
  const [m, from, to] = draft(marked);
  const p = plan(action, value, m, from, to);
  if (!p) return null;
  const text = m.text.slice(0, p.from) + p.insert + m.text.slice(p.to);
  const [a, b] = p.select;
  return a === b ? `${text.slice(0, a)}|${text.slice(a)}` : `${text.slice(0, a)}«${text.slice(a, b)}»${text.slice(b)}`;
};
const edits = (name, action, cases) => each(name, cases, (before, after, value) => assert.equal(apply(before, action, value), after));
edits('return', 'newline', [
  ['- item|', '- item\n- |'], ['1. one|', '1. one\n2. |'], ['3) c|', '3) c\n4) |'], ['* [x] done|', '* [x] done\n* [ ] |'],
  ['- ab|cd', '- ab\n- |cd'], ['- a\n    - b|', '- a\n    - b\n    - |'], ['- a\n- |', '- a\n|'], ['- a\n    - |', '- a\n- |'],
  ['> quote|', '> quote\n> |'], ['> a\n> |', '> a\n|'], ['plain|', null], ['```\n- a|\n```', null], ['- «item»', null], ['-| item', null],
  ['1. a|\n2. b\n3. c', '1. a\n2. |\n3. b\n4. c'], ['5. a|\n6. b', '5. a\n6. |\n7. b'],
  ['1. a|\n    1. x\n    2. y\n2. b\n    5. z\n    9. w', '1. a\n2. |\n    1. x\n    2. y\n3. b\n    5. z\n    6. w'],
  ['1. a|\npara\n7. b', '1. a\n2. |\npara\n7. b'], ['1. a|\n\n2. b', '1. a\n2. |\n\n3. b'], ['007. a|', '007. a\n8. |'],
  ['1. a|\n007. b', '1. a\n2. |\n3. b'],
]);
edits('backspace', 'deleteBackward', [
  ['- a\n  - |b', '- a\n- |b'], ['- [ ] |b', '|b'], ['> |q', '|q'], ['- b|c', null], ['1. a\n2) |b\n3) c', '1. a\n|b\n3) c'],
]);
edits('tab', 'indent', [
  ['- a\n- b|', '- a\n    - b|'], ['- a\n- «b\n- c»', '- a\n    - «b\n    - c»'], ['- a\n    - b\n    - c|', '- a\n    - b\n        - c|'],
  ['- a|', null], ['- a\n- b\n    - c\n- d\n        - e|', null], ['- a\npara|', null],
  ['1. a\n2. b\n3. c|\n4. d', '1. a\n2. b\n    3. c|\n3. d'],
]);
edits('shift+tab', 'outdent', [['- a\n    - b|', '- a\n- b|'], ['- a\n\t- b|', '- a\n- b|'], ['- a|', null]]);
edits('styles', 'inline', [
  ['a «bold» b', 'a **«bold»** b', 'bold'], ['a« bold »b', 'a **«bold»** b', 'bold'], ['a **«bold»** b', 'a «bold» b', 'bold'],
  ['a «**bold**» b', 'a «bold» b', 'bold'], ['**bo|ld**', 'bo|ld', 'bold'], ['say wo|rd now', 'say _wo|rd_ now', 'italic'],
  ['a | b', 'a `|` b', 'code'], ['«gone»', '~~«gone»~~', 'strikethrough'], ['***«both»***', '*«both»*', 'bold'],
  ['***«both»***', '**«both»**', 'italic'], ['«a`b»', '`` «a`b» ``', 'code'], ['«a\nb»', null, 'bold'], ['|', '**|**', 'bold'],
  ['# T\n|', '# T\n**|**', 'bold'], ['```\nco|de\n```', null, 'bold'],
]);
test('table cells keep their text', () => assert.equal(plan('inline', 'bold', parse('a | b\n--- | ---\nc | d'), 17, 17), null));
edits('links', 'link', [
  ['see «docs»', 'see [docs](«url»)'], ['«https://a.com»', '[|](https://a.com)'], ['[do|cs](https://a.com)', 'do|cs'], ['a |', 'a [|](url)'],
]);
edits('headings', 'heading', [
  ['Tit|le', '# Tit|le', 1], ['# Tit|le', '## Tit|le', 2], ['## Tit|le', 'Tit|le', 2], ['### «Title»', '«Title»', 0],
  ['«a\n- b\nc»', '# «a\n- b\n# c»', 1], ['- a|', null, 1],
]);
edits('lists', 'list', [
  ['item|', '- item|', 'bullet'], ['  - item|', '  item|', 'bullet'], ['* item|', '* [ ] item|', 'task'], ['a\n|', 'a\n- |', 'bullet'],
  ['«a\n\n- b\n> c»', '1. «a\n\n2. b\n> c»', 'ordered'], ['> q|', null, 'bullet'],
]);
edits('checkboxes', 'task', [
  ['- [ ] a|\n- [x] b', '- [ ] a|\n- [ ] b', 1], ['- [ ] a\n- [x|] b', '- [x] a\n- [x|] b', 0], ['|- a', null, 0],
]);
edits('typed box', 'typedSpace', [['[]|', '- [ ] |'], ['  [ ]|', '  - [ ] |'], ['a []|', null], ['- []|', null], ['[x]|', null]]);
const url = ' https://a.com/x \n';
edits('pasted address', 'pasteUrl', [
  ['see «docs» now', 'see [docs](https://a.com/x)| now', url], ['«docs»', null, 'not a url'], ['«a\nb»', null, url], ['docs|', null, url],
  ['`«code»`', null, url], ['[«label»](https://b.com)', null, url],
]);
edits('code blocks', 'codeBlock', [
  ['a|b', '```\na|b\n```'], ['x «one\ntw»o', '```\n«x one\ntwo»\n```'], ['|', '```\n|\n```'], ['a\n|', 'a\n```\n|\n```'],
  ['```\nco|de\n```', 'co|de'], ['```swift\nx|\n```\nafter', 'x|\nafter'], ['```\nco|de', 'co|de'], ['a\n```|\n```', 'a\n|'],
  ['«a\n```\nb»\n```', null],
]);
edits('quotes', 'quote', [
  ['a|', '> a|'], ['«a\nb»', '> «a\n> b»'], ['«a\n\nb»', '> «a\n\n> b»'], ['|', '> |'], ['> > a|', '> a|'], ['> a|', 'a|'],
  ['«> a\nb»', '«> a\n> b»'], ['  a|', '  > a|'], ['```\nx|\n```', null],
]);

const plain = { heading: null, list: null, quote: false, codeBlock: false, inline: [], link: false };
each('formatting', [
  ['|', {}], ['pl|ain', { heading: 0 }], ['## Ti|tle', { heading: 2 }], ['«# a\nb»', {}], ['- item|', { list: 'bullet' }],
  ['«- a\n\n- b»', { list: 'bullet' }], ['«- a\n1. b»', {}], ['- [ ] t|', { list: 'task' }], ['> q|', { quote: true }], ['> «a\nb»', { heading: 0 }],
  ['```\nc|\n```', { codeBlock: true }], ['[la|bel](https://example.com)', { heading: 0, link: true }],
  ['**bo|ld**', { heading: 0, inline: ['bold'] }], ['***b|i***', { heading: 0, inline: ['bold', 'italic'] }],
  ['a «**bold**» b', { heading: 0, inline: ['bold'] }], ['a **«bold»** b', { heading: 0, inline: ['bold'] }], ['a **b«ol»d** b', { heading: 0 }],
  ['~~st|rike~~', { heading: 0, inline: ['strikethrough'] }], ['`co|de`', { heading: 0, inline: ['code'] }],
], (source, expected) => assert.deepEqual(formatting(...draft(source)), { ...plain, ...expected }));
