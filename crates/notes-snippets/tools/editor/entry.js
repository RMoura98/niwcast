// The parts of CodeMirror 6 (MIT) the notes editor uses. Build: see tools/editor/README.md
export { EditorState, Prec, StateField } from '@codemirror/state';
export { Decoration, EditorView, ViewPlugin, WidgetType, keymap, placeholder } from '@codemirror/view';
export { defaultKeymap, history, historyKeymap, insertNewline, insertTab, isolateHistory } from '@codemirror/commands';
export { closeSearchPanel, openSearchPanel, search, searchKeymap, searchPanelOpen } from '@codemirror/search';
