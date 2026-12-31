'use strict';
// Asks before a link from another app or a web page runs a command. After Tinycast (AGPL-3.0):
// Features/DeepLinks/UI/DeepLinkCoordinator.swift (askConsent) and Windows/Dialog.
let link = null;
let shownAt = 0;
function answer(value) {
  const { id } = link;
  ctx.call('answerLink', { id, answer: value }).catch(() => ctx.close());
}
async function draw() {
  link = await ctx.call('link');
  if (!link) { ctx.close(); return; }
  const state = await ctx.call('state');
  useTheme(state);
  await niwcast.language.use(state.shownLanguage);
  const known = link.symbol && NIWCAST_ICONS[link.symbol];
  const own = window.niwcast.SHAPES?.[link.symbol];
  const icon = known ? drawing(link.symbol) : own ? ctx.icon(link.symbol) : /^[^\x00-\x7f]/.test(link.symbol) ? raw(link.symbol) : drawing('link');
  const no = button('Cancel', () => answer(null));
  const main = document.getElementById('link');
  main.firstElementChild.replaceChildren(...dialogParts({
    icon,
    title: `Run “${link.title}” from a link?`,
    text: link.text ? `An app or web page asked Niwcast to run this with “${link.text}”. Allow only links you trust.` : 'An app or web page asked Niwcast to run this. Allow only links you trust.',
    buttons: [button('Always Allow', () => answer('always')), button('Run Once', () => answer('once')), no],
  }));
  await document.fonts.ready;
  // Shows the window, just as tall as this.
  await ctx.fit?.(main);
  shownAt = Date.now();
  // Cancel has the focus, so an Enter meant for another window runs nothing.
  no.focus({ focusVisible: true });
}
addEventListener('keydown', (e) => {
  if (e.key === 'Escape' && link) answer(null);
  const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
  if (!step) return;
  const all = [...document.querySelectorAll('.d-buttons button')];
  all[(all.indexOf(document.activeElement) + step + all.length) % all.length]?.focus({ focusVisible: true });
});
// Going elsewhere is a no, as in Tinycast. A browser may take the keyboard back for a moment while the link opens.
addEventListener('blur', () => { if (link && Date.now() - shownAt > 800) answer(null); });
addEventListener('mousedown', (e) => { if (link && !e.target.closest('.d-box')) answer(null); });
ctx.on('link', draw);
draw().catch(() => ctx.close());
