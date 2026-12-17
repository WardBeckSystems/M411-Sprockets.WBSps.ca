/*! Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca). */
/**
 * SPROCKETS, the recorder and player: the rack view and the public entry of the face.
 *
 * Why: the user asked for it (first called the LAYBACK rack; user, 2026-12-04: "a time code locked wave recorder …
 * records 10 minute chunks that are time coded … a multi track that is based on the film layback amplifier … M410
 * transcription amp … record to a folder in the disk based on the ntp time … an overlap of 1 second exactly in the 10
 * min … an in and out … take the markings: the ARM, the Enable capture, and the inputs selection, and the time code as
 * displayed"). The transcription amplifier in the archive is the M411 (1969). src/app.ts uses SprocketsView.
 *
 * - FILM (seven modules wide): the film machine, FILM.ts.
 * - TRANSPORT (two modules wide): the time of day as timecode, LOCK (NTP), the frame rate, IN and OUT, ENABLE
 *   CAPTURE, the next cut and the files. The folder is above it. TRANSPORT.ts.
 * - HEADS: the meters of the RECORD head and the PLAY head, one row each.
 * - M411 ×N on the MAG WRITER tab: a track. Its input selection is above it (a flow, one channel or the mono sum). On
 *   its face: ARM, GAIN, SCRATCH, REC (lit while the file is written) and a square VU. M411.ts.
 *
 * The Tap does the work (Sprockets.WBSps.ca/rust, /api/sprockets). Without the Tap, the modules show in colour, with
 * nothing lit, and the inputs say 'no TAP'.
 *
 * Each module has its own file. kit.ts has the helpers that they share. film-trace.ts paints the trace on the film.
 * sprockets.ts polls the Tap. This file is the rack.
 */

import { installKnobDefs, toT, fromT } from '../../src/modules/insert-rack';
import { knobDragT, wheelT } from '../../src/modules/knob-drag';
import { racks } from '../../src/audio/engine/racks';
import { shownFrames, putText, putVar, drawWhenShown } from '../../src/modules/visible-loop';
import { registerApiHover, type ApiTarget } from '../../src/app/api-hover';
import { Pod22Rack8 } from '../../src/meters/pod22';
import { sprockets, tcLabel, type Track } from './sprockets';
import { filmFace, PERF_PX, RECORD_X, viewerX, VIEWER_Y } from './FILM';
import { FilmTrace } from './film-trace';
import { esc, flowList, dB, dotMatrix, mmss } from './kit';
import { editTape, tapeBusy } from '../../src/modules/masking-tape';
import { m411Face, tapes, GAIN } from './M411';
import { moveDial } from '../../src/modules/square-vu';
import { transportFace, askFolder, FPS, OTHER } from './TRANSPORT';


/** The SPROCKETS rack: FILM, TRANSPORT and HEADS on the SPROCKETS tab, the M411s on MAG WRITER. Why: src/app.ts builds it. */
export class SprocketsView {
  private dragging = false;
  /** The two rows of the HEADS module: the tracks of the RECORD head and of the PLAY head. */
  private heads: [Pod22Rack8, Pod22Rack8] | null = null;
  private headsFit = false;
  private trace = new FilmTrace();
  private filmStamp = -1;
  private filmDrawn: HTMLElement | null = null;
  /** The screw whose menu is open. */
  private menu: { mod: string; k: 'in' | 'out' } | null = null;
  constructor(private el: HTMLElement) {}

