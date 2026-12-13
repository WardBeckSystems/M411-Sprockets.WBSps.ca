/*! Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca). */
/**
 * The FILM machine: the drawing of the transport and of the heads, its screens, and its paint on each answer.
 *
 * Why: the user asked for it (user, 2026-12-04: "a module that is a 35mm sprocket film running over heads … a record
 * head playout that is a single MXL flow in and out for the record buffer and the playback buffer head … so the user
 * can move the sprocket to head offset to make sync … a N TRACK TAP HEAD"). The drawing follows the user's transport
 * sketch: supply reel, tension arm, hold-back sprocket, damping roller, the drum with ERASE / RECORD / PLAY, damping
 * roller, main drive sprocket, tension arm, take-up reel. index.ts puts it in a slot seven modules wide. film-trace.ts
 * paints the trace on it.
 *
 * - Top: the transport. The reels and sprockets turn at the speed of the film (35 mm: 18 in/s at 24 fps, 96 perfs a
 *   second; 16 mm: 7.2 in/s, 24). The perforations of the film move along its path.
 * - Front: the heads from the front over the full-coat. One lane for each track (N, the flow of the RECORD head), each
 *   lit by its level. The RECORD head is at the left, and the PLAY head is the offset further on. Drag the PLAY head
 *   along the perforations (or turn the mouse wheel over it; double-click: 0) to set the sprocket-to-head offset.
 * - The magnetic tape viewer lies on the film right after the PLAY head: through its lens each track is a row of
 *   bars, close where the recorded flux is strong, far apart where it is weak.
 * - Screens: OFFSET in frames + perfs, the milliseconds, FOOTAGE (feet + frames), the stock.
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
  offset_perfs: number; max_perfs: number; offset_frames: string; offset_ms: number;
  perfs_per_frame: number; film_fps: number; ips: number; feet: string; perfs_run: number;
  in: number[]; out: number[]; out_flow: string; tracks: number;
}

/** The colours of the red dot-matrix screens (lit, unlit). */
const DM_ON = '#ff3b2f', DM_OFF = 'rgba(255, 59, 47, 0.08)';
/** Gives a red dot-matrix screen of `cols` characters, aligned right. */
const dm = (text: string, cols: number) =>
  `<svg viewBox="-0.8 -0.8 ${(cols * 6.2 - 1.2 + 1.6).toFixed(1)} 7.6" preserveAspectRatio="xMidYMid meet">${renderDotMatrix(text.slice(0, cols).padStart(cols), 0, 0, 1, DM_ON, DM_OFF)}</svg>`;
/** Escapes text for HTML. */
const esc = (v: unknown): string => String(v ?? '').replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }[c]!));

/** The distance between perforations in the front view, in px. */
export const PERF_PX = 9;
/**
 * The maximum shown speed of the motion, in perforations a second.
 *
 * Why: the user asked for it (user, 2026-12-07: "pull the animation detail back … the things don't seem to all move
 * and turn"). At the real speed (70 mm at 25 fps is 125 a second), a tooth or a perforation moves about a whole pitch
 * each screen frame, so it looks stopped or moving back. All parts move at the same shown speed, so the film, the
 * wheels that it turns and the tracks on it move together, and the user can read the tracks.
 */
export const SHOWN_PERFS_S = 10;
/** Gives the shown speed divided by the real speed (≤ 1). */
export const shownScale = (f: Film) => Math.min(1, SHOWN_PERFS_S / Math.max(1, f.film_fps * f.perfs_per_frame));
/** The pitch of the perforations along the film path of the transport (its dashes, 3 + 6). */
const PATH_PITCH = 9;
/** Gives one turn of a wheel in perforations: its circumference where the film touches it, divided by the pitch. */
const turn = (r: number) => ((2 * Math.PI * r) / PATH_PITCH).toFixed(2);
/** The x of the RECORD head in the front view. */
export const RECORD_X = 150;
/** The most perforations between the heads that the front view shows before the strip breaks. */
const VIEW_PERFS = 64;
/** The geometry of the full-coat in the front view: the tracks in LANES_H, the timecode pilot below them. */
const TOP = 34, FULL_H = 120, LANES_H = 106, TC_Y = TOP + 109, TC_H = 8;
/** The period of the pilot pattern: one frame of 4 perfs. The pattern is the LTC sync word in biphase mark (a
 *  transition each cell, and a second one at mid-cell for a 1). */
