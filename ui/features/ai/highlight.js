// Colours for code in a reply. It never refuses text: what it can't tell stays plain.
// Ported from Tinycast (AGPL-3.0): Packages/SyntaxHighlighting/Sources/SyntaxHighlighting/*.swift
const set = (text) => new Set(text.split(' '));
const JS = 'as async await break case catch class const continue debugger default delete do else export extends finally for from function if import in instanceof let new of return static super switch this throw try typeof var void while with yield';
const C = 'auto break case const continue default do else enum extern for goto if inline register restrict return sizeof static struct switch typedef union volatile while';
const CPP = `${C} catch class constexpr const_cast decltype delete dynamic_cast explicit export final friend mutable namespace new noexcept operator override private protected public reinterpret_cast static_cast template this throw try typename using virtual`;
const C_TYPES = 'bool char double float int int8_t int16_t int32_t int64_t intptr_t long ptrdiff_t short signed size_t ssize_t uint8_t uint16_t uint32_t uint64_t uintptr_t unsigned void wchar_t';
const Q = '"(?:\\\\[^]|[^"\\\\\\n])*"?', A = "'(?:\\\\[^]|[^'\\\\\\n])*'?", RAW = "'[^']*'?";
const TICK = '`(?:\\\\[^]|[^`\\\\])*`?', Q3 = '"""[^]*?(?:"""|$(?![^]))', A3 = "'''[^]*?(?:'''|$(?![^]))";
const SLASH = '\\/\\/.*|\\/\\*[^]*?(?:\\*\\/|$(?![^]))', HASH = '(?<![^\\s;(|&])#.*';
const AT = '@[A-Za-z_][\\w.]*', HASHTAG = '#!?\\[[^\\]]*\\]?|#[A-Za-z_]\\w*(?:(?<=#include|#import)[ \\t]*<[^>\\n]*>?)?';
const DOLLAR = '\\$\\{[^}\\n]*\\}?|\\$[A-Za-z_]\\w*|\\$[\\d@*#?$!-]';
const FLAG = '(?<=\\s)-[-A-Za-z][\\w-]*';