  /** Draws the rack, connects its events and starts the polls and the frame loop (only while on screen). */
  build(): this {
    installKnobDefs();
    const seen = this.el; // Lazy: polled and drawn only while on screen.
    sprockets.onChange(() => this.render());
    sprockets.watch(seen);
    racks.onChange(drawWhenShown(seen, () => this.render())); // The flows that the inputs offer.
    racks.watch(seen);
    this.render();
    this.el.addEventListener('click', (e) => this.click(e));
    this.el.addEventListener('change', (e) => this.change(e));
    // A field or a list in use keeps its element (a redraw would take it from under the hand).
    this.el.addEventListener('focusin', (e) => { if ((e.target as HTMLElement).matches('input, select')) this.dragging = true; });
    this.el.addEventListener('focusout', () => { this.dragging = false; });
    this.el.addEventListener('pointerdown', (e) => this.drag(e));
    this.el.addEventListener('wheel', (e) => this.wheel(e), { passive: false });
    this.el.addEventListener('dblclick', (e) => {
      if (this.playHead(e)) { this.setOffset(0); this.render(); }
    });
    registerApiHover((el) => this.apiOf(el));
    shownFrames(seen, () => this.paint()); // Lazy: a frame loop only while on screen.
    return this;
  }

  /** Gives the tiny meters: one for each channel, with equal spaces (1 … 64). The selected ones have a lit frame. */
  private band(cls: string, key: string, n: number, sel: (c: number) => boolean, title: (c: number) => string): string {
    return `<div class="lb-band ${cls}" data-lb-band="${key}">${Array.from({ length: n }, (_, c) => `<i class="${sel(c) ? 'lb-sel' : ''}" data-lb-c="${c + 1}" title="${esc(title(c))}"><b></b></i>`).join('')}</div>`;
  }

  /**
   * Gives one module slot: the top screw picks its input (the meters of its channels beside it), the bottom screw shows its output.
   * Every face carries the number M411 (one number for each repo; `does`, at its foot, tells them apart: XTM #167). `label`
   * is its aria-label: the IS-07 tallies and the API card are named from it, so it keeps its old words.
   */
  private slot(mod: string, label: string, does: string, face: string, io: { in?: string; out: string; inBand?: string; outBand: string }, units = 1): string {
    const dim = sprockets.online ? '' : ' ir-idle';
    const screw = (k: 'in' | 'out', title: string) => `<button type="button" class="wbs-screw lb-screw lb-screw-${k}" data-lb-sel="${k}" data-lb-mod="${mod}" aria-haspopup="menu" aria-expanded="${this.menu?.mod === mod && this.menu.k === k}" title="${esc(title)}"></button>`;
    const menu = this.menu?.mod === mod ? this.menuHtml(mod, this.menu.k) : '';
    // The slot of a wide module is as wide as its modules (css/components/insert-rack.css makes each slot one module wide).
    return `<div class="ir-slot lb-slot" data-rack-units="${units}"${units > 1 ? ` style="width:${175 * units}px;min-width:${175 * units}px"` : ''}>
      <section class="wbs-mod ir-mod lb-mod" data-lb="${mod}"${units > 1 ? ` style="--rack-units:${units}"` : ''} aria-label="${esc(label)}">
        <div class="wbs-mod-top"><span>WBS</span>${io.in !== undefined ? screw('in', io.in) : '<i class="wbs-screw"></i>'}<span>M411</span></div>
        ${io.inBand ?? ''}
        <div class="wbs-mod-does">${esc(does)}</div>
        <div class="wbs-mod-grp ir-panel-grp${dim}">${face}</div>
        ${io.outBand}${screw('out', io.out)}${menu}
      </section></div>`;
  }

