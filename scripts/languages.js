// Finds English that a page forgot to translate, and words that don't fit. It returns only words of the app itself.
globalThis.words = (() => {
  // A word that the list would change is still English, unless it is a name of the made-up content.
  const forgotten = (text) => text && tr(text) !== text && !/^(Search (GitHub|Google|Wikipedia|YouTube)|Argument|Calculator|Notepad|Words inside the proof file|Lisbon)$/.test(text);
  // Kept in the page's session, because the panel starts again with each language.
  const before = { get: (page) => JSON.parse(sessionStorage.getItem(`words ${page}`) ?? 'null'), set: (page, all) => sessionStorage.setItem(`words ${page}`, JSON.stringify([...all])) };
  const shown = (node) => { const box = node.getBoundingClientRect(); return box.width > 0 && box.height > 0; };
  function* texts(root = document.body) {
    const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    while (walk.nextNode()) {
      const node = walk.currentNode, text = node.data.trim();
      if (text && !/^(SCRIPT|STYLE|KBD|TEXTAREA|OPTION)$/.test(node.parentNode.tagName) && shown(node.parentNode)) yield [node.parentNode, text];
    }
  }
  return {
    // English counts only if the page showed the same when the app was in English: a translated text can look like English to the list.
    look(page) {
      const english = new Set(), cut = new Set(), all = new Set();
      let count = 0;
      for (const [node, text] of texts()) {
        count++;
        all.add(text);
        if (forgotten(text)) english.add(text);
        if (node.scrollWidth > node.clientWidth + 1 && getComputedStyle(node).overflowX !== 'visible' && node.clientWidth) cut.add(text);
        if (node.tagName === 'BUTTON' && node.scrollHeight > node.clientHeight + 6) cut.add(`${text} (button)`);
      }
      for (const node of document.querySelectorAll('[placeholder], [aria-label], [title]')) {
        for (const name of ['placeholder', 'aria-label', 'title']) { const text = node.getAttribute(name); all.add(`${name}: ${text}`); if (forgotten(text)) english.add(`${name}: ${text}`); }
      }
      if (page && niwcast.language.code === 'en') before.set(page, all);
      const first = page && before.get(page);
      if (first) english.forEach((text) => first.includes(text) || english.delete(text));
      return JSON.stringify({ code: niwcast.language.code, count, english: [...english], cut: [...cut].map((t) => t.slice(0, 60)) });
    },
    // Window switching and menu search show the windows that are really open, so they are left out.
    pages: () => [...pages.keys()].filter((name) => !/camera|confirm|^navigation/.test(name)).sort().join('|'),
    async open(name) { await open(name); await new Promise((done) => setTimeout(done, 350)); return this.look(name); },
    // The command's id by its name in the language, and by its English name.
    async found(name) {
      const find = async (query) => (await invoke('search', { view: 'root', query, filter: 'all' }))[0]?.id;
      return JSON.stringify({ own: await find(tr(name)), english: await find(name), said: tr(name) });
    },
  };
})();
'ready'
