// Form fields that keep the cursor and what is being typed while the extension redraws the form.
import { el } from './dom.js';

const local = (iso, timed) => {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return '';
  return new Date(date - date.getTimezoneOffset() * 60000).toISOString().slice(0, timed ? 16 : 10);
};

function control(field) {
  const now = () => field.current;
  const changed = (value) => now().changed?.(value);
  const common = { onblur: () => now().left?.(), onfocus: () => now().entered?.() };
  const input = (type) => {
    const node = el('input', { type, ...common, spellcheck: false, oninput: () => changed(node.value) });
    return { node, set: (p) => { node.placeholder = p.placeholder ?? ''; if (document.activeElement !== node) node.value = p.value ?? ''; } };
  };
  switch (field.kind) {
    case 'PasswordField': return input('password');
    case 'TextArea': {
      const node = el('textarea', { ...common, rows: 4, oninput: () => changed(node.value), onkeydown: (e) => { if (e.key === 'Enter' && !e.ctrlKey) e.stopPropagation(); } });
      return { node, set: (p) => { node.placeholder = p.placeholder ?? ''; if (document.activeElement !== node) node.value = p.value ?? ''; } };
    }
    case 'Checkbox': {
      const box = el('input', { type: 'checkbox', ...common, onchange: () => changed(box.checked) }), words = el('span');
      return { node: el('label', { class: 'check' }, box, words), focus: box, set: (p) => { box.checked = p.value === true; words.textContent = p.label ?? ''; } };
    }
    case 'Dropdown': {
      const node = el('select', { ...common, onchange: () => changed(node.value) });
      let before;
      return { node, set: (p, options) => {
        const same = JSON.stringify(options);
        if (same !== before) {
          before = same;
          const groups = new Map();
          node.replaceChildren();
          for (const [value, title, section] of options) {
            let into = node;
            if (section) {
              into = groups.get(section) ?? el('optgroup', { label: section });
              if (!groups.has(section)) { groups.set(section, into); node.append(into); }
            }
            into.append(el('option', { value: value ?? '', textContent: title ?? '' }));
          }
        }
        node.value = p.value ?? '';
        // A list without a value starts on its first entry, and the extension has to know.
        if (node.selectedIndex < 0 && options.length) { node.selectedIndex = 0; if (p.value !== node.value) changed(node.value); }
      } };
    }
    case 'DatePicker': {
      let timed = true;
      const node = el('input', { type: 'datetime-local', ...common, onchange: () => changed(node.value ? { $date: new Date(timed ? node.value : `${node.value}T00:00`).toISOString() } : null) });
      return { node, set: (p) => {
        timed = p.type !== 'date';
        node.type = timed ? 'datetime-local' : 'date';
        if (document.activeElement !== node) node.value = p.value?.$date ? local(p.value.$date, timed) : '';
      } };
    }
    case 'TagPicker': {
      const node = el('div', { class: 'tags' });
      return { node, set: (p, options) => {
        const chosen = new Set(p.value ?? []);
        const at = [...node.querySelectorAll('input')].indexOf(document.activeElement);
        node.replaceChildren(...options.map(([value, title]) => el('label', { class: 'check' }, el('input', { type: 'checkbox', checked: chosen.has(value), onchange: (e) => {
          e.target.checked ? chosen.add(value) : chosen.delete(value);
          changed([...chosen]);
        } }), el('span', { textContent: title }))));
        if (at >= 0) node.querySelectorAll('input')[at]?.focus();
      } };
    }
    // A path that can be typed, or chosen in Windows' own window.
    case 'File':
    case 'Folder': {
      const { node, set } = input('text'), folder = field.kind === 'Folder';
      return { node: el('div', { class: 'path' }, node, el('button', { type: 'button', textContent: folder ? 'Choose Folder…' : 'Choose File…', onclick: () => now().pick?.(folder) })), focus: node, set };
    }
    case 'App': {
      const node = el('select', { ...common, onchange: () => changed(node.value) });
      let wanted = '', apps = [];
      const fill = () => {
        const known = apps.some((a) => a.path === wanted) || !wanted ? apps : [{ name: wanted.split(/[\\/]/).pop(), path: wanted }, ...apps];
        node.replaceChildren(el('option', { value: '', textContent: 'Choose App…' }), ...known.map((a) => el('option', { value: a.path, textContent: a.name })));
        node.value = wanted;
      };
      queueMicrotask(async () => { try { apps = await now().apps(); } catch { apps = []; } fill(); });
      return { node, set: (p) => { wanted = p.value ?? ''; fill(); } };
    }
    case 'FilePicker': {
      // What is being typed stays, but a chosen file replaces it.
      let typing = false;
      const node = el('input', { type: 'text', ...common, spellcheck: false, oninput: () => { typing = true; }, onchange: () => { typing = false; changed(node.value.split(';').map((s) => s.trim().replace(/^"|"$/g, '')).filter(Boolean)); } });
      const files = el('button', { type: 'button', textContent: 'Choose File…', onclick: () => now().pick?.(false) }), folders = el('button', { type: 'button', textContent: 'Choose Folder…', onclick: () => now().pick?.(true) });
      return { node: el('div', { class: 'path' }, node, files, folders), focus: node, set: (p) => {
        files.hidden = p.canChooseFiles === false;
        folders.hidden = p.canChooseDirectories !== true;
        node.placeholder = p.allowMultipleSelection === false ? 'Full path' : 'Full paths, separated by ;';
        if (!typing) node.value = (p.value ?? []).join('; ');
      } };
    }
    default: return input('text');
  }
}

