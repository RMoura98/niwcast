'use strict';
// Asks before a link from another app or a web page runs a command. After Tinycast (AGPL-3.0): the deep link prompt.
async function draw() {
  const link = await ctx.call('link');
  if (!link) { ctx.close(); return; }
  const state = await ctx.call('state');
  useTheme(state);
  await niwcast.language.use(state.language);
  const answer = (value) => ctx.call('answerLink', { id: link.id, answer: value }).catch(() => ctx.close());
  const no = button('Cancel', () => answer(null));
  document.getElementById('link').replaceChildren(
    el('div', {}, el('h1', { id: 'link-title' }, `Run “${link.title}”?`), el('p', {}, 'A link from another app or a web page wants to run this command.')),
    link.text ? el('p', { class: 'text' }, raw(link.text)) : '',
    el('div', { class: 'l-end' }, no, button('Always Allow', () => answer('always')), button('Run Once', () => answer('once'), { main: true })),
  );
  // Cancel has the focus, so an Enter meant for another window runs nothing.
  no.focus();
  onkeydown = (e) => { if (e.key === 'Escape') answer(null); };
}
ctx.on('link', draw);
draw().catch(() => ctx.close());
