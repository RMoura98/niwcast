'use strict';
// The bars are ported from Tinycast: Tinycast/Features/Dictation/UI/DictationPanel.swift
(() => {
  const BARS = 21;
  const ctx = niwcast.feature('dictation');
  const capsule = document.querySelector('.capsule');
  const wave = document.getElementById('wave');
  const bars = Array.from({ length: BARS }, () => wave.appendChild(document.createElement('i')));
  const button = (id, icon) => {
    const b = document.getElementById(id);
    b.append(ctx.icon(icon));
    // Without this a click would take the keyboard from the program that gets the text.
    b.addEventListener('mousedown', (e) => e.preventDefault());
    b.addEventListener('click', () => ctx.call(id));
  };
  button('cancel', 'close');
  button('finish', 'check');

  const edge = (i) => Math.min(i, BARS - 1 - i);
  const draw = (levels, height, opacity) => bars.forEach((bar, i) => {
    bar.style.height = `${3 + height * levels[i]}px`;
    bar.style.opacity = 0.4 + 0.6 * opacity(i);
  });
  const listen = (levels) => draw(levels.map((level, i) => {
    const e = Math.min(1, edge(i) / 4);
    return level * (0.2 + 0.8 * e * e * (3 - 2 * e));
  }), 25, (i) => Math.min(1, edge(i) / 3));

  let phase = 'listening';
  const still = matchMedia('(prefers-reduced-motion: reduce)');
  let last = 0;
  const work = (now) => {
    if (phase !== 'transcribing') return;
    if (now - last >= 33) {
      last = now;
      const center = (still.matches ? 0.5 : (now % 1200) / 1200) * 28 - 4;
      const levels = bars.map((_, i) => Math.max(0, 1 - Math.abs(i - center) / 4));
      draw(levels, 9, (i) => levels[i]);
    }
    if (!still.matches) requestAnimationFrame(work);
  };
  const show = (next) => {
    if (next === phase) return;
    phase = next;
    capsule.classList.toggle('busy', phase === 'transcribing');
    capsule.setAttribute('aria-label', phase === 'transcribing' ? tr('Transcribing dictation') : tr('Dictation listening'));
    if (phase === 'transcribing') requestAnimationFrame(work);
  };

  listen(new Array(BARS).fill(0));
  ctx.on('levels', (levels) => { if (phase === 'listening') listen(levels); });
  ctx.on('phase', show);
  // The recording may be over before this page has loaded.
  ctx.call('state').then((state) => (state === 'idle' ? ctx.close() : show(state)));
})();
