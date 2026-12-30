// The LaTeX a model writes, as MathML, which the browser lays out by itself. What isn't known here shows as it was written.
const NS = 'http://www.w3.org/1998/Math/MathML';
const m = (tag, props, ...children) => {
  const node = document.createElementNS(NS, tag);
  Object.entries(props ?? {}).forEach(([k, v]) => node.setAttribute(k, v));
  node.append(...children);
  return node;
};
const words = (text) => Object.fromEntries(text.trim().split(/\s+/).map((p) => { const [k, v] = p.split('='); return [k, v]; }));
const LETTERS = words(`alpha=α beta=β gamma=γ delta=δ epsilon=ϵ varepsilon=ε zeta=ζ eta=η theta=θ vartheta=ϑ iota=ι kappa=κ lambda=λ mu=μ nu=ν xi=ξ
  pi=π varpi=ϖ rho=ρ varrho=ϱ sigma=σ varsigma=ς tau=τ upsilon=υ phi=ϕ varphi=φ chi=χ psi=ψ omega=ω Gamma=Γ Delta=Δ Theta=Θ Lambda=Λ Xi=Ξ Pi=Π
  Sigma=Σ Upsilon=Υ Phi=Φ Psi=Ψ Omega=Ω infty=∞ partial=∂ nabla=∇ hbar=ℏ ell=ℓ emptyset=∅ varnothing=∅ Re=ℜ Im=ℑ aleph=ℵ angle=∠ degree=° dots=… ldots=…
  cdots=⋯ vdots=⋮ ddots=⋱ top=⊤ bot=⊥ triangle=△`);
const SIGNS = words(`pm=± mp=∓ times=× div=÷ cdot=⋅ ast=∗ star=⋆ circ=∘ bullet=∙ leq=≤ le=≤ geq=≥ ge=≥ neq=≠ ne=≠ approx=≈ equiv=≡ sim=∼ simeq=≃ cong=≅
  propto=∝ ll=≪ gg=≫ in=∈ notin=∉ ni=∋ subset=⊂ supset=⊃ subseteq=⊆ supseteq=⊇ cup=∪ cap=∩ setminus=∖ land=∧ wedge=∧ lor=∨ vee=∨ neg=¬ lnot=¬
  forall=∀ exists=∃ to=→ rightarrow=→ leftarrow=← leftrightarrow=↔ Rightarrow=⇒ Leftarrow=⇐ Leftrightarrow=⇔ implies=⟹ iff=⟺ mapsto=↦ longrightarrow=⟶
  uparrow=↑ downarrow=↓ oplus=⊕ otimes=⊗ perp=⟂ parallel=∥ mid=∣ langle=⟨ rangle=⟩ lfloor=⌊ rfloor=⌋ lceil=⌈ rceil=⌉ therefore=∴ because=∵ vert=| Vert=‖
  lvert=| rvert=| lVert=‖ rVert=‖ colon=: models=⊨ vdash=⊢ prec=≺ succ=≻`);
const BIG = words('sum=∑ prod=∏ coprod=∐ int=∫ iint=∬ iiint=∭ oint=∮ bigcup=⋃ bigcap=⋂ bigoplus=⨁ bigotimes=⨂');
const NAMES = 'sin cos tan cot sec csc arcsin arccos arctan sinh cosh tanh log ln lg exp det dim ker deg gcd hom arg lim limsup liminf max min sup inf Pr'.split(' ');
const ACCENTS = words('hat=^ widehat=^ bar=¯ overline=¯ vec=→ tilde=~ widetilde=~ dot=˙ ddot=¨');
const FONTS = { mathbb: 'double-struck', mathcal: 'script', mathscr: 'script', mathfrak: 'fraktur', mathbf: 'bold', boldsymbol: 'bold-italic', bm: 'bold-italic', mathrm: 'normal', mathit: 'italic', mathsf: 'sans-serif', mathtt: 'monospace' };
const SPACES = { ',': '.17em', ':': '.22em', ';': '.28em', '!': '-.17em', ' ': '.3em', quad: '1em', qquad: '2em' };
const FENCES = { matrix: ['', ''], pmatrix: ['(', ')'], bmatrix: ['[', ']'], Bmatrix: ['{', '}'], vmatrix: ['|', '|'], Vmatrix: ['‖', '‖'], cases: ['{', ''], aligned: ['', ''], align: ['', ''], 'align*': ['', ''], array: ['', ''], gathered: ['', ''], split: ['', ''], equation: ['', ''], 'equation*': ['', ''] };
/** Letters in another alphabet, since only `normal` still works as an attribute. */
const styled = (text, font) => {
  const at = { 'double-struck': [0x1d538, 0x1d552, 0x1d7d8], script: [0x1d49c, 0x1d4b6], fraktur: [0x1d504, 0x1d51e], bold: [0x1d400, 0x1d41a, 0x1d7ce], 'bold-italic': [0x1d468, 0x1d482, 0x1d7ce], 'sans-serif': [0x1d5a0, 0x1d5ba, 0x1d7e2], monospace: [0x1d670, 0x1d68a, 0x1d7f6] }[font];
  const holes = { 'double-struck': 'CℂHℍNℕPℙQℚRℝZℤ', script: 'BℬEℰFℱHℋIℐLℒMℳRℛeℯgℊoℴ', fraktur: 'CℭHℌIℑRℜZℨ' }[font] ?? '';
  if (!at) return text;
  return [...text].map((c) => {
    const hole = [...holes].findIndex((x, i) => i % 2 === 0 && x === c);
    if (hole >= 0) return [...holes][hole + 1];
    const from = /[A-Z]/.test(c) ? [at[0], 65] : /[a-z]/.test(c) ? [at[1], 97] : /\d/.test(c) && at[2] ? [at[2], 48] : null;
    return from ? String.fromCodePoint(from[0] + c.charCodeAt(0) - from[1]) : c;
  }).join('');
};

