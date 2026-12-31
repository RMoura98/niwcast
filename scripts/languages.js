// Finds English that a page forgot to translate, and words that don't fit. It returns only words of the app itself.
globalThis.words = (() => {
  // A word that the list would change is still English, unless it is a name of the made-up content.
  const forgotten = (text) => text && tr(text) !== text && !/^(Search (GitHub|Google|Wikipedia|YouTube)|Argument|Calculator|Notepad|Words inside the proof file)$/.test(text);
  const before = {};
  const shown = (node) => { const box = node.getBoundingClientRect(); return box.width > 0 && box.height > 0; };
  function* texts(root = document.body) {
    const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    while (walk.nextNode()) {
      const node = walk.currentNode, text = node.data.trim();
      if (text && !/^(SCRIPT|STYLE|KBD|TEXTAREA|OPTION)$/.test(node.parentNode.tagName) && shown(node.parentNode)) yield [node.parentNode, text];
    }
  }
  return {
    // `fits` is false where a cut text could be a window's title. With a name for the page, English counts only if that page showed it when it
    // was in English: a translated text can look like English to the list.
    look(fits = true, page) {
      const english = new Set(), cut = new Set(), all = new Set();
      let count = 0;
      for (const [node, text] of texts()) {
        count++;
        all.add(text);
        if (forgotten(text)) english.add(text);
        if (fits && node.scrollWidth > node.clientWidth + 1 && getComputedStyle(node).overflowX !== 'visible' && node.clientWidth) cut.add(text);
      }
      for (const node of document.querySelectorAll('[placeholder], [aria-label], [title]')) {
        for (const name of ['placeholder', 'aria-label', 'title']) { const text = node.getAttribute(name); all.add(`${name}: ${text}`); if (forgotten(text)) english.add(`${name}: ${text}`); }
      }
      if (page && niwcast.language.code === 'en') before[page] = all;
      if (page && before[page]) english.forEach((text) => before[page].has(text) || english.delete(text));
      return JSON.stringify({ code: niwcast.language.code, count, english: [...english], cut: [...cut].map((t) => t.slice(0, 60)) });
    },
    pages: () => [...pages.keys()].filter((name) => !/camera|confirm/.test(name)).sort().join('|'),
    async open(name) { await open(name); await new Promise((done) => setTimeout(done, 350)); return this.look(!/^navigation/.test(name)); },
    // The command's id by its name in the language, and by its English name.
    async found(name) {
      const find = async (query) => (await invoke('search', { view: 'root', query, filter: 'all' }))[0]?.id;
      return JSON.stringify({ own: await find(tr(name)), english: await find(name), said: tr(name) });
    },
  };
})();
'ready'