  /** Gives the menu of a screw: the input of a track (the flows, then its channels), its output, or the folder of the transport. */
  private menuHtml(mod: string, k: 'in' | 'out'): string {
    const s = sprockets.s;
    const n = +(/^TRK(\d)$/.exec(mod)?.[1] ?? 0);
    const t = s.tracks[n - 1];
    let body = '';
    if (t && k === 'in') {
      const flows = racks.flows.filter((x) => x.id !== s.flow);
      const ch = flows.find((x) => x.id === t.flow)?.channels ?? t.inputs?.length ?? 0;
      body = `<b>INPUT · TRK ${n}</b><div class="lb-menu-list">`
        + `<button type="button" class="${t.flow ? '' : 'lb-on'}" data-lb-pick-flow="">— none —</button></div>`
        + flowList(flows, (id) => id === t.flow, 'data-lb-pick-flow')
        + (t.flow ? `<b>CHANNEL</b><div class="lb-menu-chs"><button type="button" class="${t.ch ? '' : 'lb-on'}" data-lb-pick-ch="0">SUM</button>${Array.from({ length: ch }, (_, c) => `<button type="button" class="${t.ch === c + 1 ? 'lb-on' : ''}" data-lb-pick-ch="${c + 1}">${c + 1}</button>`).join('')}</div>` : '');
    } else if (mod === 'FILM' && k === 'in') {
      const flows = racks.flows.filter((x) => x.id !== s.flow && x.id !== s.film?.out_flow);
      body = `<b>INPUT · ONE FLOW, CHANNEL n TO TRACK n</b><div class="lb-menu-list">`
        + `<button type="button" class="${s.film?.input ? '' : 'lb-on'}" data-lb-pick-input="">— each M411 its own —</button></div>`
        + flowList(flows, (id) => id === s.film?.input, 'data-lb-pick-input')
        + '<small>picking one sets the tracks to its channels: as many as it has</small>';
    } else if (mod === 'FILM') {
      body = `<b>OUTPUT · PLAY HEAD</b><div class="lb-menu-list"><button type="button" class="lb-on" disabled>${esc(s.film?.out_flow ?? '')} · ${s.tracks.length} ch</button></div><small>the film, read back ${esc(s.film?.offset_frames ?? '')} frames + perfs after the RECORD head</small>`;
    } else if (t) {
      body = `<b>OUTPUT · TRK ${n}</b><div class="lb-menu-list"><button type="button" class="lb-on" disabled>${esc(s.flow)} · CH ${n}</button></div><small>into every file while ARMED; the router hears it as ${esc(s.flow)}</small>`;
    } else {
      body = `<b>OUTPUT · FILES</b><small>into the BIN on the face, a folder per day in it · ${esc(s.flow)}: all eight tracks</small>`;
    }
    return `<div class="lb-menu lb-menu-${k}" role="menu">${body}</div>`;
  }

