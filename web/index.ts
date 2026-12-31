/*! Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca). */
/**
 * SPROCKETS, the recorder and player: the rack view and the public entry of the face.
 *
 * Why: the user asked for it (first called the LAYBACK rack; user, 2026-12-04: "a time code locked wave recorder …
 * records 10 minute chunks that are time coded … a multi track that is based on the film layback amplifier … M410
 * transcription `amp` … record to a folder in the disk based on the ntp time … an overlap of 1 second exactly in the 10
 * `min` … an in and out … take the markings: the ARM, the Enable capture, and the inputs selection, and the time code as
 * displayed"). The transcription amplifier in the archive is the M411 (1969). src/app.ts uses SprocketsView.
 *
 * - FILM (seven modules wide): the film machine, FILM.ts.
 * - TRANSPORT (two modules wide): the time of day as timecode, LOCK (NTP (Network Time Protocol)), the frame rate, IN and OUT, ENABLE
 *   CAPTURE, the A/V record key and its alarm, the next cut and the files. The folder is above it. TRANSPORT.ts.
 * - HEADS: the meters of the RECORD head and the PLAY head, one row each.
 * - M411 ×N on the `MAG WRITER` tab: a track. Its input selection is above it (a flow, one channel or the mono sum). On
 *   its face: ARM, GAIN, SCRATCH, `REC` (lit while the file is written) and a square VU (Volume Unit). M411.ts.
 *
 * The Tap does the work (SUB MODULE - Sprockets.WBSps.ca/rust, /api/sprockets). Without the Tap, the modules show in colour, with
 * nothing lit, and the inputs say 'no TAP'.
 *
 * Each module has its own file. kit.ts has the helpers that they share. film-trace.ts paints the trace on the film.
 * sprockets.ts polls the Tap. This file is the rack.
 */

import { installKnobDefs, toT, fromT } from '../../src/modules/insert-rack';
import { knobDragTravel, wheelTravel } from '../../src/modules/knob-drag';
import { racks } from '../../src/audio/engine/racks';
import { shownFrames, putText, putVariable, drawWhenShown } from '../../src/modules/visible-loop';
import { registerApiHover, type ApiTarget } from '../../src/app/api-hover';
import { Pod22Rack8 } from '../../src/meters/pod22';
import { sprockets, timecodeLabel, type Track } from './sprockets';
import { filmFace, PERFORATION_PIXELS, RECORD_HEAD_LEFT, viewerCentre, VIEWER_CENTRE_VERTICAL } from './FILM';
import { FilmTrace } from './film-trace';
import { flowList, signedDecibels, dotMatrix, mmss } from './kit';
import { editTape, tapeBusy } from '../../src/modules/masking-tape';
import { trackAmplifierFace, tapes, GAIN } from './M411';
import { moveDial } from '../../src/modules/square-vu';
import { transportFace, askFolder, FRAME_RATES, OTHER } from './TRANSPORT';
import { openAudioDefinitionModel } from './audio-definition-model';
import { escapeMarkup } from '../../src/core/escape-markup';


/** The SPROCKETS rack: FILM, TRANSPORT and HEADS on the SPROCKETS tab, the M411s on `MAG WRITER`. Why: src/app.ts builds it. */
export class SprocketsView {
  private dragging = false;
  /** The two rows of the HEADS module: the tracks of the RECORD head and of the PLAY head. */
  private heads: [Pod22Rack8, Pod22Rack8] | null = null;
  private headsFit = false;
  private trace = new FilmTrace();
  private filmStamp = -1;
  private filmDrawn: HTMLElement | null = null;
  /** The screw whose menu is open. */
  private menu: { module: string; side: 'in' | 'out' } | null = null;
  constructor(private element: HTMLElement) {}

