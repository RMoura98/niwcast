'use strict';
// The small message near the bottom of the screen. Look ported from Tinycast (AGPL-3.0): Tinycast/Windows/HUD/MessageHUDView.swift
const MARKS = { success: 'M4 9.500 7.500 13 14 5.500', danger: 'M9 3.500v6.500M9 13.800v.1', info: 'M9 8v6M9 4.200v.1' };
window.__TAURI__.event.listen('toast', ({ payload }) => {
  const box = document.getElementById('toast');
  // An empty one is the end of it: the page fades, then the app hides the window.
  if (!payload) return box.classList.add('leave');
  const mark = document.createElementNS('http://www.w3.org/2000/svg', 'svg'), line = document.createElementNS(mark.namespaceURI, 'path'), text = document.createElement('span');
  mark.setAttribute('viewBox', '0 0 18 18');
  mark.setAttribute('aria-hidden', 'true');
  line.setAttribute('d', MARKS[payload.tone] ?? MARKS.info);
  mark.append(line);
  text.textContent = tr(payload.message);
  box.className = MARKS[payload.tone] ? payload.tone : 'info';
  box.replaceChildren(mark, text);
  box.hidden = false;
});
