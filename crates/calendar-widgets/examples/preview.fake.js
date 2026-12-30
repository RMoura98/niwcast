// Stands in for the app's own calls, and for what only Windows can answer.
'use strict';
{
  const listeners = [];
  // What only Windows can answer. A page may put its own values here.
  window.fake = {
    media: () => ({ app: 'player', title: 'A song with quite a long title', artist: 'Some Artist', playing: true, position: 61, duration: 225, rate: 1, canToggle: true, canNext: true, canPrevious: true }),
    artwork: () => null,
    metrics: () => {
      const t = Date.now() / 1000, wave = (a, b) => 0.5 + 0.4 * Math.sin(t / a) * Math.cos(t / b);
      return { cpu: { user: wave(3, 5) * 0.5, system: 0.08 }, memory: { used: (11 + wave(9, 4)) * 2 ** 30, total: 32 * 2 ** 30 }, rates: { down: wave(2, 7) * 4e6, up: wave(3, 4) * 6e5 }, starts: false };
    },
  };
  window.asked = [];
  window.emitted = (event, payload) => listeners.forEach((fn) => fn({ payload: { area: 'calendar-widgets', event, payload } }));
  window.__TAURI__ = {
    core: {
      async invoke(command, { method, args, height } = {}) {
        if (command === 'info') return { appearance: new URLSearchParams(location.search).get('look') ?? 'dark' };
        if (command === 'fit_window') { window.fitted = height; return null; }
        window.asked.push([method, args]);
        if (window.fake[method]) return window.fake[method](args);
        const r = await fetch('/call', { method: 'POST', body: JSON.stringify({ method, args }) });
        if (!r.ok) throw await r.text();
        return r.json();
      },
    },
    event: { async listen(_, fn) { listeners.push(fn); return () => listeners.splice(listeners.indexOf(fn), 1); } },
    window: { getCurrentWindow: () => ({ label: 'f-preview', close: () => { window.windowClosed = true; } }) },
  };
}