  /** Draws the rack, connects its events and starts the polls and the frame loop (only while on screen). */
  build(): this {
    installKnobDefs();
    const seen = this.element; // Lazy: polled and drawn only while on screen.
    sprockets.onChange(() => this.render());
    sprockets.watch(seen);
    racks.onChange(drawWhenShown(seen, () => this.render())); // The flows that the inputs offer.
    racks.watch(seen);
    this.render();
    this.element.addEventListener('click', (clickEvent) => this.click(clickEvent));
    this.element.addEventListener('change', (changeEvent) => this.change(changeEvent));
    // A field or a list in use keeps its element (a redraw would take it from under the hand).
    this.element.addEventListener('focusin', (focusEvent) => { if ((focusEvent.target as HTMLElement).matches('input, select')) this.dragging = true; });
    this.element.addEventListener('focusout', () => { this.dragging = false; });
    this.element.addEventListener('pointerdown', (pointerEvent) => this.drag(pointerEvent));
    this.element.addEventListener('wheel', (wheelEvent) => this.wheel(wheelEvent), { passive: false });
    this.element.addEventListener('dblclick', (doubleClickEvent) => {
      if (this.playHead(doubleClickEvent)) { this.setOffset(0); this.render(); }
    });
    registerApiHover((target) => this.apiOf(target));
    shownFrames(seen, () => this.paint()); // Lazy: a frame loop only while on screen.
    return this;
  }

  /** Gives the tiny meters: one for each channel, with equal spaces (1 … 64). The selected ones have a lit frame. */
  private band(className: string, key: string, meterCount: number, selected: (channel: number) => boolean, title: (channel: number) => string): string {
    return `<div class="lb-band ${className}" data-lb-band="${key}">${Array.from({ length: meterCount }, (_, channel) => `<i class="${selected(channel) ? 'lb-sel' : ''}" data-lb-c="${channel + 1}" title="${escapeMarkup(title(channel))}"><b></b></i>`).join('')}</div>`;
  }

  /**
   * Gives one module slot: the top screw picks its input (the meters of its channels beside it), the bottom screw shows its output.
   * Every face carries the number M411 (one number for each repository; `does`, at its foot, tells them apart: XTM (Ward-Beck XTM
   * console) #167). `label` is its aria-label: the IS-07 tallies and the API (Application Programming Interface) card are named from it, so it keeps its old words.
   */
  private slot(module: string, label: string, does: string, face: string, io: { in?: string; out: string; inBand?: string; outBand: string }, units = 1): string {
    const dim = sprockets.online ? '' : ' ir-idle';
    const screw = (side: 'in' | 'out', title: string) => `<button type="button" class="wbs-screw lb-screw lb-screw-${side}" data-lb-sel="${side}" data-lb-mod="${module}" aria-haspopup="menu" aria-expanded="${this.menu?.module === module && this.menu.side === side}" title="${escapeMarkup(title)}"></button>`;
    const menu = this.menu?.module === module ? this.menuHtml(module, this.menu.side) : '';
    // The slot of a wide module is as wide as its modules (css/components/insert-rack.css makes each slot one module wide).
    return `<div class="ir-slot lb-slot" data-rack-units="${units}"${units > 1 ? ` style="width:${175 * units}px;min-width:${175 * units}px"` : ''}>
      <section class="wbs-mod ir-mod lb-mod" data-lb="${module}"${units > 1 ? ` style="--rack-units:${units}"` : ''} aria-label="${escapeMarkup(label)}">
        <div class="wbs-mod-top"><span>WBS</span>${io.in !== undefined ? screw('in', io.in) : '<i class="wbs-screw"></i>'}<span>M411</span></div>
        ${io.inBand ?? ''}
        <div class="wbs-mod-does">${escapeMarkup(does)}</div>
        <div class="wbs-mod-grp ir-panel-grp${dim}">${face}</div>
        ${io.outBand}${screw('out', io.out)}${menu}
      </section></div>`;
  }