/** keywords, literals, types, comments, strings, and `more`: caps (Capitalized is a type), upper (ALL_CAPS is a constant), attr, vars, keys, plain, any (letter case doesn't matter), shell. */
const L = {
  swift: ['actor any as associatedtype async await borrowing break case catch class consuming continue convenience default defer deinit didSet do dynamic else enum extension fallthrough fileprivate final for func guard if import in indirect init inout internal is isolated lazy let macro mutating nonisolated nonmutating open operator optional override package precedencegroup private protocol public repeat required rethrows return self Self sending some static struct subscript super switch throw throws try typealias unowned var weak where while willSet', 'true false nil', '', SLASH, `${Q3}|${Q}`, { caps: 1, attr: `${AT}|${HASHTAG}` }],
  js: [JS, 'true false null undefined NaN Infinity', '', SLASH, `${Q}|${A}|${TICK}`, { caps: 1, attr: AT }],
  ts: [`${JS} abstract asserts declare enum implements infer interface is keyof module namespace override private protected public readonly satisfies type unique`, 'true false null undefined NaN Infinity', 'string number boolean any unknown never object symbol bigint', SLASH, `${Q}|${A}|${TICK}`, { caps: 1, attr: AT }],
  python: ['and as assert async await break case class cls continue def del elif else except finally for from global if import in is lambda match nonlocal not or pass raise return self try while with yield', 'True False None', 'int float str bool list dict set tuple bytes bytearray object complex frozenset', HASH, `[rbfuRBFU]{0,2}(?:${Q3}|${A3}|${Q}|${A})`, { caps: 1, upper: 1, attr: AT }],
  java: ['abstract assert break case catch class const continue default do else enum extends final finally for goto if implements import instanceof interface native new package permits private protected public record return sealed static strictfp super switch synchronized this throw throws transient try var volatile while yield', 'true false null', 'boolean byte char double float int long short void', SLASH, `${Q3}|${Q}|${A}`, { caps: 1, upper: 1, attr: AT }],
  kotlin: ['abstract annotation as break by catch class companion const constructor continue crossinline data do dynamic else enum expect external final finally for fun get if import in infix init inline inner interface internal is lateinit noinline object open operator out override package private protected public reified return sealed set super suspend tailrec this throw try typealias val var vararg when where while', 'true false null', '', SLASH, `${Q3}|${Q}|${A}`, { caps: 1, upper: 1, attr: AT }],
  c: [C, 'true false NULL', C_TYPES, SLASH, `${Q}|${A}`, { caps: 1, upper: 1, attr: HASHTAG }],
  cpp: [CPP, 'true false NULL nullptr', C_TYPES, SLASH, `${Q}|${A}`, { caps: 1, upper: 1, attr: HASHTAG }],
  objc: [`${CPP} self super nil id`, 'true false NULL nullptr YES NO', C_TYPES, SLASH, `@?${Q}|${A}`, { caps: 1, upper: 1, attr: `${AT}|${HASHTAG}` }],
  csharp: ['abstract as async await base break case catch checked class const continue default delegate do else enum event explicit extern finally fixed for foreach goto if implicit in init interface internal is lock namespace new operator out override params private protected public readonly record ref required return sealed sizeof stackalloc static struct switch this throw try typeof unchecked unsafe using var virtual volatile while yield', 'true false null', 'bool byte char decimal double float int long object sbyte short string uint ulong ushort void', SLASH, `[$@]*${Q}|${A}`, { caps: 1, upper: 1, attr: HASHTAG }],
  go: ['break case chan const continue default defer else fallthrough for func go goto if import interface map package range return select struct switch type var', 'true false nil iota', 'any bool byte complex64 complex128 error float32 float64 int int8 int16 int32 int64 rune string uint uint8 uint16 uint32 uint64 uintptr', SLASH, `${Q}|\`[^\`]*\`?|${A}`, {}],
  rust: ['as async await break const continue crate dyn else enum extern fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait type unsafe use where while', 'true false', 'i8 i16 i32 i64 i128 isize u8 u16 u32 u64 u128 usize f32 f64 bool char str', SLASH, `${Q}|'(?:\\\\[^'\\n]+|[^'\\\\\\n])'`, { caps: 1, upper: 1, attr: `${HASHTAG}|'[A-Za-z_]\\w*` }],
  ruby: ['alias and begin break case class def do else elsif end ensure for if in module next not or redo rescue retry return self super then undef unless until when while yield', 'true false nil', '', HASH, `${Q}|${A}`, { caps: 1, upper: 1, attr: '@@?[A-Za-z_]\\w*' }],
  php: ['abstract and array as break callable case catch class clone const continue declare default do echo else elseif empty extends final finally fn for foreach function global goto if implements include include_once instanceof insteadof interface isset list match namespace new or print private protected public readonly require require_once return static switch throw trait try unset use var while xor yield', 'true false null TRUE FALSE NULL', '', `${SLASH}|${HASH}`, `${Q}|${A}`, { caps: 1, upper: 1, vars: 1 }],
  lua: ['and break do else elseif end for function goto if in local not or repeat return then until while', 'true false nil', '', '--\\[\\[[^]*?(?:\\]\\]|$(?![^]))|--.*', `${Q}|${A}`, {}],
  sql: ['add all alter and as asc begin between by case check column commit constraint create cross database default delete desc distinct drop else end exists foreign from full group having if ilike in index inner insert into is join key left like limit not offset on or order outer over partition primary recursive references returning right rollback schema select set table then transaction truncate union unique update values view when where with', 'null true false', 'bigint bigserial blob bool boolean bytea char date datetime decimal double float int integer json jsonb numeric real serial smallint text time timestamp timestamptz tinyint uuid varchar', `--.*|${SLASH.split('|').slice(1).join('|')}`, `'(?:''|[^'])*'?|"[^"\\n]*"?`, { any: 1 }],
  shell: ['case do done elif else esac fi for function if in select then time until while', '', '', HASH, `"(?:\\\\[^]|[^"\\\\])*"?|${RAW}`, { vars: 1, plain: 1, shell: 1, attr: FLAG }],
  dockerfile: ['ADD ARG AS CMD COPY ENTRYPOINT ENV EXPOSE FROM HEALTHCHECK LABEL MAINTAINER ONBUILD RUN SHELL STOPSIGNAL USER VOLUME WORKDIR', '', '', HASH, `${Q}|${RAW}`, { vars: 1, plain: 1, attr: FLAG }],
  json: ['', 'true false null', '', SLASH, Q, { plain: 1, keys: `${Q}(?=\\s*:)` }],
  yaml: ['', 'true false null yes no on off True False Null Yes No On Off', '', HASH, `${Q}|'(?:''|[^'])*'?`, { plain: 1, keys: `(?<=^[ \\t]*(?:- +)*)(?:${Q}|'[^'\\n]*'|[^\\s#:'"-][^\\n#:]*?)(?=[ \\t]*:(?:\\s|$))` }],
  toml: ['', 'true false', '', HASH, `${Q3}|${A3}|${Q}|'[^'\\n]*'?`, { plain: 1, keys: '(?<=^[ \\t]*)[^\\s#=\\[][^\\n#=]*?(?=[ \\t]*=)', heads: 1 }],
  ini: ['', 'true false yes no on off', '', '(?<![^\\s])[;#].*', `${Q}|'[^'\\n]*'?`, { plain: 1, keys: '(?<=^[ \\t]*)[^\\s#;=\\[][^\\n#=]*?(?=[ \\t]*=)', heads: 1 }],
};
const NAMES = {
  js: 'javascript js jsx mjs cjs node', ts: 'typescript ts tsx mts', python: 'python py python3 py3', kotlin: 'kotlin kt kts', c: 'c h', cpp: 'cpp c++ cc cxx hpp hh hxx',
  objc: 'objc objective-c objectivec objective-cpp m mm', csharp: 'csharp cs c# dotnet', go: 'go golang', rust: 'rust rs', ruby: 'ruby rb', sql: 'sql mysql postgres postgresql sqlite pgsql plsql tsql psql',
  shell: 'bash sh shell zsh ksh console shell-session shellscript terminal', dockerfile: 'dockerfile docker', json: 'json jsonc json5 jsonl', yaml: 'yaml yml', ini: 'ini conf cfg properties',
  markup: 'html htm xhtml xml svg plist xsl xaml', css: 'css scss less', diff: 'diff patch udiff', swift: 'swift', java: 'java', php: 'php', lua: 'lua', toml: 'toml',
};
const byName = new Map(Object.entries(NAMES).flatMap(([id, names]) => names.split(' ').map((n) => [n, id])));

