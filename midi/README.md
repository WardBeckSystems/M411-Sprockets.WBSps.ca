# MIDI 2.0 profile: Sprockets.WBSps.ca

Draft, under the development manufacturer identifier 7D. Written by `midi2_profiles.py` of the site building tools; do not edit by hand.

## Profile messages (universal System Exclusive sub-ID 2)

| Sub-ID | Message |
|---|---|
| `20` | Profile Inquiry |
| `21` | Reply to Profile Inquiry |
| `22` | Set Profile On |
| `23` | Set Profile Off |
| `24` | Profile Enabled Report |
| `25` | Profile Disabled Report |

## sprockets (bucket CAPTURE, 14)

Profile `7D 00 00 0E 01`. Resources: ResourceList, DeviceInfo, X-State, X-ParameterList, X-Blocks, X-Blocks.

Blocks and connections: [BLOCKS.md](../BLOCKS.md).

The order is that of every control protocol of the Tap: the inputs, then the named parameters, then bare numbered controls.

### Inputs (source connected, signal state, level)

| Parameter | Kind |
|---|---|
| `inputs/sprockets/mN-N-read-N/source` | text |
| `inputs/sprockets/mN-N-read-N/state` | enum |
| `inputs/sprockets/mN-N-read-N/level_db` | number |

### Parameters

| Parameter | Kind |
|---|---|
| `sprockets/N/arm` | bool |
| `sprockets/N/gain` | number |
| `sprockets/N/input` | text |
| `sprockets/N/scratch` | bool |
| `sprockets/av` | bool |
| `sprockets/av_alarm` | bool |
| `sprockets/capture` | bool |
| `sprockets/fps` | enum |
| `sprockets/in` | text |
| `sprockets/out` | text |

An input reads `null` when nothing is connected, `connected` when the Tap does not measure it, `silent` or `active` when it does. A level is given only while the state is `active`.
