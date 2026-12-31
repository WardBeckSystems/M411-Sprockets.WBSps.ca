/*! Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca). */
/**
 * The client of the SPROCKETS engine in the Ward-Beck Audio Tap (SUB MODULE - Sprockets.WBSps.ca/rust, /api/sprockets): the M411
 * tracks, the time of day as timecode, and the capture to Broadcast WAVE files cut each ten minutes with one second of
 * overlap.
 *
 * Why a separate file: all modules of the rack read the same state. It polls each 250 milliseconds while the tab shows (one
 * request at a time). Between polls, the timecode and the film continue from the last answer of the Tap. index.ts,
 * FILM.ts, film-trace.ts, TRANSPORT.ts and M411.ts use it.
 */

import { ShownTimer } from '../../src/modules/visible-loop';
import { tapBase } from '../../src/core/tap-base';
import { declarePickedMicrophones } from './picked-microphones';

/** The Tap's address. */
const DAEMON = tapBase();
/** The sample rate of the machine, in hertz (the Tap's RATE). */
export const RATE = 48000;

/** One track in the status (an M411). */
export interface Track { 'n': number; flow: string; label: string; 'ch': number; 'gain_db': number; 'lo_db': number; 'hi_db': number; 'gap_db': number; scratch: boolean; arm: boolean; dbfs: number; rms: number; inputs: number[] }
import type { Film } from './FILM';

/**
 * One row of the files list in the status. `uuid` (Universally Unique Identifier) names the recording whatever its file is
 * called; `audio_sha256` is the checksum of its audio, null until it closes; `read_only` is true when the
 * finished file refuses writing, false when its disk does not keep the permission. An older Tap gives none of them.
 */
export interface LbFile { path: string; uuid?: string; audio_sha256?: string | null; read_only?: boolean | null; tc: string; tracks: number; seconds: number; open: boolean }
/** The `av` part of the GET /api/sprockets reply: the take of the A/V record key (audio and video on one frame boundary). */
export interface AvTake { running: boolean; phase: 'idle' | 'waiting' | 'recording' | 'stopping' | 'done'; alarm: boolean; alarms: string[] }

/** The GET /api/sprockets reply. */
export interface Sprockets {
  tracks: Track[];
  capture: boolean; state: 'off' | 'wait' | 'roll';
  in: string; out: string;
  fps: string; fps_choices: string[];
  tc: string; sod: number; 'next_cut_s': number; 'chunk_s': number; 'overlap_s': number;
  lock: boolean; ntp_offset: string;
  folder: string; /** Where the bin can go (the Tap's choices: now, default, recent, each drive). */ folders?: string[]; free_bytes: number | null; free_hours: number | null;
  files: LbFile[];
  flow: string;
  film?: Film;
  av?: AvTake;
  error: string;
}

/** The number of tracks at the start. */
export const TRACKS = 8;
/** Gives the state with no Tap. */
const blank = (): Sprockets => ({
  tracks: Array.from({ length: TRACKS }, (_, trackIndex) => ({ n: trackIndex + 1, flow: '', label: '', ch: 0, gain_db: 0, lo_db: 0, hi_db: 0, gap_db: 0, scratch: false, arm: false, dbfs: -120, rms: -120, inputs: [] })),
  capture: false, state: 'off', in: '', out: '', fps: '100', fps_choices: ['24', '25', '29.97', '30', '100'],
  tc: '', sod: 0, next_cut_s: 600, chunk_s: 600, overlap_s: 1, lock: false, ntp_offset: '',
  folder: '', free_bytes: null, free_hours: null, files: [], flow: 'wbs-sprockets', error: '',
  film: blankFilm(),
});
/**
 * Gives the film with no Tap: eight tracks of 70 millimetre at 29.97, and the stock still moves.
 *
 * Why: the user asked for it (user, 2026-12-04: "the film stock to be moving recording or not").
 */
const blankFilm = (): Film => ({
  input: '', input_label: '', format: '70', stacks: 2, offset_perfs: 24, max_perfs: 0, offset_frames: '4+4', offset_ms: 160.2,
  perfs_per_frame: 5, film_fps: 29.97, ips: (22.5 * 29.97) / 24, feet: '0+00', perfs_run: 0, in: [], out: [], out_flow: '', tracks: 8,
});

/** Gives the timecode of samples since midnight, as the Tap labels it (29.97: drop frame, `;` before the frames; 100: `.`). */
export function timecodeLabel(samplesOfDay: number, frameRate: string): string {
  const twoDigits = (number: number) => String(number).padStart(2, '0');
  let hours: number, minutes: number, seconds: number, frames: number;
  if (frameRate === '29.97') {
    let frameCount = Math.floor((samplesOfDay * 30000) / (1001 * RATE));
    const tenMinuteBlocks = Math.floor(frameCount / 17982), framesIntoBlock = frameCount % 17982;
    frameCount += 18 * tenMinuteBlocks + (framesIntoBlock < 2 ? 0 : 2 * Math.floor((framesIntoBlock - 2) / 1798));
    [hours, minutes, seconds, frames] = [Math.floor(frameCount / 108000), Math.floor(frameCount / 1800) % 60, Math.floor(frameCount / 30) % 60, frameCount % 30];
  } else {
    const nominalRate = frameRate === '24' ? 24 : frameRate === '25' ? 25 : frameRate === '100' ? 100 : 30;
    const frameCount = Math.floor((samplesOfDay * nominalRate) / RATE);
    [hours, minutes, seconds, frames] = [Math.floor(frameCount / (3600 * nominalRate)), Math.floor(frameCount / (60 * nominalRate)) % 60, Math.floor(frameCount / nominalRate) % 60, frameCount % nominalRate];
  }
  return `${twoDigits(hours % 24)}:${twoDigits(minutes)}:${twoDigits(seconds)}${frameRate === '29.97' ? ';' : frameRate === '100' ? '.' : ':'}${twoDigits(frames)}`;
}

