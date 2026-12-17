# SPROCKETS: the recorder and player

Sprockets.WBSps.ca holds SPROCKETS, the recorder and player of the Ward-Beck XTM.

- It is a sprocketed magnetic-film machine (full-coat, sepmag) with an M411 transcription amplifier for each track,
  a RECORD head and a PLAY head.
- It captures to Broadcast WAVE files that are locked to timecode and cut each ten minutes.
- It has two tabs: SPROCKETS (FILM, TRANSPORT and HEADS), then MAG WRITER (the M411 tracks).
- Each face shows the model number M411. The name at its foot tells them apart.

Purpose on a job: record up to 64 tracks by the clock, and read them back a set number of film frames later.

## Controls

| Module | What it does |
|---|---|
| **FILM** (seven wide; Recorder · Player) | The transport: supply reel, tension arm, hold-back sprocket, damping roller, the drum with ERASE / RECORD / PLAY, damping roller, drive sprocket, take-up reel. The film goes from the supply pack, around each wheel on clean tangents, and onto the take-up pack. The heads show from the front over the oxide: one lane for each track. The level goes onto the film at the RECORD head and moves left to right to the PLAY head. Drag the PLAY head along the perforations (mouse wheel: one perf; double-click: 0) to set the sprocket-to-head offset. The stock always moves (with or without the Tap, with or without a recording), with a timecode pilot along it. A take that starts or stops cuts the stock (a splice at the RECORD head). Before each cut, the motor cue (8 s) and the changeover cue (1 s) are burnt on four frames at the RECORD head. Screens: OFFSET (frames + perfs), MS, FOOTAGE (feet + frames). TRACKS − / +. The stock follows the tracks: 16 mm for one (7.2 in/s), 35 mm up to six (18 in/s, four perfs a frame), 70 mm up to 24 (22.5 in/s, five perfs, interleaved odd / even head stacks), WIDE above that. Top screw: one input flow, channel n to track n. Bottom screw: the flow of the PLAY head, `wbs-sprockets-play`. |
| **TRANSPORT** (two wide) | The time of day as timecode (UTC, from the clock of this machine, kept by NTP; LOCK is lit while NTP is synchronized). The rate keys 24 / 25 / 29.97 / 30 / 100. IN and OUT (a capture waits for IN and stops at OUT). The BIN: the folder that the files go to. ENABLE CAPTURE (the first time, RECORD TO asks where the files go). The next cut with its two cue lamps, the free hours, the newest files. |
| **HEADS** | The meters of the RECORD head and the PLAY head, one row each. |
| **M411** ×N (1969\|2, transcription preamplifier; on MAG WRITER) | A track. A red screen with the file that it goes into (HH-MM-SS) or ARMED. REC, ARM, GAIN, SCRATCH (the selectable filter of the data sheet, −6 dB at 6 kHz, −20 dB at 10 kHz), a square VU with masking tape. Top screw: its input (the router's outputs first, with their router names, then each other flow; one channel or the sum, with the level of each channel beside the screw). |

Capture: each armed track goes into one 24-bit 48 kHz Broadcast WAVE. The timecode in the file is always TC UTC 100
(bext TimeReference = samples since UTC midnight; iXML track names and timecode rate). The path is
`<folder>/YYYY-MM-DD/YYYY-MM-DD HH-MM-SS.wav`, from the local clock of the machine. A file is cut on each 10-minute
mark of the day and continues one second past it: consecutive files overlap by exactly 48 000 samples. To arm or
disarm a track during a capture also cuts a file.

The [Ward-Beck Audio Tap](https://github.com/WardBeckSystems/Ward-Beck-Audio-Tap) does the work (`rust/`, `GET` /
`POST /api/sprockets`). Rest the pointer on a control to see its API call. The bucket polls and draws only while it is
on screen.

## API

```
GET  /api/sprockets   {tracks: [{n, flow, label, ch, gain_db, lo_db, hi_db, gap_db, scratch, arm, dbfs, rms, inputs}],
                       capture, state: off|wait|roll, in, out, fps, fps_choices, tc, sod, next_cut_s, chunk_s, overlap_s,
                       lock, ntp_offset, folder, folders, free_bytes, free_hours, files, flow, film, error}
POST /api/sprockets   {track: {n, flow?, ch?: 0 (mono sum) | 1…, gain_db?: -20…20, lo_db?, hi_db?: -6…6, gap_db?: 0…5.5, scratch?, arm?}}
                      {tracks: 1…64} · {input: flow} · {film: {offset_perfs}} · {capture: bool}
                      {in: "HH:MM:SS:FF" | ""} · {out: …} · {fps: "24"|"25"|"29.97"|"30"|"100"} · {folder: path | ""}
```

- The Tap keeps the settings in `sprockets.json` beside its log. A restart never switches capture on.
- The parameters `sprockets/…` (CAPTURE, FPS, IN, OUT and the first eight M411 tracks) go to IS-07, IS-12, the API
  card and LOGIC.

## Files

| File | Job |
|---|---|
| `rust/src/lib.rs` | The state, the status, the devices, the POST changes and the start |
| `rust/src/timecode.rs` | Timecode labels and parsing, the UTC clock from MXL, the zone offset and the date |
| `rust/src/dsp.rs` | The SCRATCH filter and the EQ trims |
| `rust/src/bwf.rs` | The Broadcast WAVE header and the writer thread |
| `rust/src/engine.rs` | The audio thread: tracks, film, capture and cuts |
| `rust/src/folders.rs` | Where the bin goes: default, recent and drive folders |
| `rust/src/store.rs` | The settings in `sprockets.json` |
| `rust/src/plugin.rs` | The plugin for the Tap host: the route, the devices, the signal path and the parameters |
| `rust/build.rs` | Writes the plugin's endpoint catalogue |
| `web/index.ts` | The rack (SprocketsView), the public entry of the face |
| `web/sprockets.ts` | The client: polls `/api/sprockets` and sends the changes |
| `web/FILM.ts` | The FILM machine: the transport, the front view and the screens |
| `web/film-trace.ts` | The trace on the film: the flux, the splices and the cue burns |
| `web/TRANSPORT.ts` | The TRANSPORT and RECORD TO |
| `web/M411.ts` | One M411 track |
| `web/kit.ts` | The helpers that the modules share |
| `web/sprockets.css` | The face's styles |
| `test/module-test.json` | The checks for `tools/module-test.mjs` (see [TEST.md](TEST.md)) |

The face is mounted in [XTM.WBSps.ca](https://github.com/WardBeckSystems/XTM.WBSps.ca) as `Sprockets.WBSps.ca/`. It
imports shared parts only through the XTM shell: the router's outputs from `src/modules/router-flows.ts` and the
micro POD-22 rows from `src/meters/pod22.ts`. The crate `wbs-sprockets` is mounted in the Tap as
`modules/Sprockets.WBSps.ca/` and is built in its workspace (it plugs into the Tap's `plugin/` contract).

## Licence

Licensed under the Apache License 2.0 (see LICENSE and NOTICE). © 2016 Tony Kuzub, contributor and maintainer.