const TC_PERIOD = 4 * PERF_PX;
/** Gives the path of the timecode pilot along the front view. */
function pilotPath(): string {
  const bits = '0011111111111101', cell = TC_PERIOD / bits.length;
  let hi = false, d = '';
  const y = (v: boolean) => (v ? TC_Y + 1 : TC_Y + TC_H - 1);
  for (let k = -1; k * TC_PERIOD < 880 + TC_PERIOD * 2; k++) {
    [...bits].forEach((b, i) => {
      const x = 20 + k * TC_PERIOD + i * cell;
      hi = !hi; d += `${d ? 'L' : 'M'}${x.toFixed(2)} ${y(!hi)}L${x.toFixed(2)} ${y(hi)}`;
      if (b === '1') { hi = !hi; d += `L${(x + cell / 2).toFixed(2)} ${y(!hi)}L${(x + cell / 2).toFixed(2)} ${y(hi)}`; }
    });
  }
  return d;
}
/** The pilot path, made one time. */
const PILOT = pilotPath();

/** Gives a sprocket: a wheel with `teeth` teeth that turns (the group with data-film-spin). */
function sprocket(x: number, y: number, r: number, teeth: number, spin: string, brass = true): string {
  const t = Array.from({ length: teeth }, (_, i) => `<rect x="-2" y="${-r - 5}" width="4" height="6" transform="rotate(${(360 / teeth) * i})"/>`).join('');
  return `<g transform="translate(${x} ${y})"><g data-film-spin="${spin}" style="--turn:${turn(r + FILM_HALF)}"><g class="film-teeth">${t}</g>
    <circle r="${r}" fill="url(#film-${brass ? 'brass' : 'steel'})"/><circle r="${r * 0.55}" fill="#1e293b"/>
    <rect x="-1.5" y="${-r * 0.95}" width="3" height="${r * 0.4}" fill="#1e293b"/></g><circle r="${r * 0.18}" fill="#e2e8f0"/></g>`;
}
/** The radius of the oxide pack on a reel, in px. */
const PACK_R = 44;
/** Gives a reel with its oxide pack and its label. */
function reel(x: number, y: number, label: string, spin: string): string {
  return `<g transform="translate(${x} ${y})"><circle r="56" fill="#0f172a" stroke="#475569" stroke-width="2"/>
    <g data-film-spin="${spin}" style="--turn:${turn(PACK_R)}"><circle r="${PACK_R}" fill="url(#film-oxide)"/><circle r="17" fill="#0b1120" stroke="#64748b"/>
    ${[0, 120, 240].map((a) => `<rect x="-3" y="-40" width="6" height="18" rx="2" fill="#0b1120" transform="rotate(${a})"/>`).join('')}</g>
    <text y="76" class="film-lbl">${label}</text></g>`;
}
/** Gives a roller that the film turns the other way (the film goes under it), with a mark on its face so that the turn shows. */
const roller = (x: number, y: number, label?: string) =>
  `<g transform="translate(${x} ${y})"><g data-film-spin="roller" data-film-ccw style="--turn:${turn(12 + FILM_HALF)}"><circle r="12" fill="url(#film-steel)" stroke="#334155"/><rect x="-1" y="-11" width="2" height="6" fill="#334155"/></g><circle r="3" fill="#1e293b"/>${label ? `<text y="30" class="film-lbl">${label}</text>` : ''}</g>`;
/** Gives a tension arm with its roller and its label. */
const arm = (x0: number, y0: number, x1: number, y1: number, label: string) =>
  `<line x1="${x0}" y1="${y0}" x2="${x1}" y2="${y1}" stroke="#94a3b8" stroke-width="5" stroke-linecap="round"/><circle cx="${x0}" cy="${y0}" r="8" fill="url(#film-steel)"/>${roller(x1, y1)}<text x="${x1}" y="${y1 + 30}" class="film-lbl">${label}</text>`;

