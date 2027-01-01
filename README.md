# SPROCKETS: the recorder and player

<!-- made:blocks -->
## Block diagrams

Solid lines: audio or data. Dotted lines: side chain or control. What each block does: [BLOCKS.md](BLOCKS.md).

### M411 Transcription Preamplifier

```mermaid
flowchart LR
    M411__input(["TRACK INPUT"])
    M411__channel(("CHANNEL PICK"))
    M411__meter_in>"INPUT PEAKS"]
    M411__gain[/"GAIN"\]
    M411__low["LOW SHELF"]
    M411__high["HIGH SHELF"]
    M411__gap["GAP PEAK"]
    M411__lowpass["SCRATCH FILTER"]
    M411__scratch{{"SCRATCH SWITCH"}}
    M411__meter>"TRACK METER"]
    M411__head(["RECORD HEAD"])
    M411__input --> M411__channel
    M411__channel --> M411__gain
    M411__gain --> M411__low
    M411__low --> M411__high
    M411__high --> M411__gap
    M411__gap --> M411__scratch
    M411__gap --> M411__lowpass
    M411__lowpass --> M411__scratch
    M411__input --> M411__meter_in
    M411__scratch --> M411__meter
    M411__scratch --> M411__head
```

### M411 FILM SPROCKETS Film and Heads

```mermaid
flowchart LR
    M411_FILM__tracks(["TRACK SIGNALS"])
    M411_FILM__record>"RECORD HEAD"]
    M411_FILM__film["FILM LOOP"]
    M411_FILM__play>"PLAY HEAD"]
    M411_FILM__flow(["PLAY FLOW"])
    M411__scratch --> M411_FILM__tracks
    M411_FILM__tracks --> M411_FILM__film
    M411_FILM__film --> M411_FILM__play
    M411_FILM__play --> M411_FILM__flow
    M411_FILM__tracks --> M411_FILM__record
    M411__scratch["M411 · SCRATCH SWITCH"]:::outside
    classDef outside stroke-dasharray: 4 4
```

### M411 TRANSPORT SPROCKETS Transport

```mermaid
flowchart LR
    M411_TRANSPORT__clock(["HOUSE CLOCK"])
    M411_TRANSPORT__gate[["IN OUT GATE"]]
    M411_TRANSPORT__arm{{"TRACK ARM"}}
    M411_TRANSPORT__cut["FILE CUTTER"]
    M411_TRANSPORT__pcm["24 BIT PACK"]
    M411_TRANSPORT__files(["WAVE FILES"])
    M411_TRANSPORT__video[["A/V RECORD"]]
    M411_TRANSPORT__clock -.-> M411_TRANSPORT__gate
    M411_TRANSPORT__gate -.-> M411_TRANSPORT__cut
    M411_TRANSPORT__video -.-> M411_TRANSPORT__gate
    M411__scratch --> M411_TRANSPORT__arm
    M411_TRANSPORT__arm --> M411_TRANSPORT__cut
    M411_TRANSPORT__cut --> M411_TRANSPORT__pcm
    M411_TRANSPORT__pcm --> M411_TRANSPORT__files
    M411__scratch["M411 · SCRATCH SWITCH"]:::outside
    classDef outside stroke-dasharray: 4 4
```

<!-- /made:blocks -->