  /** Draws the whole rack again from the state. Why: the shape of the state changed (not only the meters). */
  private render(): void {
    if (tapeBusy(this.el)) return;
    if (this.dragging) return; // The knob in the hand and the field in use keep their elements.
    this.trace.spHtml = null; // A new film face: write its splices again.
    const s = sprockets.s;
    const on = sprockets.online;
    const openFile = s.files.find((f) => f.open);
    const tracks = s.tracks.map((t) => {
      const { face, inTitle } = m411Face(t, on, openFile);
      const nIn = t.inputs?.length ?? 0;
      return this.slot(`TRK${t.n}`, `M411 Recorder · TRK ${t.n}`, `Recorder · TRK ${t.n}`, face,
        {
          in: inTitle,
          inBand: this.band('lb-band-in', `in${t.n}`, nIn, (c) => !t.ch || t.ch === c + 1, (c) => `CH ${c + 1}${t.ch === c + 1 ? ' (recorded)' : !t.ch ? ' (in the sum)' : ''}: click to record it`),
          out: `OUTPUT: ${s.flow} CH ${t.n} (click to see)`,
          outBand: this.band('lb-band-out', `out${t.n}`, 1, () => true, () => `TRK ${t.n} out`),
        });
    }).join('');
    const face = transportFace(s, on);
    const transport = this.slot('TRANSPORT', 'SPROCKETS Timecode · Capture', 'Timecode · Capture', face, {
      out: 'OUTPUT: the files, into the BIN (click to see)',
      outBand: this.band('lb-band-out', 'out', s.tracks.length, (c) => !!s.tracks[c]?.arm, (c) => `TRK ${c + 1}${s.tracks[c]?.arm ? ' (armed)' : ''}`),
    }, 2);
    // The machine (user, 2026-12-04: "this is the tab"): the film, its heads, the tracks. Seven modules wide.
    const f = s.film;
    const film = this.slot('FILM', 'SPROCKETS Recorder · Player', 'SPROCKETS Recorder · Player', filmFace(s, on), {
      in: `INPUT: ${f?.input ? `${f.input_label || f.input}, channel n to track n` : 'each M411 its own'} (click to choose one flow for all)`,
      out: `OUTPUT: the PLAY head, ${f?.out_flow ?? 'wbs-sprockets-play'} (${s.tracks.length} channels)`,
      outBand: '',
    }, 7);
    // The meters of the heads are on their own module beside the transport, one row each (user, 2026-12-06: "the
    // output meters of the sprockets should be on a module beside the sprocket driver transport … double row").
    const heads = this.slot('HEADS', 'SPROCKETS Record · Play', 'Record · Play', `<div class="lb-heads">
        <b>RECORD</b><div class="lb-heads-row" data-lb-heads="rec" title="each track at the RECORD head"></div>
        <b>PLAY</b><div class="lb-heads-row" data-lb-heads="play" title="each track at the PLAY head: ${esc(f?.out_flow ?? 'wbs-sprockets-play')}"></div></div>`, { outBand: '', out: `OUTPUT: the PLAY head, ${f?.out_flow ?? 'wbs-sprockets-play'}` }); // Seven wide (user, 2026-12-04: "one more module wide"; 2026-12-05: "make the tape heads 2 more module wide").
    // Two tabs (user, 2026-12-04: "this should be 8 wide second page … Mag Writer"): the machine and its transport,
    // then the M411s together on MAG WRITER (rack-ratio.ts: data-rack-break starts a bay on its own tab).
    this.el.dataset.rackPageNames = 'SPROCKETS|MAG WRITER';
    this.el.innerHTML = `<div class="wbs-bay ir-bay lb-bay">${film}${transport}${heads}</div><div class="wbs-bay ir-bay lb-bay lb-bay-tracks" data-rack-break="page">${tracks}</div>`;
    const row = (k: string) => new Pod22Rack8(this.el.querySelector<HTMLElement>(`[data-lb-heads="${k}"]`)!, Math.max(2, s.tracks.length));
    this.heads = [row('rec'), row('play')];
    this.headsFit = false;
  }

  /** Handles a change: a timecode field (IN, OUT) or the BIN picker. */
  private change(e: Event): void {
    const t = e.target as HTMLElement;
    if (t.matches('select[data-lb-flow]')) sprockets.set({ track: { n: +t.dataset.lbFlow!, flow: (t as HTMLSelectElement).value, ch: 0 } });
    else if (t.matches('select[data-lb-ch]')) sprockets.set({ track: { n: +t.dataset.lbCh!, ch: +(t as HTMLSelectElement).value } });
    else if (t.matches('input[data-lb-tcin]')) sprockets.set({ [t.dataset.lbTcin!]: (t as HTMLInputElement).value.trim() });
    else if (t.matches('select[data-lb-bin]')) {
      const v = (t as HTMLSelectElement).value;
      if (v === OTHER) { (t as HTMLSelectElement).value = sprockets.s.folder; askFolder(sprockets.s.folder, (folder) => sprockets.set({ folder }), true); }
      else sprockets.set({ folder: v });
    }
    else return;
    this.dragging = false;
    (t as HTMLElement).blur();
  }

