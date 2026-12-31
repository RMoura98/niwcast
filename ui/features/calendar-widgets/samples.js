// What the cards in Manage Widgets show: always the same made-up things, never the person's own.
// Follows Tinycast (AGPL-3.0): Tinycast/Features/Widgets/Settings/WidgetSample.swift
import { nothing } from './cards.js';

export function samples(h24, fahrenheit) {
  const now = Date.now(), wave = (i, a, b) => 0.5 + 0.35 * Math.sin(i / a) * Math.cos(i / b);
  return {
    ...nothing(),
    home: {
      h24, fahrenheit, city: 'sample', flightNumber: 'sample', calendar: 'ready', hideTitles: false, cards: [],
      agenda: [{ id: '1', title: tr('Design review'), color: '#f87171', time: h24 ? '15:20' : '3:20 PM', pill: tr('in 12 min'), soon: true }],
      clocks: [{ label: tr('London'), zone: 'Europe/London' }, { label: tr('Tokyo'), zone: 'Asia/Tokyo' }, { label: tr('New York'), zone: 'America/New_York' }],
    },
    weather: { city: tr('Lisbon'), zone: 'Europe/Lisbon', fetched: now, hours: [{ at: now, condition: 'partlycloudy_day', celsius: 24 }] },
    flight: {
      state: 'found',
      flight: { number: 'BA282', phase: 'inFlight', phaseTitle: tr('In Flight'), status: tr('In Flight'), detail: tr`ETA ${h24 ? '11:05' : '11:05 AM'}`, from: { code: 'LAX' }, to: { code: 'LHR' }, progress: 0.4 },
    },
    track: { app: 'sample', title: 'Nocturne', artist: 'Frédéric Chopin', playing: true, position: 28, duration: 100, rate: 0, read: now, canToggle: true },
    others: {
      notes: { on: true, items: [{ id: '1', title: tr('Weekend plans'), at: now }, { id: '2', title: tr('Reading list'), at: now }] },
      chatSessions: { on: true, items: [{ id: '1', title: tr('Design review'), at: now, busy: true }, { id: '2', title: tr('Trip ideas'), at: now, busy: false }] },
      aiUsage: { on: true, items: [{ id: 'claude', title: 'Claude', seconds: 1, plan: { windows: [{ id: 'five_hour', title: tr('5-hour'), used: 38, level: 0, resetsAt: null }] } }] },
    },
    history: Array.from({ length: 60 }, (_, i) => ({
      at: i * 1000, cpu: { user: wave(i, 5, 9) * 0.5, system: 0.06 }, memory: { used: (10 + wave(i, 12, 7) * 4) * 2 ** 30, total: 32 * 2 ** 30 },
      rates: { down: wave(i, 4, 9) * 4e6, up: wave(i, 6, 5) * 9e5 },
    })),
  };
}
