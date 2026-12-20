/*! Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca). */
/**
 * The kit of the SPROCKETS rack: the helpers and panel parts that its modules share.
 *
 * Why a separate file: FILM, TRANSPORT, M411 and the rack use the same helpers. The router's outputs come through the
 * XTM (Ward-Beck XTM console) shell (src/modules/router-flows.ts).
 */

import { type PanelItem } from '../../src/modules/insert-rack';
import { type RackFlow } from '../../src/audio/engine/racks';
import { OUTPUTS, MXL_FLOW } from '../../src/modules/router-flows';
import { renderDotMatrix } from '../../src/views/xtm/lib/dot-matrix';

/** Escapes text for HTML (HyperText Markup Language). Why: flow names and paths go into innerHTML. */
export const escapeHtml = (text: unknown): string =>
  String(text ?? '').replace(/[&<>"]/g, (character) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[character]!));
/**
 * The router's outputs, with their router names. Why: they come first in the input menus, ready to pick (user,
 * 2026-12-04: "the outputs of the routed things should be here ready to go"). All other flows follow.
 */
const ROUTER_OUT = Object.entries(MXL_FLOW).map(([channel, id]) => ({ id, tag: OUTPUTS[+channel]?.tag ?? '', name: OUTPUTS[+channel]?.name ?? id }));
/** Gives the flow menu: ROUTER (the router's outputs), then FLOWS (all other flows). `on` lights the picked one. */
export function flowList(flows: RackFlow[], on: (id: string) => boolean, attribute: string): string {
  const pick = (id: string, label: string, title: string, small = '', off = false) =>
    `<button type="button" class="${on(id) ? 'lb-on' : ''}" ${attribute}="${escapeHtml(id)}" title="${escapeHtml(title)}"${off ? ' disabled' : ''}>${label}${small ? ` <small>${escapeHtml(small)}</small>` : ''}</button>`;
  const routed = ROUTER_OUT.map((output) => {
    const flow = flows.find((candidate) => candidate.id === output.id);
    return pick(output.id, `<b>${escapeHtml(output.tag)}</b> ${escapeHtml(output.name)}`, flow ? `${output.tag} ${output.name}: ${flow.id} · ${flow.channels} ch · ${flow.rate / 1000} kHz` : `${output.tag} ${output.name}: not sent yet (${output.id})`, flow ? String(flow.channels) : '', !flow);
  }).join('');
  const rest = flows.filter((flow) => !ROUTER_OUT.some((output) => output.id === flow.id))
    .map((flow) => pick(flow.id, escapeHtml(flow.label), `${flow.id} · ${flow.domain} · ${flow.channels} ch · ${flow.rate / 1000} kHz`, String(flow.channels))).join('');
  return `<b>ROUTER</b><div class="lb-menu-list lb-menu-router">${routed}</div><b>FLOWS</b><div class="lb-menu-list">${rest}</div>`;
}
/** Gives a decibel value with its sign (− for negative), with one decimal below 10. */
export const signedDecibels = (decibels: number) => `${decibels > 0 ? '+' : decibels < 0 ? '−' : ''}${Math.abs(decibels).toFixed(Math.abs(decibels) < 10 && decibels % 1 ? 1 : 0)}`;
/** Gives the last part of a path. */
export const base = (path: string) => path.split(/[\\/]/).pop() ?? path;
/** Gives seconds as minutes and seconds, `MM:SS`. */
export const mmss = (seconds: number) => `${String(Math.floor(seconds / 60)).padStart(2, '0')}:${String(Math.floor(seconds % 60)).padStart(2, '0')}`;

/** The colours of the small screens: the XTM's own 5×7 dot matrix, in red (user, 2026-12-04: "same as xtm but red"). */
const DOT_MATRIX_ON = '#ff3b2f', DOT_MATRIX_OFF = 'rgba(255, 59, 47, 0.08)';
/** Gives a red dot-matrix screen of `cols` characters. */
export const dotMatrix = (text: string, columns = text.length): string => {
  const padded = text.slice(0, columns).padEnd(columns);
  return `<svg viewBox="-0.8 -0.8 ${(columns * 6.2 - 1.2 + 1.6).toFixed(1)} 7.6" preserveAspectRatio="xMidYMid meet">${renderDotMatrix(padded, 0, 0, 1, DOT_MATRIX_ON, DOT_MATRIX_OFF)}</svg>`;
};

/** Gives a key, its legend and its lamp, across the panel (like the rows of the COMS). */
export const keyRow = (key: string, label: string, height: number, colour: 'red' | 'white' | 'black', lamp: string, led: 'red' | 'amber' | 'green' = 'green'): PanelItem[] => [
  { kind: 'push', key, label, at: [9, height], d: 8, colour },
  { kind: 'text', at: [22, height], s: label, size: 2.3 },
  { kind: 'led', label, at: [34, height], colour: led, meter: lamp },
];
