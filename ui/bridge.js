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
    /** For a window opened with height 0: keeps it as tall as `element`, whose own height must not follow the window. */
    fit(element) {
      const size = () => invoke('fit_window', { height: element.getBoundingClientRect().height });
      size(); // A hidden window may not draw, and then the observer stays silent.
      new ResizeObserver(size).observe(element);
    },
    close: () => window.__TAURI__.window.getCurrentWindow().close(),
  });
  const icon = (path) => `<svg viewBox="0 0 10 10" aria-hidden="true"><path d="${path}"/></svg>`;
  const SHAPES = { minimize: 'M0 5.5h10', maximize: 'M.5.5h9v9h-9z', restore: 'M.5 2.5h7v7h-7zM2.5 2.5v-2h7v7h-2', close: 'M0 0l10 10M10 0L0 10' };
  /** Niwcast's own title bar. It sits beside the body, so a page's layout never meets it. */
  function drawBar({ title, resizable }) {
    const own = window.__TAURI__.window.getCurrentWindow();
    const bar = document.createElement('div');
    bar.id = 'window-bar';
    bar.setAttribute('data-tauri-drag-region', '');
    const name = document.createElement('span');
    name.textContent = title;
    name.setAttribute('data-tauri-drag-region', '');
    const button = (id, label, run) => {
      const b = document.createElement('button');
      Object.assign(b, { type: 'button', tabIndex: -1, className: id, innerHTML: icon(SHAPES[id]) });
      b.setAttribute('aria-label', label);
      b.onclick = run;
      return b;
    };
    const max = resizable && button('maximize', 'Maximize', () => own.toggleMaximize());
    bar.append(name, ...[button('minimize', 'Minimize', () => own.minimize()), max, button('close', 'Close', () => own.close())].filter(Boolean));
    document.documentElement.append(bar);
    document.documentElement.classList.add('barred');
    // On Windows an invisible window lies over this button, so that Windows can offer Snap Layouts. It says what the mouse does.
    if (max) own.listen('window-bar', ({ payload: p }) => {
      max.classList.toggle('hover', p.hover);
      max.innerHTML = icon(SHAPES[p.maximized ? 'restore' : 'maximize']);
      max.setAttribute('aria-label', p.maximized ? 'Restore' : 'Maximize');
    });
    const active = () => bar.classList.toggle('away', !document.hasFocus());
    addEventListener('focus', active);
    addEventListener('blur', active);
  }
  if (window.niwcastBar) addEventListener('DOMContentLoaded', () => drawBar(window.niwcastBar));

  // A feature's own window follows the panel's look: light or dark, glass, and whether things move.
  if (/^(f-|toast$)/.test(window.__TAURI__.window?.getCurrentWindow().label)) {
    const light = matchMedia('(prefers-color-scheme: light)');
    const look = async () => {
      const { appearance, glass, animations } = await invoke('info');
      document.documentElement.dataset.theme = appearance === 'system' ? (light.matches ? 'light' : 'dark') : appearance;
      // Only a window that was made see-through has something to show behind it.
      document.documentElement.toggleAttribute('data-glass', !!glass && !!window.niwcastGlass);
      document.documentElement.toggleAttribute('data-still', animations === false);
    };
    light.addEventListener('change', look);
    listen('look-changed', look);
    look();
  }
  window.niwcast = { ...window.niwcast, feature };
})();
