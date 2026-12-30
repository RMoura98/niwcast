// Stands in for Tauri in the browser preview. The app's real icons.js and bridge.js run on top of it.
{
const models = [
  { id: 'small', name: 'Parakeet Small', summary: '25 languages', downloadBytes: 5e8, installed: false, progress: null },
  { id: 'tiny', name: 'Whisper Tiny', summary: '', downloadBytes: 8e7, installedBytes: 8e7, installed: true, progress: null },
];
const dictation = (method, { id } = {}) => {
  const model = models.find((m) => m.id === id);
  if (method === 'download') model.progress = { received: 2e8, unpacking: false };
  if (method === 'cancelDownload') model.progress = null;
  if (method === 'remove') model.installed = false;
  return { models };
};
window.__TAURI__ = {
  core: { invoke: async (_, { area, method, args } = {}) => {
    if (!area) return { appearance: 'dark' };
    if (area === 'dictation') return dictation(method, args);
    const r = await fetch('/call', { method: 'POST', body: JSON.stringify({ method, args }) });
    const v = await r.json();
    if (v.error) throw v.error;
    return v.ok;
  } },
  event: { listen: async (_, fn) => { window.fire = (event, payload) => fn({ payload: { area: 'settings', event, payload } }); return () => {}; } },
  window: { getCurrentWindow: () => ({ label: 'f-settings-preview', close: () => { window.closed_ = true; } }) },
};
}
