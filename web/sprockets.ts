/*! Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca). */
/**
 * The client of the SPROCKETS engine in the Ward-Beck Audio Tap (Sprockets.WBSps.ca/rust, /api/sprockets): the M411
 * tracks, the time of day as timecode, and the capture to Broadcast WAVE files cut each ten minutes with one second of
 * overlap.
 *
 * Why a separate file: all modules of the rack read the same state. It polls each 100 ms while the tab shows (one
 * request at a time). Between polls, the timecode and the film continue from the last answer of the Tap. index.ts,
 * FILM.ts, film-trace.ts, TRANSPORT.ts and M411.ts use it.
 */

import { ShownTimer } from '../../src/modules/visible-loop';
import { tapBase } from '../../src/core/tap-base';

/** The Tap's address. */
const DAEMON = tapBase();
/** The sample rate of the machine, in Hz (the Tap's RATE). */
export const RATE = 48000;

/** One track in the status (an M411). */
export interface Track { n: number; flow: string; label: string; ch: number; gain_db: number; lo_db: number; hi_db: number; gap_db: number; scratch: boolean; arm: boolean; dbfs: number; rms: number; inputs: number[] }
import type { Film } from './FILM';

/** One row of the files list in the status. */
export interface LbFile { path: string; tc: string; tracks: number; seconds: number; open: boolean }
/** The GET /api/sprockets reply. */
export interface Sprockets {
  tracks: Track[];
  capture: boolean; state: 'off' | 'wait' | 'roll';
  in: string; out: string;
  fps: string; fps_choices: string[];
  tc: string; sod: number; next_cut_s: number; chunk_s: number; overlap_s: number;
  lock: boolean; ntp_offset: string;
  folder: string; /** Where the bin can go (the Tap's choices: now, default, recent, each drive). */ folders?: string[]; free_bytes: number | null; free_hours: number | null;
  files: LbFile[];
  flow: string;
  film?: Film;
  error: string;
}

/** The number of tracks at the start. */
export const TRACKS = 8;
/** Gives the state with no Tap. */
const blank = (): Sprockets => ({
  tracks: Array.from({ length: TRACKS }, (_, i) => ({ n: i + 1, flow: '', label: '', ch: 0, gain_db: 0, lo_db: 0, hi_db: 0, gap_db: 0, scratch: false, arm: false, dbfs: -120, rms: -120, inputs: [] })),
  capture: false, state: 'off', in: '', out: '', fps: '100', fps_choices: ['24', '25', '29.97', '30', '100'],
  tc: '', sod: 0, next_cut_s: 600, chunk_s: 600, overlap_s: 1, lock: false, ntp_offset: '',
  folder: '', free_bytes: null, free_hours: null, files: [], flow: 'wbs-sprockets', error: '',
  film: FILM0(),
});
/**
 * Gives the film with no Tap: eight tracks of 70 mm at 29.97, and the stock still moves.
 *
 * Why: the user asked for it (user, 2026-12-04: "the film stock to be moving recording or not").
 */
const FILM0 = (): Film => ({
  input: '', input_label: '', format: '70', stacks: 2, offset_perfs: 24, max_perfs: 0, offset_frames: '4+4', offset_ms: 160.2,
  perfs_per_frame: 5, film_fps: 29.97, ips: (22.5 * 29.97) / 24, feet: '0+00', perfs_run: 0, in: [], out: [], out_flow: '', tracks: 8,
});

/** Gives the timecode of samples since midnight, as the Tap labels it (29.97: drop frame, `;` before the frames; 100: `.`). */
export function tcLabel(sod: number, fps: string): string {
  const p = (v: number) => String(v).padStart(2, '0');
  let h: number, m: number, s: number, f: number;
  if (fps === '29.97') {
    let fr = Math.floor((sod * 30000) / (1001 * RATE));
    const d = Math.floor(fr / 17982), md = fr % 17982;
    fr += 18 * d + (md < 2 ? 0 : 2 * Math.floor((md - 2) / 1798));
    [h, m, s, f] = [Math.floor(fr / 108000), Math.floor(fr / 1800) % 60, Math.floor(fr / 30) % 60, fr % 30];
  } else {
    const n = fps === '24' ? 24 : fps === '25' ? 25 : fps === '100' ? 100 : 30;
    const fr = Math.floor((sod * n) / RATE);
    [h, m, s, f] = [Math.floor(fr / (3600 * n)), Math.floor(fr / (60 * n)) % 60, Math.floor(fr / n) % 60, fr % n];
  }
  return `${p(h % 24)}:${p(m)}:${p(s)}${fps === '29.97' ? ';' : fps === '100' ? '.' : ':'}${p(f)}`;
}