const NUMBER = '(?<![\\w$])(?:0[xX][\\da-fA-F_]+|0[bB][01_]+|0[oO][0-7_]+|(?:\\d[\\d_]*(?:\\.\\d[\\d_]*)?|\\.\\d[\\d_]*)(?:[eE][+-]?\\d+)?)\\w*';
const INTRO = { function: set('func fn def function fun sub'), type: set('class struct enum protocol extension interface trait impl actor record typealias namespace module') };
const SHELL_LEADS = set('if then else elif do while until time sudo');

const made = new Map();
function grammar(id) {
  if (made.has(id)) return made.get(id);
  const [words, literals, types, comment, string, more] = L[id];
  const parts = [more.heads && '(?<head>(?<=^[ \\t]*)\\[.*)', more.keys && `(?<property>${more.keys})`, `(?<comment>${comment})`, more.attr && `(?<attribute>${more.attr})`,
    `(?<string>${string})`, more.vars && `(?<vars>${DOLLAR})`, `(?<number>${NUMBER})`, `(?<word>${more.shell ? '[\\p{L}_][\\p{L}\\p{N}_.\\/-]*' : '[\\p{L}_$][\\p{L}\\p{N}_$]*'})`];
  const g = { find: new RegExp(parts.filter(Boolean).join('|'), 'gmu'), words: set(words), literals: set(literals), types: set(types), more };
  made.set(id, g);
  return g;
}

