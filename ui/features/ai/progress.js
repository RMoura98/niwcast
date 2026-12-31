// The small message while a quick action works on text it will replace. It never has the keyboard, only the mouse.
// Follows Tinycast (AGPL-3.0): showProgress in Features/QuickActions/UI/QuickActionCoordinator.swift
import { el } from './dom.js';

const ctx = window.niwcast.feature('ai');
const label = el('span', { aria: { role: 'status' } });
const cancel = el('button', { type: 'button', title: tr('Cancel'), aria: { label: tr('Cancel') }, onclick: () => ctx.call('quickStop').catch(() => {}) }, ctx.icon('close'));
document.body.append(el('div', { className: 'pill' }, el('i', { className: 'spin' }), label, cancel));
ctx.call('quick').then((q) => { label.textContent = tr(q?.progress) ?? tr('Working…'); }).catch(() => {});