/** The client: the last state, the poll and the changes. */
class SprocketsClient {
  s: Sprockets = blank();
  online = false;
  /** The time of the last answer (performance.now()), to continue the timecode from it. */
  private at = 0;
  private listeners = new Set<() => void>();
  private shape = '';
  /** The poll timer, while a view that watches shows (lazy: nothing while no view shows). */
  private timer = new ShownTimer(100, () => void this.poll());
  private busy = false;

  /** Adds a listener for a change of the shape of the state. */
  onChange(cb: () => void): void { this.listeners.add(cb); }
  /** Calls the listeners. */
  private emit(): void { this.listeners.forEach((cb) => cb()); }

  /** Polls while `el` (a view of this client) is on screen. More than one view can watch. */
  watch(el: Element): void { this.timer.watch(el); }

  /** Where the film was last drawn, so that it continues without the Tap. */
  private run = { perfs: 0, at: performance.now() };

  /**
   * Gives the perforations run now: from the last poll, at the speed of the film. The film moves between polls, and
   * always: with or without a recording, with or without the Tap.
   */
  perfsNow(): number {
    const f = this.s.film ?? FILM0(), now = performance.now(), speed = f.film_fps * f.perfs_per_frame;
    const perfs = this.online && this.s.film
      ? f.perfs_run + Math.max(0, Math.min(1, (now - this.at) / 1000)) * speed
      : this.run.perfs + ((now - this.run.at) / 1000) * speed;
    // Never a small step back: an answer a little behind the guess between answers held the film (the trace wiped
    // itself on each such step; user, 2026-12-13: "sometimes it draws sometimes it erases"). Two seconds or more back
    // is a real run back (a new Tap, a restart), and goes back.
    const held = perfs < this.run.perfs && perfs > this.run.perfs - 2 * speed ? this.run.perfs : perfs;
    this.run = { perfs: held, at: now };
    return held;
  }

  /** Gives the samples since midnight now, from the last poll (no Tap: the clock of this computer). */
  sodNow(): number {
    if (!this.online) return ((Date.now() / 1000) % 86400) * RATE; // UTC, as the Tap keeps it.
    return (this.s.sod + Math.max(0, Math.min(1, (performance.now() - this.at) / 1000)) * RATE) % (86400 * RATE);
  }

  /** Counts the answers of the Tap (the film is painted again only when this changes). */
  stamp = 0;
  /** Keeps an answer of the Tap as the state. */
  private take(v: Partial<Sprockets>): void {
    this.s = { ...blank(), ...v };
    this.at = performance.now();
    this.stamp++;
  }

  /** Reads GET /api/sprockets and tells the listeners when the shape changed. */
  private async poll(): Promise<void> {
    if (this.busy) return;
    this.busy = true;
    try {
      this.take(await (await fetch(`${DAEMON}/api/sprockets`, { cache: 'no-store' })).json());
      this.online = true;
    } catch {
      if (this.online) { this.online = false; this.shape = ''; this.emit(); }
      return;
    } finally {
      this.busy = false;
    }
    // Draw again when something other than the meters and the clock changed.
    const { tc: _a, sod: _b, next_cut_s: _c, free_bytes: _d, free_hours: _e, film, ...rest } = this.s;
    const shape = JSON.stringify({ ...rest, film: film && [film.input, film.input_label, film.offset_perfs, film.tracks, film.format], tracks: rest.tracks.map(({ dbfs: _x, rms: _y, inputs, ...t }) => ({ ...t, n_in: inputs?.length ?? 0 })), files: rest.files.map((f) => [f.path, f.open]) });
    if (shape !== this.shape) { this.shape = shape; this.emit(); }
  }

  /** Sends a change (the body of POST /api/sprockets). Gives null, or the reason why not. */
  set(body: Record<string, unknown>): string | null {
    if (!this.online) return 'no TAP';
    const t = body.track as Partial<Track> & { n: number } | undefined;
    if (t) Object.assign(this.s.tracks[t.n - 1] ?? {}, t);
    for (const k of ['capture', 'fps', 'folder'] as const) if (k in body) (this.s as any)[k] = body[k];
    void fetch(`${DAEMON}/api/sprockets`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) })
      .then(async (r) => { if (r.ok) this.take(await r.json()); else this.s.error = await r.text(); })
      .catch(() => {})
      .finally(() => { this.shape = ''; void this.poll(); });
    return null;
  }
}

/** The one client of the page. */
export const sprockets = new SprocketsClient();