  /** Handles a click: a screw menu, a menu item, a channel meter, or a key. */
  private click(e: Event): void {
    const el = e.target as HTMLElement;
    const tp = el.closest<HTMLElement>('.lb-tape[data-mtape]');
    if (tp) { e.stopPropagation(); editTape(tp, tapes, () => this.render(), 16); return; }
    const sc = el.closest<HTMLElement>('[data-lb-sel]');
    if (sc) {
      const m = { mod: sc.dataset.lbMod!, k: sc.dataset.lbSel as 'in' | 'out' };
      this.menu = this.menu?.mod === m.mod && this.menu.k === m.k ? null : m;
      this.render();
      return;
    }
    const n = +(/^TRK(\d)$/.exec(el.closest<HTMLElement>('[data-lb]')?.dataset.lb ?? '')?.[1] ?? 0);
    const pf = el.closest<HTMLElement>('[data-lb-pick-flow]');
    if (pf && n) { sprockets.set({ track: { n, flow: pf.dataset.lbPickFlow, ch: 0 } }); this.render(); return; }
    const pi = el.closest<HTMLElement>('[data-lb-pick-input]');
    if (pi) {
      const id = pi.dataset.lbPickInput!, ch = racks.flows.find((x) => x.id === id)?.channels ?? 0;
      // One flow: as many tracks as it has channels (the amps increase with them).
      sprockets.set(id ? { tracks: Math.max(1, Math.min(64, ch || sprockets.s.tracks.length)), input: id } : { input: '' });
      this.menu = null; this.render(); return;
    }
    const tk = el.closest<HTMLElement>('[data-film-tracks]');
    if (tk) { sprockets.set({ tracks: Math.max(1, Math.min(64, sprockets.s.tracks.length + +tk.dataset.filmTracks!)) }); return; }
    const pc = el.closest<HTMLElement>('[data-lb-pick-ch]');
    if (pc && n) { sprockets.set({ track: { n, ch: +pc.dataset.lbPickCh! } }); this.menu = null; this.render(); return; }
    // A channel meter beside the top screw: record that channel (click again: the sum).
    const mc = el.closest<HTMLElement>('.lb-band-in [data-lb-c]');
    if (mc && n) { const c = +mc.dataset.lbC!; sprockets.set({ track: { n, ch: sprockets.s.tracks[n - 1]?.ch === c ? 0 : c } }); this.render(); return; }
    if (!el.closest('.lb-menu') && this.menu) { this.menu = null; this.render(); }
    const b = el.closest<HTMLElement>('button[data-ir-mod]');
    if (!b) return;
    const mod = b.dataset.irMod!, key = b.dataset.irKey!, s = sprockets.s;
    const trk = /^TRK(\d)$/.exec(mod);
    if (trk) {
      const t = s.tracks[+trk[1] - 1]!;
      if (key === 'arm' || key === 'scratch') sprockets.set({ track: { n: t.n, [key]: !t[key] } });
    } else if (mod === 'TRANSPORT') {
      if (key === 'capture') { if (s.capture) sprockets.set({ capture: false }); else askFolder(s.folder, (folder) => sprockets.set({ folder, capture: true })); }
      else if (key === 'fps') sprockets.set({ fps: FPS[+b.dataset.irVal!] });
      // IN / OUT: mark the timecode now. If it is marked: clear it.
      else if (key === 'in' || key === 'out') sprockets.set({ [key]: s[key] ? '' : tcLabel(sprockets.sodNow(), s.fps) });
    }
    this.render();
  }

  /** Sets a knob of a track to the position `t` (0 … 1) and sends the value. */
  private turn(knob: HTMLElement, t: number): void {
    const n = +(/^TRK(\d)$/.exec(knob.dataset.irMod!)?.[1] ?? 0);
    const tr = sprockets.s.tracks[n - 1];
    if (!tr) return;
    const v = Math.round(fromT(GAIN, Math.max(0, Math.min(1, t))) * 2) / 2;
    if (v === tr.gain_db) return;
    sprockets.set({ track: { n, gain_db: v } });
    knob.querySelectorAll('.ir-rot').forEach((g) => g.setAttribute('transform', `rotate(${(-150 + 300 * toT(GAIN, v)).toFixed(1)})`));
    knob.title = `GAIN ${dB(v)} dB`;
  }


