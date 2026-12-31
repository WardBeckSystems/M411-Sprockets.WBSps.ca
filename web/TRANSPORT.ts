/*! Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca). */
/**
 * The SPROCKETS TRANSPORT, two modules wide: timecode (NTP (Network Time Protocol)), frame rate, IN and OUT, ENABLE CAPTURE,
 * the A/V record key (audio and video on one timecode frame boundary, with its alarm), the next cut and the files. The BIN: the folder that the files go to (a red picker). RECORD TO: the folder that it asks for before the
 * first capture.
 *
 * Why a separate file: each module has its own file. index.ts uses it.
 */

import { panelHtml, type Panel, type PanelItem } from '../../src/modules/insert-rack';
import { base, dotMatrix } from './kit';
import { sprockets, type Sprockets } from './sprockets';
import { escapeMarkup } from '../../src/core/escape-markup';

/** The width of the transport in millimetres: two modules. The timecode is drawn over the panel (lb-tc). The rest are panel parts. */
const TRANSPORT_WIDTH = 81.28;
/** The timecode rates. 100 is the default (user, 2026-12-06: "a `TC` for UTC (Coordinated Universal Time) for the speed this runs at. Default 100"). */
export const FRAME_RATES = ['24', '25', '29.97', '30', '100'];
/** The panel of the transport: LOCK, the rate keys, IN, OUT, BIN, ENABLE CAPTURE and its lamps. */
const TRANSPORT_PANEL: Panel = {
  width: TRANSPORT_WIDTH, top: 128, bottom: 4,
  items: [
    { kind: 'led', label: 'LOCK: NTP synchronized', at: [10, 100], colour: 'green', meter: 'lock' }, { kind: 'text', at: [10, 95], text: 'LOCK', size: 2.1 },
    ...FRAME_RATES.flatMap((rate, rateIndex): PanelItem[] => [
      { kind: 'push', key: 'fps', label: `${rate} fps`, at: [25 + rateIndex * 12.5, 100], diameter: 6.5, colour: 'black', value: rateIndex },
      { kind: 'text', at: [25 + rateIndex * 12.5, 95], text: rate, size: 2.1 },
    ]),
    { kind: 'push', key: 'in', label: 'IN: mark the timecode now (again: clear)', at: [10, 82], diameter: 8, colour: 'white' }, { kind: 'text', at: [10, 76.5], text: 'IN', size: 2.2 },
    { kind: 'push', key: 'out', label: 'OUT: mark the timecode now (again: clear)', at: [10, 66], diameter: 8, colour: 'white' }, { kind: 'text', at: [10, 60.5], text: 'OUT', size: 2.2 },
    { kind: 'text', at: [10, 53.8], text: 'BIN', size: 2.2 },
    { kind: 'push', key: 'capture', label: 'ENABLE CAPTURE', at: [16, 40], diameter: 13, colour: 'red' },
    { kind: 'led', label: 'waiting for IN', at: [8, 27], colour: 'amber', meter: 'wait' },
    { kind: 'led', label: 'capturing', at: [24, 27], colour: 'red', meter: 'roll' },
    { kind: 'text', at: [16, 21], text: 'ENABLE CAPTURE', size: 2.2 },
    { kind: 'push', key: 'av', label: 'A/V REC: audio and video start and stop on one frame boundary', at: [40, 40], diameter: 13, colour: 'red' },
    { kind: 'led', label: 'A/V recording', at: [33, 27], colour: 'red', meter: 'av' },
    { kind: 'led', label: 'A/V alarm: a recorder stopped, a disk is low or the timecodes differ', at: [47, 27], colour: 'amber', meter: 'alarm' },
    { kind: 'text', at: [40, 21], text: 'A/V REC', size: 2.2 },
  ],
};
/** Gives a part drawn over the panel, at its corners in panel millimetres. */
const over = (className: string, left: number, top: number, right: number, bottom: number, html: string, attributes = ''): string => {
  const span = TRANSPORT_PANEL.top - TRANSPORT_PANEL.bottom;
  return `<div class="${className}" ${attributes} style="left:${((left / TRANSPORT_WIDTH) * 100).toFixed(2)}%;top:${(((TRANSPORT_PANEL.top - top) / span) * 100).toFixed(2)}%;width:${(((right - left) / TRANSPORT_WIDTH) * 100).toFixed(2)}%;height:${(((top - bottom) / span) * 100).toFixed(2)}%">${html}</div>`;
};