export function fields() {
  const root = el('div', { class: 'form' });
  let known = new Map();
  return {
    root,
    focus: (key) => ((key !== undefined && [...known.values()].find((r) => r.current?.key === key)?.wants) || root.querySelector('input, select, textarea'))?.focus(),
    update(list) {
      const next = new Map(), rows = [];
      for (const field of list) {
        const id = `${field.kind} ${field.key}`;
        let row = known.get(id);
        if (!row) {
          if (field.kind === 'Separator') row = { node: el('hr') };
          else if (field.kind === 'Description' || field.kind === 'LinkAccessory') {
            const words = field.kind === 'LinkAccessory' ? el('a', { href: '#', onclick: (e) => { e.preventDefault(); field.link?.(row.current.props.target ?? ''); } }) : el('p');
            const title = el('span', { class: 'label' });
            row = { node: el('div', { class: 'field' }, title, words), set: (p) => { title.textContent = field.kind === 'LinkAccessory' ? '' : p.title ?? ''; words.textContent = p.text ?? ''; } };
          } else {
            row = {};
            const holder = { kind: field.kind, get current() { return row.current; } };
            const made = control(holder), title = el('span', { class: 'label' }), more = el('small'), problem = el('small', { class: 'problem' });
            row.node = el('div', { class: 'field' }, title, el('div', {}, made.node, problem, more));
            row.set = (p, options) => {
              title.textContent = p.title ?? '';
              (made.focus ?? made.node).setAttribute('aria-label', p.title || p.label || '');
              more.textContent = p.info ?? '';
              problem.textContent = p.error ?? '';
              made.set(p, options);
            };
            row.wants = made.focus ?? made.node;
          }
        }
        row.current = field;
        next.set(id, row);
        rows.push(row);
      }
      // Moving a focused field in the page would take its cursor away, so only real changes touch it.
      const nodes = rows.map((r) => r.node);
      if (nodes.length !== root.children.length || nodes.some((n, i) => root.children[i] !== n)) root.replaceChildren(...nodes);
      const first = known.size === 0;
      known = next;
      rows.forEach((r) => r.set?.(r.current.props, r.current.options ?? []));
      if (first) (rows.find((r) => r.current.props.autoFocus && r.wants) ?? rows.find((r) => r.wants))?.wants.focus();
    },
  };
}