  /** Gives the menu of a screw: the input of a track (the flows, then its channels), its output, or the folder of the transport. */
  private menuHtml(module: string, side: 'in' | 'out'): string {
    const state = sprockets.state;
    const trackNumber = +(/^TRK(\d)$/.exec(module)?.[1] ?? 0);
    const track = state.tracks[trackNumber - 1];
    let body = '';
    if (track && side === 'in') {
      const flows = racks.flows.filter((flow) => flow.id !== state.flow);
      const channelCount = flows.find((flow) => flow.id === track.flow)?.channels ?? track.inputs?.length ?? 0;
      body = `<b>INPUT · TRK ${trackNumber}</b><div class="lb-menu-list">`
        + `<button type="button" class="${track.flow ? '' : 'lb-on'}" data-lb-pick-flow="">— none —</button></div>`
        + flowList(flows, (id) => id === track.flow, 'data-lb-pick-flow')
        + (track.flow ? `<b>CHANNEL</b><div class="lb-menu-chs"><button type="button" class="${track.ch ? '' : 'lb-on'}" data-lb-pick-ch="0">SUM</button>${Array.from({ length: channelCount }, (_, channel) => `<button type="button" class="${track.ch === channel + 1 ? 'lb-on' : ''}" data-lb-pick-ch="${channel + 1}">${channel + 1}</button>`).join('')}</div>` : '');
    } else if (module === 'FILM' && side === 'in') {
      const flows = racks.flows.filter((flow) => flow.id !== state.flow && flow.id !== state.film?.out_flow);
      body = `<b>INPUT · ONE FLOW, CHANNEL n TO TRACK n</b><div class="lb-menu-list">`
        + `<button type="button" class="${state.film?.input ? '' : 'lb-on'}" data-lb-pick-input="">— each M411 its own —</button></div>`
        + flowList(flows, (id) => id === state.film?.input, 'data-lb-pick-input')
        + '<small>picking one sets the tracks to its channels: as many as it has</small>';
    } else if (module === 'FILM') {
      body = `<b>OUTPUT · PLAY HEAD</b><div class="lb-menu-list"><button type="button" class="lb-on" disabled>${escapeMarkup(state.film?.out_flow ?? '')} · ${state.tracks.length} ch</button></div><small>the film, read back ${escapeMarkup(state.film?.offset_frames ?? '')} frames + perfs after the RECORD head</small>`;
    } else if (track) {
      body = `<b>OUTPUT · TRK ${trackNumber}</b><div class="lb-menu-list"><button type="button" class="lb-on" disabled>${escapeMarkup(state.flow)} · CH ${trackNumber}</button></div><small>into every file while ARMED; the router hears it as ${escapeMarkup(state.flow)}</small>`;
    } else {
      body = `<b>OUTPUT · FILES</b><small>into the BIN on the face, a folder per day in it · ${escapeMarkup(state.flow)}: all eight tracks</small>`;
    }
    return `<div class="lb-menu lb-menu-${side}" role="menu">${body}</div>`;
  }