  /** Gives the knob of a track under an event, with its track. */
  private knobOf(e: Event): { el: HTMLElement; tr: Track } | null {
    const el = (e.target as HTMLElement).closest<HTMLElement>('.ir-knob[data-ir-mod]');
    const tr = el && sprockets.s.tracks[+(/^TRK(\d)$/.exec(el.dataset.irMod!)?.[1] ?? 0) - 1];
    return el && tr ? { el, tr } : null;
  }

  /** Gives the PLAY head under the pointer, with its SVG (to convert one perforation of the front view to screen px). */
  private playHead(e: Event): { g: SVGGElement; svg: SVGSVGElement } | null {
    const g = (e.target as Element).closest<SVGGElement>('[data-film-play]');
    const svg = g?.ownerSVGElement;
    return g && svg && sprockets.online && sprockets.s.film ? { g, svg } : null;
  }

  /** Sets the sprocket-to-head offset, in perforations (clamped to the film's maximum), and sends it. */
  private setOffset(perfs: number): void {
    const f = sprockets.s.film;
    if (!f) return;
    perfs = Math.max(0, Math.min(f.max_perfs, Math.round(perfs)));
    if (perfs === f.offset_perfs) return;
    f.offset_perfs = perfs;
    sprockets.set({ film: { offset_perfs: perfs } });
  }

  /** Handles a drag: a knob of a track, or the PLAY head. */
  private drag(e: PointerEvent): void {
    const ph = this.playHead(e);
    if (ph) {
      // Drag the PLAY head along the perforations: the sprocket-to-head offset (user: "so the user can move the
      // sprocket to head offset to make sync").
      const m = ph.svg.getScreenCTM();
      if (!m) return;
      this.dragging = true;
      ph.g.setPointerCapture(e.pointerId);
      const move = (ev: PointerEvent) => {
        const x = (ev.clientX - m.e) / m.a;
        const p = Math.round((x - RECORD_X) / PERF_PX);
        this.setOffset(p);
        const play = RECORD_X + Math.min(sprockets.s.film?.offset_perfs ?? 0, 64) * PERF_PX;
        ph.g.setAttribute('transform', `translate(${play} 0)`);
        // The tape viewer goes with the head; its bars are written again for the new place on the next answer.
        const v = ph.svg.querySelector<SVGGElement>('[data-film-viewer]'), cx = viewerX(play);
        if (v && v.dataset.filmViewer !== String(cx)) {
          v.dataset.filmViewer = String(cx);
          v.setAttribute('transform', `translate(${cx} ${VIEWER_Y})`);
          v.querySelector('[data-film-viewer-film]')?.setAttribute('transform', `translate(${-cx} ${-VIEWER_Y})`);
          this.filmStamp = -1;
        }
      };
      const up = () => { ph.g.removeEventListener('pointermove', move); this.dragging = false; this.render(); };
      ph.g.addEventListener('pointermove', move);
      ph.g.addEventListener('pointerup', up, { once: true });
      ph.g.addEventListener('pointercancel', up, { once: true });
      return;
    }
    const k = sprockets.online ? this.knobOf(e) : null;
    if (!k || e.button > 0) return;
    // The drag law (src/modules/knob-drag.ts): up / down, 200 px for the sweep; a tap changes nothing.
    knobDragT(e, k.el, GAIN, toT(GAIN, k.tr.gain_db), (t) => this.turn(k.el, t), (moved) => { this.dragging = false; if (moved) this.render(); });
    this.dragging = true;
  }

