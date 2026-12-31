// The notes editor: CodeMirror showing Markdown as it will look, with the raw syntax on the line being edited.
// Behaviour follows Tinycast (AGPL-3.0): Notes/UI/NoteMarkdownStyler.swift, NoteTextView.swift and NoteEditorView.swift.
import {
  closeSearchPanel, Decoration, defaultKeymap, EditorState, EditorView, history, historyKeymap, insertNewline, insertTab, isolateHistory,
  keymap, openSearchPanel, placeholder, Prec, search, searchKeymap, searchPanelOpen, StateField, ViewPlugin, WidgetType,
} from './vendor/codemirror.js';
import { hidesMarker, inlines, isList, lineAt, parse, restingCaret, revealed } from './markdown.js';
import { formatting, plan } from './markdown-edit.js';

const parsed = StateField.define({
  create: (state) => parse(state.doc.toString()),
  update: (value, tr) => (tr.docChanged ? parse(tr.newDoc.toString()) : value),
});

/** Windows equivalents of Tinycast's keys. Digits go by position, since Shift changes what they type. */
const KEYS = {
  'Ctrl+KeyB': ['inline', 'bold'], 'Ctrl+KeyI': ['inline', 'italic'], 'Ctrl+KeyE': ['inline', 'code'], 'Ctrl+KeyK': ['link'],
  'Ctrl+Shift+KeyX': ['inline', 'strikethrough'], 'Ctrl+Shift+KeyB': ['quote'], 'Ctrl+Shift+KeyC': ['codeBlock'],
  'Ctrl+Shift+Digit7': ['list', 'ordered'], 'Ctrl+Shift+Digit8': ['list', 'bullet'], 'Ctrl+Shift+Digit9': ['list', 'task'],
  'Ctrl+Shift+Digit0': ['heading', 0], 'Ctrl+Shift+Digit1': ['heading', 1], 'Ctrl+Shift+Digit2': ['heading', 2], 'Ctrl+Shift+Digit3': ['heading', 3],
};

class Marker extends WidgetType {
  constructor(kind, label) { super(); this.kind = kind; this.label = label; }
  eq(other) { return other.kind === this.kind && other.label === this.label; }
  toDOM() {
    const mark = document.createElement('span');
    mark.className = `md-marker md-${this.kind}`;
    mark.textContent = this.label;
    if (this.kind.startsWith('task')) {
      mark.setAttribute('role', 'checkbox');
      mark.setAttribute('aria-checked', String(this.kind === 'task-done'));
    }
    return mark;
  }
  ignoreEvent() { return false; }
}
class Rule extends WidgetType {
  eq() { return true; }
  toDOM() { return Object.assign(document.createElement('span'), { className: 'md-rule' }); }
  ignoreEvent() { return false; }
}

const hide = Decoration.replace({});
const mark = (name) => Decoration.mark({ class: name });
const syntax = mark('md-syntax');
const SPANS = {
  strong: mark('md-strong'), emphasis: mark('md-emphasis'), strongEmphasis: mark('md-strong md-emphasis'),
  strikethrough: mark('md-strike'), code: mark('md-code'),
};
const canOpen = (url) => /^(https?:|mailto:)/i.test(url);