  /** Draws the whole rack again from the state. Why: the shape of the state changed (not only the meters). */
  private render(): void {
    if (tapeBusy(this.element)) return;
    if (this.dragging) return; // The knob in the hand and the field in use keep their elements.
    this.trace.splicesHtml = null; // A new film face: write its splices again.
    const state = sprockets.state;
    const on = sprockets.online;
    const openFile = state.files.find((file) => file.open);
    const tracks = state.tracks.map((track) => {
      const { face, inTitle } = trackAmplifierFace(track, on, openFile);
      const inputCount = track.inputs?.length ?? 0;
      return this.slot(`TRK${track.n}`, `M411 Recorder · TRK ${track.n}`, `Recorder · TRK ${track.n}`, face,
        {
          in: inTitle,
          inBand: this.band('lb-band-in', `in${track.n}`, inputCount, (channel) => !track.ch || track.ch === channel + 1, (channel) => `CH ${channel + 1}${track.ch === channel + 1 ? ' (recorded)' : !track.ch ? ' (in the sum)' : ''}: click to record it`),
          out: `OUTPUT: ${state.flow} CH ${track.n} (click to see)`,
          outBand: this.band('lb-band-out', `out${track.n}`, 1, () => true, () => `TRK ${track.n} out`),
        });
    }).join('');
    const face = transportFace(state, on);
    const transport = this.slot('TRANSPORT', 'SPROCKETS Timecode · Capture', 'Timecode · Capture', face, {
      out: 'OUTPUT: the files, into the BIN (click to see)',
      outBand: this.band('lb-band-out', 'out', state.tracks.length, (channel) => !!state.tracks[channel]?.arm, (channel) => `TRK ${channel + 1}${state.tracks[channel]?.arm ? ' (armed)' : ''}`),
    }, 2);
    // The machine (user, 2026-12-04: "this is the tab"): the film, its heads, the tracks. Seven modules wide.
    const filmState = state.film;
    const film = this.slot('FILM', 'SPROCKETS Recorder · Player', 'SPROCKETS Recorder · Player', filmFace(state, on), {
      in: `INPUT: ${filmState?.input ? `${filmState.input_label || filmState.input}, channel n to track n` : 'each M411 its own'} (click to choose one flow for all)`,
      out: `OUTPUT: the PLAY head, ${filmState?.out_flow ?? 'wbs-sprockets-play'} (${state.tracks.length} channels)`,
      outBand: '',
    }, 7);
    // The meters of the heads are on their own module beside the transport, one row each (user, 2026-12-06: "the
    // output meters of the sprockets should be on a module beside the sprocket driver transport … double row").
    const heads = this.slot('HEADS', 'SPROCKETS Record · Play', 'Record · Play', `<div class="lb-heads">
        <b>RECORD</b><div class="lb-heads-row" data-lb-heads="rec" title="each track at the RECORD head"></div>
        <b>PLAY</b><div class="lb-heads-row" data-lb-heads="play" title="each track at the PLAY head: ${escapeMarkup(filmState?.out_flow ?? 'wbs-sprockets-play')}"></div></div>`, { outBand: '', out: `OUTPUT: the PLAY head, ${filmState?.out_flow ?? 'wbs-sprockets-play'}` }); // Seven wide (user, 2026-12-04: "one more module wide"; 2026-12-05: "make the tape heads 2 more module wide").
    // Two tabs (user, 2026-12-04: "this should be 8 wide second page … `Mag Writer`"): the machine and its transport,
    // then the M411s together on `MAG WRITER` (rack-ratio.ts: data-rack-break starts a bay on its own tab).
    this.element.dataset.rackPageNames = 'SPROCKETS|MAG WRITER';
    this.element.innerHTML = `<div class="wbs-bay ir-bay lb-bay">${film}${transport}${heads}</div><div class="wbs-bay ir-bay lb-bay lb-bay-tracks" data-rack-break="page">${tracks}</div>`;
    const row = (head: string) => new Pod22Rack8(this.element.querySelector<HTMLElement>(`[data-lb-heads="${head}"]`)!, Math.max(2, state.tracks.length));
    this.heads = [row('rec'), row('play')];
    this.headsFit = false;
  }

  /** Handles a change: a timecode field (IN, OUT) or the BIN picker. */
  private change(changeEvent: Event): void {
    const target = changeEvent.target as HTMLElement;
    if (target.matches('select[data-lb-flow]')) sprockets.set({ track: { n: +target.dataset.lbFlow!, flow: (target as HTMLSelectElement).value, ch: 0 } });
    else if (target.matches('select[data-lb-ch]')) sprockets.set({ track: { n: +target.dataset.lbCh!, ch: +(target as HTMLSelectElement).value } });
    else if (target.matches('input[data-lb-tcin]')) sprockets.set({ [target.dataset.lbTcin!]: (target as HTMLInputElement).value.trim() });
    else if (target.matches('select[data-lb-bin]')) {
      const value = (target as HTMLSelectElement).value;
      if (value === OTHER) { (target as HTMLSelectElement).value = sprockets.state.folder; askFolder(sprockets.state.folder, (folder) => sprockets.set({ folder }), true); }
      else sprockets.set({ folder: value });
    }
    else return;
    this.dragging = false;
    (target as HTMLElement).blur();
  }