function wordKind(g, code, m, previous) {
  const { more } = g;
  const word = more.any ? m[0].toLowerCase() : m[0];
  const after = code.slice(m.index + m[0].length, m.index + m[0].length + 40);
  if (more.shell) {
    if (g.words.has(word)) return 'keyword';
    const lead = /(?:^|[\n;|&(]|(?:^|\n)\$)[ \t]*$/.test(code.slice(Math.max(0, m.index - 80), m.index)) || SHELL_LEADS.has(previous);
    return lead ? (after[0] === '=' ? 'property' : 'function') : null;
  }
  const dotted = code[m.index - 1] === '.' && code[m.index - 2] !== '.';
  if (!dotted) {
    if (g.words.has(word)) return 'keyword';
    if (INTRO.function.has(previous) && g.words.has(previous)) return 'function';
    if (INTRO.type.has(previous) && g.words.has(previous)) return 'type';
    if (g.literals.has(word)) return 'constant';
    if (g.types.has(word)) return 'type';
  }
  const capital = more.caps && /^[A-Z]/.test(word);
  if (!more.plain && (/^\s*\(/.test(after) || (g === made.get('rust') && /^![([{]/.test(after)))) return capital ? 'type' : 'function';
  if (more.upper && /^[A-Z][A-Z\d_]+$/.test(word)) return 'constant';
  return capital ? 'type' : null;
}

function* code(id, text) {
  const g = grammar(id);
  let previous = null, end = 0;
  for (const m of text.matchAll(g.find)) {
    if (/\S/.test(text.slice(end, m.index))) previous = null;
    end = m.index + m[0].length;
    const [name] = Object.entries(m.groups).find(([, v]) => v !== undefined);
    const kind = name === 'word' ? wordKind(g, text, m, previous) : { vars: 'property', head: 'type' }[name] ?? name;
    previous = name === 'word' ? (g.more.any ? m[0].toLowerCase() : m[0]) : null;
    if (kind) yield [m.index, end, kind];
  }
}

function* markup(text) {
  for (const m of text.matchAll(/<!--[\s\S]*?(?:-->|$)|<!\[CDATA\[[\s\S]*?(?:\]\]>|$)|(<[/!?]?)([\w:.-]+)((?:"[^"]*"?|'[^']*'?|[^<>"'])*)|&#?\w+;/g)) {
    const at = m.index;
    if (!m[1]) { yield [at, at + m[0].length, m[0][0] === '&' ? 'constant' : m[0].startsWith('<!--') ? 'comment' : 'string']; continue; }
    const name = at + m[1].length;
    yield [name, name + m[2].length, 'keyword'];
    const from = name + m[2].length;
    for (const a of m[3].matchAll(/("[^"]*"?|'[^']*'?)|[\w:@.-]+/g)) yield [from + a.index, from + a.index + a[0].length, a[1] ? 'string' : 'attribute'];
  }
}

function* css(text) {
  const find = /(\/\*[\s\S]*?(?:\*\/|$)|(?<![:\w])\/\/.*)|("[^"\n]*"?|'[^'\n]*'?)|(@[\w-]+)|(--[\w-]+|\$[\w-]+)|(?<![\w-])([\w-]+)(?=\s{0,9}:[^{};]{0,300}(?:[;}]|$))|(#[\da-fA-F]{3,8}\b|(?<![\w-])-?(?:\d+\.?\d*|\.\d+)(?:%|[a-z]+)?)|(?<![\w-])([\w-]+)(?=\()|([.#][A-Za-z_][\w-]*|::?[a-z-]+)/g;
  const kinds = ['comment', 'string', 'keyword', 'property', 'property', 'number', 'function', 'type'];
  for (const m of text.matchAll(find)) yield [m.index, m.index + m[0].length, kinds[m.slice(1).findIndex((v) => v !== undefined)]];
}

function* diff(text) {
  for (const m of text.matchAll(/^.+$/gm)) {
    const line = m[0];
    const kind = /^(diff |index |--- |\+\+\+ )/.test(line) ? 'keyword' : line.startsWith('@@') ? 'attribute' : line[0] === '+' ? 'inserted' : line[0] === '-' ? 'deleted' : null;
    if (kind) yield [m.index, m.index + line.length, kind];
  }
}

/** Pieces of `text` in order, as `[kind or null, piece]`. Put together they are the text again. */
export function highlight(text, language) {
  const id = byName.get(String(language ?? '').toLowerCase().split(/[\s{,:]/)[0]);
  // It runs again for each part of a reply that arrives, so a huge block stays plain.
  if (!id || text.length > 40_000) return [[null, text]];
  const out = [];
  let at = 0;
  const other = { markup, css, diff }[id];
  for (const [from, to, kind] of other ? other(text) : code(id, text)) {
    if (from < at || to <= from) continue;
    if (from > at) out.push([null, text.slice(at, from)]);
    out.push([kind, text.slice(from, to)]);
    at = to;
  }
  if (at < text.length) out.push([null, text.slice(at)]);
  return out;
}
