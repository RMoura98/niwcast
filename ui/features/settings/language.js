'use strict';
// Shows the app's English in another of Tinycast's nine languages. Works for any page:
//   await niwcast.language.use('de');      // or 'system'
//   niwcast.language.tr('Clipboard History')
// Text without a translation stays English. The words are in lang/<code>.js, mostly Tinycast's own (AGPL-3.0:
// Resources/Localizable.xcstrings), made by tools/build-language.py.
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
  async function use(code) {
    const next = !code || code === 'system' ? match(navigator.languages || navigator.language) : LANGUAGES[code] ? code : match(code);
    if (!loaded[next]) {
      await new Promise((done) => {
        const script = document.createElement('script');
        script.src = `${home}lang/${next}.js`;
        script.onload = script.onerror = done;
        document.head.append(script);
      });
    }
    if (next === language.code) return;
    language.code = loaded[next] ? next : 'en';
    words = loaded[next] || {};
    seen.clear();
    // `Version {0}` also translates "Version 0.1.0". The longest wording is tried first.
    patterns = Object.entries(words).filter(([key]) => /\{\d\}/.test(key)).map(([key, to]) => {
      const parts = key.split(/\{\d\}/);
      const order = [...key.matchAll(/\{(\d)\}/g)].map((m) => m[1]);
      return { size: parts.join('').length, end: key, to, order, test: new RegExp(`^${parts.map((p) => p.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('(.+?)')}$`, 's') };
    }).filter((p) => p.size > 3).sort((a, b) => b.size - a.size);
    document.documentElement.lang = language.code;
  }
  function tr(text) {
    if (language.code === 'en' || !text) return text;
    if (seen.has(text)) return seen.get(text);
    const key = plain(text);
    let out = words[key];
    if (out === undefined) {
      for (const p of patterns) {
        const hit = p.test.exec(key);
        // A short wording such as `Choose {0}` is for names, not for whole sentences.
        if (!hit || (p.size < 10 && (key.length > 60 || /[.?!]$/.test(key)) && !/[.?!]$/.test(p.end))) continue;
        const values = Object.fromEntries(p.order.map((n, i) => [n, words[hit[i + 1]] ?? hit[i + 1]]));
        out = p.to.replace(/\{(\d)\}/g, (_, n) => values[n] ?? '');
        break;
      }
    }
    if (seen.size > 5000) seen.clear();
    seen.set(text, out ?? text);
    return out ?? text;
  }
  const language = { code: 'en', all: LANGUAGES, use, tr, add: (code, list) => { loaded[code] = list; } };
  window.niwcast = { ...window.niwcast, language };
})();
