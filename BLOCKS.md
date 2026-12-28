# Block diagrams: Sprockets.WBSps.ca

Written from `blocks.json` by `tools/block_diagrams.py`; do not edit by hand. Solid lines: audio or data. Dotted lines: side chain or control.

## M411 Transcription Preamplifier

Read from: [rust/src/engine.rs](rust/src/engine.rs), [rust/src/dsp.rs](rust/src/dsp.rs), [rust/src/lib.rs](rust/src/lib.rs), [rust/src/mix_follow.rs](rust/src/mix_follow.rs), [rust/src/plugin.rs](rust/src/plugin.rs), [rust/src/av_record.rs](rust/src/av_record.rs), [module.json](module.json)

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

| Block | Role | What it does | Parameters |
|---|---|---|---|
| TRACK INPUT | input | the track's MXL flow at 48 kHz; at most 2 s of catch up | `sprockets/N/input` |
| CHANNEL PICK | mixer | one channel of the flow, or channel 0: the average of all | – |
| INPUT PEAKS | meter | peak of each channel of the source | – |
| GAIN | gain | -20 to +20 dB in 0.5 dB steps | `sprockets/N/gain` |
| LOW SHELF | filter | 100 Hz shelf, -6 to +6 dB; 0 dB is out of circuit | – |
| HIGH SHELF | filter | 5 kHz shelf, -6 to +6 dB; 0 dB is out of circuit | – |
| GAP PEAK | filter | peak of Q 2, 0 to 5.5 dB, moving from 20 kHz down to 10 kHz as it rises | – |
| SCRATCH FILTER | filter | third order low-pass at 5 kHz (a biquad, then one pole); always runs | – |
| SCRATCH SWITCH | switch | takes the filtered or the unfiltered signal | `sprockets/N/scratch` |
| TRACK METER | meter | peak and RMS (root mean square) of the block | – |
| RECORD HEAD | output | wbs-sprockets, one channel for each track (8, up to 64) | – |

## M411 FILM SPROCKETS Film and Heads

Read from: [rust/src/engine.rs](rust/src/engine.rs), [rust/src/dsp.rs](rust/src/dsp.rs), [rust/src/lib.rs](rust/src/lib.rs), [rust/src/mix_follow.rs](rust/src/mix_follow.rs), [rust/src/plugin.rs](rust/src/plugin.rs), [rust/src/av_record.rs](rust/src/av_record.rs), [module.json](module.json)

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

| Block | Role | What it does | Parameters |
|---|---|---|---|
| TRACK SIGNALS | input | the processed tracks of the M411 modules | – |
| RECORD HEAD | meter | peak of each track as it goes onto the film | – |
| FILM LOOP | delay | 5 s ring; the play head is 24 perforations behind by default (16, 35 or 70 mm format by the track count; 24 or 25 film frames a second) | – |
| PLAY HEAD | meter | peak of each played channel | – |
| PLAY FLOW | output | wbs-sprockets-play | – |

## M411 TRANSPORT SPROCKETS Transport

Read from: [rust/src/engine.rs](rust/src/engine.rs), [rust/src/dsp.rs](rust/src/dsp.rs), [rust/src/lib.rs](rust/src/lib.rs), [rust/src/mix_follow.rs](rust/src/mix_follow.rs), [rust/src/plugin.rs](rust/src/plugin.rs), [rust/src/av_record.rs](rust/src/av_record.rs), [module.json](module.json)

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

| Block | Role | What it does | Parameters |
|---|---|---|---|
| HOUSE CLOCK | generator | wall time paced by the steady clock; NTP (Network Time Protocol) status read every 10 s | – |
| IN OUT GATE | control | capture rolls at once, or waits for the IN timecode and stops at the OUT timecode; 24, 25, 29.97, 30 or 100 frames (default 100) | `sprockets/capture` `sprockets/fps` `sprockets/in` `sprockets/out` |
| TRACK ARM | switch | only armed tracks are written | `sprockets/N/arm` |
| FILE CUTTER | processor | a new file every 10 minutes of the day or when the armed tracks change; 1 s overlap | – |
| 24 BIT PACK | processor | clipped to full scale and packed as 24 bit PCM (pulse code modulation) | – |
| WAVE FILES | output | Broadcast Wave files with the timecode, and a JSON sidecar of the mix | – |
| A/V RECORD | control | A/V REC starts audio and the X757 video recorder on one frame boundary, at least 0.5 s ahead, and raises alarms | – |
