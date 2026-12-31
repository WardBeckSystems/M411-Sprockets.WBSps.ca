# Test: SPROCKETS

## Automated test

From a clone of this repository alone: `node test/run.mjs` (it fetches the shell that
[module-interface.json](module-interface.json) names and writes `test/results/`; the guide is "Test a module" in the XTM's
[docs/SDK.md](https://github.com/WardBeckSystems/XTM.WBSps.ca/blob/main/docs/SDK.md#test-a-module)).

Run this command in the XTM ([XTM.WBSps.ca](https://github.com/WardBeckSystems/XTM.WBSps.ca)):

```sh
node tools/module-test.mjs Sprockets.WBSps.ca
```

The command uses [test/module-test.json](test/module-test.json). It checks these items:

| Check | What it checks |
|---|---|
| Links | Each link in the Markdown and HTML of this repo resolves. The files are tracked by git. The `#anchors` are on their headings. |
| `cargo test -p wbs-sprockets` | The devices (eight M411s, the recorder and the film). The folder choices and the recent folders. Timecode labels and parsing at each rate (drop frame too). The date and the Broadcast WAVE header (bext TimeReference). The SCRATCH filter against the data sheet. The shapes of the EQ trims. The POST changes (tracks, IN, rate, film offset, stock, no feedback). Each parameter reads a value. The default flows of follow mix and the sidecar file. The A/V REC key with its two threads, over stand-in `/api/x-record` and `/api/x-iso` routes of the plugin registry. A replay disk with under ten minutes left is an alarm while its cameras are in the take (told once; ten minutes, an unknown reading and a take without replay cameras are not). The identity of a recording: found after a rename and a move, the checksum after a header edit and a changed sample, copies, an older file, a file cut short. A finished take refuses writing and can be moved and deleted; a disk that ignores or refuses the permission is told; an export and a repair leave the bytes of the source unchanged; a name that is taken is kept. The capture context: a file alone says who, on what microphone, when and at what gain; what is not known is left out; a change during the take; a take that is cut short; a name only with the agreement, and not saved. |
| The XTM, headless, on RECORDING → SPROCKETS | At least 2 modules, M411 shown, no part outside a module, no script error. |
| RECORD STRIPS and the recordings of a day (part of `cargo test -p wbs-sprockets`) | A mono strip takes one track and a stereo strip two; the strips past 64 tracks are named; the sidecar names the strip and the side. Two files that overlap by one second read as one unbroken ramp; another capture and other tracks are another recording; a file with no sidecar; an open file, another format and a bad day are refused with the reason |
| `test/picked-microphones.test.mjs` | The microphones picked on the FADERS strips go to the recorder with the flow of their input: input 1 and input 2 of a strip, one flow with two different microphones (none is sent), a pick that is gone |
| `GET /api/sprockets` (only when the Tap answers on :8467) | The keys `tracks`, `state`, `fps`, `tc`, `folder` |

Exit 0: each part passed or was skipped. A failure gives the reason under the summary table. The screenshot is in
the scratch folder. Add `--external` to check the outside links too.

## Test by hand

Start the Audio Tap (`http://localhost:8467`) and open the XTM.

1. Open RECORDING → SPROCKETS. Make sure that the film moves around the transport with a timecode pilot, with or
   without the Tap.
2. Make sure that the TRANSPORT shows the time of day as timecode and that LOCK is lit while NTP is synchronized.
   Push the rate keys 24 / 25 / 29.97 / 30 / 100.
3. Push TRACKS + / −. Make sure that the stock changes (16 mm for one, 35 mm up to six, 70 mm up to 24).
4. Drag the PLAY head along the perforations. Make sure that OFFSET changes. Double-click: 0.
5. On MAG WRITER, push ARM on a track (its screen shows ARMED) and set GAIN. Push ENABLE CAPTURE (the first time,
   RECORD TO asks for a folder). Make sure that the screen shows the file and that the film has a splice at the RECORD
   head.
6. Make sure that a file is cut on each 10-minute mark and overlaps the next by one second. See the newest files on
   the TRANSPORT.

Last test by hand: no record in this repository.

## Links

[.github/workflows/links.yml](.github/workflows/links.yml) checks each Markdown link on each push, each pull request
and each week (two at a time; a 429 counts as a pass).

## Test this repository alone

A clone of this repository is enough: the shared crates come from git. On Linux, first install `libasound2-dev libudev-dev pkg-config`.

```sh
cargo test --locked --manifest-path rust/Cargo.toml
```
