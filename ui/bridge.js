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
  // A feature's own window follows the panel's light or dark look.
  if (window.__TAURI__.window?.getCurrentWindow().label.startsWith('f-')) {
    const light = matchMedia('(prefers-color-scheme: light)');
    const look = async () => {
      const { appearance } = await invoke('info');
      document.documentElement.dataset.theme = appearance === 'system' ? (light.matches ? 'light' : 'dark') : appearance;
    };
    light.addEventListener('change', look);
    listen('look-changed', look);
    look();
  }
  window.niwcast = { ...window.niwcast, feature };
})();
