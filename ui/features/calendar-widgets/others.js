// The cards with another area's things: Notes, AI Usage and AI Chat Sessions.
// Follows Tinycast (AGPL-3.0): Tinycast/Features/Widgets/UI/{UsageCard,ScheduleCards}.swift (RecentItemsCard)
import { h, svg, draw } from './cards.js';

// The marks of the two services, from Tinycast's assets. They only say whose limit it is.
const MARKS = {
  claude: 'm4.7144 15.9555 4.7174-2.6471.079-.2307-.079-.1275h-.2307l-.7893-.0486-2.6956-.0729-2.3375-.0971-2.2646-.1214-.5707-.1215-.5343-.7042.0546-.3522.4797-.3218.686.0608 1.5179.1032 2.2767.1578 1.6514.0972 2.4468.255h.3886l.0546-.1579-.1336-.0971-.1032-.0972L6.973 9.8356l-2.55-1.6879-1.3356-.9714-.7225-.4918-.3643-.4614-.1578-1.0078.6557-.7225.8803.0607.2246.0607.8925.686 1.9064 1.4754 2.4893 1.8336.3643.3035.1457-.1032.0182-.0728-.164-.2733-1.3539-2.4467-1.445-2.4893-.6435-1.032-.17-.6194c-.0607-.255-.1032-.4674-.1032-.7285L6.287.1335 6.6997 0l.9957.1336.419.3642.6192 1.4147 1.0018 2.2282 1.5543 3.0296.4553.8985.2429.8318.091.255h.1579v-.1457l.1275-1.706.2368-2.0947.2307-2.6957.0789-.7589.3764-.9107.7468-.4918.5828.2793.4797.686-.0668.4433-.2853 1.8517-.5586 2.9021-.3643 1.9429h.2125l.2429-.2429.9835-1.3053 1.6514-2.0643.7286-.8196.85-.9046.5464-.4311h1.0321l.759 1.1293-.34 1.1657-1.0625 1.3478-.8804 1.1414-1.2628 1.7-.7893 1.36.0729.1093.1882-.0183 2.8535-.607 1.5421-.2794 1.8396-.3157.8318.3886.091.3946-.3278.8075-1.967.4857-2.3072.4614-3.4364.8136-.0425.0304.0486.0607 1.5482.1457.6618.0364h1.621l3.0175.2247.7892.522.4736.6376-.079.4857-1.2142.6193-1.6393-.3886-3.825-.9107-1.3113-.3279h-.1822v.1093l1.0929 1.0686 2.0035 1.8092 2.5075 2.3314.1275.5768-.3218.4554-.34-.0486-2.2039-1.6575-.85-.7468-1.9246-1.621h-.1275v.17l.4432.6496 2.3436 3.5214.1214 1.0807-.17.3521-.6071.2125-.6679-.1214-1.3721-1.9246L14.38 17.959l-1.1414-1.9428-.1397.079-.674 7.2552-.3156.3703-.7286.2793-.6071-.4614-.3218-.7468.3218-1.4753.3886-1.9246.3157-1.53.2853-1.9004.17-.6314-.0121-.0425-.1397.0182-1.4328 1.9672-2.1796 2.9446-1.7243 1.8456-.4128.164-.7164-.3704.0667-.6618.4008-.5889 2.386-3.0357 1.4389-1.882.929-1.0868-.0062-.1579h-.0546l-6.3385 4.1164-1.1293.1457-.4857-.4554.0608-.7467.2307-.2429 1.9064-1.3114Z',
  codex: 'M22.2819 9.8211a5.9847 5.9847 0 0 0-.5157-4.9108 6.0462 6.0462 0 0 0-6.5098-2.9A6.0651 6.0651 0 0 0 4.9807 4.1818a5.9847 5.9847 0 0 0-3.9977 2.9 6.0462 6.0462 0 0 0 .7427 7.0966 5.98 5.98 0 0 0 .511 4.9107 6.051 6.051 0 0 0 6.5146 2.9001A5.9847 5.9847 0 0 0 13.2599 24a6.0557 6.0557 0 0 0 5.7718-4.2058 5.9894 5.9894 0 0 0 3.9977-2.9001 6.0557 6.0557 0 0 0-.7475-7.0729zm-9.022 12.6081a4.4755 4.4755 0 0 1-2.8764-1.0408l.1419-.0804 4.7783-2.7582a.7948.7948 0 0 0 .3927-.6813v-6.7369l2.02 1.1686a.071.071 0 0 1 .038.052v5.5826a4.504 4.504 0 0 1-4.4945 4.4944zm-9.6607-4.1254a4.4708 4.4708 0 0 1-.5346-3.0137l.142.0852 4.783 2.7582a.7712.7712 0 0 0 .7806 0l5.8428-3.3685v2.3324a.0804.0804 0 0 1-.0332.0615L9.74 19.9502a4.4992 4.4992 0 0 1-6.1408-1.6464zM2.3408 7.8956a4.485 4.485 0 0 1 2.3655-1.9728V11.6a.7664.7664 0 0 0 .3879.6765l5.8144 3.3543-2.0201 1.1685a.0757.0757 0 0 1-.071 0l-4.8303-2.7865A4.504 4.504 0 0 1 2.3408 7.872zm16.5963 3.8558L13.1038 8.364 15.1192 7.2a.0757.0757 0 0 1 .071 0l4.8303 2.7913a4.4944 4.4944 0 0 1-.6765 8.1042v-5.6772a.79.79 0 0 0-.407-.667zm2.0107-3.0231l-.142-.0852-4.7735-2.7818a.7759.7759 0 0 0-.7854 0L9.409 9.2297V6.8974a.0662.0662 0 0 1 .0284-.0615l4.8303-2.7866a4.4992 4.4992 0 0 1 6.6802 4.66zM8.3065 12.863l-2.02-1.1638a.0804.0804 0 0 1-.038-.0567V6.0742a4.4992 4.4992 0 0 1 7.3757-3.4537l-.142.0805L8.704 5.459a.7948.7948 0 0 0-.3927.6813zm1.0976-2.3654l2.602-1.4998 2.6069 1.4998v2.9994l-2.5974 1.4997-2.6067-1.4997Z',
};
const OFF = { notes: tr('Notes is off'), ai: tr('Niwcast AI is off') };
const open = (strip, what, id) => () => strip.ctx.call('openOther', { what, id });
/** `3d 1h`, `2h 14m`, and never less than a minute. */
const duration = (ms) => {
  const m = Math.max(1, Math.floor(ms / 60_000)), days = Math.floor(m / 1440), hours = Math.floor(m / 60) % 24;
  return [days && tr`${days}d`, hours && tr`${hours}h`, !days && m % 60 && tr`${m % 60}m`].filter(Boolean).join(' ');
};
const age = (at) => {
  const m = Math.floor((Date.now() - at) / 60_000);
  if (m < 1) return tr('now');
  return m < 60 ? tr`${m}m` : m < 1440 ? tr`${Math.floor(m / 60)}h` : tr`${Math.floor(m / 1440)}d`;
};

