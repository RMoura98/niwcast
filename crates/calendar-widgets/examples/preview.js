// Stands in for the panel around a view: preview.html?view=<name>.
const views = await import('/features/calendar-widgets/view.js');
const name = new URLSearchParams(location.search).get('view') ?? 'home';
const feature = window.niwcast.feature('calendar-widgets');
const $ = (id) => document.getElementById(id);
let list = [], focused = false;
const ctx = { ...feature, back() {}, open: (v) => { window.opened = v; }, setQuery: (t) => { $('query').value = t; }, searchVisible() {},
  status: (t, bad) => { $('status').textContent = t; $('status').className = bad ? 'error' : ''; },
  actions: (a) => { list = window.actions = a; $('actions-button').textContent = a[0]?.label ?? ''; } };
const home = name === 'home', view = home ? views.home : views.default[name], root = document.createElement('div');
if (home) $('strips').append(root);
root.classList.add('f-calendar-widgets');
if (!home) { $('list').classList.add('custom'); $('list').append(root); $('query').placeholder = view.placeholder; }
view.mount(root, ctx);
view.query?.('', ctx);
$('query').oninput = () => view.query?.($('query').value, ctx);
addEventListener('keydown', (e) => {
  if (home && !focused) { focused = e.key === 'ArrowUp' && view.focus(ctx); return; }
  if (view.key?.(e, ctx)) e.preventDefault();
  else if (home) focused &&= e.key !== 'ArrowDown';
  else if (e.key === 'Enter') list[0]?.run();
});
window.view = view;
