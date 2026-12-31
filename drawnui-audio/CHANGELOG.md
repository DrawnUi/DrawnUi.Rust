# Changelog

## 0.1.5 (crates.io, 2026-12-31)

Stable release of 0.1.5-preview.1 and preview.2 below, plus:

- Web: sound plays on pages whose Content Security Policy allows no `eval`.

What's New since 0.1.4:

- Web: sound plays on pages with a strict Content Security Policy.
- Spatial sound for moving mono sources (`spatial` feature).
- More scheduling headroom in the browser for heavy games (`web-long-buffer` feature), and `Audio::prepare_frame` to fill the output before a heavy frame.

## 0.1.5-preview.2 (crates.io, 2026-12-31)

- In the browser the sound is mixed in steps of 512 frames again; `web-long-buffer` mixes in steps of 2048.

## 0.1.5-preview.1 (crates.io, 2026-12-30)

- Optional `spatial` feature adds `Audio::spatial_generator`, `SpatialGenerator` and `Spatializer` for moving mono sources.
- Optional `web-long-buffer` feature increases browser scheduling headroom for render-heavy games.
- `Audio::prepare_frame(reserve_ms)`: refills the browser output before a heavy frame; other platforms ignore it.
- In the browser the sound is mixed in steps of 2048 frames.

## 0.1.4 (crates.io, 2026-12-21)

- Up to 1024 channels (`MAX_CHANNELS`, was 64); 16 at first as before. Idle channels cost the mixer
  nothing: each buffer visits only the channels with a note.

## 0.1.1 (crates.io, 2026-12-09)

- Browser: on iPhone and iPad, the sound comes back with the first tap after the user returns from
  another app or tab.

## 0.1.0 (crates.io, 2026-11-21)

Impulse Tracker's model: samples (decoded from WAV, MP3, OGG Vorbis and FLAC once, streamed
while they play, or made in code, with forward and ping-pong loops) played as notes on up to 64
numbered channels with volume, panning, mute, solo and live pitch and note volume; a note cuts the
channel's note or lets it ring on in the background; `Audio::play` takes the next free channel.
Every sample plays at its own pitch on any output. Streams and generators take `Layout::Mono` or
`Layout::Stereo`; the output's channel count is `speakers()`.

The first version: sound output on Windows, macOS, Linux, iOS, Android (cpal) and the browser
(Web Audio through emscripten's OpenAL, started by the user's first click, tap or key), streams the
app pushes (mono or stereo, lock-free, a fixed room, `queued` to pace a producer), generators that
fill buffers on the audio side, a mixer with a volume per source and a master volume, pause and
resume, a new device opened by itself when the playing one goes away, and a null output that
records the mix for tests.