/** Notes and chats: two rows a column, the newest first. */
function recent({ id, area, icon, empty, what, first }) {
  const all = (strip) => strip.others[id]?.items ?? [];
  const items = (strip) => (strip.home.hideTitles ? [] : all(strip));
  return {
    items,
    capacity: (strip, card, columns) => columns * 2,
    again: (now) => (now.items?.some((i) => i.busy) ? 2000 : 30_000),
    draw(strip, card) {
      const now = strip.others[id], title = { notes: tr('Notes'), ai: tr('AI Chat Sessions') }[area];
      if (!now) return strip.note(card, title, tr('Loading…'));
      if (now.error) return strip.note(card, title, tr('Refresh to try again'));
      if (!now.on) return strip.note(card, OFF[area], tr('Turn it on in Settings'));
      if (!now.items.length) return strip.note(card, ...empty);
      if (strip.home.hideTitles) return strip.note(card, title, `${now.items.length}${now.items.length === 32 ? '+' : ''}`);
      return strip.columns(strip.visible(card), 2, (item) => {
        const mark = draw(item.busy ? 'typing' : icon, `${area === 'notes' ? 'cw-orange' : 'cw-accent'}${item.busy ? ' busy' : ''}`);
        const node = h('div', 'cw-event', mark, h('span', 'cw-title', item.title),
          [4, 8].includes(card.span) ? h('small', 'right', item.busy ? tr('Replying') : age(item.at)) : null);
        node.title = item.busy ? `${item.title} · ${tr('Replying')}` : item.title;
        if (strip.interactive) node.onclick = (e) => { e.stopPropagation(); strip.act(open(strip, what, item.id)); };
        return node;
      });
    },
    choices(strip, card) {
      const now = strip.others[id], retry = [tr('Refresh'), () => strip.refreshOther(id)];
      if (!now || now.error) return [retry];
      if (!now.on) return area === 'ai' ? [[tr('AI Settings'), open(strip, 'aiSettings')], retry] : [retry];
      return [...first.map(([label, to]) => [label, open(strip, to)]), ...strip.visible(card).map((i) => [i.title, open(strip, what, i.id)])];
    },
  };
}

