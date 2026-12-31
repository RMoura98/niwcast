import { api } from './page.js';
import { el } from './preview.js';

const box = el('div', 'box-level'), picture = el('div'), words = el('p'), bar = el('div', 'bar'), fill = el('i'), read = el('span'), level = el('div', 'level');
bar.append(fill);
level.append(bar, read);
box.append(picture, level, words);
box.setAttribute('role', 'status');
document.body.append(box);

function draw(v) {
  if (!v) return;
  const silent = v.muted || v.percent === 0;
  picture.replaceChildren(api.icon(v.microphone ? (v.muted ? 'micoff' : 'mic') : silent ? 'mute' : 'volume'));
  picture.className = v.microphone && v.muted ? 'off' : '';
  level.hidden = !!v.microphone;
  words.hidden = !v.microphone;
  words.textContent = v.muted ? tr('Microphone Muted') : tr('Microphone Unmuted');
  fill.style.width = `${v.muted ? 0 : v.percent}%`;
  read.textContent = v.muted ? tr('Muted') : `${v.percent}%`;
}
api.on('volume-box', draw);
api.call('volumeBox').then(draw);