class Unknown extends Error {}

function read(source) {
  const tokens = source.match(/\\(?:[a-zA-Z]+|[\s\S])|\d+(?:[.,]\d+)*|\s+|[\s\S]/gu) ?? [];
  let i = 0, depth = 0;
  const skip = () => { while (/^\s+$/.test(tokens[i] ?? '')) i++; };
  const raw = () => {
    skip();
    if (tokens[i] !== '{') return tokens[i++] ?? '';
    let level = 0, out = '';
    do { const t = tokens[i++]; if (t === '{' && level++ === 0) continue; if (t === '}' && --level === 0) break; out += t; } while (i < tokens.length);
    return out;
  };
  const row = (stop) => {
    if (++depth > 60) throw new Unknown();
    const out = [];
    for (skip(); i < tokens.length && !stop(tokens[i]); skip()) out.push(scripts());
    depth--;
    return m('mrow', null, ...out);
  };
  const group = () => {
    skip();
    if (i >= tokens.length) throw new Unknown();
    if (tokens[i] !== '{') return atom();
    i++;
    const r = row((t) => t === '}');
    if (tokens[i++] !== '}') throw new Unknown();
    return r;
  };
  const scripts = () => {
    let base = tokens[i] === '^' || tokens[i] === '_' ? m('mrow') : atom();
    let sub, sup;
    for (skip(); ; skip()) {
      if (tokens[i] === '_' && !sub) { i++; sub = group(); } else if (tokens[i] === '^' && !sup) { i++; sup = group(); } else if (tokens[i] === "'") {
        let primes = '';
        while (tokens[i] === "'") { primes += '′'; i++; }
        sup = sup ? m('mrow', null, m('mo', null, primes), sup) : m('mo', null, primes);
      } else if (tokens[i] === '\\limits' || tokens[i] === '\\nolimits') i++;
      else break;
    }
    if (!sub && !sup) return base;
    const over = base.dataset?.limits ?? base.getAttribute('data-limits');
    const [both, low, high] = over ? ['munderover', 'munder', 'mover'] : ['msubsup', 'msub', 'msup'];
    return sub && sup ? m(both, null, base, sub, sup) : sub ? m(low, null, base, sub) : m(high, null, base, sup);
  };
  const fence = () => {
    skip();
    const t = tokens[i++] ?? '';
    if (t === '.') return '';
    if (t.startsWith('\\')) { const name = t.slice(1); return { '{': '{', '}': '}', '|': '‖' }[name] ?? SIGNS[name] ?? ''; }
    return t;
  };
  const wall = (c, side) => (c ? [m('mo', { fence: 'true', stretchy: 'true', form: side }, c)] : []);
  const table = (name) => {
    if (!FENCES[name]) throw new Unknown();
    if (name === 'array') raw();
    const rows = [[]];
    while (true) {
      rows.at(-1).push(row((t) => t === '&' || t === '\\\\' || t === '\\end'));
      const t = tokens[i++];
      if (t === '\\\\') rows.push([]);
      else if (t === '\\end') { raw(); break; } else if (t !== '&') throw new Unknown();
    }
    if (rows.length > 1 && rows.at(-1).every((c) => !c.childNodes.length)) rows.pop();
    const align = /align|split/.test(name) ? (n) => (n % 2 ? 'left' : 'right') : name === 'cases' ? () => 'left' : () => 'center';
    const body = m('mtable', { displaystyle: /align|split|gather|equation/.test(name) }, ...rows.map((r) => m('mtr', null, ...r.map((c, n) => m('mtd', { style: `text-align:${align(n)}` }, c)))));
    return m('mrow', null, ...wall(FENCES[name][0], 'prefix'), body, ...wall(FENCES[name][1], 'postfix'));
  };
  const atom = () => {
    const t = tokens[i++];
    if (t === '{') { i--; return group(); }
    if (/^\d/.test(t)) return m('mn', null, t);
    if (/^\p{L}$/u.test(t)) return m('mi', null, t);
    if (!t.startsWith('\\')) {
      if (t === '}' || t === '&') throw new Unknown();
      return m('mo', /[()[\]|]/.test(t) ? { stretchy: 'false' } : null, t === '-' ? '−' : t === '*' ? '∗' : t === '~' ? '\u00a0' : t);
    }
    const name = t.slice(1);
    if (LETTERS[name]) return m('mi', /^[A-Z]/.test(name) ? { mathvariant: 'normal' } : null, LETTERS[name]);
    if (SIGNS[name]) return m('mo', /angle|vert|floor|ceil/i.test(name) ? { stretchy: 'false' } : null, SIGNS[name]);
    if (BIG[name]) return m('mo', name.endsWith('int') ? { largeop: 'true' } : { largeop: 'true', movablelimits: 'true', 'data-limits': '1' }, BIG[name]);
    if (NAMES.includes(name)) return m('mi', { mathvariant: 'normal', ...(/^(lim|max|min|sup|inf|limsup|liminf|det|gcd|Pr)$/.test(name) ? { 'data-limits': '1' } : {}) }, name);
    if (SPACES[name]) return m('mspace', { width: SPACES[name] });
    if (['{', '}', '%', '$', '#', '&', '_'].includes(name)) return m('mo', { stretchy: 'false' }, name);
    if (name === '|') return m('mo', { stretchy: 'false' }, '‖');
    if (/^[dtc]?frac$/.test(name)) { const a = group(); return m('mfrac', name === 'dfrac' ? { displaystyle: 'true' } : null, a, group()); }
    if (/^[dt]?binom$/.test(name)) { const a = group(); return m('mrow', null, ...wall('(', 'prefix'), m('mfrac', { linethickness: '0' }, a, group()), ...wall(')', 'postfix')); }
    if (name === 'sqrt') {
      skip();
      if (tokens[i] !== '[') return m('msqrt', null, group());
      i++;
      const root = row((x) => x === ']');
      i++;
      return m('mroot', null, group(), root);
    }
    if (ACCENTS[name]) return m('mover', { accent: 'true' }, group(), m('mo', { stretchy: String(/wide|over/.test(name)) }, ACCENTS[name]));
    if (name === 'underline') return m('munder', null, group(), m('mo', { stretchy: 'true' }, '_'));
    if (name === 'underbrace' || name === 'overbrace') return m(name === 'underbrace' ? 'munder' : 'mover', { 'data-limits': '1' }, group(), m('mo', { stretchy: 'true' }, name === 'underbrace' ? '⏟' : '⏞'));
    if (name === 'overset' || name === 'underset') { const a = group(); const b = group(); return m(name === 'overset' ? 'mover' : 'munder', null, b, a); }
    if (FONTS[name]) {
      const text = raw().replace(/\s+/g, '');
      if (/[\\{}^_]/.test(text)) throw new Unknown();
      return m('mi', FONTS[name] === 'normal' ? { mathvariant: 'normal' } : null, styled(text, FONTS[name]));
    }
    if (/^(text|textrm|textbf|textit|operatorname|mbox)$/.test(name)) return m(name === 'operatorname' ? 'mi' : 'mtext', name === 'operatorname' ? { mathvariant: 'normal' } : null, raw());
    if (name === 'left') {
      const open = fence();
      const inside = row((x) => x === '\\right');
      if (tokens[i++] !== '\\right') throw new Unknown();
      return m('mrow', null, ...wall(open, 'prefix'), inside, ...wall(fence(), 'postfix'));
    }
    if (/^([bB]igg?|middle)[lrm]?$/.test(name)) return m('mo', { stretchy: 'true' }, fence());
    if (name === 'begin') return table(raw());
    if (name === 'boxed') return m('mrow', { style: 'border:1px solid;padding:.2em .4em' }, group());
    if (/^(displaystyle|textstyle|nonumber|notag)$/.test(name)) return m('mrow');
    throw new Unknown();
  };
  const all = row(() => false);
  return all;
}

/** An element for one formula. `raw` is what was written, delimiters and all, so a copy gives it back. */
export function math(source, block, written) {
  const node = document.createElement(block ? 'div' : 'span');
  node.className = block ? 'math block' : 'math';
  node.title = written;
  try {
    node.append(m('math', { display: block ? 'block' : 'inline', alttext: source }, read(source.trim())));
  } catch { node.textContent = written; }
  return node;
}

/** Copying a selection that holds formulas gives the LaTeX back. */
export function copyWithMath(e) {
  const s = getSelection();
  if (s.isCollapsed || !s.rangeCount) return;
  const part = s.getRangeAt(0).cloneContents();
  const found = [...part.querySelectorAll('.math')];
  if (!found.length) return;
  found.forEach((n) => { n.textContent = n.title; });
  const box = document.createElement('div');
  box.className = 'f-ai copying';
  box.append(part);
  document.body.append(box);
  e.clipboardData.setData('text/plain', box.innerText);
  e.preventDefault();
  box.remove();
}