/** A wheel that the film goes on: centre, the radius of the centre line of the film on it, and the direction it turns (1 = clockwise). */
type Wheel = [x: number, y: number, r: number, cw: 1 | -1];
/** Half the thickness of the film: it sits on the face of a wheel, not through it. */
const FILM_HALF = 3.5;
/** The threading: from the top of the supply pack, under the tension roller, over the hold-back, under a damping
 *  roller, over the drum, under a damping roller, over the drive, under the tension roller, onto the top of the take-up pack. */
const THREADING: Wheel[] = [
  [70, 120, PACK_R, 1],
  [192, 162, 12 + FILM_HALF, -1],
  [270, 162, 30 + FILM_HALF, 1],
  [354, 236, 12 + FILM_HALF, -1],
  [460, 205, 58 + FILM_HALF, 1],
  [566, 236, 12 + FILM_HALF, -1],
  [650, 162, 30 + FILM_HALF, 1],
  [728, 162, 12 + FILM_HALF, -1],
  [850, 120, PACK_R, 1],
];

/** Gives the straight run from wheel a to wheel b: where it leaves a and where it touches b (tangent to both, and
 *  each wheel turns its own way). */
function tangent(a: Wheel, b: Wheel): [number, number, number, number] {
  const [x1, y1, r1, c1] = a, [x2, y2, r2, c2] = b;
  const dx = x2 - x1, dy = y2 - y1, L = Math.hypot(dx, dy);
  // Signed radii: the normal n from each centre to its touch point satisfies n·d = R1 − R2.
  const R1 = -c1 * r1, R2 = -c2 * r2, k = (R1 - R2) / L, h = Math.sqrt(Math.max(0, 1 - k * k));
  const ux = dx / L, uy = dy / L;
  for (const sgn of [1, -1]) {
    const nx = k * ux - sgn * h * uy, ny = k * uy + sgn * h * ux;
    const t = [x1 + R1 * nx, y1 + R1 * ny, x2 + R2 * nx, y2 + R2 * ny] as [number, number, number, number];
    // The film that leaves a must move in the direction that a turns there (screen y down: clockwise = (−n.y, n.x)).
    const ox = (t[0] - x1) / r1, oy = (t[1] - y1) / r1;
    if (((t[2] - t[0]) * -oy + (t[3] - t[1]) * ox) * c1 > 0) return t;
  }
  return [x1, y1, x2, y2];
}

/** Gives the path of the film: tangent runs between the wheels, wrapped around each one. */
function filmPath(): string {
  const f = (v: number) => v.toFixed(1);
  const runs = THREADING.slice(1).map((w, i) => tangent(THREADING[i], w));
  // Wound on: the film comes off the edge of the supply pack and goes around the take-up pack (user, 2026-12-04: "this
  // needs to curve under or go onto the spool"), WIND of a turn each, so it is never a loose end in the air.
  const WIND = (300 / 360) * 2 * Math.PI;
  const onPack = ([x, y, r, cw]: Wheel, px: number, py: number, back: boolean): [number, number] => {
    const a = Math.atan2(py - y, px - x) + (back ? -1 : 1) * cw * WIND;
    return [x + r * Math.cos(a), y + r * Math.sin(a)];
  };
  const [sw, tw] = [THREADING[0], THREADING[THREADING.length - 1]];
  const s0 = onPack(sw, runs[0][0], runs[0][1], true);
  let d = `M ${f(s0[0])} ${f(s0[1])} A ${f(sw[2])} ${f(sw[2])} 0 1 ${sw[3] > 0 ? 1 : 0} ${f(runs[0][0])} ${f(runs[0][1])} L ${f(runs[0][2])} ${f(runs[0][3])}`;
  for (let i = 1; i < runs.length; i++) {
    const [x, y, r, cw] = THREADING[i];
    const a0 = Math.atan2(runs[i - 1][3] - y, runs[i - 1][2] - x), a1 = Math.atan2(runs[i][1] - y, runs[i][0] - x);
    const sweep = ((cw * (a1 - a0)) % (2 * Math.PI) + 2 * Math.PI) % (2 * Math.PI);
    d += ` A ${f(r)} ${f(r)} 0 ${sweep > Math.PI ? 1 : 0} ${cw > 0 ? 1 : 0} ${f(runs[i][0])} ${f(runs[i][1])} L ${f(runs[i][2])} ${f(runs[i][3])}`;
  }
  const last = runs[runs.length - 1], t1 = onPack(tw, last[2], last[3], false);
  d += ` A ${f(tw[2])} ${f(tw[2])} 0 1 ${tw[3] > 0 ? 1 : 0} ${f(t1[0])} ${f(t1[1])}`;
  return d;
}