/** The client: the last state, the poll and the changes. */
class SprocketsClient {
  state: Sprockets = blank();
  online = false;
  /** The time of the last answer (performance.now()), to continue the timecode from it. */
  private at = 0;
  private listeners = new Set<() => void>();
  private shape = '';
  /** The poll timer, while a view that watches shows (lazy: nothing while no view shows). */
  private timer = new ShownTimer(250, () => void this.poll());
  private busy = false;

  /** Adds a listener for a change of the shape of the state. */
  onChange(listener: () => void): void { this.listeners.add(listener); }
  /** Calls the listeners. */
  private emit(): void { this.listeners.forEach((listener) => listener()); }

  /** Polls while `el` (a view of this client) is on screen. More than one view can watch. */
  watch(element: Element): void { this.timer.watch(element); }

  /** Where the film was last drawn, so that it continues without the Tap. */
  private run = { perforations: 0, at: performance.now() };

  /**
   * Gives the perforations run now: from the last poll, at the speed of the film. The film moves between polls, and
   * always: with or without a recording, with or without the Tap.
   */
  perforationsNow(): number {
    const film = this.state.film ?? blankFilm(), now = performance.now(), speed = film.film_fps * film.perfs_per_frame;
    const perforations = this.online && this.state.film
      ? film.perfs_run + Math.max(0, Math.min(1, (now - this.at) / 1000)) * speed
      : this.run.perforations + ((now - this.run.at) / 1000) * speed;
    // Never a small step back: an answer a little behind the guess between answers held the film (the trace wiped
    // itself on each such step; user, 2026-12-13: "sometimes it draws sometimes it erases"). Two seconds or more back
    // is a real run back (a new Tap, a restart), and goes back.
    const held = perforations < this.run.perforations && perforations > this.run.perforations - 2 * speed ? this.run.perforations : perforations;
    this.run = { perforations: held, at: now };
    return held;
  }

  /** Gives the samples since midnight now, from the last poll (no Tap: the clock of this computer). */
  samplesOfDayNow(): number {
    if (!this.online) return ((Date.now() / 1000) % 86400) * RATE; // UTC (Coordinated Universal Time), as the Tap keeps it.
    return (this.state.sod + Math.max(0, Math.min(1, (performance.now() - this.at) / 1000)) * RATE) % (86400 * RATE);
  }

  /** Counts the answers of the Tap (the film is painted again only when this changes). */
  stamp = 0;
  /** Keeps an answer of the Tap as the state. */
  private take(reply: Partial<Sprockets>): void {
    this.state = { ...blank(), ...reply };
    this.at = performance.now();
    this.stamp++;
  }

  /** Reads GET /api/sprockets and tells the listeners when the shape changed. */
  private async poll(): Promise<void> {
    if (this.busy) return;
    this.busy = true;
    try {
      this.take(await (await fetch(`${DAEMON}/api/sprockets`, { cache: 'no-store' })).json());
      if (!this.online) void declarePickedMicrophones(DAEMON);
      this.online = true;
    } catch {
      if (this.online) { this.online = false; this.shape = ''; this.emit(); }
      return;
    } finally {
      this.busy = false;
    }
    // Draw again when something other than the meters and the clock changed.
    const { tc: _timecode, sod: _samplesOfDay, next_cut_s: _nextCut, free_bytes: _freeBytes, free_hours: _freeHours, film, ...rest } = this.state;
    const shape = JSON.stringify({ refused: this.refusal(), ...rest, film: film && [film.input, film.input_label, film.offset_perfs, film.tracks, film.format], tracks: rest.tracks.map(({ dbfs: _peak, rms: _rms, inputs, ...track }) => ({ ...track, n_in: inputs?.length ?? 0 })), files: rest.files.map((file) => [file.path, file.open]) });
    if (shape !== this.shape) { this.shape = shape; this.emit(); }
  }

  /** Why the Tap refused the last change, and until when (performance.now()) to show it: the next poll would hide it. */
  private refused = { reason: '', until: 0 };
  /** Gives why the Tap refused a change in the last eight seconds, else "". */
  refusal(): string { return performance.now() < this.refused.until ? this.refused.reason : ''; }

  /** Sends a change (the body of POST /api/sprockets). Gives null, or the reason why not. */
  set(body: Record<string, unknown>): string | null {
    if (!this.online) return 'no TAP';
    const track = body.track as Partial<Track> & { 'n': number } | undefined;
    if (track) Object.assign(this.state.tracks[track.n - 1] ?? {}, track);
    // At the same time as the capture and not before it: a record key does not wait. The file takes a pick that comes
    // after its start as a change.
    if (body.capture || body.av) void declarePickedMicrophones(DAEMON);
    for (const key of ['capture', 'fps', 'folder'] as const) if (key in body) (this.state as any)[key] = body[key];
    void fetch(`${DAEMON}/api/sprockets`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) })
      .then(async (response) => {
        if (response.ok) { this.take(await response.json()); return; }
        const text = await response.text();
        let reason = text;
        try { reason = JSON.parse(text).error ?? text; } catch {}
        this.refused = { reason, until: performance.now() + 8000 };
      })
      .catch(() => {})
      .finally(() => { this.shape = ''; void this.poll(); });
    return null;
  }
}

/** The one client of the page. */
export const sprockets = new SprocketsClient();