  /** Handles the mouse wheel: a knob of a track, or the PLAY head (one perforation a notch). */
  private wheel(e: WheelEvent): void {
    if (this.playHead(e) && sprockets.s.film) { e.preventDefault(); this.setOffset(sprockets.s.film.offset_perfs + (e.deltaY < 0 ? 1 : -1)); this.render(); return; }
    const k = sprockets.online ? this.knobOf(e) : null;
    if (!k) return;
    e.preventDefault();
    const d = wheelT(e, GAIN);
    if (d) this.turn(k.el, toT(GAIN, k.tr.gain_db) + d);
  }

  /** Paints each frame while the tab shows: the timecode, the lamps, the bars and the countdown. */
  private paint(): void {
    const s = sprockets.s, on = sprockets.online;
    const sod = sprockets.sodNow();
    const tc = this.el.querySelector<HTMLElement>('[data-lb-tc]');
    const label = tcLabel(sod, s.fps);
    if (tc && tc.dataset.shown !== label) { tc.dataset.shown = label; tc.innerHTML = dotMatrix(label); }
    const cut = this.el.querySelector<HTMLElement>('[data-lb-cut]');
    if (cut) putText(cut, on ? mmss(s.chunk_s - ((sod / 48000) % s.chunk_s)) : '--:--');
    // The cue marks in the corner of the countdown, as a projectionist sees them: the motor cue at 8 s, the changeover at 1 s.
    const left = s.chunk_s - ((sod / 48000) % s.chunk_s);
    this.el.querySelectorAll<HTMLElement>('[data-lb-burn]').forEach((b) => b.classList.toggle('on', on && left <= +b.dataset.lbBurn!));
    const free = this.el.querySelector<HTMLElement>('[data-lb-free]');
    if (free) putText(free, on && s.free_hours != null ? `${s.free_hours} h free` : '');
    const roll = s.state === 'roll';
    const lamps: Record<string, Record<string, boolean>> = { TRANSPORT: { lock: s.lock, wait: s.state === 'wait', roll } };
    for (const t of s.tracks) lamps[`TRK${t.n}`] = { arm: t.arm, scratch: t.scratch, rec: roll && t.arm };
    this.el.querySelectorAll<HTMLElement>('[data-lb]').forEach((m) => {
      const l = lamps[m.dataset.lb!] ?? {};
      m.querySelectorAll<HTMLElement>('[data-ir-lamp]').forEach((e) => e.classList.toggle('lit', on && !!l[e.dataset.irLamp!]));
    });
    // The square VU of each M411: the RMS of the track, 0 VU = −18 dBFS (the needle has its own ballistics, square-vu.ts).
    for (const t of s.tracks) {
      const nd = this.el.querySelector(`[data-lb-vu="${t.n}"] .ir-vusq-needle`);
      if (nd) moveDial(nd, on && typeof t.rms === 'number' && t.rms > -100 ? t.rms + 18 : -60);
    }
    const fin = s.film?.in ?? [], fout = s.film?.out ?? [];
    this.heads?.[0].render(on ? { peak: fin, rms: fin } : null);
    this.heads?.[1].render(on ? { peak: fout, rms: fout } : null);
    // The bars are drawn on their first frame: stretched one time to fill their row.
    if (this.heads && !this.headsFit) {
      const v = this.el.querySelectorAll('.lb-heads-row svg');
      v.forEach((x) => x.setAttribute('preserveAspectRatio', 'none'));
      this.headsFit = v.length > 0;
    }
    // The film: on each answer from the Tap, or one time when it is drawn again (its motion is CSS loops).
    const filmEl = this.el.querySelector<HTMLElement>('.film-face');
    if (filmEl && (sprockets.stamp !== this.filmStamp || filmEl !== this.filmDrawn)) {
      this.filmStamp = sprockets.stamp;
      this.filmDrawn = filmEl;
      this.trace.paint(filmEl, sprockets.perfsNow(), on);
    }
    // The tiny meters: −60 … 0 dBFS.
    const h = (db: number | undefined) => `${Math.max(0, Math.min(100, (((on ? db : -120) ?? -120) + 60) / 60 * 100)).toFixed(0)}%`;
    this.el.querySelectorAll<HTMLElement>('[data-lb-band]').forEach((band) => {
      const k = band.dataset.lbBand!, n = +(k.match(/\d+$/)?.[0] ?? 0);
      const lv = k.startsWith('in') ? s.tracks[n - 1]?.inputs ?? [] : k === 'out' ? s.tracks.map((t) => t.dbfs) : [s.tracks[n - 1]?.dbfs ?? -120];
      band.querySelectorAll<HTMLElement>('b').forEach((b, c) => putVar(b, '--h', h(lv[c])));
    });
  }

