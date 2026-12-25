/*! Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca). */
/**
 * The FILM machine: the drawing of the transport and of the heads, its screens, and its paint on each answer.
 *
 * Why: the user asked for it (user, 2026-12-04: "a module that is a `35mm` sprocket film running over heads … a record
 * head playout that is a single MXL (Media eXchange Layer) flow in and out for the record buffer and the playback buffer head … so the user
 * can move the sprocket to head offset to make sync … a N TRACK TAP HEAD"). The drawing follows the user's transport
 * sketch: supply reel, tension arm, hold-back sprocket, damping roller, the drum with ERASE / RECORD / PLAY, damping
 * roller, main drive sprocket, tension arm, take-up reel. index.ts puts it in a slot seven modules wide. film-trace.ts
 * paints the trace on it.
 *
 * - Top: the transport. The reels and sprockets turn at the speed of the film (35 millimetre: 18 inches a second at 24
 *   frames a second, 96 perforations a second; 16 millimetre: 7.2 inches a second, 24). The perforations of the film move along its path.
 * - Front: the heads from the front over the full-coat. One lane for each track (N, the flow of the RECORD head), each
 *   lit by its level. The RECORD head is at the left, and the PLAY head is the offset further on. Drag the PLAY head
 *   along the perforations (or turn the mouse wheel over it; double-click: 0) to set the sprocket-to-head offset.
 * - The magnetic tape viewer lies on the film right after the PLAY head: through its lens each track is a row of
 *   bars, close where the recorded flux is strong, far apart where it is weak.
 * - Screens: OFFSET in frames + perforations, the milliseconds, FOOTAGE (feet + frames), the stock.
 *
 * The Tap runs the film (Sprockets.WBSps.ca/rust, /api/sprockets {film}). The top screw picks the flow of the RECORD
 * head. The bottom screw shows the flow of the PLAY head (wbs-sprockets-play).
 */

import { renderDotMatrix } from '../../src/views/xtm/lib/dot-matrix';
import { type Sprockets } from './sprockets';
import { putVar } from '../../src/modules/visible-loop';

/** The `film` part of the GET /api/sprockets reply. */
export interface Film {
  input: string; input_label: string; format: string; stacks: number;
  'offset_perfs': number; 'max_perfs': number; offset_frames: string; 'offset_ms': number;
  'perfs_per_frame': number; film_fps: number; 'ips': number; feet: string; 'perfs_run': number;
  in: number[]; out: number[]; out_flow: string; tracks: number;
}

/** The colours of the red dot-matrix screens (lit, unlit). */
const DOT_MATRIX_ON = '#ff3b2f', DOT_MATRIX_OFF = 'rgba(255, 59, 47, 0.08)';
/** Gives a red dot-matrix screen of `cols` characters, aligned right. */
const dotMatrix = (text: string, columns: number) =>
  `<svg viewBox="-0.8 -0.8 ${(columns * 6.2 - 1.2 + 1.6).toFixed(1)} 7.6" preserveAspectRatio="xMidYMid meet">${renderDotMatrix(text.slice(0, columns).padStart(columns), 0, 0, 1, DOT_MATRIX_ON, DOT_MATRIX_OFF)}</svg>`;