/** What to draw for one line, as decorations. */
function drawLine(markdown, index, isRevealed, add) {
  const line = markdown.lines[index];
  const { from, content, end } = line;
  const whole = (name, style = '', more = {}) => add(from, from, Decoration.line({ attributes: { class: name, style, ...more } }));
  const span = (a, b, look) => { if (b > a) add(a, b, look); };
  switch (line.kind) {
    case 'heading':
      whole(`md-h${Math.min(line.depth, 3)}${index ? '' : ' md-first'}`);
      span(from, content, isRevealed ? syntax : hide);
      break;
    case 'bullet': case 'ordered': case 'task': {
      whole(`md-item${line.checked ? ' md-done' : ''}`, `--level:${line.level + 1}`);
      if (!hidesMarker(line, isRevealed)) span(from, content, mark('md-raw'));
      else {
        const kind = line.kind === 'task' ? (line.checked ? 'task-done' : 'task') : line.kind;
        const label = line.kind === 'bullet' ? '•' : line.kind === 'ordered' ? markdown.text.slice(from, content).trim() : '';
        add(from, content, Decoration.replace({ widget: new Marker(kind, label) }));
      }
      break;
    }
    case 'quote':
      whole('md-quote', `--level:${line.depth}`);
      span(from, content, isRevealed ? syntax : hide);
      break;
    case 'rule':
      if (isRevealed) span(from, end, syntax); else add(from, end, Decoration.replace({ widget: new Rule() }));
      break;
    case 'table': whole('md-table'); break;
    case 'code': case 'fenceOpen': case 'fenceClose': {
      const [first, last] = markdown.fences.find(([a, b]) => a <= index && index <= b);
      const edge = (index === first ? ' md-top' : '') + (index === last ? ' md-bottom' : '');
      const fence = line.kind === 'code' ? '' : isRevealed ? ' md-fence' : ' md-fence md-hidden';
      whole(`md-block${edge}${fence}`, '', line.language ? { 'data-language': line.language } : {});
      break;
    }
  }
  for (const s of inlines(markdown, line)) {
    const [a, b] = s.inner;
    if (s.url !== undefined) {
      if (isRevealed || canOpen(s.url)) span(a, b, Decoration.mark({ class: 'md-link', attributes: isRevealed ? {} : { 'data-url': s.url, title: s.url } }));
    } else span(a, b, SPANS[s.kind]);
    for (const [x, y] of s.marks) span(x, y, isRevealed ? syntax : hide);
  }
}

/**
 * Makes the editor in `parent`.
 * `sized()` runs when the text may need more or less room.
 * `changed()` runs after every edit, `moved(formatting)` when the selection or text changed, `open(url)` for a clicked link.
 */