/** Gives the transport, from the user's drawing (viewBox 920 × 300). */
function transportSvg(f: Film): string {
  // The path of the film: supply → arm → hold-back → damping → drum (over its top) → damping → drive → arm → take-up.
  const path = filmPath();
  return `<svg class="film-transport" viewBox="0 0 920 300" preserveAspectRatio="xMidYMid meet" aria-hidden="true">
    <defs>
      <radialGradient id="film-steel" cx="40%" cy="40%" r="60%"><stop offset="0" stop-color="#e2e8f0"/><stop offset="0.65" stop-color="#94a3b8"/><stop offset="1" stop-color="#475569"/></radialGradient>
      <radialGradient id="film-brass" cx="40%" cy="40%" r="60%"><stop offset="0" stop-color="#fde68a"/><stop offset="0.6" stop-color="#d97706"/><stop offset="1" stop-color="#78350f"/></radialGradient>
      <linearGradient id="film-oxide" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#5c3a21"/><stop offset="0.5" stop-color="#7c4d2b"/><stop offset="1" stop-color="#4a2e19"/></linearGradient>
      <linearGradient id="film-head" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="#334155"/><stop offset="0.5" stop-color="#64748b"/><stop offset="1" stop-color="#1e293b"/></linearGradient>
    </defs>
    <text x="20" y="26" class="film-title">${f.format === 'WIDE' ? 'WIDE-BANDWIDTH' : `${esc(f.format)}MM`} FULL-COAT · ${+f.ips.toFixed(1)} IPS @ ${f.film_fps} FPS · ${f.tracks}-TRACK TAP HEAD</text>
    ${reel(70, 120, 'SUPPLY', 'reel')}${reel(850, 120, 'TAKE-UP', 'reel')}
    <path d="${path}" fill="none" stroke="#7c4d2b" stroke-width="7" stroke-linejoin="round"/>
    <path d="${path}" fill="none" stroke="#fde68a" stroke-width="2" stroke-dasharray="3 6" data-film-perfs class="film-perfs"/>
    ${arm(150, 90, 192, 162, 'TENSION')}${arm(770, 90, 728, 162, 'TENSION')}
    ${sprocket(270, 162, 30, 16, 'sprocket')}<text x="270" y="222" class="film-lbl film-brass">HOLD-BACK</text>
    ${sprocket(650, 162, 30, 16, 'sprocket')}<text x="650" y="222" class="film-lbl film-brass">DRIVE</text>
    ${roller(354, 236, 'DAMPING')}${roller(566, 236, 'DAMPING')}
    <g transform="translate(460 205)"><g data-film-spin="drum" style="--turn:${turn(58 + FILM_HALF)}"><circle r="58" fill="url(#film-steel)" stroke="#334155" stroke-width="2"/><circle r="40" fill="none" stroke="#475569" stroke-dasharray="4 4"/><circle r="11" fill="#1e293b"/></g><text y="84" class="film-lbl">DRUM</text></g>
    <g transform="translate(372 62)"><rect width="176" height="58" rx="5" fill="#111827" stroke="#334155"/>
      ${['ERASE', 'RECORD', 'PLAY'].map((h, i) => `<g transform="translate(${14 + i * 54} 10)"><text x="21" y="8" class="film-head-lbl film-head-${h.toLowerCase()}">${h}</text><rect y="14" width="42" height="28" rx="3" fill="url(#film-head)" stroke="#0b1120"/><rect x="20" y="16" width="2" height="24" class="film-gap" data-film-gap="${h.toLowerCase()}"/></g>`).join('')}
    </g>
  </svg>`;
}

