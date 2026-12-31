/*! Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca). */
/**
 * The M411 (1969, transcription preamplifier) as a track of SPROCKETS, on `MAG WRITER`: its red screen, ARM, GAIN,
 * SCRATCH, `REC` and its small square VU (Volume Unit) (the equaliser trims and the bar were removed, 2026-12-08).
 *
 * Why a separate file: each module has its own file. index.ts uses it.
 */

import { panelHtml, type Panel, type PanelKnob } from '../../src/modules/insert-rack';
import { signedDecibels, base, dotMatrix, keyRow } from './kit';
import { maskingTape, tapeStore } from '../../src/modules/masking-tape';
import { squareVuSvg } from '../../src/modules/square-vu';

/**
 * The masking tape at the foot of each dubber: the user writes, colours or draws on it (the XTM (Ward-Beck XTM console)'s
 * src/modules/masking-tape.ts).
 *
 * Why: the user asked for it (user, 2026-12-07: "masking tape at the bottom", "for each `mag` dubber").
 */
export const tapes = tapeStore('xtm.sprockets');
import type { Track, LbFile } from './sprockets';
import { escapeMarkup } from '../../src/core/escape-markup';

/** Gives the name of a file for an eight-character screen: its clock, HH-MM-SS (the date is its folder). */
export const fileClock = (path: string) => (/(\d\d-\d\d-\d\d)(?: \(\d+\))?\.wav$/i.exec(path)?.[1] ?? base(path).replace(/\.wav$/i, '')).toUpperCase().slice(0, 8);

/** The GAIN knob of the M411: −20 … +20 decibels in 0.5 decibel steps. */
export const GAIN: PanelKnob = {
  kind: 'knob', key: 'gain_db', label: 'GAIN', at: [20.3, 86], diameter: 10, minimum: -20, maximum: 20, step: 0.5, unit: 'dB',
  scale: [[-20, '−20'], [0, '0'], [20, '+20']], fmt: (decibels) => `${signedDecibels(decibels)} dB`,
};
/**
 * The panel of the M411 as a track: `REC` at the top under the screen, above the lamp of ARM (user, 2026-12-08: "move
 * record button up top"), then ARM, GAIN and SCRATCH. The square VU is below them (m411Face).
 */
const M411_PANEL: Panel = {
  width: 40.64, top: 128, bottom: 4,
  items: [
    { kind: 'text', at: [22, 114], text: 'REC', size: 2.3 }, { kind: 'led', label: 'recording', at: [34, 114], colour: 'red', meter: 'rec' },
    ...keyRow('arm', 'ARM', 104, 'red', 'arm', 'red'),
    GAIN, { kind: 'text', at: [20.3, 76.5], text: 'GAIN', size: 2.2 },
    ...keyRow('scratch', 'SCRATCH', 67, 'black', 'scratch', 'amber'),
  ],
};

/** Gives the face of an M411 and the title of its input (the screen, the panel, the square VU and its tape). */
export function trackAmplifierFace(track: Track, on: boolean, openFile: LbFile | undefined): { face: string; inTitle: string } {
  // The screen: the file that the track goes into (user, 2026-12-04: "this should be the file name and 8 wide"). The
  // Tap names the files by the clock, YYYY-MM-DD HH-MM-SS.wav, so the time fills the eight characters.
  const name = !on ? 'NO TAP' : track.arm && openFile ? fileClock(openFile.path) : track.arm ? 'ARMED' : '--------';
  const inTitle = `INPUT: ${on ? (track.flow ? `${track.label || track.flow}, ${track.ch ? `channel ${track.ch}` : 'the mono sum'}` : 'none') : 'start the Ward-Beck Audio Tap'} (click to choose)`;
  const face = panelHtml({ id: `TRK${track.n}` }, M411_PANEL, { arm: track.arm, gain_db: track.gain_db, scratch: track.scratch })
      // A function, not a string: in a replacement string `$` patterns in a flow label or a file path would copy panel markup into the title.
      .replace(/<\/div>$/, () => `<div class="lb-screen" style="left:6%;width:88%;top:${((128 - 126.5) / 124 * 100).toFixed(2)}%;height:${(7 / 124 * 100).toFixed(2)}%" title="${escapeMarkup(track.arm && openFile ? `${openFile.path} · ${inTitle}` : inTitle)}">${dotMatrix(name, 8)}</div>`
        // The small square VU of the track under SCRATCH, with its tape on the black of the meter (user, 2026-12-08:
        // "replace the bar meter and the knob … those knobs did nothing … a small VU meter square … the masking tape over the meter").
        + `<div class="ir-vusq lb-vu" data-lb-vu="${track.n}" style="left:50%;top:${((128 - 34) / 124 * 100).toFixed(2)}%">${squareVuSvg()}`
        + `<div class="lb-vu-chin">${maskingTape(tapes, `TRK${track.n}`, '', { className: 'lb-tape' })}</div></div></div>`);
  return { face, inTitle };
}
