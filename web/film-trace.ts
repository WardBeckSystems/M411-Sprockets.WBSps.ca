/*! Copyright (c) 2016 Tony Kuzub, contributor and maintainer (i@like.audio). Licensed under the Apache License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0). Ward-Beck Systems is a trademark (Ward-Beck.com - Ward-Beck.ca). */
/**
 * The trace on the FILM, kept from frame to frame: the flux put on at the RECORD head, the splices and the cue burns.
 *
 * Why a separate file: the trace has its own state from frame to frame, apart from the drawing of the machine in
 * FILM.ts. index.ts uses it.
 */

import { sprockets } from './sprockets';
import { paintFilm, shownScale, laneOf, spliceSvg, burnSvg, PERF_PX, RECORD_X, LENS_R } from './FILM';

/**
 * Gives the bars a px of film for a level (0 … 1) under the tape viewer: none in silence, one each 10 px when weak, one
 * each 1.8 px at full level. Why: the user's "closely and far spaced lines" (2026-12-13).
 */
const barsPerPx = (a: number) => (a < 0.05 ? 0 : 1 / (1.8 + 8.2 * Math.pow(1 - a, 1.5)));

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
   * the motor cue 8 s before and the changeover cue 1 s before, each four frames burnt in the top right corner. The
   * value is the perforation at the RECORD head where each started.
   */
  private burns: number[] = [];
  spHtml: string | null = null;
  private lastLeft: number | null = null;
  /**
   * Paints on each answer: the levels put on the film at the RECORD head, moved right to the PLAY head (the user's
   * "Sprocketed Magnetic Film" drawing: blank film left of the RECORD head, the flux right of it).
   */
  paint(el: HTMLElement, perfs: number, on: boolean): void {
    const f = sprockets.s.film;
    paintFilm(el, f, perfs, on);
    if (!f) return;
    // The film as shown (SHOWN_PERFS_S): k px for each real perforation, so the tracks move at the speed of the wheels.
    const k = PERF_PX * shownScale(f);
    const n = f.tracks, span = (900 - RECORD_X) / k + 2;
    // Perforations a second. The trace is drawn half a second past the head, for the gaps between answers.
    const speed = Math.max(1, f.film_fps * f.perfs_per_frame), lead = speed * 0.5;
    // A film that ran back (a new Tap, a restart: two seconds or more) starts clean. A smaller step back is the jitter
    // of the answers, not a run back: the trace stays (user, 2026-12-13: "sometimes it draws sometimes it erases").
    const last = this.flux[0]?.[this.flux[0].length - 1]?.[0];
    if (this.flux.length !== n || (last != null && perfs < last - 2 * speed)) { this.flux = Array.from({ length: n }, () => []); this.splices = []; }
    // RECORD pushed: the stock is cut at the RECORD head, and the take to disk starts there. Released: cut again.
    const roll = on && sprockets.s.state === 'roll';
    if (this.rolled !== null && roll !== this.rolled) this.splices.push([perfs, roll]);
    this.rolled = roll;
    this.splices = this.splices.filter(([p]) => perfs - p <= span);
    // The countdown to the next cut goes past 8 s and 1 s: a cue is burnt at the RECORD head.
    const st = sprockets.s, left = st.chunk_s - ((sprockets.sodNow() / 48000) % st.chunk_s);
    if (on && this.lastLeft !== null) for (const t of [8, 1]) if (this.lastLeft > t && left <= t) this.burns.push(perfs);
    this.lastLeft = left;
    this.burns = this.burns.filter((p) => perfs - p <= span + 4 * f.perfs_per_frame);
    el.classList.toggle('rolling', roll);
    const sp = el.querySelector('[data-film-splices]');
    const by = laneOf(n, 0).y + 7;
    // (Written only when there is something new. No splice and no burn on the film: nothing is written.)
    const spHtml = this.splices.map(([p, start]) => spliceSvg(RECORD_X + (perfs - p) * k, start)).join('')
      // Four frames each, a burn in the corner of each frame (the last perforation of the frame), as far as the film has run.
      + this.burns.flatMap((p) => [0, 1, 2, 3].map((k) => p + (k + 1) * f.perfs_per_frame - 1).filter((q) => q <= perfs)
        .map((q) => burnSvg(RECORD_X + (perfs - q) * k, by))).join('');
    if (sp && spHtml !== this.spHtml) { this.spHtml = spHtml; sp.innerHTML = spHtml; }
    el.querySelectorAll<SVGPathElement>('[data-film-trace]').forEach((p) => {
      const i = +p.dataset.filmTrace!, run = this.flux[i]!;
      const db = on ? f.in[i] ?? -120 : -120;
      const a = Math.max(0, Math.min(1, (db + 60) / 60));
      const prev = run[run.length - 1];
      if (!prev || perfs - prev[0] > 0.25) run.push([perfs, a, prev ? prev[2] + barsPerPx(a) * (perfs - prev[0]) * k : 0]);
      while (run.length && perfs - run[0]![0] > span) run.shift();
      const { y, h } = laneOf(n, i), mid = y + h / 2, amp = (h / 2) * 0.85;
      // The flux: an envelope around the centre line of the lane. Now is at the RECORD head; older is further right.
      let up = '', down = '';
      // The newest level goes ahead of the head (clipped there) until the next answer draws it.
      const ahead = run.length ? [[perfs + lead, run[run.length - 1]![1], 0] as [number, number, number]] : [];
      const all = run.concat(ahead);
      for (let j = all.length - 1; j >= 0; j--) {
        const [pp, v] = all[j]!, x = (RECORD_X + (perfs - pp) * k).toFixed(1);
        up += `${up ? 'L' : 'M'}${x} ${(mid - v * amp).toFixed(1)}`;
        down = `L${x} ${(mid + v * amp).toFixed(1)}` + down;
      }
      p.setAttribute('d', up ? `${up}${down}Z` : '');
    });
    // The tape viewer: under its lens, each lane a row of bars across the lane where the phase passes a whole number.
    const viewer = el.querySelector<SVGGElement>('[data-film-viewer]');
    if (viewer) {
      // What the lens shows now and in the second the film slides on before the next answer, in px of the front view.
      const cx = +viewer.dataset.filmViewer!, x0 = cx - LENS_R - speed * k - 2, x1 = cx + LENS_R + 2;
      const p0 = perfs - (x1 - RECORD_X) / k, p1 = perfs - (x0 - RECORD_X) / k;
      viewer.querySelectorAll<SVGPathElement>('[data-film-mag]').forEach((path) => {
        const i = +path.dataset.filmMag!, run = this.flux[i] ?? [];
        const { y, h } = laneOf(n, i), y0 = (y + h * 0.12).toFixed(1), bh = (h * 0.76).toFixed(1);
        let d = '';
        for (let j = 1; j < run.length; j++) {
          const [pa, , fa] = run[j - 1]!, [pb, , fb] = run[j]!;
          if (pb < p0 || pa > p1 || fb <= fa) continue;
          for (let b = Math.floor(fa) + 1; b <= fb; b++) {
            const pp = pa + ((b - fa) / (fb - fa)) * (pb - pa);
            if (pp >= p0 && pp <= p1) d += `M${(RECORD_X + (perfs - pp) * k).toFixed(1)} ${y0}v${bh}`;
          }
        }
        if (path.getAttribute('d') !== d) path.setAttribute('d', d); // Written only when the flux there changed.
      });
    }
    // Slide on at the speed of the film until the next answer (the compositor does it, no frame loop).
    const px = speed * k;
    el.querySelectorAll<SVGGElement>('[data-film-scroll]').forEach((g) => {
      this.slides.get(g)?.cancel();
      this.slides.set(g, g.animate([{ transform: 'translateX(0px)' }, { transform: `translateX(${px.toFixed(1)}px)` }], { duration: 1000, easing: 'linear', fill: 'forwards' }));
    });
  }
  /** The slide that runs on each scrolled group. */
  private slides = new WeakMap<SVGGElement, Animation>();
}