  /** Handles a click: a screw menu, a menu item, a channel meter, or a key. */
  private click(clickEvent: Event): void {
    const target = clickEvent.target as HTMLElement;
    const tape = target.closest<HTMLElement>('.lb-tape[data-mtape]');
    if (tape) { clickEvent.stopPropagation(); editTape(tape, tapes, () => this.render(), 16); return; }
    const screw = target.closest<HTMLElement>('[data-lb-sel]');
    if (screw) {
      const picked = { module: screw.dataset.lbMod!, side: screw.dataset.lbSel as 'in' | 'out' };
      this.menu = this.menu?.module === picked.module && this.menu.side === picked.side ? null : picked;
      this.render();
      return;
    }
    const trackNumber = +(/^TRK(\d)$/.exec(target.closest<HTMLElement>('[data-lb]')?.dataset.lb ?? '')?.[1] ?? 0);
    const pickedFlow = target.closest<HTMLElement>('[data-lb-pick-flow]');
    if (pickedFlow && trackNumber) { sprockets.set({ track: { n: trackNumber, flow: pickedFlow.dataset.lbPickFlow, ch: 0 } }); this.render(); return; }
    const pickedInput = target.closest<HTMLElement>('[data-lb-pick-input]');
    if (pickedInput) {
      const id = pickedInput.dataset.lbPickInput!, channelCount = racks.flows.find((flow) => flow.id === id)?.channels ?? 0;
      // One flow: as many tracks as it has channels (the amps increase with them).
      sprockets.set(id ? { tracks: Math.max(1, Math.min(64, channelCount || sprockets.state.tracks.length)), input: id } : { input: '' });
      this.menu = null; this.render(); return;
    }
    const tracksKey = target.closest<HTMLElement>('[data-film-tracks]');
    if (tracksKey) { sprockets.set({ tracks: Math.max(1, Math.min(64, sprockets.state.tracks.length + +tracksKey.dataset.filmTracks!)) }); return; }
    const pickedChannel = target.closest<HTMLElement>('[data-lb-pick-ch]');
    if (pickedChannel && trackNumber) { sprockets.set({ track: { n: trackNumber, ch: +pickedChannel.dataset.lbPickCh! } }); this.menu = null; this.render(); return; }
    // A channel meter beside the top screw: record that channel (click again: the sum).
    const channelMeter = target.closest<HTMLElement>('.lb-band-in [data-lb-c]');
    if (channelMeter && trackNumber) { const channel = +channelMeter.dataset.lbC!; sprockets.set({ track: { n: trackNumber, ch: sprockets.state.tracks[trackNumber - 1]?.ch === channel ? 0 : channel } }); this.render(); return; }
    if (!target.closest('.lb-menu') && this.menu) { this.menu = null; this.render(); }
    const modelKey = target.closest<HTMLElement>('[data-lb-adm]');
    if (modelKey) { openAudioDefinitionModel(modelKey.dataset.lbAdm!); return; }
    const button = target.closest<HTMLElement>('button[data-ir-mod]');
    if (!button) return;
    const module = button.dataset.irMod!, key = button.dataset.irKey!, state = sprockets.state;
    const trackMatch = /^TRK(\d)$/.exec(module);
    if (trackMatch) {
      const track = state.tracks[+trackMatch[1] - 1]!;
      if (key === 'arm' || key === 'scratch') sprockets.set({ track: { n: track.n, [key]: !track[key] } });
    } else if (module === 'TRANSPORT') {
      if (key === 'capture') { if (state.capture) sprockets.set({ capture: false }); else askFolder(state.folder, (folder) => sprockets.set({ folder, capture: true })); }
      // The A/V record key: like ENABLE CAPTURE, it asks where the files go before the first take.
      else if (key === 'av') { if (state.av?.running) sprockets.set({ av: false }); else askFolder(state.folder, (folder) => { if (folder !== state.folder) sprockets.set({ folder }); sprockets.set({ av: true }); }); }
      else if (key === 'fps') sprockets.set({ fps: FRAME_RATES[+button.dataset.irVal!] });
      // IN / OUT: mark the timecode now. If it is marked: clear it.
      else if (key === 'in' || key === 'out') sprockets.set({ [key]: state[key] ? '' : timecodeLabel(sprockets.samplesOfDayNow(), state.fps) });
    }
    this.render();
  }

  /** Sets a knob of a track to the position `t` (0 … 1) and sends the value. */
  private turn(knob: HTMLElement, position: number): void {
    const trackNumber = +(/^TRK(\d)$/.exec(knob.dataset.irMod!)?.[1] ?? 0);
    const track = sprockets.state.tracks[trackNumber - 1];
    if (!track) return;
    const gain = Math.round(fromT(GAIN, Math.max(0, Math.min(1, position))) * 2) / 2;
    if (gain === track.gain_db) return;
    sprockets.set({ track: { n: trackNumber, gain_db: gain } });
    knob.querySelectorAll('.ir-rot').forEach((group) => group.setAttribute('transform', `rotate(${(-150 + 300 * toT(GAIN, gain)).toFixed(1)})`));
    knob.title = `GAIN ${signedDecibels(gain)} dB`;
  }