/** The magnetic tape viewer: its outer radius, the radius of its lens, and the centre of the strip it lies on (y). */
export const VIEWER_R = 84, LENS_R = 61, VIEWER_Y = TOP - 16 + (FULL_H + 32) / 2;
/** Gives the centre (x) of the viewer for the PLAY head at `play`: just right of the head, kept on the film. */
export const viewerX = (play: number) => Math.min(play + 15 + 3 + VIEWER_R, 920 - VIEWER_R - 2);

/**
 * Gives the magnetic tape viewer lying on the film right after the PLAY head: a chrome ring, a tinted lens, and through
 * the lens each track as a row of short bars across its lane, close where the flux is strong and far apart where it is
 * weak (film-trace.ts writes one path a lane, data-film-mag, in film coordinates that slide with the film).
 *
 * Why: the user asked for it (user, 2026-12-13: "before the tape bin i would like a tape magnifier... it should display
 * the intensity of the magnetic illustration intensity as they closely and far spaced lines", "right after the play
 * head"). The ring and the lens follow the user's drawing of the real viewer (its gradients scaled to VIEWER_R); the
 * ring carries only "MAGNETIC TAPE VIEWER" (no maker's name or mark). The shadow is a gradient, not a filter, so the
 * sliding bars never make the browser blur it again.
 */
function viewerSvg(n: number, play: number): string {
  const cx = viewerX(play), cy = VIEWER_Y, s = VIEWER_R / 272, r = (v: number) => (v * s).toFixed(1);
  const tr = 234 * s;
  return `<g class="film-viewer" data-film-viewer="${cx}" transform="translate(${cx} ${cy})" aria-hidden="true">
    <defs>
      <linearGradient id="film-v-outer" x1="0%" y1="0%" x2="100%" y2="100%"><stop offset="0%" stop-color="#e2e5e8"/><stop offset="25%" stop-color="#8a9096"/><stop offset="50%" stop-color="#222528"/><stop offset="75%" stop-color="#aeb4ba"/><stop offset="100%" stop-color="#484d52"/></linearGradient>
      <radialGradient id="film-v-ring" cx="50%" cy="50%" r="50%"><stop offset="68%" stop-color="#141618"/><stop offset="73%" stop-color="#4a4e52"/><stop offset="82%" stop-color="#1e2022"/><stop offset="93%" stop-color="#2d3135"/><stop offset="98%" stop-color="#d0d4d8"/><stop offset="100%" stop-color="#5a5e62"/></radialGradient>
      <linearGradient id="film-v-rim" x1="0%" y1="100%" x2="100%" y2="0%"><stop offset="0%" stop-color="#111315"/><stop offset="50%" stop-color="#8b9298"/><stop offset="100%" stop-color="#1c1e20"/></linearGradient>
      <radialGradient id="film-v-tint" cx="45%" cy="45%" r="55%"><stop offset="0%" stop-color="#c98b55" stop-opacity="0.25"/><stop offset="75%" stop-color="#8c5327" stop-opacity="0.35"/><stop offset="100%" stop-color="#3d210d" stop-opacity="0.65"/></radialGradient>
      <radialGradient id="film-v-shadow"><stop offset="0.86" stop-color="#1a120b" stop-opacity="0.5"/><stop offset="1" stop-color="#1a120b" stop-opacity="0"/></radialGradient>
      <clipPath id="film-lens"><circle r="${r(198)}"/></clipPath>
      <path id="film-v-arc" d="M ${(-tr).toFixed(1)} 0 A ${tr.toFixed(1)} ${tr.toFixed(1)} 0 1 1 ${tr.toFixed(1)} 0"/>
    </defs>
    <circle cx="4" cy="3" r="${VIEWER_R + 6}" fill="url(#film-v-shadow)"/>
    <circle r="${VIEWER_R}" fill="url(#film-v-outer)" stroke="#4a4d50" stroke-width="0.6"/>
    <circle r="${r(265)}" fill="url(#film-v-ring)"/>
    <circle r="${r(212)}" fill="url(#film-v-rim)"/>
    <circle r="${r(203)}" fill="#181a1c"/>
    <g clip-path="url(#film-lens)">
      <rect x="${-VIEWER_R}" y="${-VIEWER_R}" width="${VIEWER_R * 2}" height="${VIEWER_R * 2}" class="film-v-coat"/>
      <g transform="translate(${-cx} ${-cy})" data-film-viewer-film><g class="film-mag" data-film-scroll>${Array.from({ length: n }, (_, i) => `<path data-film-mag="${i}" d=""/>`).join('')}</g></g>
      <circle r="${r(198)}" fill="url(#film-v-tint)"/>
      <circle r="${r(196)}" fill="none" stroke="#1c1108" stroke-width="2" stroke-opacity="0.5"/>
      <path d="M ${r(-162)} ${r(-100)} A ${r(185)} ${r(185)} 0 0 1 ${r(148)} ${r(-120)} A ${r(210)} ${r(210)} 0 0 0 ${r(-162)} ${r(-100)} Z" fill="#fff" fill-opacity="0.14"/>
    </g>
    <path d="M ${r(-240)} ${r(-115)} A ${r(268)} ${r(268)} 0 0 1 ${r(-92)} ${r(-248)}" fill="none" stroke="#fff" stroke-width="1" stroke-opacity="0.65" stroke-linecap="round"/>
    <path d="M ${r(223)} ${r(-140)} A ${r(268)} ${r(268)} 0 0 1 ${r(253)} ${r(90)}" fill="none" stroke="#fff" stroke-width="0.8" stroke-opacity="0.45" stroke-linecap="round"/>
    <text class="film-v-lbl"><textPath href="#film-v-arc" startOffset="50%" text-anchor="middle">MAGNETIC TAPE VIEWER</textPath></text>
  </g>`;
}