/** Gives the face of the TRANSPORT: its panel, with the timecode, the IN / OUT fields, the next cut and the newest files over it. */
export function transportFace(state: Sprockets, on: boolean): string {
  // A finished file opens its ADM sheet. One that is still being written has no model and cannot get one.
  const nameOf = (path: string) => base(path).replace(/\.wav$/, '');
  const files = state.files.slice(0, 4).map((file) => `<li class="${file.open ? 'lb-open' : ''}" title="${escapeMarkup(`${file.path} · ${file.tracks} tracks · ${file.seconds} s${file.uuid ? ` · ${file.uuid}` : ''}${file.read_only ? ' · read-only' : ''}${file.open ? '' : ' · click: ADM'}`)}">${file.open ? escapeMarkup(nameOf(file.path)) : `<button type="button" class="lb-adm-file" data-lb-adm="${escapeMarkup(file.path)}">${escapeMarkup(nameOf(file.path))}</button>`}</li>`).join('');
  // The alarms of the A/V take and a refused key come first: the newest files are under them.
  const troubles = [sprockets.refusal(), ...(state.av?.alarms ?? []), state.error].filter(Boolean)
    .map((text) => `<li class="lb-err" title="${escapeMarkup(text)}">${escapeMarkup(text)}</li>`).join('');
  const face = panelHtml({ id: 'TRANSPORT' }, TRANSPORT_PANEL, { fps: Math.max(0, FRAME_RATES.indexOf(state.fps)), in: !!state.in, out: !!state.out, capture: state.capture, av: !!state.av?.running })
    // A function, not a string: in a replacement string `$` patterns in a file path, a folder or an error would copy panel markup.
    .replace(/<\/div>$/, () => [
      over('lb-tc', 4, 124, 77.28, 108, `<span data-lb-tc>${dotMatrix('--:--:--:--')}</span>`, 'title="UTC as timecode at the rate below: this machine\'s clock kept by NTP"'),
      over('lb-field', 18, 85.5, 77.28, 78.5, `<input type="text" class="lb-tcin" data-lb-tcin="in" value="${escapeMarkup(state.in)}" placeholder="--:--:--:--" spellcheck="false" aria-label="IN timecode"${sprockets.online ? '' : ' disabled'}>`),
      over('lb-field', 18, 69.5, 77.28, 62.5, `<input type="text" class="lb-tcin" data-lb-tcin="out" value="${escapeMarkup(state.out)}" placeholder="--:--:--:--" spellcheck="false" aria-label="OUT timecode"${sprockets.online ? '' : ' disabled'}>`),
      // The BIN (user, 2026-12-06: "the path and a selector to the path"): the folder on a red screen. A click picks
      // another of the Tap's choices, or OTHER (typed in RECORD TO).
      over('lb-field lb-bin', 18, 57, 77.28, 50.5, `<select data-lb-bin aria-label="BIN: the folder the files go to, a folder per day in it" title="${escapeMarkup(state.folder)}"${sprockets.online ? '' : ' disabled'}>${[...new Set([state.folder, ...(state.folders ?? [])].filter(Boolean))].map((folder) => `<option value="${escapeMarkup(folder)}"${folder === state.folder ? ' selected' : ''}>${escapeMarkup(folder)}</option>`).join('')}<option value="${OTHER}">OTHER FOLDER…</option></select>`),
      over('lb-cut', 52, 50, 77.28, 30, '<b>NEXT CUT</b><span data-lb-cut>--:--</span><small data-lb-free></small><i class="lb-burns" title="the cue marks: motor at 8 s, changeover at 1 s"><i data-lb-burn="8"></i><i data-lb-burn="1"></i></i>'),
      over('lb-adm-key', 57, 27, 75, 20, `<button type="button" class="wbs-key" data-lb-adm="" title="ADM (Audio Definition Model): show and declare the beds and objects of a recording, and make the ADM file"${on ? '' : ' disabled'}>ADM</button>`),
      over('lb-files', 4, 17, 77.28, 2, `<ol>${troubles}${on ? '' : '<li class="lb-err">needs the Ward-Beck Audio Tap</li>'}${files}</ol>`),
    ].join('') + '</div>');
  return face;
}

/**
 * The localStorage key of the folder that the user kept in RECORD TO. RECORD TO asks where the recordings go before
 * the first capture: a prompt on the page with the folder that the Tap would use, to change or keep. When the user
 * keeps it, this browser does not ask again for that folder. A folder for each day goes in it.
 *
 * Why: the user asked for it (user, 2026-12-04: "where are the recordings going? … i was never asked where to record").
 */
const ASKED_KEY = 'xtm.sprockets.folder';
/** The last choice of the BIN picker: type a folder. */
export const OTHER = '\u0000other';
/**
 * Shows RECORD TO and calls `go` with the folder. It does not ask when the folder was kept before. `ask`: always ask
 * (OTHER FOLDER… of the BIN), not only before the first capture.
 */
export function askFolder(now: string, go: (folder: string) => void, ask = false): void {
  try { if (!ask && now && localStorage.getItem(ASKED_KEY) === now) return go(now); } catch {}
  const back = document.createElement('div');
  back.className = 'lb-ask-back';
  back.innerHTML = `<form class="lb-ask" role="dialog" aria-label="Where to record">
      <b>RECORD TO</b>
      <p>SPROCKETS writes a Broadcast WAVE every 10 minutes, in a folder per day inside this folder, on the machine running the TAP.</p>
      <input type="text" name="folder" spellcheck="false" aria-label="Folder" value="${escapeMarkup(now)}">
      <div><button type="button" class="wbs-key" data-ask="no">CANCEL</button><button type="submit" class="wbs-key active">RECORD HERE</button></div>
    </form>`;
  const close = () => back.remove();
  const folderInput = back.querySelector<HTMLInputElement>('input')!;
  back.querySelector('form')!.addEventListener('submit', (submitEvent) => {
    submitEvent.preventDefault();
    const folder = folderInput.value.trim() || now;
    try { localStorage.setItem(ASKED_KEY, folder); } catch {}
    close();
    go(folder);
  });
  back.addEventListener('click', (clickEvent) => { if (clickEvent.target === back || (clickEvent.target as HTMLElement).closest('[data-ask="no"]')) close(); });
  back.addEventListener('keydown', (keyEvent) => { if (keyEvent.key === 'Escape') close(); keyEvent.stopPropagation(); });
  document.body.appendChild(back);
  folderInput.focus();
  folderInput.select();
}