  /** Gives the knob of a track under an event, with its track. */
  private knobOf(event: Event): { knob: HTMLElement; track: Track } | null {
    const knob = (event.target as HTMLElement).closest<HTMLElement>('.ir-knob[data-ir-mod]');
    const track = knob && sprockets.state.tracks[+(/^TRK(\d)$/.exec(knob.dataset.irMod!)?.[1] ?? 0) - 1];
    return knob && track ? { knob: knob, track: track } : null;
  }

  /** Gives the PLAY head under the pointer, with its SVG (Scalable Vector Graphics) (to convert one perforation of the front view to screen pixels). */
  private playHead(event: Event): { group: SVGGElement; svg: SVGSVGElement } | null {
    const group = (event.target as Element).closest<SVGGElement>('[data-film-play]');
    const svg = group?.ownerSVGElement;
    return group && svg && sprockets.online && sprockets.state.film ? { group: group, svg } : null;
  }

  /** Sets the sprocket-to-head offset, in perforations (clamped to the film's maximum), and sends it. */
  private setOffset(perforations: number): void {
    const film = sprockets.state.film;
    if (!film) return;
    perforations = Math.max(0, Math.min(film.max_perfs, Math.round(perforations)));
    if (perforations === film.offset_perfs) return;
    film.offset_perfs = perforations;
    sprockets.set({ film: { offset_perfs: perforations } });
  }

  /** Handles a drag: a knob of a track, or the PLAY head. */
  private drag(pointerEvent: PointerEvent): void {
    const playHead = this.playHead(pointerEvent);
    if (playHead) {
      // Drag the PLAY head along the perforations: the sprocket-to-head offset (user: "so the user can move the
      // sprocket to head offset to make sync").
      const screenMatrix = playHead.svg.getScreenCTM();
      if (!screenMatrix) return;
      this.dragging = true;
      playHead.group.setPointerCapture(pointerEvent.pointerId);
      const move = (moveEvent: PointerEvent) => {
        const horizontal = (moveEvent.clientX - screenMatrix.e) / screenMatrix.a;
        const perforations = Math.round((horizontal - RECORD_HEAD_LEFT) / PERFORATION_PIXELS);
        this.setOffset(perforations);
        const play = RECORD_HEAD_LEFT + Math.min(sprockets.state.film?.offset_perfs ?? 0, 64) * PERFORATION_PIXELS;
        playHead.group.setAttribute('transform', `translate(${play} 0)`);
        // The tape viewer goes with the head; its bars are written again for the new place on the next answer.
        const viewer = playHead.svg.querySelector<SVGGElement>('[data-film-viewer]'), centre = viewerCentre(play);
        if (viewer && viewer.dataset.filmViewer !== String(centre)) {
          viewer.dataset.filmViewer = String(centre);
          viewer.setAttribute('transform', `translate(${centre} ${VIEWER_CENTRE_VERTICAL})`);
          viewer.querySelector('[data-film-viewer-film]')?.setAttribute('transform', `translate(${-centre} ${-VIEWER_CENTRE_VERTICAL})`);
          this.filmStamp = -1;
        }
      };
      const up = () => { playHead.group.removeEventListener('pointermove', move); this.dragging = false; this.render(); };
      playHead.group.addEventListener('pointermove', move);
      playHead.group.addEventListener('pointerup', up, { once: true });
      playHead.group.addEventListener('pointercancel', up, { once: true });
      return;
    }
    const knob = sprockets.online ? this.knobOf(pointerEvent) : null;
    if (!knob || pointerEvent.button > 0) return;
    // The drag law (src/modules/knob-drag.ts): up / down, 200 pixels for the sweep; a tap changes nothing.
    knobDragTravel(pointerEvent, knob.knob, GAIN, toT(GAIN, knob.track.gain_db), (position) => this.turn(knob.knob, position), (moved) => { this.dragging = false; if (moved) this.render(); });
    this.dragging = true;
  }

  /** Handles the mouse wheel: a knob of a track, or the PLAY head (one perforation a notch). */
  private wheel(wheelEvent: WheelEvent): void {
    if (this.playHead(wheelEvent) && sprockets.state.film) { wheelEvent.preventDefault(); this.setOffset(sprockets.state.film.offset_perfs + (wheelEvent.deltaY < 0 ? 1 : -1)); this.render(); return; }
    const knob = sprockets.online ? this.knobOf(wheelEvent) : null;
    if (!knob) return;
    wheelEvent.preventDefault();
    const step = wheelTravel(wheelEvent, GAIN);
    if (step) this.turn(knob.knob, toT(GAIN, knob.track.gain_db) + step);
  }

