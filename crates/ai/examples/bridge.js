// Stands in for the app's bridge.js while a page is previewed in a browser.
(() => {
  const heard = [];
  new EventSource('/events').onmessage = (e) => { const m = JSON.parse(e.data); (window.told ??= []).push(m.app ? m : m.event); heard.forEach((h) => h(m)); };
  const post = async (path, body) => {
    const r = await (await fetch(path, { method: 'POST', body: JSON.stringify(body) })).json();
    if ('error' in r) throw r.error;
    return r.value;
  };
  window.niwcast = {
    ...window.niwcast, post, heard,
    feature: () => ({
      call: (method, args = {}) => post('/call', { method, args }),
      on(event, fn) { const h = (m) => m.event === event && fn(m.payload); heard.push(h); return () => heard.splice(heard.indexOf(h), 1); },
      icon: (name) => window.niwcast.drawing(name), close: () => { document.body.dataset.closed = 1; },
    }),
  };
})();
