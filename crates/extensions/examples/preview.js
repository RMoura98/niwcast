import views from './view.js';
const post = async (p, b) => { const r = await (await fetch(p, { method: 'POST', body: JSON.stringify(b) })).json(); if ('error' in r) throw r.error; return r.ok ?? r; };
const root = document.querySelector('#list'), q = document.querySelector('#query'), st = document.querySelector('#status'), hints = document.querySelector('#hints');
let view, ons = [], actions = [];
const ctx = {
  call: (method, args = {}) => post('/call', { method, args }), on(ev, fn) { const o = [ev, fn]; ons.push(o); return () => { ons = ons.filter((x) => x !== o); }; },
  close() { window.closedPanel = true; }, open: (v) => show(v), back() {}, setQuery(t) { q.value = t; view?.query(t, ctx); }, status(t, e) { st.textContent = t; st.className = e ? 'error' : ''; },
  icon: (n) => window.niwcast.drawing(n), actions(a) { actions = a; window.actions = a; hints.textContent = a.map((x) => x.label + (x.keys.length ? ` (${x.keys.join('+')})` : '')).slice(0, 5).join('  |  '); }, searchVisible(v) { q.style.visibility = v ? '' : 'hidden'; if (v && !document.activeElement?.closest('.cover')) q.focus(); },
};
window.show = (name) => { view?.unmount(); ons = []; const fresh = root.cloneNode(false); fresh.className = 'custom f-extensions'; root.replaceChildren(); root.className = 'custom f-extensions'; view = views[name]; q.placeholder = view.placeholder; q.value = ''; view.mount(root, ctx); view.query('', ctx); };
window.runCommand = async (id) => show(await post('/run', { id }));
window.action = (i) => actions[i].run();
q.oninput = () => view.query(q.value, ctx);
addEventListener('keydown', (e) => { if (e.key === 'Escape') { view.back(ctx); return; } if (view.key(e, ctx)) { e.preventDefault(); return; } if (e.key === 'Enter' && actions[0]) actions[0].run(); });
let from = 0; (async function poll() { try { const r = await post('/events', { from }); from = r.at; for (const c of r.calls) { const m = /^emit: (\w+) (.*)$/s.exec(c); if (m) ons.filter((o) => o[0] === m[1]).forEach((o) => o[1](JSON.parse(m[2]))); } } catch {} setTimeout(poll, 40); })();
show('store');