  /** Paints each frame while the tab shows: the timecode, the lamps, the bars and the countdown. */
  private paint(): void {
    const state = sprockets.state, on = sprockets.online;
    const samplesOfDay = sprockets.samplesOfDayNow();
    const timecodeScreen = this.element.querySelector<HTMLElement>('[data-lb-tc]');
    const label = timecodeLabel(samplesOfDay, state.fps);
    if (timecodeScreen && timecodeScreen.dataset.shown !== label) { timecodeScreen.dataset.shown = label; timecodeScreen.innerHTML = dotMatrix(label); }
    const cut = this.element.querySelector<HTMLElement>('[data-lb-cut]');
    if (cut) putText(cut, on ? mmss(state.chunk_s - ((samplesOfDay / 48000) % state.chunk_s)) : '--:--');
    // The cue marks in the corner of the countdown, as a projectionist sees them: the motor cue at 8 s, the changeover at 1 s.
    const left = state.chunk_s - ((samplesOfDay / 48000) % state.chunk_s);
    this.element.querySelectorAll<HTMLElement>('[data-lb-burn]').forEach((burn) => burn.classList.toggle('on', on && left <= +burn.dataset.lbBurn!));
    const free = this.element.querySelector<HTMLElement>('[data-lb-free]');
    if (free) putText(free, on && state.free_hours != null ? `${state.free_hours} h free` : '');
    const roll = state.state === 'roll';
    const lamps: Record<string, Record<string, boolean>> = { TRANSPORT: { lock: state.lock, wait: state.state === 'wait', roll, av: !!state.av?.running, alarm: !!state.av?.alarm } };
    for (const track of state.tracks) lamps[`TRK${track.n}`] = { arm: track.arm, scratch: track.scratch, rec: roll && track.arm };
    this.element.querySelectorAll<HTMLElement>('[data-lb]').forEach((module) => {
      const lit = lamps[module.dataset.lb!] ?? {};
      module.querySelectorAll<HTMLElement>('[data-ir-lamp]').forEach((lamp) => lamp.classList.toggle('lit', on && !!lit[lamp.dataset.irLamp!]));
    });
    // The square VU of each M411: the RMS (Root Mean Square) of the track, 0 VU = −18 decibels full scale (the needle has its own ballistics, square-vu.ts).
    for (const track of state.tracks) {
      const needle = this.element.querySelector(`[data-lb-vu="${track.n}"] .ir-vusq-needle`);
      if (needle) moveDial(needle, on && typeof track.rms === 'number' && track.rms > -100 ? track.rms + 18 : -60);
    }
    const inputLevels = state.film?.in ?? [], outputLevels = state.film?.out ?? [];
    this.heads?.[0].render(on ? { peak: inputLevels, rms: inputLevels } : null);
    this.heads?.[1].render(on ? { peak: outputLevels, rms: outputLevels } : null);
    // The bars are drawn on their first frame: stretched one time to fill their row.
    if (this.heads && !this.headsFit) {
      const rows = this.element.querySelectorAll('.lb-heads-row svg');
      rows.forEach((row) => row.setAttribute('preserveAspectRatio', 'none'));
      this.headsFit = rows.length > 0;
    }
    // The film: on each answer from the Tap, or one time when it is drawn again (its motion is CSS (Cascading Style Sheets) loops).
    const filmElement = this.element.querySelector<HTMLElement>('.film-face');
    if (filmElement && (sprockets.stamp !== this.filmStamp || filmElement !== this.filmDrawn)) {
      this.filmStamp = sprockets.stamp;
      this.filmDrawn = filmElement;
      this.trace.paint(filmElement, sprockets.perforationsNow(), on);
    }
    // The tiny meters: −60 … 0 dBFS.
    const heightOf = (decibels: number | undefined) => `${Math.max(0, Math.min(100, (((on ? decibels : -120) ?? -120) + 60) / 60 * 100)).toFixed(0)}%`;
    this.element.querySelectorAll<HTMLElement>('[data-lb-band]').forEach((band) => {
      const bandKey = band.dataset.lbBand!, trackNumber = +(bandKey.match(/\d+$/)?.[0] ?? 0);
      const levels = bandKey.startsWith('in') ? state.tracks[trackNumber - 1]?.inputs ?? [] : bandKey === 'out' ? state.tracks.map((track) => track.dbfs) : [state.tracks[trackNumber - 1]?.dbfs ?? -120];
      band.querySelectorAll<HTMLElement>('b').forEach((bar, channel) => putVariable(bar, '--h', heightOf(levels[channel])));
    });
  }