<!-- made:top -->
| Module | What it does | Live module | Archive document | Core code |
|---|---|---|---|---|
| **M411 Transcription Preamplifier** | ONE TRACK OF THE RECORDER | [#sprockets-2](https://xtm.wbsps.ca/#sprockets-2) | [M411](https://github.com/WardBeckSystems/MODULES.AMPLIFIERS.M411-Transcription-Preamplifier) | [wbs-sprockets](https://github.com/WardBeckSystems/M411-Sprockets.WBSps.ca/tree/main/rust/src) |
| **M411 SPROCKETS Film** | THE FILM: RECORD HEAD, THEN PLAY HEAD | [#sprockets](https://xtm.wbsps.ca/#sprockets) | new; from [M411](https://github.com/WardBeckSystems/MODULES.AMPLIFIERS.M411-Transcription-Preamplifier) | [wbs-sprockets](https://github.com/WardBeckSystems/M411-Sprockets.WBSps.ca/tree/main/rust/src) |
| **M411 SPROCKETS Transport** | TIMECODE, AND CAPTURE TO WAVE FILES | [#sprockets](https://xtm.wbsps.ca/#sprockets) | new; from [M411](https://github.com/WardBeckSystems/MODULES.AMPLIFIERS.M411-Transcription-Preamplifier) | [wbs-sprockets](https://github.com/WardBeckSystems/M411-Sprockets.WBSps.ca/tree/main/rust/src) |
| **M411 SPROCKETS Heads** | THE LEVELS AT THE TWO HEADS | [#sprockets](https://xtm.wbsps.ca/#sprockets) | new; from [M411](https://github.com/WardBeckSystems/MODULES.AMPLIFIERS.M411-Transcription-Preamplifier) | [wbs-sprockets](https://github.com/WardBeckSystems/M411-Sprockets.WBSps.ca/tree/main/rust/src) |
<!-- /made:top -->

Sprockets.WBSps.ca holds SPROCKETS, the recorder and player of the Ward-Beck XTM.

- It is a sprocketed magnetic-film machine (full-coat, sepmag) with an M411 transcription amplifier for each track,
  a RECORD head and a PLAY head.
- It captures to Broadcast WAVE files that are locked to timecode and cut each ten minutes.
- The XTM shows it under **RECORDING → SPROCKETS**.
- It has two tabs: SPROCKETS (FILM, TRANSPORT and HEADS), then MAG WRITER (the M411 tracks).
- Each face shows the model number M411. The name at its foot tells them apart.

Purpose on a job: record up to 64 tracks by the clock, and read them back a set number of film frames later.

## Manual

<!-- made:manual -->
The same manual is in the console: put the pointer on the module and press **?**.

- M411 Transcription Preamplifier
- M411 SPROCKETS Film
- M411 SPROCKETS Transport
- M411 SPROCKETS Heads

### M411 Transcription Preamplifier

#### What it is for

Each of these M411 modules is one track of the recorder. It selects what the track records and sets its level. Use it to arm the tracks before a recording.

#### How it works

A track takes one channel of a flow, or the mono sum of all its channels. GAIN and SCRATCH change the sound before the record head, so the file has it with these settings. The file is Broadcast WAVE, 24 bit and 48 kHz, with all armed tracks in it. The module arms a track; ENABLE CAPTURE on the transport starts the recording.

#### On the face

| No. | Control | What it does |
|---|---|---|
| 1 | **Top screw** | Opens the list of inputs: the outputs of the router first, then all other flows. After a flow you pick SUM or one channel. |
| 2 | **Channel meters** | Only with a flow on the track. Show the level of each channel of the flow. A click records that channel; a second click records the sum. |
| 3 | **File screen** | Shows the start time of the file that the track goes into, ARMED, or dashes when the track is not armed. |
| 4 | **REC** | Lights red while the track is written to the file. |
| 5 | **ARM** | Puts the track in the next recording. The red lamp lights. A change during a recording starts a new file. |
| 6 | **GAIN** | Sets the level from −20 to +20 dB in steps of 0.5 dB. It starts at 0 dB. |
| 7 | **SCRATCH** | Takes away the noise of old discs with a low-pass filter at 5 kHz. The amber lamp lights while it is in. |
| 8 | **VU meter** | Shows the level of the track. 0 VU is −18 dBFS. |
| 9 | **Tape** | Takes a name, a colour or a drawing for the track. |
| 10 | **Bottom screw** | Shows the flow and the channel where the track goes out. |

#### How to set up a track

1. Push the top screw and pick a flow.
2. Pick one channel, or SUM.
3. Turn GAIN until the VU meter moves around 0 VU.
4. Push ARM until its lamp lights.
5. Click the tape and write the name of the source.

**Result:** The screen shows ARMED and the track is ready for ENABLE CAPTURE.

#### How to copy an old disc

1. Pick the flow of the turntable at the top screw.
2. Push ARM.
3. Play a loud part and set GAIN.
4. Listen with SCRATCH in and with SCRATCH out.
5. Start the recording on the transport.

**Result:** The file has the disc with the filter that you selected.

#### If something is wrong

| What you see or hear | Why | What to do |
|---|---|---|
| REC stays dark during a recording. | The track is not armed. | Push ARM. The recorder starts a new file with this track in it. |
| The VU meter does not move. | The track has no input, or its flow is silent. | Push the top screw and look which flow is lit. |
| The recording has no high tones. | SCRATCH was in. | Push SCRATCH out before you record music. |
| The file screen shows NO TAP. | The Audio Tap does not run on this computer. | Start the Ward-Beck Audio Tap. |

### M411 SPROCKETS Film

#### What it is for

This M411 is the film machine of the recorder. It records all tracks on a moving film and plays them back a short time later. Use it to delay sound so that it fits a picture.

#### How it works

The RECORD head writes the tracks on the film, and the PLAY head reads them further on. The distance between the heads is the delay. The PLAY head gives a flow with all tracks. The width of the film follows the number of tracks: 16 mm for one track, 35 mm for up to 6, 70 mm for up to 24, and wider for up to 64. The film moves also when nothing is recorded to a file.

#### On the face

| No. | Control | What it does |
|---|---|---|
| 1 | **Top screw** | Opens the list of inputs. One flow for all sets track 1 to channel 1, track 2 to channel 2, and so on. |
| 2 | **Transport** | Shows the reels, the sprockets and the drum with its heads. It has no keys. |
| 3 | **RECORD head** | Lights for each track that has sound. |
| 4 | **PLAY head** | Sets the delay. Drag it along the film, or turn the mouse wheel over it for one perforation. A double-click sets it to 0. |
| 5 | **MAGNETIC TAPE VIEWER** | Shows the strength of the recording on each track. Bars that stand close together mean a strong signal. |
| 6 | **OFFSET** | Shows the distance between the heads in frames and perforations. |
| 7 | **MS** | Shows the same distance in milliseconds. |
| 8 | **FOOTAGE** | Counts the film that ran, in feet and frames. |
| 9 | **TRACKS − and +** | Set the number of tracks from 1 to 64. It starts at 8. |
| 10 | **Bottom screw** | Shows the flow of the PLAY head. |

#### How to delay a programme to fit a picture

1. Push the top screw and pick the flow of the programme.
2. Watch the picture together with the flow of the PLAY head.
3. Drag the PLAY head to the right when the sound is too early.
4. Turn the mouse wheel over the head for the last step.
5. Write down the value of MS.

**Result:** The sound fits the picture, and MS shows the delay.

#### How to record a wide flow

1. Push the top screw and pick a flow with many channels.
2. Look at TRACKS; it takes the number of channels.
3. Go to MAG WRITER and push ARM on the tracks that you need.

**Result:** Each channel has its own track on the film.

#### If something is wrong

| What you see or hear | Why | What to do |
|---|---|---|
| PLAY has no sound, but RECORD has. | The sound is still on its way between the heads. | Wait for the time that MS shows. |
| You cannot drag the PLAY head. | The Audio Tap does not run, so the film is only a picture. | Start the Ward-Beck Audio Tap. |
| The heads show only some tracks. | The other tracks have no input. | Push the top screw and pick one flow for all, or set each M411. |

### M411 SPROCKETS Transport

#### What it is for

This M411 starts and stops the recording. It shows the timecode, sets where the files go and warns you when something stops. Use it for each recording to disk.

#### How it works

The timecode is the time of day in UTC (Coordinated Universal Time), from the clock of the computer. ENABLE CAPTURE writes all armed tracks into one file. The recorder cuts the file on each 10-minute mark and continues it for one second more, so that two files overlap. A finished file is read-only. A/V REC starts the sound and the video recorder of OBS Studio on the same frame.

#### On the face

| No. | Control | What it does |
|---|---|---|
| 1 | **Timecode screen** | Shows the time of day as timecode, at the rate that you selected. |
| 2 | **LOCK** | Lights green while NTP (Network Time Protocol) keeps the clock right. |
| 3 | **24, 25, 29.97, 30 and 100** | Select the frames each second of the timecode. 100 is lit at the start. |
| 4 | **IN** | Marks the start of the recording at this moment. A second push clears it. You can also type the time in the field. |
| 5 | **OUT** | Marks the stop of the recording in the same way. |
| 6 | **BIN** | Selects the folder for the files. OTHER FOLDER lets you type a path. The recorder makes a folder for each day in it. |
| 7 | **ENABLE CAPTURE** | Starts and stops the recording. The amber lamp lights while it waits for IN, and the red lamp while it records. |
| 8 | **A/V REC** | Starts and stops the sound and the video together. The red lamp lights while both record. The amber lamp is an alarm. |
| 9 | **NEXT CUT** | Counts down to the next file. Two marks light at 8 s and at 1 s. Below it stand the hours that fit on the disk. |
| 10 | **File list** | Shows the alarms first and then the four newest files. |
| 11 | **Bottom screw** | Shows where the files and the tracks go. |

#### How to record now

1. Push ARM on each track that you need, on MAG WRITER.
2. Look at LOCK.
3. Pick the folder at BIN.
4. Push ENABLE CAPTURE.
5. Confirm the folder with RECORD HERE when the card RECORD TO opens.
6. Push ENABLE CAPTURE again to stop.

**Result:** The new file stands at the top of the list, and it is read-only.

#### How to record a programme between two times

1. Type the start in the field beside IN.
2. Type the end in the field beside OUT.
3. Push ENABLE CAPTURE.
4. Leave the module open and look at the amber lamp.

**Result:** The recording starts at IN and stops at OUT by itself.

#### How to record sound and picture together

1. Start OBS Studio and set its recording to MKV or Hybrid MP4.
2. Connect it at the X757 RECORD DESTINATION.
3. Push A/V REC.
4. Look at the red lamp and the amber lamp.
5. Push A/V REC again to stop.

**Result:** A small file beside the sound file has the timecode of both recordings.

#### If something is wrong

| What you see or hear | Why | What to do |
|---|---|---|
| ENABLE CAPTURE is lit, but nothing is recorded. | The recorder waits for IN, or no track is armed. | Clear IN with a push, and push ARM on a track. |
| LOCK is dark. | The clock of the computer has no time server. | Look at the M123 NTP Changeover. The timecode can be wrong until LOCK lights. |
| The amber lamp at A/V REC lights. | A recorder stopped, a disk is almost full, or the timecodes differ. | Read the first line of the file list; it names the reason. |
| The list says that it needs the Ward-Beck Audio Tap. | The Audio Tap does not run on this computer. | Start the Ward-Beck Audio Tap. |

#### Good to know

- The file name is the local date and time of the start.
- The timecode inside the file always counts from midnight UTC, at any rate.

### M411 SPROCKETS Heads

#### What it is for

This M411 has the meters of the film machine: what goes onto the film and what comes off it. Use it to see at one look that all tracks record and play.

#### How it works

The upper row shows each track at the RECORD head, after GAIN and SCRATCH. The lower row shows the same tracks at the PLAY head, later by the distance between the heads. The number of bars follows the number of tracks.

#### On the face

| No. | Control | What it does |
|---|---|---|
| 1 | **RECORD** | Shows the level of each track that goes onto the film. |
| 2 | **PLAY** | Shows the level of each track that comes off the film. |
| 3 | **Bottom screw** | Shows the name of the flow that carries the PLAY head. |

#### How to check the machine before a recording

1. Send sound to all tracks.
2. Look at the bars of RECORD.
3. Look at the bars of PLAY a moment later.
4. Push the bottom screw and read the name of the flow.

**Result:** Both rows show the same tracks, and you know which flow to listen to.

#### If something is wrong

| What you see or hear | Why | What to do |
|---|---|---|
| A bar of RECORD stays dark. | That track has no input, or its source is silent. | Go to the M411 of the track and push its top screw. |
| RECORD moves but PLAY does not. | The sound did not reach the PLAY head yet. | Wait for the time that MS shows on the film machine. |
| The face is dark and nothing moves. | The Audio Tap does not run on this computer. | Start the Ward-Beck Audio Tap. |
<!-- /made:manual -->

## Front

<!-- made:front -->
<img src="docs/front.png" alt="The front of the M411 Transcription Preamplifier" height="420">
<img src="docs/front-m411-sprockets-recorder-player.png" alt="The front of the M411 SPROCKETS Film" width="560">
<img src="docs/front-m411-timecode-capture.png" alt="The front of the M411 SPROCKETS Transport" height="420">
<img src="docs/front-m411-record-play.png" alt="The front of the M411 SPROCKETS Heads" height="420">
<!-- /made:front -->

## In its bucket

<!-- made:bucket -->
<img src="docs/bucket.png" alt="The whole bucket: SPROCKETS in the XTM" width="100%">
<!-- /made:bucket -->

## Its board

<!-- made:board -->
Hold the model number M411 for 0.6 s: the board opens.

<img src="docs/pcb.png" alt="The board: IN, GUIDE, CIRCUIT, SETTINGS, OUT" width="100%">
<!-- /made:board -->

## How to use

<!-- made:use -->
Open the XTM at [#sprockets-2](https://xtm.wbsps.ca/#sprockets-2) and [#sprockets](https://xtm.wbsps.ca/#sprockets). The [Ward-Beck Audio Tap](https://github.com/WardBeckSystems/Ward-Beck-Audio-Tap) must run on the same computer.

The steps of each job are in the [Manual](#manual).
<!-- /made:use -->

## Controls

| Module | What it does |
|---|---|
| **FILM** (seven wide; Recorder · Player) | The transport: supply reel, tension arm, hold-back sprocket, damping roller, the drum with ERASE / RECORD / PLAY, damping roller, drive sprocket, take-up reel. The film goes from the supply pack, around each wheel on clean tangents, and onto the take-up pack. The heads show from the front over the oxide: one lane for each track. The level goes onto the film at the RECORD head and moves left to right to the PLAY head. Drag the PLAY head along the perforations (mouse wheel: one perf; double-click: 0) to set the sprocket-to-head offset. The stock always moves (with or without the Tap, with or without a recording), with a timecode pilot along it. A take that starts or stops cuts the stock (a splice at the RECORD head). Before each cut, the motor cue (8 s) and the changeover cue (1 s) are burnt on four frames at the RECORD head. Screens: OFFSET (frames + perfs), MS, FOOTAGE (feet + frames). TRACKS − / +. The stock follows the tracks: 16 mm for one (7.2 in/s), 35 mm up to six (18 in/s, four perfs a frame), 70 mm up to 24 (22.5 in/s, five perfs, interleaved odd / even head stacks), WIDE above that. Top screw: one input flow, channel n to track n. Bottom screw: the flow of the PLAY head, `wbs-sprockets-play`. |
| **TRANSPORT** (two wide) | The time of day as timecode (UTC, from the clock of this machine, kept by NTP; LOCK is lit while NTP is synchronized). The rate keys 24 / 25 / 29.97 / 30 / 100. IN and OUT (a capture waits for IN and stops at OUT). The BIN: the folder that the files go to. ENABLE CAPTURE (the first time, RECORD TO asks where the files go). A/V REC: the audio capture and the video recorder (X757 RECORD DESTINATION, OBS (Open Broadcaster Software) Studio; set MKV or Hybrid MP4) start and stop on one timecode frame boundary; its amber lamp and the files list give the alarms (a recorder stopped or stopped growing, a disk is low, the timecodes differ), and `<name>.wav.av.json` beside the audio file keeps both timecodes. The video start is measured from the time OBS takes to answer: OBS takes no timecode. The cameras that the replay (X751, mxl-replay) records at the key press are named in that file (`replay_cameras`), and the alarm comes when one stops; the key does not start or stop them, because the replay records all the time and a changed `REC` setting applies only at its next start. The replay's disk is watched while its cameras are in the take: under ten minutes left at the rate it writes now (X751 DISK LEFT) gives the alarm `replay disk low`. By API (Application Programming Interface): `{"av": true | false}`. The next cut with its two cue lamps, the free hours, the newest files. |
| **HEADS** | The meters of the RECORD head and the PLAY head, one row each. |
| **M411** ×N (1969\|2, transcription preamplifier; on MAG WRITER) | A track. A red screen with the file that it goes into (HH-MM-SS) or ARMED. REC, ARM, GAIN, SCRATCH (the selectable filter of the data sheet, −6 dB at 6 kHz, −20 dB at 10 kHz), a square VU with masking tape. Top screw: its input (the router's outputs first, with their router names, then each other flow; one channel or the sum, with the level of each channel beside the screw). |

Capture: each armed track goes into one 24-bit 48 kHz Broadcast WAVE. The timecode in the file is always TC UTC 100
(bext TimeReference = samples since UTC midnight; iXML track names and timecode rate). The path is
`<folder>/YYYY-MM-DD/YYYY-MM-DD HH-MM-SS.wav`, from the local clock of the machine. A file is cut on each 10-minute
mark of the day and continues one second past it: consecutive files overlap by exactly 48 000 samples. To arm or
disarm a track during a capture also cuts a file.

A file that passes 4 GB (ten minutes of 50 tracks or more) becomes RF64 while it is recorded: the same chunks, with
64-bit sizes in the chunk `ds64`, which takes the place of the empty chunk `JUNK` at the start. Shorter files stay WAVE files.
Not every program opens RF64; ffmpeg and libsndfile (and the programs made with them) do.
GStreamer 1.24 plays only its first 2 GB. See
[AUDIO-FORMATS.md](https://github.com/WardBeckSystems/Ward-Beck-Audio-Tap/blob/main/docs/AUDIO-FORMATS.md) of the Tap.

### The identity of a recording

A recording is named by its UUID (Universally Unique Identifier), not by its path. A renamed or moved file keeps it.

| Where | What |
|---|---|
| The iXML chunk of the file | `FILE_UID`: the UUID (version 7: it starts with the time of the first sample), from the moment the file opens. `WARD_BECK` / `AUDIO_SHA256`: the checksum, from the moment it closes; spaces until then |
| The iXML chunk of a take | `WARD_BECK` / `CAPTURE_START`: the moment of the first sample on the clock of this computer, with its zone (`2026-12-30T20:15:00-05:00`). The asset catalogue of the Tap keeps it as the creation date of the take. The `bext` chunk has the local day and the time of UTC (Coordinated Universal Time), with no zone |
| `<name>.wav.json` | `asset`: `{uuid, audio_sha256}` |
| `<name>.wav.av.json` | `audio_uuid`, beside `audio_file` |
| `GET /api/sprockets` | `uuid`, `audio_sha256` and `read_only` (null until the file closes) in each row of `files` |

- The checksum is SHA-256 (Secure Hash Algorithm, 256 bits) of the audio data only. A header edit does not change it.
  The writer thread counts it as it writes, so nothing is read again at the close.
- `GET /api/sprockets/asset?uuid=<uuid>` gives where the recording is now: `{uuid, files: [{path, audio_sha256,
  read_only, derived_from}], searched}`. It reads the headers of the WAVE and FLAC files in the BIN, the default folder, the recent folders and the
  Sprockets folder of each drive, eight folders deep. A file moved elsewhere is not found until the BIN goes there.
- `&check=1` also reads the audio (seconds for a long file) and adds `check: {state, audio_sha256}`: `unchanged`,
  `changed`, `not sealed` (no checksum in the file: still recording, or cut short by a crash) or `unreadable`.
- A copy has the UUID of its original: `files` gives each of them.
- A file from before this has no UUID. It opens and plays as before, is named by its path, and is not written to.

### The capture context

Each file says how it was made, with nothing to type at the time of the take. Rule: declared, never guessed. Each value
stands with its `source`, and what is not known is left out.

| Value | Where it is known | In the context |
|---|---|---|
| Sample rate, date, timecode | SPROCKETS | The format chunk, `bext` and `SPEED` in the iXML chunk, as before |
| Clock | The NTP (Network Time Protocol) client of the Tap | `clock`: `timecode_from`, `synchronized`, `daemon`, `server`, `stratum`, `offset`. In iXML also `TIMECODE_SOURCE` / `PROTOCOL` `TOD` (time of day) |
| Gain of the recorder | The settings of the M411 | `tracks[].recorder`: GAIN, the equaliser trims, SCRATCH |
| Input | The settings of the M411 | `tracks[].input`: the flow and the channel |
| The modules before the input, with their settings (a trim, an equaliser) | The signal path of the Tap | `tracks[].path.modules`: the twelve nearest |
| Microphone and pattern | Picked on a FADERS strip in this browser, or declared | `tracks[].declared[].microphone` |
| Gain of the microphone preamplifier | Declared. The Tap cannot read it | `tracks[].declared[].preamplifier_gain_db` |
| Performer | Declared | `tracks[].declared[].performer` |
| Room, operator | Declared | `room` (in iXML also `LOCATION` / `LOCATION_NAME`), `operator` |

- In the file: JSON (JavaScript Object Notation) in the iXML chunk, `WARD_BECK` / `CAPTURE_CONTEXT`. The coding history of
  the `bext` chunk has a line for each track with the gains and the microphone, without names of people. The sidecar has
  the same as `capture_context`.
- **The file has the values at its start.** Each 10-minute file has its own start. A change during the file goes in
  `CAPTURE_CHANGES` as `{sample, what, now}`; `now: null` is a value that is not known any more. `sample` is where the
  writer noticed it, at most about one second late. The changes are written while the take runs, so a take that is cut
  short has them. The header has room for about a hundred; then `left_out` counts the others, and the sidecar
  (`capture_context_changes`) has them all. A changed clock offset alone is not a change.
- A microphone belongs to its source, not to the track. `place` tells how it stands: `this input`, or `routed into this
  input` for a source before it (in a mix there can be many, and one of them can be silent).
- The signal path and the clock are read on their own thread, each second and each ten seconds. An answer older than 30
  seconds is not used.
- A repaired copy has the context of its take. An export has none, because the names were declared for the recording; its
  link leads to the source.
- The files are not signed. C2PA (Coalition for Content Provenance and Authenticity) signing needs a key and decisions of
  the owner.

What the Tap cannot know, an operator declares:

```sh
curl -s localhost:8467/api/sprockets/declaration -d '{"room": "Studio A", "operator": {"name": "…", "agreed": true}, "sources": [{"flow": "<flow id>", "channel": 1, "microphone": {"maker": "…", "model": "…", "pattern": "cardioid", "serial_number": "…"}, "preamplifier_gain_db": 42, "performer": {"name": "…", "agreed": true}}]}'
```

- A key that is not given stays, `null` takes it back, and a wrong key changes nothing. `channel` 0 or none is the whole flow.
- A name needs `"agreed": true`: the person agreed to have it in the files. A name is forgotten when the Tap restarts, is not in
  `sprockets.json`, the log, the command journal or `GET /api/sprockets`, and can be read at `GET
  /api/sprockets/declaration`. **A name in a finished file stays there**: to take it back afterwards, delete the file and its
  sidecar, or keep an export.
- The room, the microphones and the preamplifier gains stay in `sprockets.json`, with the time when they were declared.
- The picks on the FADERS strips go to the Tap when SPROCKETS opens and at each push of ENABLE CAPTURE or A/V REC in that
  browser (`source`: `picked on FADERS channel 3`). They never replace what an operator declared here.

### A finished recording is not written to again

| State | On the disk |
|---|---|
| Recording | Writable. The writer thread adds audio and corrects the sizes in the header each second |
| Finished (it has its checksum) | Read-only: the write permission is taken from everyone. The checksum is the last write |
| Cut short by a crash or a full disk | Writable, no checksum, and left as it is. A repair makes a finished copy |

- You can still rename, move and delete a finished file: only the permission bits of the file change. To write to it,
  give the permission back (`chmod u+w`).
- A disk without permission bits (an exFAT card, some network drives) cannot do this. The capture goes on. The row of the
  file has `"read_only": false`, and the TRANSPORT, `error` and the log say `finished but not read-only: …`.
- Files from before this keep their permissions. The sidecars stay writable: they are descriptions, not audio.
- A finished file goes into the asset catalogue of the Tap at its close, and the asset ledger gets `sealed` for it. The
  writer does not wait for the catalogue. Without the catalogue the log says `… is not in the catalogue: …`, the file is
  whole all the same, and `POST /api/catalogue/unregistered` registers it later.
- A file is never recorded over another one. When the name is taken (two Taps that record to one network folder), the new
  file is `<name> (2).wav`.

A change of audio is a new file beside the recording, read-only too, with a UUID and a checksum of its own:

```sh
curl -s localhost:8467/api/sprockets/asset -d '{"uuid": "<uuid>", "make": "export", "first_sample": 48000, "end_sample": 96000, "gain_db": -3, "fade_in_samples": 480, "fade_out_samples": 480}'
curl -s localhost:8467/api/sprockets/asset -d '{"uuid": "<uuid>", "make": "repair"}'
curl -s localhost:8467/api/sprockets/asset -d '{"uuid": "<uuid>", "make": "flac"}'
```

- `export` writes `<name> export.wav`: the part from `first_sample` up to `end_sample` (default: all), with the gain
  (−120 … 40 dB) and straight fades. It refuses a source that is not finished or whose audio has changed.
  `clipped_samples` counts the samples that the gain made too loud; they are held at full scale.
- `repair` writes `<name> repair.wav` from a take that was cut short: all the audio to the end of the file, with a
  correct header. It refuses a file that changed in the last 10 seconds: it can still be recording.
- `flac` writes `<name>.flac`, a FLAC (Free Lossless Audio Codec) copy with every sample the same. FLAC has at most 8 channels: a
  recording with more tracks becomes a set, `<name> tracks 1-8.flac` … Each file is decoded again and compared with the
  recording before it is given. The UUID, the link to the source, the track names and the checksum are in its comments, with the
  names of the iXML elements. The checksum is that of the decoded samples, so a copy with every track has the checksum of its
  recording. The capture context comes along only with `"context": true`. No new file is made from a FLAC copy.
  The answer is `{files: [ … ]}`, with the keys below for each file.
- The answer is `{uuid, path, audio_sha256, read_only, not_read_only, clipped_samples, derived_from}`. It comes when the
  file is written (seconds for a long one).
- Each new file goes into the asset catalogue of the Tap with the relation to its source, so everything that was made from
  a recording is found from it. `in_catalogue` says so for each file, else `not_in_catalogue` has the reason; the file is
  made all the same.
- The new file names its source by the UUID: `HISTORY` / `PARENT_UID` in the iXML chunk, with the recipe in `WARD_BECK` /
  `RECIPE`, and `derived_from: {uuid, audio_sha256, file, recipe}` in its sidecar. `GET /api/sprockets/asset` gives
  `derived_from` and `read_only` for each file.

The [Ward-Beck Audio Tap](https://github.com/WardBeckSystems/Ward-Beck-Audio-Tap) does the work (`rust/`, `GET` /
`POST /api/sprockets`). Rest the pointer on a control to see its API call. The bucket polls and draws only while it is
on screen.

## Ins and outs

<!-- made:io -->
| Module |  | Flow | Channels | Rate |
|---|---|---|---|---|
| M411 | in | the audio that you pick on the face | – | – |
| M411 | out | `wbs-sprockets-play` | – | – |
| M411 | out | `wbs-sprockets` | – | – |

Control by a protocol: each line of [Parameters](#parameters) has the same path in NMOS IS-12, NMOS IS-07 (a tally), Ember+ and SMPTE ST 2138. By RPC, `sprockets/1/gain` is `GetSprockets1Gain` and `SetSprockets1Gain`; by OSC, the address `/sprockets/1/gain`.
<!-- /made:io -->

## API

<!-- made:api -->
The Tap answers on `http://localhost:8467`. The answers below are from a Tap with no settings, cut where "…" stands. Send a body with `curl -s localhost:8467/<route> -d '<body>'`.

**`GET /api/sprockets`**: all: tracks, transport, timecode, NTP lock, files, meters, free disk

```json
{
  "tracks": [{ "n": 1, "flow": "", "label": "", "ch": 0, "gain_db": 0, "…": "8 more keys" }, "… 7 more"],
  "capture": false,
  "follow_mix": true,
  "state": "off",
  "in": "",
  "out": "",
  "fps": "100",
  "fps_choices": ["24", "25", "… 3 more"],
  "tc": "15:21:19.60",
  "sod": 2653421174,
  "next_cut_s": 520.4,
  "chunk_s": 600,
  "overlap_s": 1,
  "lock": false,
  "av": { "running": false, "phase": "idle", "alarm": false, "alarms": [] },
  "…": "9 more keys"
}
```

**`POST /api/sprockets`**. The answer is the new state, as `GET` gives it.

```jsonc
{"fps":"24"}
{"capture":false}
{"av":false}
```
<!-- /made:api -->

```
GET  /api/sprockets   {tracks: [{n, flow, label, ch, gain_db, lo_db, hi_db, gap_db, scratch, arm, dbfs, rms, inputs}],
                       capture, state: off|wait|roll, in, out, fps, fps_choices, tc, sod, next_cut_s, chunk_s, overlap_s,
                       lock, ntp_offset, folder, folders, free_bytes, free_hours, files, flow, film, error,
                       av: {running, phase, alarm, alarms, …}}
POST /api/sprockets   {track: {n, flow?, ch?: 0 (mono sum) | 1…, gain_db?: -20…20, lo_db?, hi_db?: -6…6, gap_db?: 0…5.5, scratch?, arm?}}
                      {tracks: 1…64} · {input: flow} · {film: {offset_perfs}} · {capture: bool}
                      {in: "HH:MM:SS:FF" | ""} · {out: …} · {fps: "24"|"25"|"29.97"|"30"|"100"} · {folder: path | ""}
                      {av: bool}  (A/V REC: audio and video)
```

- `GET /api/sprockets/asset?uuid=<uuid>[&check=1]` finds a recording. See [The identity of a recording](#the-identity-of-a-recording).
- `POST /api/sprockets/asset` makes a new file from a recording. See [A finished recording is not written to again](#a-finished-recording-is-not-written-to-again).
- `GET` and `POST /api/sprockets/declaration`: what is declared for the recordings. See [The capture context](#the-capture-context).
- `n` is the number of a track, 1 … the number of tracks (8 at the start, max. 64).
- `{follow_mix: bool}` is also a POST field, and `GET` gives `follow_mix` (default `true`). See [Follow mix](#follow-mix).
- `{record_strips: true}` is also a POST field. See [Record strips](#record-strips).
- `GET /api/sprockets/replay?day=2026-12-30` lists the recordings of a day. See [The recordings of a day](#the-recordings-of-a-day).
- `GET /api/mixmanifest` gives `{masters, anc}`: each master with its sources, and the ANC (ancillary) data.
- The Tap keeps the settings in `sprockets.json` beside its log. A restart never switches capture on.
- The parameters `sprockets/…` (CAPTURE, FPS, IN, OUT and the first eight M411 tracks) go to IS-07, IS-12, the API
  card and LOGIC.

## Parameters

<!-- made:params -->
| Path | Label | Kind | Range | Unit | Step |  |
|---|---|---|---|---|---|---|
| `sprockets/capture` | SPROCKETS · CAPTURE | bool | true, false | – | – | get, set |
| `sprockets/fps` | SPROCKETS · FPS | enum | 24, 25, 29.97, 30, 100 | – | – | get, set |
| `sprockets/av` | SPROCKETS · A/V REC | bool | true, false | – | – | get, set |
| `sprockets/av_alarm` | SPROCKETS · A/V ALARM | bool | true, false | – | – | get |
| `sprockets/in` | SPROCKETS · IN | text | – | – | – | get, set |
| `sprockets/out` | SPROCKETS · OUT | text | – | – | – | get, set |
| `sprockets/<n>/gain`, n = 1 … 8 | M411 TRACK 1 · GAIN | number | −20 … 20 | dB | 0.5 | get, set |
| `sprockets/<n>/arm`, n = 1 … 8 | M411 TRACK 1 · ARM | bool | true, false | – | – | get, set |
| `sprockets/<n>/scratch`, n = 1 … 8 | M411 TRACK 1 · SCRATCH | bool | true, false | – | – | get, set |
| `sprockets/<n>/input`, n = 1 … 8 | M411 TRACK 1 · INPUT | text | – | – | – | get, set |

All of them, with their values now: `GET /api/params`.
<!-- /made:params -->

## Hooks and handles

<!-- made:hooks -->
### DSP and engine

Crate [`wbs-sprockets`](https://github.com/WardBeckSystems/M411-Sprockets.WBSps.ca/tree/main/rust/src)

<details>
<summary>31 public items</summary>

| Public item | What it does |
|---|---|
| `struct WaveHeader` | The header of a file, and the places in it that are filled later. |
| `fn broadcast_wave_header(tracks: &[String], samples_of_day: u64, date: &str, timecode: &str, frame_rate: &str, identifier: &Uuid) -> WaveHeader` | Gives the header of a file that a capture makes. |
| `struct WaveIdentity` | What a Broadcast WAVE file says of itself, and where its audio is. |
| `fn read_capture_context(path: &Path) -> Result<Value, String>` | Reads the capture context of the Broadcast WAVE file at `path`: `{start, changes}` (capture_context.rs). |
| `fn read_identity(path: &Path) -> Result<WaveIdentity, String>` | Reads the identity of the Broadcast WAVE file or the FLAC copy at `path`. |
| `fn audio_checksum(path: &Path, identity: &WaveIdentity) -> Result<String, String>` | Reads all the audio of the file at `path` and gives its checksum. |
| `fn find(identifier: Uuid, folders: &[PathBuf]) -> Vec<PathBuf>` | Finds the recording `identifier` under `folders`, by what the files say and not by their names. |
| `fn plug()` | Plugs the M411 tracks into the host: the route, the signal path and the parameters. |
| `fn timecode_label(samples_of_day: u64, frame_rate: &str) -> String` | Gives the timecode label of samples since midnight (29.97: drop frame, `;` before the frames; 100: `.`). |
| `fn timecode_parse(text: &str, frame_rate: &str) -> Result<u64, String>` | Reads "HH:MM:SS:FF" (with `:`, `;`, `.` or `,` between) and gives the samples since midnight at the start of that frame. |
| `const RECORD_FRAME_RATE: &str = "100"` | The timecode rate of all recordings: TC UTC 100, at all rates that the TRANSPORT shows. |
| `const RATE: u32 = 48000` | The sample rate of the machine, in hertz. |
| `const TRACKS: usize = 8` | The number of tracks at the start. |
| `const MOST_TRACKS: usize = 64` | The most tracks a machine has. |
| `const CHUNK: u64 = 600 * RATE_SAMPLES` | The length of a file: ten minutes of the day … |
| `const OVERLAP: u64 = RATE_SAMPLES` | … plus exactly one second into the next file. |
| `const FRAME_RATES: [&str; 5] = ["24", "25", "29.97", "30", "100"]` | The timecode rates. |
| `const FLOW: &str = "wbs-sprockets"` | The MXL flow of the record head (the tracks after GAIN, the equaliser and SCRATCH). |
| `const TRIM_DECIBELS: f64 = 6.0` | The range of the `LO` and `HI` equaliser trims, ± decibels. |
| `const GAP_DECIBELS: f64 = 5.5` | The most GAP equaliser: 0 … +5.5 decibels. |
| `const FILM_FLOW: &str = "wbs-sprockets-play"` | The MXL flow of the PLAY head. |
| `const FILM_CHANNELS: usize = 8` | The number of tracks on the heads with nothing on them. |
| `fn status() -> Value` | Gives the status of the machine (GET /api/sprockets). |
| `fn asset(query: &str) -> Result<Value, String>` | Finds the recording that `query` names (GET /api/sprockets/asset?uuid=…&check=1) in every folder that the bin can be. |
| `fn replay(query: &str) -> Result<Value, String>` | Lists the recordings of a day for REPLAY (GET /api/sprockets/replay?day=2026-12-30): each capture as one recording (its files joined), and the files that … |
| `fn derive(request: &Map<String, Value>) -> Result<Value, String>` | Makes a new file from a recording (POST /api/sprockets/asset): an export with a recipe, or a repaired copy. |
| `fn declarations() -> Value` | Gives what is declared for the recordings (GET /api/sprockets/declaration), names of people too. |
| `fn declare(changes: &Map<String, Value>) -> Result<Value, String>` | Declares the room, the operator, or the microphone, preamplifier gain and performer of a source (POST /api/sprockets/declaration). |
| `fn devices() -> Vec<wbs_plugin::Device>` | Gives the devices of SPROCKETS (GET /api/plugins): one M411 for each track, the recorder (the transport and the flow of the record head) and the film (the flow … |
| `fn post(changes: &Map<String, Value>) -> Result<Value, String>` | Applies one POST /api/sprockets. |
| `fn start()` | Starts the machine: it restores the settings, then starts the writer thread, the audio thread and the thread that gathers the capture context. |

</details>

### Face

<details>
<summary>34 exports</summary>

| Export | File | What it is |
|---|---|---|
| `const PERFORATION_PIXELS` | [web/FILM.ts](web/FILM.ts) | The distance between perforations in the front view, in pixels. |
| `const SHOWN_PERFORATIONS_A_SECOND` | [web/FILM.ts](web/FILM.ts) | The maximum shown speed of the motion, in perforations a second. |
| `const shownScale` | [web/FILM.ts](web/FILM.ts) | Gives the shown speed divided by the real speed (≤ 1). |
| `const RECORD_HEAD_LEFT` | [web/FILM.ts](web/FILM.ts) | The horizontal position of the RECORD head in the front view. |
| `const STRIP_LEFT` | [web/FILM.ts](web/FILM.ts) | The ends of the strip in the front view, far past its view box, so that the film runs from edge to edge of a module of any width. |
| `const VIEWER_RADIUS` | [web/FILM.ts](web/FILM.ts) | The magnetic tape viewer: its outer radius, the radius of its lens, and the centre of the strip it lies on (y). |
| `const viewerCentre` | [web/FILM.ts](web/FILM.ts) | Gives the centre (x) of the viewer for the PLAY head at `play`: just right of the head, kept on the film. |
| `filmFace(state, online)` | [web/FILM.ts](web/FILM.ts) | Gives the face of the FILM (in its module): the transport, the front view, the screens and the format keys. |
| `burnSvg(horizontal, vertical)` | [web/FILM.ts](web/FILM.ts) | Gives a cigarette burn: the changeover cue punched in the top right corner of the frame, a burnt ring around a clear hole, at `horizontal` pixels right of the … |
| `spliceSvg(horizontal, start)` | [web/FILM.ts](web/FILM.ts) | Gives a splice where the stock was cut (RECORD pushed or released), at `horizontal` pixels right of the RECORD head. |
| `laneOf(tracks, lane)` | [web/FILM.ts](web/FILM.ts) | Gives the geometry of lane `lane` for the trace painter: its top and its height in the front view. |
| `paintFilm(element, film, perforations, online)` | [web/FILM.ts](web/FILM.ts) | Paints the film on each answer from the Tap (not each frame): the lanes and head gaps light, and the footage counts. |
| `const tapes` | [web/M411.ts](web/M411.ts) | The masking tape at the foot of each dubber: the user writes, colours or draws on it (the XTM (Ward-Beck XTM console)'s src/modules/masking-tape.ts). |
| `const fileClock` | [web/M411.ts](web/M411.ts) | Gives the name of a file for an eight-character screen: its clock, HH-MM-SS (the date is its folder). |
| `const GAIN` | [web/M411.ts](web/M411.ts) | The GAIN knob of the M411: −20 … +20 decibels in 0.5 decibel steps. |
| `trackAmplifierFace(track, on, openFile)` | [web/M411.ts](web/M411.ts) | Gives the face of an M411 and the title of its input (the screen, the panel, the square VU and its tape). |
| `const FRAME_RATES` | [web/TRANSPORT.ts](web/TRANSPORT.ts) | The timecode rates. |
| `transportFace(state, on)` | [web/TRANSPORT.ts](web/TRANSPORT.ts) | Gives the face of the TRANSPORT: its panel, with the timecode, the IN / OUT fields, the next cut and the newest files over it. |
| `const OTHER` | [web/TRANSPORT.ts](web/TRANSPORT.ts) | The last choice of the BIN picker: type a folder. |
| `askFolder(now, go, ask)` | [web/TRANSPORT.ts](web/TRANSPORT.ts) | Shows RECORD TO and calls `go` with the folder. |
| `class FilmTrace` | [web/film-trace.ts](web/film-trace.ts) | The trace of the FILM. |
| `class SprocketsView` | [web/index.ts](web/index.ts) | The SPROCKETS bucket: FILM, TRANSPORT and HEADS on the SPROCKETS tab, the M411s on `MAG WRITER`. |
| `flowList(flows, on, attribute)` | [web/kit.ts](web/kit.ts) | Gives the flow menu: ROUTER (the router's outputs), then FLOWS (all other flows). |
| `const signedDecibels` | [web/kit.ts](web/kit.ts) | Gives a decibel value with its sign (− for negative), with one decimal below 10. |
| `const base` | [web/kit.ts](web/kit.ts) | Gives the last part of a path. |
| `const mmss` | [web/kit.ts](web/kit.ts) | Gives seconds as minutes and seconds, `MM:SS`. |
| `const dotMatrix` | [web/kit.ts](web/kit.ts) | Gives a red dot-matrix screen of `cols` characters. |
| `const keyRow` | [web/kit.ts](web/kit.ts) | Gives a key, its legend and its lamp, across the panel (like the rows of the COMS). |
| `pickedSources(picks, strips, declared, secondPicks)` | [web/picked-microphones.ts](web/picked-microphones.ts) | Gives the sources to declare: each picked input of a strip with a flow, and `null` for a flow whose pick is gone. |
| `declarePickedMicrophones(tap)` | [web/picked-microphones.ts](web/picked-microphones.ts) | Sends the picks to the Tap at `tap`. |
| `const RATE` | [web/sprockets.ts](web/sprockets.ts) | The sample rate of the machine, in hertz (the Tap's RATE). |
| `const TRACKS` | [web/sprockets.ts](web/sprockets.ts) | The number of tracks at the start. |
| `timecodeLabel(samplesOfDay, frameRate)` | [web/sprockets.ts](web/sprockets.ts) | Gives the timecode of samples since midnight, as the Tap labels it (29.97: drop frame, `;` before the frames; 100: `.`). |
| `const sprockets` | [web/sprockets.ts](web/sprockets.ts) | The one client of the page. |

</details>

`data-*` handles (the code looks for them): `data-ask`, `data-film-gap`, `data-film-lane`, `data-film-mag`, `data-film-play`, `data-film-play-gap`, `data-film-record-gap`, `data-film-scr`, `data-film-scroll`, `data-film-splices`, `data-film-trace`, `data-film-tracks`, `data-film-viewer`, `data-film-viewer-film`, `data-ir-key`, `data-ir-lamp`, `data-ir-mod`, `data-ir-val`, `data-lb`, `data-lb-band`, `data-lb-bin`, `data-lb-burn`, `data-lb-c`, `data-lb-ch`, `data-lb-cut`, `data-lb-flow`, `data-lb-free`, `data-lb-heads`, `data-lb-mod`, `data-lb-pick-ch`, `data-lb-pick-flow`, `data-lb-pick-input`, `data-lb-sel`, `data-lb-tc`, `data-lb-tcin`, `data-lb-vu`, `data-mtape`, `data-rack-page-names`, `data-shown`.

`data-*` marks (the face writes them; the XTM's shell or CSS reads them): `data-film-ccw`, `data-film-perfrow`, `data-film-perfs`, `data-film-spin`, `data-film-tc`, `data-rack-break`, `data-rack-units`.
<!-- /made:hooks -->

## Build with it

<!-- made:build -->
The crate `wbs-sprockets` is a member of the workspace of the [Ward-Beck Audio Tap](https://github.com/WardBeckSystems/Ward-Beck-Audio-Tap), where this repo is `modules/SUB MODULE - Sprockets.WBSps.ca`. It builds there, and alone in a clone of this repository. Another crate of the workspace uses it with:

```toml
[dependencies]
wbs-sprockets = { path = "../../SUB MODULE - Sprockets.WBSps.ca/rust" }
```

The example [rust/examples/use_it.rs](rust/examples/use_it.rs):

```rust
//! The header of a two-track Broadcast WAVE that starts at 10:00:00.00. No Tap is needed.
use wbs_sprockets::{broadcast_wave_header, timecode_label, timecode_parse, RATE, RECORD_FRAME_RATE, WaveHeader};
use uuid::Uuid;

fn main() {
    let start = timecode_parse("10:00:00:00", RECORD_FRAME_RATE).unwrap(); // samples since midnight
    assert_eq!(start, 10 * 3600 * u64::from(RATE));
    let timecode = timecode_label(start, RECORD_FRAME_RATE);
    let tracks = ["LEFT".to_string(), "RIGHT".to_string()];
    let WaveHeader { bytes: header, size_at: data_size_at, .. } = broadcast_wave_header(&tracks, start, "2026-01-31", &timecode, RECORD_FRAME_RATE, &Uuid::now_v7());
    assert_eq!(&header[..4], b"RIFF");
    println!("{timecode}: {} bytes of header, the data size goes at byte {data_size_at}", header.len());
}
```

Build and test:

```sh
cargo test --manifest-path rust/Cargo.toml
cargo run --manifest-path rust/Cargo.toml --example use_it

git clone --recurse-submodules https://github.com/WardBeckSystems/Ward-Beck-Audio-Tap && cd Ward-Beck-Audio-Tap
cargo test -p wbs-sprockets
cargo run -p wbs-sprockets --example use_it

# the face, in the XTM
git clone --recurse-submodules https://github.com/WardBeckSystems/XTM.WBSps.ca && cd XTM.WBSps.ca
npm install && npx vite
```
<!-- /made:build -->

## Reuse it

<!-- made:reuse -->
- **As a Tap plugin**: `wbs-sprockets` plugs into the Audio Tap. Put it in the dependencies of `host/`; the host finds its `plug()`. Leave it out, and the Tap runs without it.
- **As a face**: the XTM mounts this repo as `SUB MODULE - Sprockets.WBSps.ca/`. The face imports the parts that it shares (the module shell, the dot screens) from the `src/` of the XTM, so it runs inside the XTM or a page with that folder. The XTM uses it so (`src/app.ts`):

  ```ts
  mountLazy(sprocketsStageElement, () => import('../SUB MODULE - Sprockets.WBSps.ca/web'), (loaded, element) => new loaded.SprocketsView(element).build());
  ```
- **Licence**: Apache 2.0 ([LICENSE](LICENSE), [NOTICE](NOTICE)). Keep the notices. Ward-Beck Systems is a trademark; the licence does not cover the name.
<!-- /made:reuse -->

## Test

<!-- made:test -->
The tests and the procedure by hand: [TEST.md](TEST.md). From the XTM's folder:

```sh
node tools/module-test.mjs Sprockets.WBSps.ca
```
<!-- /made:test -->

## Follow mix

With `follow_mix` on and no track set by hand, ENABLE CAPTURE fills the tracks: first the flow of each master, then
each source of the masters, one time each (max. 64). Each of these tracks is armed. The face has no key for
`follow_mix`. To switch it, use `POST /api/sprockets`.

Each Broadcast WAVE file gets a sidecar file `<name>.wav.json` (schema `wbs-sprockets-sidecar/1`). It gives the start
time, the tracks, the masters with their sources, and the ANC data.

## Record strips

`POST /api/sprockets {"record_strips": true}` puts each FADERS strip that has a source on its own armed tracks, in the
order of the strips. The purpose is REPLAY (XTM #430): a recording that can be played back onto the same strips.

- A mono strip takes one track (channel 1 of its flow). A stereo strip takes two (channels 1 and 2). This is what the
  strip itself takes of its flow. Follow mix is different: it leaves out a strip that is off or that only feeds a SUB,
  and each of its tracks is the average of all channels of a flow.
- GAIN is 0 and the three equaliser trims are out: the track is the flow before the SENS of the strip.
- `GET` gives `strip` and `side` on each track (`side` 1: mono or left, 2: right; 0 and 0: no strip). The sidecar of
  each file has them too (`null` for a track of no strip). A flow, a channel or an input set by hand takes them away.
- The machine has max. 64 tracks. The strips that get no track are in `strips_left_out` of `GET`. A stereo strip is
  never cut in two.
- `follow_mix` goes off, so that a capture does not put the mix over these tracks.
- It is refused while a take rolls, and when FADERS has no strip with a source.
- The face has no key for it yet.

FADERS gives the list of its strips through the registry of the Tap (the `anc` entry `faders` of `GET
/api/mixmanifest`). It is the input in use of each strip, never a playback flow.

## The recordings of a day

`GET /api/sprockets/replay?day=2026-12-30` reads the folder of that day in each folder of the BIN. It reads the headers
and the sidecars, not the audio.

```
{"day": "2026-12-30",
 "recordings": [{"uuid": "0199…", "date": "2026-12-30", "start": "19:00:00:00", "seconds": 5400, "tracks": 24,
                 "files": 9, "strips": [1, 2, 5], "sidecar": true}],
 "refused": ["…/2026-12-30 21.40.00.wav: the file is open (a capture writes it), or it was never closed"]}
```

- A capture cuts a file each 10 minutes, with 1 second that the next file has too. Here the files of one capture are
  one recording, joined by the sample at which each file starts. The shared second is read one time.
- `uuid` is the UUID of the first file. `start` is the time code of the first sample, at the frame rate of the machine.
- A change of the armed tracks starts another recording, and so does another capture.
- A file with no sidecar is listed by the date and time in its header, and names no strip (`sidecar: false`).
- Refused, each with its reason: a file that is open, a FLAC copy, and a file that is not 48 kHz, 24 bit.

**Not built yet:** the player of these recordings (load, play, stop, locate, loop, assign) and its flows
`wbs-sprockets-strip-<n>`. The PLAY head of the machine still reads a loop in memory, not the files.

## Install

The plugin is part of the Ward-Beck Audio Tap. To install the Tap, obey its
[Quick Start](https://github.com/WardBeckSystems/Ward-Beck-Audio-Tap#-quick-start).
The full Tap includes this plugin.

To use a change, commit it here, move the submodule pointer `modules/Sprockets.WBSps.ca` in the Tap, and build the
Tap (`linux/install.sh` on Linux).

The face is part of the XTM. At [xtm.wbsps.ca](https://xtm.wbsps.ca) you install nothing.
To make a local build, run these commands in a clone of the XTM with its submodules:

```sh
npm install
npm run build
npm run preview
```

To publish a change:

1. Commit the change in this repository.
2. Move the submodule pointer in the XTM.
3. The owner of the site runs `deploy.sh` in the XTM.

## MIDI 2.0

MIDI (Musical Instrument Digital Interface) 2.0 profile: [midi/README.md](midi/README.md) and
[midi/profile.json](midi/profile.json). The profile is a **draft**. It is not registered with the MIDI Association.
It lists CAPTURE, the frame rate, IN, OUT, and GAIN, ARM, SCRATCH and INPUT of the first eight tracks. It does not
list `follow_mix`. The profile names the bucket CAPTURE (`7D 00 00 0E 01`); the XTM menu name is RECORDING.
`tools/midi2_profiles.py` in the WBSps.ca workspace writes the two files. Do not edit them by hand.

## Files

| File | Job |
|---|---|
| `rust/src/lib.rs` | The state, the status, the devices, the POST changes and the start |
| `rust/src/timecode.rs` | Timecode labels and parsing, the UTC clock from MXL, the zone offset and the date |
| `rust/src/dsp.rs` | The SCRATCH filter and the EQ trims |
| `rust/src/broadcast_wave.rs` | The Broadcast WAVE header and the writer thread |
| `rust/src/long_wave.rs` | The 64-bit sizes of a file above 4 GB (RF64) |
| `rust/src/identity.rs` | The UUID and the checksum of a recording, and the reader of the headers |
| `rust/src/derive.rs` | A new file made from a recording: export, repair, FLAC |
| `rust/src/catalogue.rs` | Each take at its close, and each new file with its source, goes into the asset catalogue |
| `rust/src/flac_copy.rs` | The FLAC copy |
| `rust/src/engine.rs` | The audio thread: tracks, film, capture and cuts |
| `rust/src/folders.rs` | Where the bin goes: default, recent and drive folders |
| `rust/src/mix_follow.rs` | Follow mix and the sidecar file of each recording |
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

## Test this repository alone

A clone of this repository is enough: the shared crates come from git. On Linux, first install `libasound2-dev libudev-dev pkg-config`.

```sh
cargo test --locked --manifest-path rust/Cargo.toml
```

## Licence

Licensed under the Apache License 2.0 (see LICENSE and NOTICE). © 2016 Tony Kuzub, contributor and maintainer.
