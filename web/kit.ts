/*! Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca). */
/**
 * The kit of the SPROCKETS rack: the helpers and panel parts that its modules share.
 *
 * Why a separate file: FILM, TRANSPORT, M411 and the rack use the same helpers. The router's outputs come through the
 * XTM shell (src/modules/router-flows.ts).
 */

import { type PanelItem } from '../../src/modules/insert-rack';
import { type RackFlow } from '../../src/audio/engine/racks';
import { OUTPUTS, MXL_FLOW } from '../../src/modules/router-flows';
import { renderDotMatrix } from '../../src/views/xtm/lib/dot-matrix';

/** Escapes text for HTML. Why: flow names and paths go into innerHTML. */
export const esc = (v: unknown): string =>
  String(v ?? '').replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]!));
/**
 * The router's outputs, with their router names. Why: they come first in the input menus, ready to pick (user,
 * 2026-12-04: "the outputs of the routed things should be here ready to go"). All other flows follow.
 */
const ROUTER_OUT = Object.entries(MXL_FLOW).map(([c, id]) => ({ id, tag: OUTPUTS[+c]?.tag ?? '', name: OUTPUTS[+c]?.name ?? id }));
/** Gives the flow menu: ROUTER (the router's outputs), then FLOWS (all other flows). `on` lights the picked one. */
export function flowList(flows: RackFlow[], on: (id: string) => boolean, attr: string): string {
  const pick = (id: string, label: string, title: string, small = '', off = false) =>
    `<button type="button" class="${on(id) ? 'lb-on' : ''}" ${attr}="${esc(id)}" title="${esc(title)}"${off ? ' disabled' : ''}>${label}${small ? ` <small>${esc(small)}</small>` : ''}</button>`;
  const routed = ROUTER_OUT.map((r) => {
    const f = flows.find((x) => x.id === r.id);
    return pick(r.id, `<b>${esc(r.tag)}</b> ${esc(r.name)}`, f ? `${r.tag} ${r.name}: ${f.id} · ${f.channels} ch · ${f.rate / 1000} kHz` : `${r.tag} ${r.name}: not sent yet (${r.id})`, f ? String(f.channels) : '', !f);
  }).join('');
  const rest = flows.filter((x) => !ROUTER_OUT.some((r) => r.id === x.id))
    .map((x) => pick(x.id, esc(x.label), `${x.id} · ${x.domain} · ${x.channels} ch · ${x.rate / 1000} kHz`, String(x.channels))).join('');
  return `<b>ROUTER</b><div class="lb-menu-list lb-menu-router">${routed}</div><b>FLOWS</b><div class="lb-menu-list">${rest}</div>`;
}
/** Gives a dB value with its sign (− for negative), with one decimal below 10. */
export const dB = (v: number) => `${v > 0 ? '+' : v < 0 ? '−' : ''}${Math.abs(v).toFixed(Math.abs(v) < 10 && v % 1 ? 1 : 0)}`;
/** Gives the last part of a path. */
export const base = (p: string) => p.split(/[\\/]/).pop() ?? p;
/** Gives seconds as MM:SS. */
export const mmss = (s: number) => `${String(Math.floor(s / 60)).padStart(2, '0')}:${String(Math.floor(s % 60)).padStart(2, '0')}`;

/** The colours of the small screens: the XTM's own 5×7 dot matrix, in red (user, 2026-12-04: "same as xtm but red"). */
const DM_ON = '#ff3b2f', DM_OFF = 'rgba(255, 59, 47, 0.08)';
/** Gives a red dot-matrix screen of `cols` characters. */
export const dotMatrix = (text: string, cols = text.length): string => {
  const t = text.slice(0, cols).padEnd(cols);
  return `<svg viewBox="-0.8 -0.8 ${(cols * 6.2 - 1.2 + 1.6).toFixed(1)} 7.6" preserveAspectRatio="xMidYMid meet">${renderDotMatrix(t, 0, 0, 1, DM_ON, DM_OFF)}</svg>`;
};

/** Gives a key, its legend and its lamp, across the panel (like the rows of the COMS). */
export const keyRow = (key: string, label: string, y: number, colour: 'red' | 'white' | 'black', lamp: string, led: 'red' | 'amber' | 'green' = 'green'): PanelItem[] => [
  { kind: 'push', key, label, at: [9, y], d: 8, colour },
  { kind: 'text', at: [22, y], s: label, size: 2.3 },
  { kind: 'led', label, at: [34, y], colour: led, meter: lamp },
];