export function createEditor(parent, { changed, moved, open, sized }) {
  let renders = true;

  const drawing = ViewPlugin.fromClass(class {
    constructor(view) { this.shown = new Set(); this.dragging = false; this.draw(view); }
    update(update) {
      if (update.docChanged || update.selectionSet || update.viewportChanged || update.focusChanged || !update.transactions.length || renders !== this.renders) this.draw(update.view);
    }
    draw(view) {
      this.renders = renders;
      if (!renders) { this.shown = new Set(); this.marks = Decoration.none; return; }
      const markdown = view.state.field(parsed), { from, to } = view.state.selection.main;
      // Showing syntax in the middle of a drag would move the text under the pointer.
      if (!this.dragging) this.shown = revealed(markdown, from, to, view.hasFocus);
      const found = [];
      for (const range of view.visibleRanges) {
        const last = lineAt(markdown, range.to);
        for (let i = lineAt(markdown, range.from); i <= last; i++) {
          drawLine(markdown, i, this.shown.has(i), (a, b, look) => found.push(look.range(a, b)));
        }
      }
      this.marks = Decoration.set(found, true);
    }
  }, {
    decorations: (v) => v.marks,
    eventHandlers: {
      mousedown(event, view) {
        if (!renders || event.button) return false;
        const box = event.target.closest?.('.md-task, .md-task-done');
        if (box) {
          event.preventDefault();
          act('task', lineAt(view.state.field(parsed), view.posAtDOM(box)));
          return true;
        }
        const link = event.target.closest?.('[data-url]');
        if (link) {
          event.preventDefault();
          open(link.dataset.url);
          return true;
        }
        this.dragging = true;
        const done = () => { this.dragging = false; view.dispatch({ selection: view.state.selection }); };
        addEventListener('mouseup', done, { once: true });
        return false;
      },
    },
  });

  // Keeps a resting caret out of hidden syntax.
  const caret = EditorState.transactionFilter.of((tr) => {
    if (!renders || !tr.selection || tr.docChanged || !tr.newSelection.main.empty || tr.newSelection.ranges.length > 1) return tr;
    const at = tr.newSelection.main.head;
    const shown = view.plugin(drawing)?.shown ?? new Set();
    const rest = restingCaret(tr.startState.field(parsed), at, tr.startState.selection.main.head, false, shown);
    return rest === at ? tr : [tr, { selection: { anchor: rest }, sequential: true }];
  });

  /** Runs one of Tinycast's edits. False when it doesn't apply here, so the key does what it usually does. */
  function act(action, value) {
    if (!renders || view.composing) return false;
    const { from, to } = view.state.selection.main;
    const edit = plan(action, value, view.state.field(parsed), from, to);
    if (!edit) return false;
    view.dispatch({
      changes: { from: edit.from, to: edit.to, insert: edit.insert }, selection: { anchor: edit.select[0], head: edit.select[1] },
      annotations: isolateHistory.of('full'), scrollIntoView: action !== 'task', userEvent: 'input.format',
    });
    return true;
  }

  /** From the start of a bullet's text, left goes to the end of the line above. */
  const left = () => {
    const { head, empty } = view.state.selection.main, markdown = view.state.field(parsed);
    const index = lineAt(markdown, head), line = markdown.lines[index];
    if (!renders || !empty || head !== line.content || !hidesMarker(line, true)) return false;
    if (index) view.dispatch({ selection: { anchor: markdown.lines[index - 1].end }, scrollIntoView: true });
    return true;
  };

  const extensions = [
    parsed, drawing, caret, history(), search({ top: true }), EditorView.lineWrapping, placeholder(tr('Start writing…')),
    EditorView.contentAttributes.of({ spellcheck: 'true', 'aria-label': tr('Note') }),
    Prec.high(keymap.of([
      { key: 'Enter', run: () => act('newline') || insertNewline(view) },
      { key: 'Backspace', run: () => act('deleteBackward') },
      { key: 'Tab', run: () => act('indent') || insertTab(view) },
      { key: 'Shift-Tab', run: () => { act('outdent'); return true; } },
      { key: 'ArrowLeft', run: left }, { key: 'Ctrl-ArrowLeft', run: left },
    ])),
    Prec.highest(EditorView.domEventHandlers({
      keydown(event) {
        const chord = (event.ctrlKey ? 'Ctrl+' : '') + (event.altKey ? 'Alt+' : '') + (event.shiftKey ? 'Shift+' : '') +
          (/^[a-z]$/i.test(event.key) ? `Key${event.key.toUpperCase()}` : event.code);
        const action = KEYS[chord];
        if (!renders || !action || event.isComposing) return false;
        event.preventDefault();
        if (!event.repeat) act(...action);
        return true;
      },
      paste(event) {
        const text = event.clipboardData?.getData('text/plain');
        if (!text || !act('pasteUrl', text)) return false;
        event.preventDefault();
        return true;
      },
    })),
    EditorView.inputHandler.of((_, from, to, text) => text === ' ' && from === to && act('typedSpace')),
    keymap.of([...searchKeymap.filter((k) => ['Mod-f', 'F3', 'Mod-g', 'Escape'].includes(k.key)), ...defaultKeymap, ...historyKeymap]),
    EditorView.updateListener.of((update) => {
      if (update.docChanged) changed();
      if (update.docChanged || update.geometryChanged || update.transactions.length) sized();
      if (update.docChanged || update.selectionSet) report();
    }),
  ];
  const report = () => {
    const { from, to } = view.state.selection.main;
    moved(formatting(view.state.field(parsed), from, to));
  };

  let lineBreak = '\n';
  const view = new EditorView({ parent, state: EditorState.create({ extensions }) });
  return {
    act, view,
    /** How much higher the page has to be to show all of the text. Negative when there is room to spare. */
    lacks: () => view.contentHeight - view.scrollDOM.clientHeight,
    focus: () => view.focus(),
    text: () => view.state.doc.sliceString(0, view.state.doc.length, lineBreak),
    /** Shows another note, with an undo history of its own. */
    load(text) {
      // A file keeps the line breaks it came with.
      lineBreak = text.includes('\r\n') ? '\r\n' : '\n';
      view.setState(EditorState.create({ doc: text, extensions }));
      report();
    },
    /** The same note, changed in another program. */
    refresh(text) {
      const at = Math.min(view.state.selection.main.head, text.replace(/\r\n?/g, '\n').length);
      this.load(text);
      view.dispatch({ selection: { anchor: at } });
    },
    renderMarkdown(on) { renders = on; view.dispatch({}); view.dom.classList.toggle('plain', !on); },
    find: () => openSearchPanel(view),
    /** False when the search bar wasn't open. */
    closeFind() { const was = searchPanelOpen(view.state); if (was) { closeSearchPanel(view); view.focus(); } return was; },
  };
}