  /** Gives the Audio Tap call of a SPROCKETS control, for the card that a resting pointer opens (src/app/api-hover.ts). */
  private apiOf(hovered: Element): ApiTarget | null {
    if (!this.element.contains(hovered)) return null;
    const target = hovered as HTMLElement, state = sprockets.state;
    const module = target.closest('.ir-slot')?.querySelector('[data-lb]')?.getAttribute('aria-label') ?? 'SPROCKETS';
    const does = 'Ward-Beck SPROCKETS: an M411 a track, record and play heads, captured to Broadcast WAVE, timecoded by the time of day (NTP), a file every 10 minutes with 1 second over';
    const post = (control: string, value: string, range: string, body: Record<string, unknown>, read: string): ApiTarget =>
      ({ module, does, control, value, range, method: 'POST', path: '/api/sprockets', body, read: `/api/sprockets → ${read}` });
    if (target.matches('select[data-lb-flow]')) { const trackNumber = +target.dataset.lbFlow!; return post('input', state.tracks[trackNumber - 1]?.label || 'nothing', 'any MXL flow: GET /api/racks/flows', { track: { n: trackNumber, flow: (target as HTMLSelectElement).value || '<flow id>' } }, `tracks[${trackNumber - 1}].flow`); }
    if (target.matches('select[data-lb-ch]')) { const trackNumber = +target.dataset.lbCh!; return post('channel', String(state.tracks[trackNumber - 1]?.ch ?? 0), '0 (mono sum) | 1 …', { track: { n: trackNumber, ch: state.tracks[trackNumber - 1]?.ch ?? 0 } }, `tracks[${trackNumber - 1}].ch`); }
    if (target.matches('input[data-lb-tcin]')) { const side = target.dataset.lbTcin!; return post(side.toUpperCase(), (state as any)[side] || 'none', 'HH:MM:SS:FF | ""', { [side]: (state as any)[side] || 'HH:MM:SS:FF' }, side); }
    if (target.matches('select[data-lb-bin]')) return post('BIN', state.folder, 'a path ("" = the default): a folder per day in it; the choices in folders', { folder: state.folder }, 'folder');
    const moduleId = target.dataset.irMod, key = target.dataset.irKey;
    if (!moduleId || !key) return null;
    const trackMatch = /^TRK(\d)$/.exec(moduleId);
    if (trackMatch) {
      const trackNumber = +trackMatch[1], track = state.tracks[trackNumber - 1]!;
      if (key === 'gain_db') return post('GAIN', `${signedDecibels(track.gain_db)} dB`, '−20 … +20 dB', { track: { n: trackNumber, gain_db: track.gain_db } }, `tracks[${trackNumber - 1}].gain_db`);
      if (key === 'arm' || key === 'scratch') return post(key.toUpperCase(), String(track[key]), 'true | false', { track: { n: trackNumber, [key]: !track[key] } }, `tracks[${trackNumber - 1}].${key}`);
    }
    if (moduleId === 'TRANSPORT') {
      if (key === 'capture') return post('ENABLE CAPTURE', String(state.capture), 'true | false', { capture: !state.capture }, 'capture, state');
      if (key === 'av') return post('A/V REC', String(!!state.av?.running), 'true | false', { av: !state.av?.running }, 'av');
      if (key === 'fps') return post('frame rate', state.fps, FRAME_RATES.join(' | '), { fps: FRAME_RATES[+(target.dataset.irVal ?? 0)] }, 'fps');
      if (key === 'in' || key === 'out') return post(key.toUpperCase(), state[key] || 'none', 'HH:MM:SS:FF | ""', { [key]: state[key] ? '' : 'HH:MM:SS:FF' }, key);
    }
    return null;
  }
}
