'use strict';
// What a feature's page may do. Load icons.js first if the page shows icons.
(() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const feature = (area) => ({
    call: (method, args = {}) => invoke('feature_call', { area, method, args }),
    /** Returns a function that stops listening. */
    on(event, fn) {
      let stopped = false;
      const off = listen('feature', ({ payload: p }) => { if (!stopped && p.area === area && p.event === event) fn(p.payload); });
      return () => { stopped = true; off.then((f) => f()); };
    },
    icon: (name) => window.niwcast.drawing(name),
    close: () => window.__TAURI__.window.getCurrentWindow().close(),
  });
  window.niwcast = { ...window.niwcast, feature };
})();
