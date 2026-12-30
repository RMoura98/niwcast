// Examples for the panel illustration. Sample data only.
const $ = id => document.getElementById(id);
const row = ([name, color, letter, kind], i) =>
  `<div class="row${i ? '' : ' sel'}"><b class="ico" style="background:${color}">${letter}</b><span>${name}</span><em>${kind}</em></div>`;
const teal = '#0f766e';
const demos = [
  { name: 'Apps', query: 'vis', action: 'Open Application',
    html: '<small>Results</small>' + [['Visual Studio Code', '#1677c7', 'V', 'Application'], ['Visual Studio', '#7a45c4', 'V', 'Application']].map(row).join('') },
  { name: 'Calculator', query: '12*(3+4)', action: 'Copy Answer',
    html: '<small>Calculator</small><div class="calc"><span>12×(3+4)</span><i></i><span>84</span></div>' },
  { name: 'Clipboard', query: '', action: 'Paste to Active App',
    html: '<small>Recent</small>' + [['Meeting moved to 15:00, room 2', teal, 'T', 'Just now'], ['https://github.com', teal, 'L', '4 min ago'], ['Thanks, that works for me', teal, 'T', '20 min ago']].map(row).join('') },
  { name: 'Emoji', query: '', action: 'Paste to Active App',
    html: '<small>Smileys and symbols</small><div class="grid">' + [...'😀😂😍🤔😎🥳👍🙏🔥✨🎉🚀💡✅🌍🎵🍕🌱😴🤝👀💪📌🏆'].map((e, i) => `<span${i ? '' : ' class="sel"'}>${e}</span>`).join('') + '</div>' },
  { name: 'Quicklinks', query: 'g rust traits', action: 'Open',
    html: '<small>Quicklinks</small>' + [['Search Google for “rust traits”', teal, 'G', 'Quicklink']].map(row).join('') },
];
const hints = { Clipboard: 'Search what you copied', Emoji: 'Search emoji and symbols' };

$('dock').innerHTML = demos.map((d, i) => `<button type="button" id="demo-${i}">${d.name}</button>`).join('');
const buttons = [...$('dock').children];
const show = i => {
  const d = demos[i];
  $('query').textContent = d.query;
  $('hint').textContent = hints[d.name] || '';
  $('action').textContent = d.action;
  $('list').innerHTML = d.html;
  buttons.forEach((b, j) => b.setAttribute('aria-pressed', j === i));
};
buttons.forEach((b, i) => b.addEventListener('click', () => show(i)));
show(0);