/** Escapes text for HTML (HyperText Markup Language). */
const escapeHtml = (text: unknown): string => String(text ?? '').replace(/[&<>"]/g, (character) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[character]!));

/** The distance between perforations in the front view, in pixels. */
export const PERFORATION_PIXELS = 9;
/**
 * The maximum shown speed of the motion, in perforations a second.
 *
 * Why: the user asked for it (user, 2026-12-07: "pull the animation detail back … the things don't seem to all move
 * and turn"). At the real speed (70 millimetre at 25 frames a second is 125 a second), a tooth or a perforation moves about a whole pitch
 * each screen frame, so it looks stopped or moving back. All parts move at the same shown speed, so the film, the
 * wheels that it turns and the tracks on it move together, and the user can read the tracks.
 */
export const SHOWN_PERFORATIONS_A_SECOND = 10;
/** Gives the shown speed divided by the real speed (≤ 1). */
export const shownScale = (film: Film) => Math.min(1, SHOWN_PERFORATIONS_A_SECOND / Math.max(1, film.film_fps * film.perfs_per_frame));
/** The pitch of the perforations along the film path of the transport (its dashes, 3 + 6). */
const PATH_PITCH = 9;
/** Gives one turn of a wheel in perforations: its circumference where the film touches it, divided by the pitch. */
const turn = (radius: number) => ((2 * Math.PI * radius) / PATH_PITCH).toFixed(2);
/** The horizontal position of the RECORD head in the front view. */
export const RECORD_HEAD_LEFT = 150;
/** The most perforations between the heads that the front view shows before the strip breaks. */
const VIEW_PERFORATIONS = 64;
/** The geometry of the full-coat in the front view: the tracks in LANES_HEIGHT, the timecode pilot below them. */
const TOP = 34, FULL_COAT_HEIGHT = 120, LANES_HEIGHT = 106, TIMECODE_TOP = TOP + 109, TIMECODE_HEIGHT = 8;
/**
 * The ends of the strip in the front view, far past its view box, so that the film runs from edge to edge of a module of
 * any width (user, 2026-12-23: "the film should go edge to edge width"). The module clips it (sprockets.css).
 */
export const STRIP_LEFT = 20 - 53 * 18, STRIP_RIGHT = 1840;
const STRIP_WIDTH = STRIP_RIGHT - STRIP_LEFT;
/** The period of the pilot pattern: one frame of 4 perforations. The pattern is the LTC (Linear Timecode) sync word in biphase mark (a
 *  transition each cell, and a second one at mid-cell for a 1). */
const TIMECODE_PERIOD = 4 * PERFORATION_PIXELS;
/** Gives the path of the timecode pilot along the front view. */
function pilotPath(): string {
  const bits = '0011111111111101', cell = TIMECODE_PERIOD / bits.length;
  let high = false, path = '';
  const levelTop = (upper: boolean) => (upper ? TIMECODE_TOP + 1 : TIMECODE_TOP + TIMECODE_HEIGHT - 1);
  for (let frame = Math.floor((STRIP_LEFT - 20) / TIMECODE_PERIOD) - 1; 20 + frame * TIMECODE_PERIOD < STRIP_RIGHT + TIMECODE_PERIOD; frame++) {
    [...bits].forEach((bit, bitIndex) => {
      const horizontal = 20 + frame * TIMECODE_PERIOD + bitIndex * cell;
      high = !high; path += `${path ? 'L' : 'M'}${horizontal.toFixed(2)} ${levelTop(!high)}L${horizontal.toFixed(2)} ${levelTop(high)}`;
      if (bit === '1') { high = !high; path += `L${(horizontal + cell / 2).toFixed(2)} ${levelTop(!high)}L${(horizontal + cell / 2).toFixed(2)} ${levelTop(high)}`; }
    });
  }
  return path;
}
/** The pilot path, made one time. */
const PILOT = pilotPath();

/** Gives a sprocket: a wheel with `teeth` teeth that turns (the group with data-film-spin). */
function sprocket(horizontal: number, vertical: number, radius: number, teeth: number, spin: string, brass = true): string {
  const teethSvg = Array.from({ length: teeth }, (_, toothIndex) => `<rect x="-2" y="${-radius - 5}" width="4" height="6" transform="rotate(${(360 / teeth) * toothIndex})"/>`).join('');
  return `<g transform="translate(${horizontal} ${vertical})"><g data-film-spin="${spin}" style="--turn:${turn(radius + FILM_HALF)}"><g class="film-teeth">${teethSvg}</g>
    <circle r="${radius}" fill="url(#film-${brass ? 'brass' : 'steel'})"/><circle r="${radius * 0.55}" fill="#1e293b"/>
    <rect x="-1.5" y="${-radius * 0.95}" width="3" height="${radius * 0.4}" fill="#1e293b"/></g><circle r="${radius * 0.18}" fill="#e2e8f0"/></g>`;
}
/** The radius of a reel and of the oxide pack on it, and the places of the two reels, in the units of the transport. */
// drawn at a radius of 110 and scaled up to fill the transport's height (user, 2026-12-24: "the supply and takeup need to be larger")
const DRAWN_RADIUS = 110, REEL_RADIUS = 142, PACK_RADIUS = 111, SUPPLY_HORIZONTAL = -37, TAKE_UP_HORIZONTAL = 957, REEL_VERTICAL = 150;
/**
 * Gives a silver reel with four round holes, its oxide pack behind it and its label (user, 2026-12-23: "bigger silver
 * reels with the 4 hols like thesa"). The oxide shows round the rim of each hole.
 */
function reel(horizontal: number, label: string, spin: string): string {
  const holes = [0, 90, 180, 270].map((angle) => `<circle cy="-64" r="25" class="film-reel-hole" transform="rotate(${angle})"/>`).join('');
  return `<g transform="translate(${horizontal} ${REEL_VERTICAL})"><g transform="scale(${(REEL_RADIUS / DRAWN_RADIUS).toFixed(4)})"><g data-film-spin="${spin}" style="--turn:${turn(PACK_RADIUS)}">
    <circle r="${DRAWN_RADIUS}" fill="url(#film-reel)" stroke="#8a8f96" stroke-width="2.5"/><circle r="${DRAWN_RADIUS - 6}" fill="none" stroke="#f1f3f5" stroke-opacity="0.6"/>${holes}
    <circle r="22" fill="url(#film-reel)" stroke="#6b7077" stroke-width="1.5"/><circle r="8" fill="#1e293b"/><circle cx="-13" cy="8" r="3" fill="#4b5057"/><circle cx="13" cy="8" r="3" fill="#4b5057"/></g></g>
    <text y="${REEL_RADIUS - 14}" class="film-lbl film-reel-lbl">${label}</text></g>`;
}
/** Gives a roller that the film turns the other way (the film goes under it), with a mark on its face so that the turn shows. */
const roller = (horizontal: number, vertical: number, label?: string) =>
  `<g transform="translate(${horizontal} ${vertical})"><g data-film-spin="roller" data-film-ccw style="--turn:${turn(12 + FILM_HALF)}"><circle r="12" fill="url(#film-steel)" stroke="#334155"/><rect x="-1" y="-11" width="2" height="6" fill="#334155"/></g><circle r="3" fill="#1e293b"/>${label ? `<text y="30" class="film-lbl">${label}</text>` : ''}</g>`;
/** Gives a tension arm with its roller and its label. */
const arm = (pivotHorizontal: number, pivotVertical: number, rollerHorizontal: number, rollerVertical: number, label: string) =>
  `<line x1="${pivotHorizontal}" y1="${pivotVertical}" x2="${rollerHorizontal}" y2="${rollerVertical}" stroke="#94a3b8" stroke-width="5" stroke-linecap="round"/><circle cx="${pivotHorizontal}" cy="${pivotVertical}" r="8" fill="url(#film-steel)"/>${roller(rollerHorizontal, rollerVertical)}<text x="${rollerHorizontal}" y="${rollerVertical + 30}" class="film-lbl">${label}</text>`;

/** A wheel that the film goes on: centre, the radius of the centre line of the film on it, and the direction it turns (1 = clockwise). */
type Wheel = [horizontal: number, vertical: number, radius: number, turn: 1 | -1];
/** Half the thickness of the film: it sits on the face of a wheel, not through it. */
const FILM_HALF = 3.5;
/** The threading: from the top of the supply pack, under the tension roller, over the hold-back, under a damping
 *  roller, over the drum, under a damping roller, over the drive, under the tension roller, onto the top of the take-up pack. */
const THREADING: Wheel[] = [
  [SUPPLY_HORIZONTAL, REEL_VERTICAL, PACK_RADIUS, 1],
  [192, 162, 12 + FILM_HALF, -1],
  [270, 162, 30 + FILM_HALF, 1],
  [354, 236, 12 + FILM_HALF, -1],
  [460, 205, 58 + FILM_HALF, 1],
  [566, 236, 12 + FILM_HALF, -1],
  [650, 162, 30 + FILM_HALF, 1],
  [728, 162, 12 + FILM_HALF, -1],
  [TAKE_UP_HORIZONTAL, REEL_VERTICAL, PACK_RADIUS, 1],
];

/** Gives the straight run from wheel a to wheel b: where it leaves a and where it touches b (tangent to both, and
 *  each wheel turns its own way). */
function tangent(fromWheel: Wheel, toWheel: Wheel): [number, number, number, number] {
  const [fromHorizontal, fromVertical, fromRadius, fromTurn] = fromWheel, [toHorizontal, toVertical, toRadius, toTurn] = toWheel;
  const deltaHorizontal = toHorizontal - fromHorizontal, deltaVertical = toVertical - fromVertical, distance = Math.hypot(deltaHorizontal, deltaVertical);
  // Signed radii: the normal n from each centre to its touch point satisfies n·d = R1 − R2.
  const fromSignedRadius = -fromTurn * fromRadius, toSignedRadius = -toTurn * toRadius, cosine = (fromSignedRadius - toSignedRadius) / distance, sine = Math.sqrt(Math.max(0, 1 - cosine * cosine));
  const unitHorizontal = deltaHorizontal / distance, unitVertical = deltaVertical / distance;
  for (const side of [1, -1]) {
    const normalHorizontal = cosine * unitHorizontal - side * sine * unitVertical, normalVertical = cosine * unitVertical + side * sine * unitHorizontal;
    const touchPoints = [fromHorizontal + fromSignedRadius * normalHorizontal, fromVertical + fromSignedRadius * normalVertical, toHorizontal + toSignedRadius * normalHorizontal, toVertical + toSignedRadius * normalVertical] as [number, number, number, number];
    // The film that leaves a must move in the direction that a turns there (screen y down: clockwise = (−n.y, n.x)).
    const outwardHorizontal = (touchPoints[0] - fromHorizontal) / fromRadius, outwardVertical = (touchPoints[1] - fromVertical) / fromRadius;
    if (((touchPoints[2] - touchPoints[0]) * -outwardVertical + (touchPoints[3] - touchPoints[1]) * outwardHorizontal) * fromTurn > 0) return touchPoints;
  }
  return [fromHorizontal, fromVertical, toHorizontal, toVertical];
}

/** One piece of the path of the film: a straight run, or the arc on a wheel (angles in radians, clockwise on the screen). */
type Piece =
  | { from: [number, number]; to: [number, number] }
  | { wheel: Wheel; start: number; sweep: number };

/** Gives the path of the film: tangent runs between the wheels, wrapped around each one; and its pieces in order. */
function filmPath(): { path: string; pieces: Piece[] } {
  const fixed = (value: number) => value.toFixed(1);
  const runs = THREADING.slice(1).map((wheel, wheelIndex) => tangent(THREADING[wheelIndex], wheel));
  // Wound on: the film comes off the edge of the supply pack and goes around the take-up pack (user, 2026-12-04: "this
  // needs to curve under or go onto the spool"), WIND of a turn each, so it is never a loose end in the air.
  const WIND = (300 / 360) * 2 * Math.PI;
  const onPack = ([horizontal, vertical, radius, turn]: Wheel, pointHorizontal: number, pointVertical: number, back: boolean): [number, number] => {
    const angle = Math.atan2(pointVertical - vertical, pointHorizontal - horizontal) + (back ? -1 : 1) * turn * WIND;
    return [horizontal + radius * Math.cos(angle), vertical + radius * Math.sin(angle)];
  };
  const [supplyWheel, takeUpWheel] = [THREADING[0], THREADING[THREADING.length - 1]];
  const supplyStart = onPack(supplyWheel, runs[0][0], runs[0][1], true);
  const angleOn = ([horizontal, vertical]: Wheel, pointHorizontal: number, pointVertical: number) => Math.atan2(pointVertical - vertical, pointHorizontal - horizontal);
  const line = ([fromHorizontal, fromVertical, toHorizontal, toVertical]: [number, number, number, number]): Piece => ({ from: [fromHorizontal, fromVertical], to: [toHorizontal, toVertical] });
  const pieces: Piece[] = [{ wheel: supplyWheel, start: angleOn(supplyWheel, ...supplyStart), sweep: WIND }, line(runs[0])];
  let path = `M ${fixed(supplyStart[0])} ${fixed(supplyStart[1])} A ${fixed(supplyWheel[2])} ${fixed(supplyWheel[2])} 0 1 ${supplyWheel[3] > 0 ? 1 : 0} ${fixed(runs[0][0])} ${fixed(runs[0][1])} L ${fixed(runs[0][2])} ${fixed(runs[0][3])}`;
  for (let runIndex = 1; runIndex < runs.length; runIndex++) {
    const [horizontal, vertical, radius, turn] = THREADING[runIndex];
    const angleIn = Math.atan2(runs[runIndex - 1][3] - vertical, runs[runIndex - 1][2] - horizontal), angleOut = Math.atan2(runs[runIndex][1] - vertical, runs[runIndex][0] - horizontal);
    const sweep = ((turn * (angleOut - angleIn)) % (2 * Math.PI) + 2 * Math.PI) % (2 * Math.PI);
    pieces.push({ wheel: THREADING[runIndex], start: angleIn, sweep }, line(runs[runIndex]));
    path += ` A ${fixed(radius)} ${fixed(radius)} 0 ${sweep > Math.PI ? 1 : 0} ${turn > 0 ? 1 : 0} ${fixed(runs[runIndex][0])} ${fixed(runs[runIndex][1])} L ${fixed(runs[runIndex][2])} ${fixed(runs[runIndex][3])}`;
  }
  const last = runs[runs.length - 1], takeUpEnd = onPack(takeUpWheel, last[2], last[3], false);
  path += ` A ${fixed(takeUpWheel[2])} ${fixed(takeUpWheel[2])} 0 1 ${takeUpWheel[3] > 0 ? 1 : 0} ${fixed(takeUpEnd[0])} ${fixed(takeUpEnd[1])}`;
  pieces.push({ wheel: takeUpWheel, start: angleOn(takeUpWheel, last[2], last[3]), sweep: WIND });
  return { path, pieces };
}

/** The length of one perforation mark along the film path of the transport. */
const PATH_MARK = 3;
/**
 * Gives the perforation marks of one piece of the film path, in a group that slides (a straight run) or turns (an arc)
 * by one pitch and starts again (sprockets.css).
 *
 * Why: the marks were one dashed path with an animated stroke-dashoffset, which the browser painted again on the main
 * thread in every frame (XTM (Ward-Beck XTM console) #264). A transform animation runs on the compositor.
 */
function perforationMarks(piece: Piece): string {
  const dashes = `stroke-dasharray="${PATH_MARK} ${PATH_PITCH - PATH_MARK}"`;
  // Whole pitches only, so that a mark hardly passes the end of its piece as it moves on by one pitch.
  const lengthFor = (length: number) => (Math.max(1, Math.round(length / PATH_PITCH)) - 1) * PATH_PITCH + PATH_MARK;
  if ('from' in piece) {
    const deltaHorizontal = piece.to[0] - piece.from[0], deltaVertical = piece.to[1] - piece.from[1];
    const degrees = (Math.atan2(deltaVertical, deltaHorizontal) * 180) / Math.PI;
    return `<g transform="translate(${piece.from[0].toFixed(2)} ${piece.from[1].toFixed(2)}) rotate(${degrees.toFixed(3)})"><path data-film-perfs="slide" d="M 0 0 H ${lengthFor(Math.hypot(deltaHorizontal, deltaVertical))}" ${dashes}/></g>`;
  }
  const [horizontal, vertical, radius, direction] = piece.wheel;
  const drawn = lengthFor(radius * piece.sweep) / radius, end = piece.start + direction * drawn;
  const point = (angle: number) => `${(radius * Math.cos(angle)).toFixed(2)} ${(radius * Math.sin(angle)).toFixed(2)}`;
  const step = (((direction * PATH_PITCH) / radius) * 180) / Math.PI;
  return `<g transform="translate(${horizontal} ${vertical})"><path data-film-perfs="turn" style="--step:${step.toFixed(3)}deg" d="M ${point(piece.start)} A ${radius} ${radius} 0 ${drawn > Math.PI ? 1 : 0} ${direction > 0 ? 1 : 0} ${point(end)}" ${dashes}/></g>`;
}

/** Gives the transport, from the user's drawing (viewBox 1280 × 300: the reels stand out to the sides). */
function transportSvg(film: Film): string {
  // The path of the film: supply → arm → hold-back → damping → drum (over its top) → damping → drive → arm → take-up.
  const { path, pieces } = filmPath();
  return `<svg class="film-transport" viewBox="-180 0 1280 300" preserveAspectRatio="xMidYMid meet" aria-hidden="true">
    <defs>
      <radialGradient id="film-steel" cx="40%" cy="40%" r="60%"><stop offset="0" stop-color="#e2e8f0"/><stop offset="0.65" stop-color="#94a3b8"/><stop offset="1" stop-color="#475569"/></radialGradient>
      <radialGradient id="film-brass" cx="40%" cy="40%" r="60%"><stop offset="0" stop-color="#fde68a"/><stop offset="0.6" stop-color="#d97706"/><stop offset="1" stop-color="#78350f"/></radialGradient>
      <linearGradient id="film-reel" x1="0.15" y1="0.1" x2="0.85" y2="0.9"><stop offset="0" stop-color="#eceff1"/><stop offset="0.55" stop-color="#c3c8cd"/><stop offset="1" stop-color="#8d939a"/></linearGradient>
      <linearGradient id="film-oxide" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#5c3a21"/><stop offset="0.5" stop-color="#7c4d2b"/><stop offset="1" stop-color="#4a2e19"/></linearGradient>
      <linearGradient id="film-head" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="#334155"/><stop offset="0.5" stop-color="#64748b"/><stop offset="1" stop-color="#1e293b"/></linearGradient>
    </defs>
    <text x="48" y="26" class="film-title">${film.format === 'WIDE' ? 'WIDE-BANDWIDTH' : `${escapeHtml(film.format)}MM`} FULL-COAT · ${+film.ips.toFixed(1)} IPS @ ${film.film_fps} FPS · ${film.tracks}-TRACK TAP HEAD</text>
    <path d="${path}" fill="none" stroke="#7c4d2b" stroke-width="7" stroke-linejoin="round"/>
    <g fill="none" stroke="#fde68a" stroke-width="2">${pieces.map(perforationMarks).join('')}</g>
    ${reel(SUPPLY_HORIZONTAL, 'SUPPLY', 'reel')}${reel(TAKE_UP_HORIZONTAL, 'TAKE-UP', 'reel')}
    ${arm(150, 90, 192, 162, 'TENSION')}${arm(770, 90, 728, 162, 'TENSION')}
    ${sprocket(270, 162, 30, 16, 'sprocket')}<text x="270" y="222" class="film-lbl film-brass">HOLD-BACK</text>
    ${sprocket(650, 162, 30, 16, 'sprocket')}<text x="650" y="222" class="film-lbl film-brass">DRIVE</text>
    ${roller(354, 236, 'DAMPING')}${roller(566, 236, 'DAMPING')}
    <g transform="translate(460 205)"><g data-film-spin="drum" style="--turn:${turn(58 + FILM_HALF)}"><circle r="58" fill="url(#film-steel)" stroke="#334155" stroke-width="2"/><circle r="40" fill="none" stroke="#475569" stroke-dasharray="4 4"/><circle r="11" fill="#1e293b"/></g><text y="84" class="film-lbl">DRUM</text></g>
    <g transform="translate(372 62)"><rect width="176" height="58" rx="5" fill="#111827" stroke="#334155"/>
      ${['ERASE', 'RECORD', 'PLAY'].map((headName, headIndex) => `<g transform="translate(${14 + headIndex * 54} 10)"><text x="21" y="8" class="film-head-lbl film-head-${headName.toLowerCase()}">${headName}</text><rect y="14" width="42" height="28" rx="3" fill="url(#film-head)" stroke="#0b1120"/><rect x="20" y="16" width="2" height="24" class="film-gap" data-film-gap="${headName.toLowerCase()}"/></g>`).join('')}
    </g>
  </svg>`;
}

/** The magnetic tape viewer: its outer radius, the radius of its lens, and the centre of the strip it lies on (y). */
export const VIEWER_RADIUS = 84, LENS_RADIUS = 61, VIEWER_CENTRE_VERTICAL = TOP - 16 + (FULL_COAT_HEIGHT + 32) / 2;
/** Gives the centre (x) of the viewer for the PLAY head at `play`: just right of the head, kept on the film. */
export const viewerCentre = (play: number) => Math.min(play + 15 + 3 + VIEWER_RADIUS, 920 - VIEWER_RADIUS - 2);

/**
 * Gives the magnetic tape viewer lying on the film right after the PLAY head: a chrome ring, a tinted lens, and through
 * the lens each track as a row of short bars across its lane, close where the flux is strong and far apart where it is
 * weak (film-trace.ts writes one path a lane, data-film-mag, in film coordinates that slide with the film).
 *
 * Why: the user asked for it (user, 2026-12-13: "before the tape bin i would like a tape magnifier... it should display
 * the intensity of the magnetic illustration intensity as they closely and far spaced lines", "right after the play
 * head"). The ring and the lens follow the user's drawing of the real viewer (its gradients scaled to VIEWER_RADIUS); the
 * ring carries only "MAGNETIC TAPE VIEWER" (no maker's name or mark). The shadow is a gradient, not a filter, so the
 * sliding bars never make the browser blur it again.
 */
function viewerSvg(trackCount: number, play: number): string {
  const centreHorizontal = viewerCentre(play), centreVertical = VIEWER_CENTRE_VERTICAL, scale = VIEWER_RADIUS / 272, scaled = (size: number) => (size * scale).toFixed(1);
  const textRadius = 234 * scale;
  return `<g class="film-viewer" data-film-viewer="${centreHorizontal}" transform="translate(${centreHorizontal} ${centreVertical})" aria-hidden="true">
    <defs>
      <linearGradient id="film-v-outer" x1="0%" y1="0%" x2="100%" y2="100%"><stop offset="0%" stop-color="#e2e5e8"/><stop offset="25%" stop-color="#8a9096"/><stop offset="50%" stop-color="#222528"/><stop offset="75%" stop-color="#aeb4ba"/><stop offset="100%" stop-color="#484d52"/></linearGradient>
      <radialGradient id="film-v-ring" cx="50%" cy="50%" r="50%"><stop offset="68%" stop-color="#141618"/><stop offset="73%" stop-color="#4a4e52"/><stop offset="82%" stop-color="#1e2022"/><stop offset="93%" stop-color="#2d3135"/><stop offset="98%" stop-color="#d0d4d8"/><stop offset="100%" stop-color="#5a5e62"/></radialGradient>
      <linearGradient id="film-v-rim" x1="0%" y1="100%" x2="100%" y2="0%"><stop offset="0%" stop-color="#111315"/><stop offset="50%" stop-color="#8b9298"/><stop offset="100%" stop-color="#1c1e20"/></linearGradient>
      <radialGradient id="film-v-tint" cx="45%" cy="45%" r="55%"><stop offset="0%" stop-color="#c98b55" stop-opacity="0.25"/><stop offset="75%" stop-color="#8c5327" stop-opacity="0.35"/><stop offset="100%" stop-color="#3d210d" stop-opacity="0.65"/></radialGradient>
      <radialGradient id="film-v-shadow"><stop offset="0.86" stop-color="#1a120b" stop-opacity="0.5"/><stop offset="1" stop-color="#1a120b" stop-opacity="0"/></radialGradient>
      <clipPath id="film-lens"><circle r="${scaled(198)}"/></clipPath>
      <path id="film-v-arc" d="M ${(-textRadius).toFixed(1)} 0 A ${textRadius.toFixed(1)} ${textRadius.toFixed(1)} 0 1 1 ${textRadius.toFixed(1)} 0"/>
    </defs>
    <circle cx="4" cy="3" r="${VIEWER_RADIUS + 6}" fill="url(#film-v-shadow)"/>
    <circle r="${VIEWER_RADIUS}" fill="url(#film-v-outer)" stroke="#4a4d50" stroke-width="0.6"/>
    <circle r="${scaled(265)}" fill="url(#film-v-ring)"/>
    <circle r="${scaled(212)}" fill="url(#film-v-rim)"/>
    <circle r="${scaled(203)}" fill="#181a1c"/>
    <g clip-path="url(#film-lens)">
      <rect x="${-VIEWER_RADIUS}" y="${-VIEWER_RADIUS}" width="${VIEWER_RADIUS * 2}" height="${VIEWER_RADIUS * 2}" class="film-v-coat"/>
      <g transform="translate(${-centreHorizontal} ${-centreVertical})" data-film-viewer-film><g class="film-mag" data-film-scroll>${Array.from({ length: trackCount }, (_, lane) => `<path data-film-mag="${lane}" d=""/>`).join('')}</g></g>
      <circle r="${scaled(198)}" fill="url(#film-v-tint)"/>
      <circle r="${scaled(196)}" fill="none" stroke="#1c1108" stroke-width="2" stroke-opacity="0.5"/>
      <path d="M ${scaled(-162)} ${scaled(-100)} A ${scaled(185)} ${scaled(185)} 0 0 1 ${scaled(148)} ${scaled(-120)} A ${scaled(210)} ${scaled(210)} 0 0 0 ${scaled(-162)} ${scaled(-100)} Z" fill="#fff" fill-opacity="0.14"/>
    </g>
    <path d="M ${scaled(-240)} ${scaled(-115)} A ${scaled(268)} ${scaled(268)} 0 0 1 ${scaled(-92)} ${scaled(-248)}" fill="none" stroke="#fff" stroke-width="1" stroke-opacity="0.65" stroke-linecap="round"/>
    <path d="M ${scaled(223)} ${scaled(-140)} A ${scaled(268)} ${scaled(268)} 0 0 1 ${scaled(253)} ${scaled(90)}" fill="none" stroke="#fff" stroke-width="0.8" stroke-opacity="0.45" stroke-linecap="round"/>
    <text class="film-v-lbl"><textPath href="#film-v-arc" startOffset="50%" text-anchor="middle">MAGNETIC TAPE VIEWER</textPath></text>
  </g>`;
}

/** Gives the front view: N lanes on the full-coat, the two heads and the offset between them (viewBox 920 × 190). */
function frontSvg(film: Film): string {
  const trackCount = Math.max(1, film.tracks), top = TOP, height = FULL_COAT_HEIGHT, lane = LANES_HEIGHT / trackCount;
  const gapPixels = Math.min(film.offset_perfs, VIEW_PERFORATIONS) * PERFORATION_PIXELS;
  const play = RECORD_HEAD_LEFT + gapPixels;
  const broken = film.offset_perfs > VIEW_PERFORATIONS;
  const lanes = Array.from({ length: trackCount }, (_, lane) => `<rect x="${STRIP_LEFT}" y="${(top + lane * lane + 0.6).toFixed(1)}" width="${STRIP_WIDTH}" height="${(lane - 1.2).toFixed(1)}" class="film-lane" data-film-lane="${lane}"/>`).join('');
  const head = (horizontal: number, kind: 'record' | 'play') => `<g class="film-fhead film-fhead-${kind}" transform="translate(${horizontal} 0)"${kind === 'play' ? ' data-film-play' : ''}>
      <rect x="-15" y="${top - 18}" width="30" height="${height + 36}" rx="4" fill="url(#film-head)" stroke="#0b1120"/>
      ${Array.from({ length: trackCount }, (_, lane) => {
        // 70 millimetre and wider: interleaved odd / even stacks, with the gaps staggered (the user's 70 millimetre drawing).
        const stagger = film.stacks > 1 ? (lane % 2 ? 5 : -5) : 0;
        return `<rect x="${-9 + stagger * 0.6}" y="${(top + lane * lane + lane * 0.15).toFixed(1)}" width="18" height="${Math.max(1, lane * 0.7).toFixed(1)}" rx="1" fill="#0f172a" stroke="#475569" stroke-width="0.6"/><rect x="${-0.8 + stagger}" y="${(top + lane * lane + lane * 0.15).toFixed(1)}" width="1.6" height="${Math.max(1, lane * 0.7).toFixed(1)}" class="film-gap" data-film-${kind}-gap="${lane}"/>`;
      }).join('')}
      <rect x="-0.8" y="${TIMECODE_TOP}" width="1.6" height="${TIMECODE_HEIGHT}" class="film-gap film-gap-tc lit"/>
      <text y="${top - 22}" class="film-head-lbl film-head-${kind}">${kind.toUpperCase()}${film.stacks > 1 ? ' ODD·EVEN' : ''}</text></g>`;
  return `<svg class="film-front" viewBox="0 0 920 190" preserveAspectRatio="xMidYMid meet">
    <rect x="${STRIP_LEFT}" y="${top - 16}" width="${STRIP_WIDTH}" height="${height + 32}" fill="url(#film-oxide)"/>
    <g data-film-perfrow>${[top - 10, top + height + 4].map((rowTop) => Array.from({ length: Math.ceil(STRIP_WIDTH / (PERFORATION_PIXELS * 2)) + 1 }, (_, perforationIndex) => `<rect x="${STRIP_LEFT + perforationIndex * PERFORATION_PIXELS * 2}" y="${rowTop}" width="${PERFORATION_PIXELS * 0.9}" height="6" rx="1.5" fill="#1a1006"/>`).join('')).join('')}</g>
    ${lanes}
    <clipPath id="film-coat"><rect x="${STRIP_LEFT}" y="${top - 16}" width="${STRIP_WIDTH}" height="${height + 32}"/></clipPath>
    <g clip-path="url(#film-coat)"><g class="film-pilot" data-film-tc><path d="${PILOT}"/></g><text x="26" y="${TIMECODE_TOP + TIMECODE_HEIGHT - 1}" class="film-tc-lbl">TC</text>
      <g data-film-splices data-film-scroll></g></g>
    <clipPath id="film-written"><rect x="${RECORD_HEAD_LEFT}" y="0" width="${STRIP_RIGHT - RECORD_HEAD_LEFT}" height="190"/></clipPath>
    <g clip-path="url(#film-written)"><g class="film-traces" data-film-scroll>${Array.from({ length: trackCount }, (_, lane) => `<path data-film-trace="${lane}" d=""/>`).join('')}</g></g>
    <line x1="${RECORD_HEAD_LEFT}" y1="${top + height + 22}" x2="${play}" y2="${top + height + 22}" stroke="#fde68a" stroke-width="1.5"/>
    ${Array.from({ length: Math.min(film.offset_perfs, VIEW_PERFORATIONS) + 1 }, (_, perforationIndex) => `<line x1="${RECORD_HEAD_LEFT + perforationIndex * PERFORATION_PIXELS}" y1="${top + height + 18}" x2="${RECORD_HEAD_LEFT + perforationIndex * PERFORATION_PIXELS}" y2="${top + height + (perforationIndex % film.perfs_per_frame ? 22 : 26)}" stroke="#fde68a" stroke-width="1"/>`).join('')}
    ${broken ? `<text x="${play - 6}" y="${top + height + 16}" class="film-lbl" text-anchor="end">// ${film.offset_perfs} PERFS</text>` : ''}
    ${head(RECORD_HEAD_LEFT, 'record')}${head(play, 'play')}
    ${viewerSvg(trackCount, play)}
  </svg>`;
}

/** Gives the face of the FILM (in its module): the transport, the front view, the screens and the format keys. */
export function filmFace(state: Sprockets, online: boolean): string {
  const film = state.film;
  if (!film) return '<div class="film-face"></div>';
  return `<div class="film-face${online ? '' : ' ir-idle'}">
    ${transportSvg(film)}
    ${frontSvg(film)}
    <div class="film-ctl">
      <div class="film-scr" title="the sprocket-to-head offset: RECORD head to PLAY head, frames + perfs (drag the PLAY head)"><b>OFFSET</b><span data-film-scr="offset">${dotMatrix(film.offset_frames, 7)}</span></div>
      <div class="film-scr" title="the offset in milliseconds"><b>MS</b><span data-film-scr="ms">${dotMatrix(film.offset_ms.toFixed(1), 7)}</span></div>
      <div class="film-scr" title="footage run: feet + frames"><b>FOOTAGE</b><span data-film-scr="feet">${dotMatrix(film.feet, 8)}</span></div>
      <div class="film-keys" title="tracks: an M411 each; the film as wide as they need (16 mm: 1, 35 mm: 6, 70 mm: 24, wide: 64)"><b>TRACKS</b><button type="button" class="film-key" data-film-tracks="-1" aria-label="one track fewer"${online ? '' : ' disabled'}>−</button><span class="film-n">${dotMatrix(String(film.tracks), 2)}</span><button type="button" class="film-key" data-film-tracks="1" aria-label="one track more"${online ? '' : ' disabled'}>+</button></div>
    </div>
  </div>`;
}

/** Gives a cigarette burn (user, 2026-12-04: "i want to see cigarette burns in the count down"): the changeover cue
 *  punched in the top right corner of the frame, a burnt ring around a clear hole, at `horizontal` pixels right of the RECORD head. */
export function burnSvg(horizontal: number, vertical: number): string {
  return `<g class="film-burn" transform="translate(${horizontal.toFixed(1)} ${vertical.toFixed(1)})"><circle r="6.5" class="film-burn-scorch"/><circle r="4" class="film-burn-hole"/></g>`;
}

/** Gives a splice where the stock was cut (RECORD pushed or released), at `horizontal` pixels right of the RECORD head. */
export function spliceSvg(horizontal: number, start: boolean): string {
  const topEdge = TOP - 16, bottomEdge = TOP + FULL_COAT_HEIGHT + 16;
  return `<g class="film-splice${start ? ' film-splice-in' : ''}" transform="translate(${horizontal.toFixed(1)} 0)"><rect x="-7" y="${topEdge}" width="14" height="${bottomEdge - topEdge}" class="film-splice-tape"/><line x1="-4" y1="${topEdge}" x2="4" y2="${bottomEdge}" class="film-splice-cut"/></g>`;
}

/** Gives the geometry of lane `lane` for the trace painter: its top and its height in the front view. */
export function laneOf(tracks: number, lane: number): { top: number; height: number } {
  const trackCount = Math.max(1, tracks), laneHeight = LANES_HEIGHT / trackCount;
  return { top: TOP + lane * laneHeight, height: laneHeight };
}

/**
 * Paints the film on each answer from the Tap (not each frame): the lanes and head gaps light, and the footage counts.
 *
 * Why: the motion (reels, sprockets, drum, perforations, the pilot) is CSS (Cascading Style Sheets) loops at the speed of the film, set here one
 * time (user, 2026-12-07: "once it renders once it should stop animating or commit it to memory as a loop … ultra
 * memory conservative").
 */
export function paintFilm(element: HTMLElement, film: Film | undefined, perforations: number, online: boolean): void {
  if (!film) return;
  // The seconds that a perforation takes to pass, as shown (SHOWN_PERFORATIONS_A_SECOND). sprockets.css turns each wheel and moves each row from it.
  putVar(element, '--film-perf', `${(1 / (Math.max(1, film.film_fps * film.perfs_per_frame) * shownScale(film))).toFixed(5)}s`);
  const lit = (decibels: number | undefined) => online && (decibels ?? -120) > -60;
  const level = (decibels: number | undefined) => (online ? Math.max(0, Math.min(1, ((decibels ?? -120) + 60) / 60)) : 0);
  element.querySelectorAll<SVGElement>('[data-film-lane]').forEach((laneRectangle) => { const lane = +laneRectangle.getAttribute('data-film-lane')!; putVar(laneRectangle, '--a', level(Math.max(film.in[lane] ?? -120, film.out[lane] ?? -120)).toFixed(2)); });
  element.querySelectorAll<SVGElement>('[data-film-record-gap]').forEach((gap) => gap.classList.toggle('lit', lit(film.in[+gap.getAttribute('data-film-record-gap')!])));
  element.querySelectorAll<SVGElement>('[data-film-play-gap]').forEach((gap) => gap.classList.toggle('lit', lit(film.out[+gap.getAttribute('data-film-play-gap')!])));
  element.querySelectorAll<SVGElement>('[data-film-gap="record"]').forEach((gap) => gap.classList.toggle('lit', lit(Math.max(...film.in, -120))));
  element.querySelectorAll<SVGElement>('[data-film-gap="play"]').forEach((gap) => gap.classList.toggle('lit', lit(Math.max(...film.out, -120))));
  // The footage from the film as it moves (the Tap's count, continued between polls and without the Tap).
  const framesPerFoot = film.format === '16' ? 40 : film.format === '35' ? 16 : 12.8, frames = perforations / Math.max(1, film.perfs_per_frame);
  const footage = `${Math.floor(frames / framesPerFoot)}+${String(Math.floor(frames % framesPerFoot)).padStart(2, '0')}`;
  const feet = element.querySelector<HTMLElement>('[data-film-scr="feet"]');
  if (feet && feet.dataset.shown !== footage) { feet.dataset.shown = footage; feet.innerHTML = dotMatrix(footage, 8); }
}
