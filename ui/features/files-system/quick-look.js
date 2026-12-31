import { api } from './page.js';
import { el, release, stage } from './preview.js';

const bar = el('header'), name = el('strong'), facts = el('span');
bar.setAttribute('data-tauri-drag-region', '');
const close = el('button');
close.type = 'button';
close.setAttribute('aria-label', tr('Close'));
close.append(api.icon('close'));
close.onclick = () => api.call('closeQuickLook');
bar.append(close, name, facts);
document.body.append(bar);

let ticket = 0, now = null;
async function show() {
  const mine = ++ticket;
  const p = await api.call('quickLookFile').catch(() => null);
  if (mine !== ticket) return;
  if (!p) return api.close();
  release(now);
  name.textContent = document.title = p.name;
  facts.textContent = [p.type, p.size, p.online && tr('Online only')].filter(Boolean).join(' · ');
  const next = stage(p, p.path, api, true);
  if (now) now.replaceWith(next); else document.body.append(next);
  now = next;
}
// Only if a click gave this window the keyboard.
document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape' || (e.ctrlKey && e.key.toLowerCase() === 'y')) { e.preventDefault(); api.call('closeQuickLook'); }
});
api.on('quick-look', show);
show();
