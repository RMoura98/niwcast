'use strict';
// Shows the app's English in another of Tinycast's nine languages. Load it first, on every page and without `defer`.
//   tr('Clipboard History')     text of the app
//   tr`Saved as ${name}`        the same with values, which stay as they are. In lang/<code>.js that is `Saved as {0}`
// Only words of the app go through it, never a file's name or anything else of the person's. Text without a translation
// stays English. The words are in lang/<code>.js, partly Tinycast's own (AGPL-3.0: Resources/Localizable.xcstrings),
// made by crates/settings/tools/build-language.py.
(() => {
  const LANGUAGES = { en: 'English', de: 'Deutsch', es: 'Español', fr: 'Français', ja: '日本語', ko: '한국어', pt: 'Português', ru: 'Русский', 'zh-Hans': '简体中文' };
  const home = document.currentScript.src.replace(/[^/]*$/, '');
  const loaded = { en: {} };
  let words = {};
  let patterns = [];
  const seen = new Map();
  const plain = (text) => text.replace(/[’‘]/g, "'").replace(/\u00a0/g, ' ');

  function match(wanted) {
    for (const tag of [wanted].flat()) {
      const base = tag.toLowerCase().split('-')[0];
      if (base === 'zh') return 'zh-Hans';
      if (LANGUAGES[base]) return base;
    }
    return 'en';
  }
  const known = (code) => (!code || code === 'system' ? match(navigator.languages || navigator.language) : LANGUAGES[code] ? code : match(code));

  function show(next) {
    language.code = loaded[next] ? next : 'en';
    // Windows' own way of writing dates, where it is set to the same language.
    language.locale = match(navigator.language) === language.code ? navigator.language : language.code;
    words = loaded[next] || {};
    seen.clear();
    // `Version {0}` also translates "Version 0.1.0", for messages that arrive whole. One that starts with words comes before
    // one that starts with a value, so “Alias for Search Quicklinks” is an alias and not some quicklinks. Then the longest.
    patterns = Object.entries(words).filter(([key]) => /\{\d\}/.test(key)).map(([key, to]) => {
      const parts = key.split(/\{\d\}/);
      const order = [...key.matchAll(/\{(\d)\}/g)].map((m) => m[1]);
      // What stands in quotes is a name or what the person typed.
      const names = parts.slice(0, -1).map((p) => /[“"]$/.test(p));
      return { size: parts.join('').length, end: key, to, order, names, open: !parts[0], test: new RegExp(`^${parts.map((p) => p.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('(.+?)')}$`, 's') };
    }).filter((p) => p.size > 3).sort((a, b) => a.open - b.open || b.size - a.size);
    document.documentElement.lang = language.code;
  }
  let first = 'en';
  function add(code, list) {
    loaded[code] = list;
    if (code === first) show(code);
  }
  /** For a page that changes its language while it is open. */
  async function use(code) {
    const next = known(code);
    if (!loaded[next]) {
      await new Promise((done) => {
        const script = document.createElement('script');
        script.src = `${home}lang/${next}.js`;
        script.onload = script.onerror = done;
        document.head.append(script);
      });
    }
    keep(next);
    if (next !== language.code) show(next);
  }
  // Every page of the app reads this, so a new window knows the language before it draws anything.
  function keep(code) {
    try { localStorage.setItem('language', code); } catch { /* Then a page starts in English. */ }
  }
  const fill = (text, values) => text.replace(/\{(\d)\}/g, (whole, n) => values[n] ?? whole);

  function tr(text, ...values) {
    if (Array.isArray(text)) {
      const key = text.reduce((all, part, i) => `${all}{${i - 1}}${part}`);
      return fill(words[plain(key)] ?? key, values);
    }
    if (language.code === 'en' || !text) return text;
    if (seen.has(text)) return seen.get(text);
    const key = plain(text);
    let out = words[key];
    if (out === undefined) {
      for (const p of patterns) {
        const hit = p.test.exec(key);
        // A short wording such as `Choose {0}` is for names, not for whole sentences.
        if (!hit || (p.size < 10 && (key.length > 60 || /[.?!]$/.test(key)) && !/[.?!]$/.test(p.end))) continue;
        const values = Object.fromEntries(p.order.map((n, i) => [n, (!p.names[i] && words[hit[i + 1]]) || hit[i + 1]]));
        out = fill(p.to, values);
        break;
      }
    }
    if (seen.size > 5000) seen.clear();
    seen.set(text, out ?? text);
    return out ?? text;
  }
  /** The same as a list, for text around nodes: tr.parts`Run ${code} first.` */
  tr.parts = (text, ...values) => {
    const key = text.reduce((all, part, i) => `${all}{${i - 1}}${part}`);
    return (words[plain(key)] ?? key).split(/\{(\d)\}/).map((part, i) => (i % 2 ? values[part] : part)).filter((part) => part !== '');
  };
  /** Translates what the page's HTML holds, before anything of the person's is on the page. */
  function page() {
    if (!document.body) return addEventListener('readystatechange', page, { capture: true, once: true }); // Before deferred scripts.
    if (language.code === 'en') return;
    document.title = tr(document.title);
    const texts = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT, (n) => (/^(SCRIPT|STYLE|KBD)$/.test(n.parentNode.tagName) ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT));
    while (texts.nextNode()) {
      const node = texts.currentNode, text = node.data.trim();
      if (text) node.data = node.data.replace(text, () => tr(text));
    }
    for (const name of ['title', 'placeholder', 'aria-label']) {
      document.body.querySelectorAll(`[${name}]`).forEach((node) => node.setAttribute(name, tr(node.getAttribute(name))));
    }
  }
  /** For the panel, which stays loaded: starts it again in another language. False when it already has that one. */
  function follow(code) {
    if (known(code) === first) return false;
    keep(known(code));
    try { if (localStorage.getItem('language') !== known(code)) return false; } catch { return false; }
    location.reload();
    return true;
  }
  const language = { code: 'en', locale: 'en', all: LANGUAGES, use, page, follow, add };
  window.niwcast = { ...window.niwcast, language };
  window.tr = tr;

  try { first = known(localStorage.getItem('language') || 'en'); } catch { /* English. */ }
  if (first === 'en') show(first);
  // Written into the page, it runs before the scripts that follow.
  else document.write(`<script src="${home}lang/${first}.js"></${'script'}>`);
})();
