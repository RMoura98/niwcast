// A question over the page, before anything is deleted or added. True for yes.
export function ask(parent, { title, message, confirm, danger = true }) {
  return new Promise((resolve) => {
    const before = document.activeElement;
    const make = (tag, text, props) => Object.assign(document.createElement(tag), { textContent: text, ...props });
    const box = make('div', '', { className: 'question' });
    box.setAttribute('role', 'alertdialog');
    box.setAttribute('aria-label', title);
    const no = make('button', tr('Cancel'), { type: 'button' }), yes = make('button', confirm, { type: 'button', className: danger ? 'danger' : 'main' });
    const buttons = make('div', '', { className: 'buttons' });
    buttons.append(no, yes);
    box.append(make('p', title, { className: 'question-title' }), make('p', message), buttons);
    const shade = make('div', '', { className: 'shade' });
    shade.append(box);

    const done = (answer) => {
      removeEventListener('keydown', key, true);
      watch.disconnect();
      shade.remove();
      if (before?.isConnected) before.focus();
      resolve(answer);
    };
    // Every key belongs to the question while it is open.
    const key = (e) => {
      e.stopImmediatePropagation();
      if (e.altKey && e.key === 'F4') return;
      e.preventDefault();
      if (e.key === 'Escape') done(false);
      // A held Enter picked "delete" and must not answer too.
      else if (e.key === 'Enter' || e.key === ' ') { if (!e.repeat) done(document.activeElement !== no); }
      else if (['Tab', 'ArrowLeft', 'ArrowRight'].includes(e.key)) (document.activeElement === no ? yes : no).focus();
    };
    // The page went to another view: that is a no.
    const watch = new MutationObserver(() => { if (!shade.isConnected) done(false); });
    addEventListener('keydown', key, true);
    shade.onmousedown = (e) => { e.preventDefault(); e.stopPropagation(); if (e.target === shade) done(false); };
    no.onclick = () => done(false);
    yes.onclick = () => done(true);
    parent.append(shade);
    watch.observe(document.body, { childList: true, subtree: true });
    yes.focus();
  });
}
