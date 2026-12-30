// Stands in for Tauri and the app behind the page: the search lists this feature's commands, and the rest goes to the example's server.
(() => {
  const post = async (path, body = {}) => { const r = await (await fetch(path, { method: 'POST', body: JSON.stringify(body) })).json(); if ('error' in r) throw r.error; return 'ok' in r ? r.ok : r; };
  const listeners = [];
  const emit = (event, payload) => listeners.filter((l) => l[0] === event).forEach((l) => l[1]({ payload }));
  const info = { version: 'preview', hotkey: '', problems: [], bar: [], appearance: new URLSearchParams(location.search).get('look') ?? 'dark', animations: false, emojiColumns: 8, features: [{ id: 'extensions', view: true, style: true }] };
  const rows = async (query) => (await post('/commands')).filter((c) => c.title.toLowerCase().includes(query.toLowerCase()))
    .map((c) => ({ ...c, id: `f:extensions/${c.id}`, accessory: 'Command', section: 'Results', highlights: [], actions: [{ id: 'open', label: 'Open Command', keys: ['Enter'] }] }));
  const answers = {
    info: () => info,
    search: ({ query }) => rows(query),
    run: async ({ id, values }) => { const done = await post('/run', { id: id.split('/')[1], values }); return done.kind === 'view' ? { kind: 'view', value: `extensions/${done.value}` } : done; },
    icon: ({ id }) => post('/icon', { id: id.split('/')[1] }),
    feature_call: ({ method, args }) => post('/call', { method, args }),
    hide: () => emit('panel-hidden'),
  };
  window.__TAURI__ = {
    core: { invoke: async (name, args = {}) => { try { return await answers[name]?.(args); } catch (e) { throw String(e); } } },
    event: { listen: async (event, fn) => { const l = [event, fn]; listeners.push(l); return () => listeners.splice(listeners.indexOf(l), 1); } },
    window: { getCurrentWindow: () => ({ label: 'panel' }) },
  };
  /** For tests: what the app does when the panel opens on a view, or loses the keyboard. */
  window.openPanel = (view = 'root') => emit('panel-reset', { view, query: '' });
  window.blurPanel = () => emit('panel-hidden');
  window.hostCalls = [];
  let from = 0;
  (async function poll() {
    try {
      const r = await post('/events', { from });
      from = r.at;
      for (const call of r.calls) {
        const [, event, payload] = /^emit: (\w+) (.*)$/s.exec(call) ?? [];
        if (event) { emit('feature', { area: 'extensions', event, payload: JSON.parse(payload) }); continue; }
        window.hostCalls.push(call);
        if (call.startsWith('show_view: ')) openPanel(`extensions/${call.slice(11)}`);
        if (call === 'hide_panel') blurPanel();
      }
    } catch { /* The example was stopped. */ }
    setTimeout(poll, 40);
  })();
})();