const readings = (strip) => (strip.others.aiUsage?.items ?? []).flatMap((p) => (p.plan?.windows ?? []).map((w) => ({
  ...w, title: tr(w.title), app: p.id, provider: p.title,
  // The last reading stays on the card, with a sign that it is old.
  note: p.error ? tr("Couldn't refresh") : p.seconds >= 900 ? tr`Updated ${duration(p.seconds * 1000)} ago` : '',
})));

function mark(r) {
  const box = h('span', 'cw-mark', svg('svg', { viewBox: '0 0 24 24', 'aria-hidden': 'true' }, svg('path', { d: MARKS[r.app] })));
  if (r.note) box.append(h('i', '', '!'));
  return box;
}
function gauge(r) {
  const ring = (cls, more = {}) => svg('circle', { cx: 16, cy: 16, r: 14.75, pathLength: 100, class: cls, ...more });
  const used = Math.min(100, Math.max(0, r.used));
  return h('span', `cw-gauge level${r.level}`, svg('svg', { viewBox: '0 0 32 32', 'aria-hidden': 'true' }, ring('track'), used > 0 ? ring('fill', { 'stroke-dasharray': `${used} 100` }) : ''), mark(r));
}
function reading(r, style) {
  const percent = `${Math.round(r.used)}%`;
  const node = style === 'row'
    ? h('div', `cw-event level${r.level}`, mark(r), h('span', 'cw-title', r.title), h('b', 'right', percent))
    : h('div', 'cw-limit', gauge(r), h('span', '', h('b', '', style === 'single' ? tr`${percent} used` : percent), h('small', '', r.title)));
  const resets = r.resetsAt && (r.resetsAt > Date.now() ? tr`Resets in ${duration(r.resetsAt - Date.now())}` : tr('Reset due'));
  node.title = [r.provider, r.title, tr`${percent} used`, resets, r.note].filter(Boolean).join(' · ');
  node.setAttribute('role', 'img');
  node.setAttribute('aria-label', node.title);
  return node;
}

const usage = {
  items: readings,
  capacity: (strip, { span }, columns) => (readings(strip).length > 4 ? columns * 2 : Math.min(4, Math.floor(span / 2))),
  // Asking again is what makes the AI area read the limits, so this follows Tinycast's three minutes.
  again: (now) => (now.items?.some((p) => p.busy) ? 1000 : 180_000),
  draw(strip, card) {
    const now = strip.others.aiUsage;
    if (!now) return strip.note(card, tr('AI Usage'), tr('Loading…'));
    if (now.error) return strip.note(card, tr("Couldn't read usage"), tr('Refresh to try again'));
    if (!now.on) return strip.note(card, OFF.ai, tr('Turn it on in Settings'));
    if (!now.items.length) return strip.note(card, tr('No usage to show'), tr('Connect an account in AI Settings'));
    const all = readings(strip), shown = strip.visible(card);
    if (!all.length) {
      if (now.items.some((p) => p.busy)) return strip.note(card, tr('AI Usage'), tr('Checking usage…'));
      return now.items.every((p) => p.noLimits) ? strip.note(card, tr('No usage to show'), tr('This account has no plan limits'))
        : strip.note(card, tr("Couldn't read usage"), tr('Refresh to try again'));
    }
    if (all.length > 4) return strip.columns(shown, 2, (r) => reading(r, 'row'));
    return h('div', 'cw-limits', ...shown.map((r) => reading(r, shown.length === 1 ? 'single' : 'gauge')));
  },
  choices(strip) {
    const now = strip.others.aiUsage, refresh = [tr('Refresh'), () => strip.refreshOther('aiUsage')], settings = [tr('AI Settings'), open(strip, 'aiSettings')];
    return now?.on && now.items.length ? [refresh, settings] : [settings, refresh];
  },
};

export const OTHERS = {
  notes: recent({ id: 'notes', area: 'notes', icon: 'note', empty: [tr('No notes yet'), tr('Create your first note')], what: 'note', first: [[tr('Search Notes'), 'searchNotes'], [tr('Create Note'), 'newNote']] }),
  aiUsage: usage,
  chatSessions: recent({ id: 'chatSessions', area: 'ai', icon: 'chat', empty: [tr('No chats yet'), tr('Open AI Chat to get started')], what: 'chat', first: [[tr('Chat History'), 'chatHistory']] }),
};
