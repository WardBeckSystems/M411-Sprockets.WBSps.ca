/*! Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca). */
/**
 * The trace on the FILM, kept from frame to frame: the flux put on at the RECORD head, the splices and the cue burns.
 *
 * Why a separate file: the trace has its own state from frame to frame, apart from the drawing of the machine in
 * FILM.ts. index.ts uses it.
 */

import { sprockets } from './sprockets';
import { paintFilm, shownScale, laneOf, spliceSvg, burnSvg, PERFORATION_PIXELS, RECORD_HEAD_LEFT, STRIP_RIGHT, LENS_RADIUS } from './FILM';

/**
 * Gives the bars a pixel of film for a level (0 … 1) under the tape viewer: none in silence, one each 10 pixels when weak, one
 * each 1.8 pixels at full level. Why: the user's "closely and far spaced lines" (2026-12-13).
 */
const barsPerPixel = (level: number) => (level < 0.05 ? 0 : 1 / (1.8 + 8.2 * Math.pow(1 - level, 1.5)));

/** The trace of the FILM. Why: index.ts keeps one for the rack and paints it on each answer of the Tap. */
export class FilmTrace {
  /**
   * What the RECORD head put on the film: for each lane, (perforation, level, phase) as the film moved past it. The
   * phase counts the viewer's bars from the start of the run, so a bar keeps its place on the film from answer to answer.
   */
  private flux: Array<Array<[number, number, number]>> = [];
  /**
   * Where the stock was cut (user, 2026-12-04: "WHEN record is hit the stock gets chopped and the recording to disk
   * begins"): the perforation at the RECORD head, and if the take started (or stopped) there.
   */
  private splices: Array<[number, boolean]> = [];
  private rolled: boolean | null = null;
  /**
   * The cue marks before each cut (user, 2026-12-04: "cigarette burns in the count down"), as at the end of a reel:
   * the motor cue 8 seconds before and the changeover cue 1 second before, each four frames burnt in the top right corner. The
   * value is the perforation at the RECORD head where each started.
   */
  private burns: number[] = [];
  splicesHtml: string | null = null;
  private lastLeft: number | null = null;
  /**
   * Paints on each answer: the levels put on the film at the RECORD head, moved right to the PLAY head (the user's
   * "Sprocketed Magnetic Film" drawing: blank film left of the RECORD head, the flux right of it).
   */
  paint(element: HTMLElement, perforations: number, on: boolean): void {
    const film = sprockets.state.film;
    paintFilm(element, film, perforations, on);
    if (!film) return;
    // The film as shown (SHOWN_PERFORATIONS_A_SECOND): `pixelsPerPerforation` pixels for each real perforation, so the tracks move at the speed of the wheels.
    const pixelsPerPerforation = PERFORATION_PIXELS * shownScale(film);
    const trackCount = film.tracks, span = (STRIP_RIGHT - RECORD_HEAD_LEFT) / pixelsPerPerforation + 2;
    // Perforations a second. The trace is drawn half a second past the head, for the gaps between answers.
    const speed = Math.max(1, film.film_fps * film.perfs_per_frame), lead = speed * 0.5;
    // A film that ran back (a new Tap, a restart: two seconds or more) starts clean. A smaller step back is the jitter
    // of the answers, not a run back: the trace stays (user, 2026-12-13: "sometimes it draws sometimes it erases").
    const last = this.flux[0]?.[this.flux[0].length - 1]?.[0];
    if (this.flux.length !== trackCount || (last != null && perforations < last - 2 * speed)) { this.flux = Array.from({ length: trackCount }, () => []); this.splices = []; }
    // RECORD pushed: the stock is cut at the RECORD head, and the take to disk starts there. Released: cut again.
    const roll = on && sprockets.state.state === 'roll';
    if (this.rolled !== null && roll !== this.rolled) this.splices.push([perforations, roll]);
    this.rolled = roll;
    this.splices = this.splices.filter(([perforation]) => perforations - perforation <= span);
    // The countdown to the next cut goes past 8 seconds and 1 second: a cue is burnt at the RECORD head.
    const state = sprockets.state, left = state.chunk_s - ((sprockets.samplesOfDayNow() / 48000) % state.chunk_s);
    if (on && this.lastLeft !== null) for (const cueSeconds of [8, 1]) if (this.lastLeft > cueSeconds && left <= cueSeconds) this.burns.push(perforations);
    this.lastLeft = left;
    this.burns = this.burns.filter((perforation) => perforations - perforation <= span + 4 * film.perfs_per_frame);
    element.classList.toggle('rolling', roll);
    const splicesGroup = element.querySelector('[data-film-splices]');
    const burnHeight = laneOf(trackCount, 0).top + 7;
    // (Written only when there is something new. No splice and no burn on the film: nothing is written.)
    const html = this.splices.map(([perforation, start]) => spliceSvg(RECORD_HEAD_LEFT + (perforations - perforation) * pixelsPerPerforation, start)).join('')
      // Four frames each, a burn in the corner of each frame (the last perforation of the frame), as far as the film has run.
      + this.burns.flatMap((perforation) => [0, 1, 2, 3].map((frameIndex) => perforation + (frameIndex + 1) * film.perfs_per_frame - 1).filter((burnPerforation) => burnPerforation <= perforations)
        .map((burnPerforation) => burnSvg(RECORD_HEAD_LEFT + (perforations - burnPerforation) * pixelsPerPerforation, burnHeight))).join('');
    if (splicesGroup && html !== this.splicesHtml) { this.splicesHtml = html; splicesGroup.innerHTML = html; }
    element.querySelectorAll<SVGPathElement>('[data-film-trace]').forEach((tracePath) => {
      const lane = +tracePath.dataset.filmTrace!, run = this.flux[lane]!;
      const decibels = on ? film.in[lane] ?? -120 : -120;
      const level = Math.max(0, Math.min(1, (decibels + 60) / 60));
      const previous = run[run.length - 1];
      if (!previous || perforations - previous[0] > 0.25) run.push([perforations, level, previous ? previous[2] + barsPerPixel(level) * (perforations - previous[0]) * pixelsPerPerforation : 0]);
      while (run.length && perforations - run[0]![0] > span) run.shift();
      const { top: top, height: height } = laneOf(trackCount, lane), mid = top + height / 2, amplitude = (height / 2) * 0.85;
      // The flux: an envelope around the centre line of the lane. Now is at the RECORD head; older is further right.
      let up = '', down = '';
      // The newest level goes ahead of the head (clipped there) until the next answer draws it.
      const ahead = run.length ? [[perforations + lead, run[run.length - 1]![1], 0] as [number, number, number]] : [];
      const all = run.concat(ahead);
      for (let pointIndex = all.length - 1; pointIndex >= 0; pointIndex--) {
        const [pointPerforation, pointLevel] = all[pointIndex]!, horizontal = (RECORD_HEAD_LEFT + (perforations - pointPerforation) * pixelsPerPerforation).toFixed(1);
        up += `${up ? 'L' : 'M'}${horizontal} ${(mid - pointLevel * amplitude).toFixed(1)}`;
        down = `L${horizontal} ${(mid + pointLevel * amplitude).toFixed(1)}` + down;
      }
      tracePath.setAttribute('d', up ? `${up}${down}Z` : '');
    });
    // The tape viewer: under its lens, each lane a row of bars across the lane where the phase passes a whole number.
    const viewer = element.querySelector<SVGGElement>('[data-film-viewer]');
    if (viewer) {
      // What the lens shows now and in the second the film slides on before the next answer, in pixels of the front view.
      const lensCentre = +viewer.dataset.filmViewer!, leftEdge = lensCentre - LENS_RADIUS - speed * pixelsPerPerforation - 2, rightEdge = lensCentre + LENS_RADIUS + 2;
      const firstPerforation = perforations - (rightEdge - RECORD_HEAD_LEFT) / pixelsPerPerforation, lastPerforation = perforations - (leftEdge - RECORD_HEAD_LEFT) / pixelsPerPerforation;
      viewer.querySelectorAll<SVGPathElement>('[data-film-mag]').forEach((path) => {
        const lane = +path.dataset.filmMag!, run = this.flux[lane] ?? [];
        const { top: top, height: height } = laneOf(trackCount, lane), barTop = (top + height * 0.12).toFixed(1), barHeight = (height * 0.76).toFixed(1);
        let pathData = '';
        for (let pointIndex = 1; pointIndex < run.length; pointIndex++) {
          const [perforationBefore, , phaseBefore] = run[pointIndex - 1]!, [perforationAfter, , phaseAfter] = run[pointIndex]!;
          if (perforationAfter < firstPerforation || perforationBefore > lastPerforation || phaseAfter <= phaseBefore) continue;
          for (let bar = Math.floor(phaseBefore) + 1; bar <= phaseAfter; bar++) {
            const barPerforation = perforationBefore + ((bar - phaseBefore) / (phaseAfter - phaseBefore)) * (perforationAfter - perforationBefore);
            if (barPerforation >= firstPerforation && barPerforation <= lastPerforation) pathData += `M${(RECORD_HEAD_LEFT + (perforations - barPerforation) * pixelsPerPerforation).toFixed(1)} ${barTop}v${barHeight}`;
          }
        }
        if (path.getAttribute('d') !== pathData) path.setAttribute('d', pathData); // Written only when the flux there changed.
      });
    }
    // Slide on at the speed of the film until the next answer (the compositor does it, no frame loop).
    const slidePixels = speed * pixelsPerPerforation;
    element.querySelectorAll<SVGGElement>('[data-film-scroll]').forEach((group) => {
      this.slides.get(group)?.cancel();
      this.slides.set(group, group.animate([{ transform: 'translateX(0px)' }, { transform: `translateX(${slidePixels.toFixed(1)}px)` }], { duration: 1000, easing: 'linear', fill: 'forwards' }));
    });
  }
  /** The slide that runs on each scrolled group. */
  private slides = new WeakMap<SVGGElement, Animation>();
}
