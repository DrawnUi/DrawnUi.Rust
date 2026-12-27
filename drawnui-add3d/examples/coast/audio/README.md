# Coast audio assets

All 7 recordings use [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/).

| Coast sound | Freesound recording | Creator |
| --- | --- | --- |
| Grandstands | [MLB Crowd Cheer - 09032022.wav](https://freesound.org/people/tylermyers1992/sounds/649156/) | tylermyers1992 |
| Gulls | [seagull.wav](https://freesound.org/people/speakingmusic/sounds/586831/) | speakingmusic |
| Exhaust | [Car Antilag (No cleanup, 32float)](https://freesound.org/people/modusmogulus/sounds/797835/) | modusmogulus |
| Body impact | [S37-14 Two cars crash foley; good metallic bump.wav](https://freesound.org/people/craigsmith/sounds/675466/) | craigsmith |
| Barrier impact | [metallic crash.wav](https://freesound.org/people/BehanSean/sounds/422438/) | BehanSean |
| Sliding contact | [Metal Scrape](https://freesound.org/people/dslrguide/sounds/321480/) | dslrguide |
| Tire squeal | [Chrysler LHS tire squeal 03 (04-25-2009).wav](https://freesound.org/people/audible-edge/sounds/71738/) | audible-edge |

## Files and processing

Files contain signed 16-bit little-endian mono PCM at 22,050 Hz, except for grandstands in planar stereo at 16,000 Hz.

- `stands.pcm` contains 25 seconds of stereo stadium cheering, filtered from 145 to 6900 Hz with 500 ms crossfade. Playback starts 10.12 seconds into original recording and advances continuously between stands. Upper seating projects voices above track level while original stereo channels add width.
- `gulls.pcm` uses 20 seconds of filtered Pacific gull calls starting at 1.6 seconds, with 500 ms crossfade. Runtime positioning follows moving birds, with full distance gain inside 34 m and final fade from 115 to 155 m.
- `afterfire0.pcm`, `afterfire1.pcm` and `afterfire2.pcm` rotate between 3 recorded anti-lag bursts when exhaust flames ignite. ABS pressure releases reuse short, pitch-lowered transients from these recordings with independent timing and fade.
- `body.pcm` and `barrier.pcm` blend both crash recordings in different proportions with reduced pitch and treble. Collision speed controls intensity.
- Wet skids blend rubber with filtered water noise. Packed snow uses granular friction noise. Local grip controls crossfade, including tunnel shelter.
- `tires.pcm` combines hard cornering at 8.41 and 6.05 seconds with 100 ms crossfades. Speed, steering rate and braking control playback.
- `scrape.pcm` loops filtered steel friction with crossfaded ends. Slip speed controls playback rate and gain.

Binaural rendering uses [KEMAR measurements](https://sound.media.mit.edu/resources/KEMAR.html) by Bill Gardner and Keith Martin, copyright 1994 MIT Media Laboratory.
