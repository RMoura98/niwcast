// What a file looks like, for the pane beside the list and for the Quick Look window.
export const el = (tag, cls, text) => {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text != null) node.textContent = text;
  return node;
};
const picture = (src) => {
  const img = el('img');
  img.alt = '';
  img.src = src;
  return img;
};

/** `p` is the answer of `preview`. `large` plays at once and draws sharper pages. */
export function stage(p, path, api, large = false) {
  const box = el('div', 'stage');
  const still = () => box.replaceChildren(p?.image ? picture(p.image) : api.icon(p?.isDir ? 'folder' : 'file'));
  if (p?.media) {
    const player = el(p.media.kind);
    player.controls = true;
    player.preload = 'metadata';
    player.autoplay = large;
    player.disablePictureInPicture = true;
    player.setAttribute('controlslist', 'nodownload noremoteplayback');
    if (p.image) player.poster = p.image;
    player.onerror = still; // A format the page can't play.
    player.src = p.media.url;
    if (p.media.kind === 'audio') box.append(p.image ? picture(p.image) : api.icon('wave'));
    box.append(player);
  } else if (p?.pages) pages(box, p.pages, path, api, large);
  else if (p?.text != null) box.append(el('pre', '', p.text));
  else still();
  return box;
}

/** Stops sound and lets go of the file. */
export function release(root) {
  for (const player of root?.querySelectorAll('audio, video') ?? []) {
    player.onerror = null;
    player.pause();
    player.removeAttribute('src');
    player.load();
  }
}

// Every page has its place at once, and is drawn when it comes near.
function pages(box, sizes, path, api, large) {
  const list = el('div', 'pages');
  list.tabIndex = -1;
  const near = new IntersectionObserver((entries) => {
    for (const { isIntersecting, target } of entries) {
      if (!isIntersecting) continue;
      near.unobserve(target);
      const width = Math.round(Math.min(target.clientWidth * devicePixelRatio, large ? 2000 : 1000));
      api.call('pdfPage', { path, page: target.page, width }).then((src) => { if (src) target.append(picture(src)); }, () => {});
    }
  }, { root: list, rootMargin: '400px' });
  sizes.forEach(([w, h], i) => {
    const page = el('div', 'page');
    page.page = i;
    page.style.aspectRatio = `${w} / ${h}`;
    list.append(page);
    near.observe(page);
  });
  box.append(list);
}