/** Gives the front view: N lanes on the full-coat, the two heads and the offset between them (viewBox 920 × 190). */
function frontSvg(f: Film): string {
  const n = Math.max(1, f.tracks), top = TOP, h = FULL_H, lane = LANES_H / n;
  const gapPx = Math.min(f.offset_perfs, VIEW_PERFS) * PERF_PX;
  const play = RECORD_X + gapPx;
  const broken = f.offset_perfs > VIEW_PERFS;
  const lanes = Array.from({ length: n }, (_, i) => `<rect x="20" y="${(top + i * lane + 0.6).toFixed(1)}" width="880" height="${(lane - 1.2).toFixed(1)}" class="film-lane" data-film-lane="${i}"/>`).join('');
  const head = (x: number, kind: 'record' | 'play') => `<g class="film-fhead film-fhead-${kind}" transform="translate(${x} 0)"${kind === 'play' ? ' data-film-play' : ''}>
      <rect x="-15" y="${top - 18}" width="30" height="${h + 36}" rx="4" fill="url(#film-head)" stroke="#0b1120"/>
      ${Array.from({ length: n }, (_, i) => {
        // 70 mm and wider: interleaved odd / even stacks, with the gaps staggered (the user's 70 mm drawing).
        const dx = f.stacks > 1 ? (i % 2 ? 5 : -5) : 0;
        return `<rect x="${-9 + dx * 0.6}" y="${(top + i * lane + lane * 0.15).toFixed(1)}" width="18" height="${Math.max(1, lane * 0.7).toFixed(1)}" rx="1" fill="#0f172a" stroke="#475569" stroke-width="0.6"/><rect x="${-0.8 + dx}" y="${(top + i * lane + lane * 0.15).toFixed(1)}" width="1.6" height="${Math.max(1, lane * 0.7).toFixed(1)}" class="film-gap" data-film-${kind}-gap="${i}"/>`;
      }).join('')}
      <rect x="-0.8" y="${TC_Y}" width="1.6" height="${TC_H}" class="film-gap film-gap-tc lit"/>
      <text y="${top - 22}" class="film-head-lbl film-head-${kind}">${kind.toUpperCase()}${f.stacks > 1 ? ' ODD·EVEN' : ''}</text></g>`;
  return `<svg class="film-front" viewBox="0 0 920 190" preserveAspectRatio="xMidYMid meet">
    <rect x="20" y="${top - 16}" width="880" height="${h + 32}" rx="3" fill="url(#film-oxide)"/>
    <g data-film-perfrow>${[top - 10, top + h + 4].map((y) => Array.from({ length: 100 }, (_, i) => `<rect x="${20 + i * PERF_PX * 2}" y="${y}" width="${PERF_PX * 0.9}" height="6" rx="1.5" fill="#1a1006"/>`).join('')).join('')}</g>
    ${lanes}
    <clipPath id="film-coat"><rect x="20" y="${top - 16}" width="880" height="${h + 32}"/></clipPath>
    <g clip-path="url(#film-coat)"><g class="film-pilot" data-film-tc><path d="${PILOT}"/></g><text x="26" y="${TC_Y + TC_H - 1}" class="film-tc-lbl">TC</text>
      <g data-film-splices data-film-scroll></g></g>
    <clipPath id="film-written"><rect x="${RECORD_X}" y="0" width="${900 - RECORD_X}" height="190"/></clipPath>
    <g clip-path="url(#film-written)"><g class="film-traces" data-film-scroll>${Array.from({ length: n }, (_, i) => `<path data-film-trace="${i}" d=""/>`).join('')}</g></g>
    <line x1="${RECORD_X}" y1="${top + h + 22}" x2="${play}" y2="${top + h + 22}" stroke="#fde68a" stroke-width="1.5"/>
    ${Array.from({ length: Math.min(f.offset_perfs, VIEW_PERFS) + 1 }, (_, i) => `<line x1="${RECORD_X + i * PERF_PX}" y1="${top + h + 18}" x2="${RECORD_X + i * PERF_PX}" y2="${top + h + (i % f.perfs_per_frame ? 22 : 26)}" stroke="#fde68a" stroke-width="1"/>`).join('')}
    ${broken ? `<text x="${play - 6}" y="${top + h + 16}" class="film-lbl" text-anchor="end">// ${f.offset_perfs} PERFS</text>` : ''}
    ${head(RECORD_X, 'record')}${head(play, 'play')}
    ${viewerSvg(n, play)}
  </svg>`;
}

/** Gives the face of the FILM (in its module): the transport, the front view, the screens and the format keys. */
export function filmFace(s: Sprockets, online: boolean): string {
  const f = s.film;
  if (!f) return '<div class="film-face"></div>';
  return `<div class="film-face${online ? '' : ' ir-idle'}">
    ${transportSvg(f)}
    ${frontSvg(f)}
    <div class="film-ctl">
      <div class="film-scr" title="the sprocket-to-head offset: RECORD head to PLAY head, frames + perfs (drag the PLAY head)"><b>OFFSET</b><span data-film-scr="offset">${dm(f.offset_frames, 7)}</span></div>
      <div class="film-scr" title="the offset in milliseconds"><b>MS</b><span data-film-scr="ms">${dm(f.offset_ms.toFixed(1), 7)}</span></div>
      <div class="film-scr" title="footage run: feet + frames"><b>FOOTAGE</b><span data-film-scr="feet">${dm(f.feet, 8)}</span></div>
      <div class="film-keys" title="tracks: an M411 each; the film as wide as they need (16 mm: 1, 35 mm: 6, 70 mm: 24, wide: 64)"><b>TRACKS</b><button type="button" class="film-key" data-film-tracks="-1" aria-label="one track fewer"${online ? '' : ' disabled'}>−</button><span class="film-n">${dm(String(f.tracks), 2)}</span><button type="button" class="film-key" data-film-tracks="1" aria-label="one track more"${online ? '' : ' disabled'}>+</button></div>
    </div>
  </div>`;
}

/** Gives a cigarette burn (user, 2026-12-04: "i want to see cigarette burns in the count down"): the changeover cue
 *  punched in the top right corner of the frame, a burnt ring around a clear hole, at `x` px right of the RECORD head. */
export function burnSvg(x: number, y: number): string {
  return `<g class="film-burn" transform="translate(${x.toFixed(1)} ${y.toFixed(1)})"><circle r="6.5" class="film-burn-scorch"/><circle r="4" class="film-burn-hole"/></g>`;
}

/** Gives a splice where the stock was cut (RECORD pushed or released), at `x` px right of the RECORD head. */
export function spliceSvg(x: number, start: boolean): string {
  const y0 = TOP - 16, y1 = TOP + FULL_H + 16;
  return `<g class="film-splice${start ? ' film-splice-in' : ''}" transform="translate(${x.toFixed(1)} 0)"><rect x="-7" y="${y0}" width="14" height="${y1 - y0}" class="film-splice-tape"/><line x1="-4" y1="${y0}" x2="4" y2="${y1}" class="film-splice-cut"/></g>`;
}

/** Gives the geometry of lane `i` for the trace painter: its top and its height in the front view. */
export function laneOf(tracks: number, i: number): { y: number; h: number } {
  const n = Math.max(1, tracks), h = LANES_H / n;
  return { y: TOP + i * h, h };
}

/**
 * Paints the film on each answer from the Tap (not each frame): the lanes and head gaps light, and the footage counts.
 *
 * Why: the motion (reels, sprockets, drum, perforations, the pilot) is CSS loops at the speed of the film, set here one
 * time (user, 2026-12-07: "once it renders once it should stop animating or commit it to memory as a loop … ultra
 * memory conservative").
 */
export function paintFilm(el: HTMLElement, f: Film | undefined, perfs: number, online: boolean): void {
  if (!f) return;
  // The seconds that a perforation takes to pass, as shown (SHOWN_PERFS_S). sprockets.css turns each wheel and moves each row from it.
  putVar(el, '--film-perf', `${(1 / (Math.max(1, f.film_fps * f.perfs_per_frame) * shownScale(f))).toFixed(5)}s`);
  const lit = (db: number | undefined) => online && (db ?? -120) > -60;
  const a = (db: number | undefined) => (online ? Math.max(0, Math.min(1, ((db ?? -120) + 60) / 60)) : 0);
  el.querySelectorAll<SVGElement>('[data-film-lane]').forEach((r) => { const i = +r.getAttribute('data-film-lane')!; putVar(r, '--a', a(Math.max(f.in[i] ?? -120, f.out[i] ?? -120)).toFixed(2)); });
  el.querySelectorAll<SVGElement>('[data-film-record-gap]').forEach((r) => r.classList.toggle('lit', lit(f.in[+r.getAttribute('data-film-record-gap')!])));
  el.querySelectorAll<SVGElement>('[data-film-play-gap]').forEach((r) => r.classList.toggle('lit', lit(f.out[+r.getAttribute('data-film-play-gap')!])));
  el.querySelectorAll<SVGElement>('[data-film-gap="record"]').forEach((r) => r.classList.toggle('lit', lit(Math.max(...f.in, -120))));
  el.querySelectorAll<SVGElement>('[data-film-gap="play"]').forEach((r) => r.classList.toggle('lit', lit(Math.max(...f.out, -120))));
  // The footage from the film as it moves (the Tap's count, continued between polls and without the Tap).
  const fpf = f.format === '16' ? 40 : f.format === '35' ? 16 : 12.8, fr = perfs / Math.max(1, f.perfs_per_frame);
  const ft = `${Math.floor(fr / fpf)}+${String(Math.floor(fr % fpf)).padStart(2, '0')}`;
  const feet = el.querySelector<HTMLElement>('[data-film-scr="feet"]');
  if (feet && feet.dataset.shown !== ft) { feet.dataset.shown = ft; feet.innerHTML = dm(ft, 8); }
}