  /** Gives the Audio Tap call of a SPROCKETS control, for the card that a resting pointer opens (src/app/api-hover.ts). */
  private apiOf(el: Element): ApiTarget | null {
    if (!this.el.contains(el)) return null;
    const h = el as HTMLElement, s = sprockets.s;
    const module = h.closest('.ir-slot')?.querySelector('[data-lb]')?.getAttribute('aria-label') ?? 'SPROCKETS';
    const does = 'Ward-Beck SPROCKETS: an M411 a track, record and play heads, captured to Broadcast WAVE, timecoded by the time of day (NTP), a file every 10 minutes with 1 second over';
    const post = (control: string, value: string, range: string, body: Record<string, unknown>, read: string): ApiTarget =>
      ({ module, does, control, value, range, method: 'POST', path: '/api/sprockets', body, read: `/api/sprockets → ${read}` });
    if (h.matches('select[data-lb-flow]')) { const n = +h.dataset.lbFlow!; return post('input', s.tracks[n - 1]?.label || 'nothing', 'any MXL flow: GET /api/racks/flows', { track: { n, flow: (h as HTMLSelectElement).value || '<flow id>' } }, `tracks[${n - 1}].flow`); }
    if (h.matches('select[data-lb-ch]')) { const n = +h.dataset.lbCh!; return post('channel', String(s.tracks[n - 1]?.ch ?? 0), '0 (mono sum) | 1 …', { track: { n, ch: s.tracks[n - 1]?.ch ?? 0 } }, `tracks[${n - 1}].ch`); }
    if (h.matches('input[data-lb-tcin]')) { const k = h.dataset.lbTcin!; return post(k.toUpperCase(), (s as any)[k] || 'none', 'HH:MM:SS:FF | ""', { [k]: (s as any)[k] || 'HH:MM:SS:FF' }, k); }
    if (h.matches('select[data-lb-bin]')) return post('BIN', s.folder, 'a path ("" = the default): a folder per day in it; the choices in folders', { folder: s.folder }, 'folder');
    const m = h.dataset.irMod, key = h.dataset.irKey;
    if (!m || !key) return null;
    const trk = /^TRK(\d)$/.exec(m);
    if (trk) {
      const n = +trk[1], t = s.tracks[n - 1]!;
      if (key === 'gain_db') return post('GAIN', `${dB(t.gain_db)} dB`, '−20 … +20 dB', { track: { n, gain_db: t.gain_db } }, `tracks[${n - 1}].gain_db`);
      if (key === 'arm' || key === 'scratch') return post(key.toUpperCase(), String(t[key]), 'true | false', { track: { n, [key]: !t[key] } }, `tracks[${n - 1}].${key}`);
    }
    if (m === 'TRANSPORT') {
      if (key === 'capture') return post('ENABLE CAPTURE', String(s.capture), 'true | false', { capture: !s.capture }, 'capture, state');
      if (key === 'fps') return post('frame rate', s.fps, FPS.join(' | '), { fps: FPS[+(h.dataset.irVal ?? 0)] }, 'fps');
      if (key === 'in' || key === 'out') return post(key.toUpperCase(), s[key] || 'none', 'HH:MM:SS:FF | ""', { [key]: s[key] ? '' : 'HH:MM:SS:FF' }, key);
    }
    return null;
  }
}
