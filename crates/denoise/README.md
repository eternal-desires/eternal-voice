# denoise

Microphone noise suppression for Eternal Voice: a pure-Rust port of [RNNoise](https://github.com/xiph/rnnoise) 0.2
(Xiph.Org) with its small "little" model, plus a strength control and a noise gate. No dependencies, no C, no
allocation while processing.

- **Exact port.** For the same input it gives bit-for-bit the same audio and voice probabilities as the C library
  (MSVC, `/fp:precise`, generic C path). `tests/matches_c.rs` checks this.
- **Fast.** About 3 % of one core in release builds (30 s of audio in 0.9 s), about 5 % at `opt-level = 2`.
  Unoptimised it is slower than real time, so keep it optimised in debug builds too.
- **Mono 48 kHz f32 at full scale ±1** in and out.

## Use

```rust
use denoise::{NoiseGate, NoiseSuppressor};

let mut ns = NoiseSuppressor::new();   // ~70 KB, boxed inside
ns.set_strength(100.0);                // 0 = original, 100 = fully denoised
let mut gate = NoiseGate::new(48_000); // threshold -30 dB, range 100 %, attack 20 ms, release 20 ms, hold 50 ms
gate.set_threshold_db(-30.0);

// On the capture thread, any number of samples at a time:
ns.process(&mut samples);
gate.process(&mut samples);
```

- `NoiseSuppressor::process` delays the signal by `LATENCY_SAMPLES` (1440 samples, 30 ms): 10 ms of buffering plus
  RNNoise's own 20 ms. Between 0 and 100 % strength the original is mixed in, delayed to line up.
- `NoiseSuppressor::preload()` parses the model (4.6 MB, a few ms) ahead of the first frame.
- `reset()` clears the audio history, e.g. after the microphone changes; it does not allocate.
- `voice_probability()` is RNNoise's 0 to 1 estimate that the last 10 ms held speech.
- `NoiseGate` is a downward expander: below the threshold the gain is `1 + (level - threshold) / (range * threshold)`,
  smoothed in dB with the attack and release times, and held open for the hold time after the level last crossed
  the threshold. Range 0 % cuts everything below the threshold.

## Measured

A 30 s speech clip with fan, hum and keyboard noise mixed in:

| | noise in speech pauses | speech level |
|---|---|---|
| Fan | -36.6 dB | -0.6 dB |
| Mains hum | -31.8 dB | -0.4 dB |
| Keyboard | -33.9 dB | -0.4 dB |
| All three | -23.0 dB | -0.6 dB |
| All three, gate at -30 dB as well | -49.4 dB | -0.5 dB |

Without a hold time the gate lowers normal speech by about 3.7 dB at a -30 dB threshold, which is why the default
hold is 50 ms.

## Test

```
cargo test --release --manifest-path crates/denoise/Cargo.toml
cargo run --release --manifest-path crates/denoise/Cargo.toml --example rnproc -- in.f32 out.f32 --stream
```

`rnproc` reads and writes raw mono 48 kHz f32 files. Options: `--stream` (use `NoiseSuppressor` instead of whole
frames), `--strength N`, `--gate DB`, `--hold MS`.

## Licence

RNNoise and its model are BSD 3-clause; see `COPYING`. The files this port follows are copyright Jean-Marc
Valin, the Xiph.Org Foundation, Mozilla, Amazon, Gregor Richards, CSIRO, Octasic Inc. and Mark Borgerding. The port keeps that licence. An app that ships it has to
include the copyright notice and licence text, for example on an About or licences page.
