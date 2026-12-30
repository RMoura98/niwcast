// What this area's own windows share: the look of the app.
const { invoke } = window.__TAURI__.core;
const light = matchMedia('(prefers-color-scheme: light)');
let wanted = 'dark';
const paint = () => { document.documentElement.dataset.theme = wanted === 'system' ? (light.matches ? 'light' : 'dark') : wanted; };
const look = () => invoke('info').then((i) => { wanted = i.appearance ?? 'dark'; paint(); }).catch(() => {});
light.addEventListener('change', paint);
window.__TAURI__.event.listen('look-changed', look);
document.addEventListener('contextmenu', (e) => e.preventDefault());
look();
export const api = window.niwcast.feature('files-system');
