// The views of the extensions feature: a running command, the store, and what is installed.
import { CommandView } from './command.js';
import { ManagePage, StorePage } from './library.js';

// Extensions may pick other colours and icons for a light look, so they are told which one it is.
const tellLook = () => window.niwcast?.feature?.('extensions').call('look', { light: document.documentElement.dataset.theme === 'light' }).catch(() => {});
tellLook();
new MutationObserver(tellLook).observe(document.documentElement, { attributeFilter: ['data-theme'] });

const view = (placeholder, Kind) => {
  let page = null;
  return {
    placeholder,
    // A box of our own: the app gives every direct child of the root its full height.
    mount(root, ctx) {
      const box = document.createElement('div');
      box.className = 'page';
      root.replaceChildren(box);
      page = new Kind(box, ctx);
    },
    query(text) { page?.query(text); },
    key(event) { return page?.key(event) ?? false; },
    back() { return page?.back() ?? false; },
    unmount() { page?.unmount(); page = null; },
  };
};

export default {
  command: view('Search…', CommandView),
  store: view('Search for an extension, or paste a GitHub link', StorePage),
  manage: view('Search installed extensions', ManagePage),
};
