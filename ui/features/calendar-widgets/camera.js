// The camera window: a mirror that takes a photo, or a last look before joining a meeting.
// Behaviour follows Tinycast (AGPL-3.0): Tinycast/Features/Camera
import { h } from './cards.js';

const ctx = niwcast.feature('calendar-widgets');
const root = document.getElementById('camera');
const video = h('video');
video.muted = true;
video.playsInline = true;
const REASONS = {
  NotAllowedError: tr('Niwcast can’t use the camera. Allow it in Windows Settings, Privacy & security, Camera, then open this again.'),
  NotFoundError: tr('No camera found. Connect one and open this again.'),
  NotReadableError: tr('Another app is using the camera. Close it there and open this again.'),
};
let info, stream, cameras = [], problem = '', shown = false, closing = false, busy = false, opened = 0;
const remembered = (key) => { try { return localStorage.getItem(`camera.${key}`); } catch { return null; } };
const remember = (key, value) => { try { localStorage.setItem(`camera.${key}`, value); } catch { /* Only a preference. */ } };
let mirrored = remembered('mirrored') !== 'false';

// The window is hidden until it has its height, so nobody has to watch the camera start.
const show = () => { if (!shown) { shown = true; opened = performance.now(); ctx.fit(root); } };
const stopCamera = () => { stream?.getTracks().forEach((t) => t.stop()); stream = null; video.srcObject = null; };
async function finish(join = false) {
  if (closing) return;
  closing = true;
  stopCamera(); // First, so the camera's light is out before the window is gone.
  try { await ctx.call('cameraDone', { join }); } catch { /* Closing matters more. */ }
  ctx.close();
}

async function startCamera(id) {
  const old = stream;
  try {
    const size = { width: { ideal: 1920 }, height: { ideal: 1080 } };
    // Many cameras can't open twice, so the old one goes first.
    old?.getTracks().forEach((t) => t.stop());
    const pick = (deviceId) => navigator.mediaDevices.getUserMedia({ video: { ...size, ...(deviceId && { deviceId: { exact: deviceId } }) }, audio: false });
    // The camera used last time may have been unplugged since.
    const next = await pick(id).catch((e) => { if (id && ['OverconstrainedError', 'NotFoundError'].includes(e.name)) return pick(); throw e; });
    if (closing) return next.getTracks().forEach((t) => t.stop());
    stream = next;
    const [track] = stream.getVideoTracks();
    track.onended = () => { stopCamera(); problem = tr('The camera was disconnected.'); render(); };
    video.srcObject = stream;
    await video.play();
    problem = '';
    remember('device', track.getSettings().deviceId ?? '');
    cameras = (await navigator.mediaDevices.enumerateDevices()).filter((d) => d.kind === 'videoinput');
  } catch (e) {
    stopCamera();
    problem = REASONS[e.name] ?? tr('The camera didn’t start. Open this again to retry.');
  }
  render();
  show();
}
function switchCamera() {
  const now = stream?.getVideoTracks()[0].getSettings().deviceId;
  const next = cameras[(cameras.findIndex((c) => c.deviceId === now) + 1) % cameras.length];
  if (next) startCamera(next.deviceId);
}

async function takePhoto() {
  if (!stream || busy) return;
  busy = true;
  const canvas = h('canvas');
  [canvas.width, canvas.height] = [video.videoWidth, video.videoHeight];
  const paint = canvas.getContext('2d');
  // The photo is what the person framed, so it's mirrored along with the preview.
  if (mirrored) { paint.translate(canvas.width, 0); paint.scale(-1, 1); }
  paint.drawImage(video, 0, 0);
  let ok = true;
  try {
    const png = new Promise((done, fail) => canvas.toBlob((b) => (b ? done(b) : fail(new Error('empty'))), 'image/png'));
    await navigator.clipboard.write([new ClipboardItem({ 'image/png': png })]);
  } catch { ok = false; }
  await ctx.call('photo', { ok }).catch(() => {});
  if (ok) return finish();
  busy = false;
}

const untilStart = () => {
  const m = Math.ceil((info.start - Date.now()) / 60_000);
  return m > 0 ? tr`in ${m} min` : tr('Now');
};
function render() {
  if (closing) return;
  const button = (label, key, cls, run) => {
    const b = h('button', cls, label, key ? h('kbd', '', key) : null);
    b.type = 'button';
    b.onclick = run;
    return b;
  };
  const join = info.mode === 'join';
  const mirror = button(tr('Mirror'), '', '', () => { mirrored = !mirrored; remember('mirrored', mirrored); render(); });
  mirror.setAttribute('aria-pressed', String(mirrored));
  video.classList.toggle('mirrored', mirrored);
  const stage = info.camera ? h('div', 'cw-stage', stream ? video : h('p', '', problem || tr('Starting the camera…')))
    : h('div', 'cw-ask', h('b', '', tr`Join ${info.title}?`), h('span', '', `${untilStart()} · ${info.when} · ${info.provider}`));
  const live = info.camera && stream;
  root.replaceChildren(stage, h('div', 'cw-controls', live ? mirror : null, live && cameras.length > 1 ? button(tr('Switch Camera'), '', '', switchCamera) : null,
    h('span', 'gap', join && info.camera ? `${info.title} · ${untilStart()}` : ''),
    button(join ? tr('Not Now') : tr('Close'), 'Esc', '', () => finish()),
    join ? button(tr('Join'), '↵', 'main', () => finish(true)) : live ? button(tr('Take Photo'), '↵', 'main', takePhoto) : null));
  if (live && video.paused) video.play().catch(() => {});
}

addEventListener('keydown', (e) => {
  if (e.key === 'Escape') { e.preventDefault(); finish(); }
  // A key still held from the launcher must not answer the question.
  else if (e.key === 'Enter' && !e.repeat && performance.now() - opened > 400) { e.preventDefault(); if (info?.mode === 'join') finish(true); else takePhoto(); }
});
// Clicking elsewhere closes the mirror. Windows' own permission question also takes the focus, so only once video is live.
// Before joining, that means Not Now. The question without a camera stays, since it opens by itself.
addEventListener('blur', () => { if (stream && shown && !busy) finish(); });
addEventListener('pagehide', stopCamera);
document.addEventListener('contextmenu', (e) => e.preventDefault());

info = await ctx.call('camera');
opened = performance.now();
root.classList.toggle('asking', !info.camera);
render();
if (info.camera) {
  startCamera(remembered('device'));
  // Windows' question about the camera needs a window to belong to, and a slow camera an explanation.
  navigator.permissions?.query({ name: 'camera' }).then((p) => { if (p.state === 'prompt') show(); }, () => {});
  setTimeout(show, 3000);
} else show();
if (info.mode === 'join') setInterval(render, 20_000);
