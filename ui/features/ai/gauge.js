// How full the model's memory is: a ring beside Send, and a card with the numbers while the pointer or the keyboard is on it.
// Layout follows Tinycast (AGPL-3.0): Features/AI/Chat/UI/AIChatDetailView.swift (ContextGauge, ContextCard)
import { el } from './dom.js';

const NS = 'http://www.w3.org/2000/svg';
const number = (n) => n.toLocaleString(niwcast.language.locale);
const bytes = (n) => (n < 1000 ? tr`${n} bytes` : `${(n / 1000).toFixed(n < 10_000 ? 1 : 0)} KB`);

export class Gauge {
  constructor() {
    const circle = (cls) => {
      const c = document.createElementNS(NS, 'circle');
      Object.entries({ cx: 8, cy: 8, r: 6.5, pathLength: 100, class: cls }).forEach(([k, v]) => c.setAttribute(k, v));
      return c;
    };
    const svg = document.createElementNS(NS, 'svg');
    svg.setAttribute('viewBox', '0 0 16 16');
    this.fill = circle('fill');
    svg.append(circle('track'), this.fill);
    this.ring = el('button', { type: 'button', className: 'gauge' }, svg);
    this.card = el('div', { className: 'context', hidden: true });
    const over = (on) => () => { this.card.hidden = !on || this.ring.hidden; };
    Object.assign(this.ring, { onmouseenter: over(true), onmouseleave: over(false), onfocus: over(true), onblur: over(false) });
  }
  show(chat) {
    const c = chat.now;
    this.ring.hidden = !c?.context;
    if (this.ring.hidden) { this.card.hidden = true; return; }
    const { context } = c, u = c.entries.findLast((e) => e.usage)?.usage, { prefs, servers } = chat.setup;
    const input = (u?.inputTokens ?? 0) + (u?.cachedInputTokens ?? 0), held = u ? input + (u.outputTokens ?? 0) : 0;
    // The model's own measure where it gives one, else what Niwcast sends at most.
    const full = u?.contextWindow ? held / u.contextWindow : context.bytes / context.budget;
    const level = full >= 1 ? 2 : full >= 0.8 ? 1 : 0, percent = `${Math.round(full * 100)}%`;
    this.ring.className = `gauge level${level}`;
    this.fill.setAttribute('stroke-dasharray', `${Math.min(100, full * 100)} 100`);
    this.ring.setAttribute('aria-label', tr`Context ${percent}, ${context.sent} of ${context.total} messages sent`);
    const row = (name, value) => el('div', {}, el('dt', {}, name), el('dd', {}, value));
    const bar = el('i');
    bar.style.width = `${Math.min(100, full * 100)}%`;
    const tools = c.scope.enabled && c.model?.can.tools && prefs.mcpEnabled ? servers.filter((s) => s.server.enabled && !c.scope.excluded.includes(s.server.slug)).length : 0;
    this.card.className = `context limit level${level}`;
    this.card.replaceChildren(
      el('div', { className: 'limit-top' }, el('b', {}, tr('Context')), el('b', {}, percent)), el('div', { className: 'track' }, bar),
      context.sent < context.total && el('p', { className: 'error' }, tr('The oldest messages are no longer sent to the model.')),
      el('h3', {}, tr('Tokens')),
      el('dl', {}, ...(u ? [
        row(tr('In context'), u.contextWindow ? tr`${number(held)} of ${number(u.contextWindow)}` : number(held)),
        row(tr('Input'), [number(input), u.cachedInputTokens && tr`${number(u.cachedInputTokens)} cached`].filter(Boolean).join(' · ')),
        row(tr('Output'), [number(u.outputTokens ?? 0), u.reasoningTokens && tr`${number(u.reasoningTokens)} thinking`].filter(Boolean).join(' · ')),
        ...(u.costUsd ? [row(tr('Cost'), `$${u.costUsd.toPrecision(2)}`)] : [])] : [row(tr('Last reply'), tr('Not reported yet'))])),
      el('h3', {}, tr('Next message')),
      el('dl', {}, row(tr('Model'), c.model?.name ?? tr('None')), row(tr('History'), tr`${bytes(context.bytes)} of ${bytes(context.budget)}`), row(tr('Messages'), tr`${context.sent} of ${context.total}`),
        ...(chat.files.length ? [row(tr('Attached'), `${chat.files.length} · ${bytes(chat.files.reduce((n, f) => n + f.data.length * 3 / 4, 0) | 0)}`)] : []),
        row(tr('System prompt'), c.preset || prefs.systemPromptEnabled ? tr('On') : tr('Off')), row(tr('Web search'), prefs.webSearch && c.model?.can.webSearch ? tr('On') : tr('Off')),
        row(tr('MCP servers'), tools ? tr`${tools} in reach` : tr('None'))));
    [...this.card.childNodes].filter((n) => n.nodeType === 3).forEach((n) => n.remove());
  }
}
