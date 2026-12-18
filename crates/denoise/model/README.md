# RNNoise model weights

`rnnoise_little.bin` holds the floating-point weights of Xiph's official RNNoise "little" model, in RNNoise's own
weight-blob layout. `src/nnet.rs` embeds it with `include_bytes!` and parses it once per process.

| | |
|---|---|
| Code it belongs to | https://github.com/xiph/rnnoise, commit 70f1d256acd4b34a572f999a05c87bf00b67730d (RNNoise 0.2) |
| Model release | `model_version` 0a8755f8e2d834eff6a54714ecc7d75f9932e845df35f8b59bc52a7cfe6e8b37 |
| Download | https://media.xiph.org/rnnoise/models/rnnoise_data-0a8755f8e2d834eff6a54714ecc7d75f9932e845df35f8b59bc52a7cfe6e8b37.tar.gz (its SHA-256 is the same hash) |
| Source file | `src/rnnoise_data_little.c` in that archive |
| `rnnoise_little.bin` SHA-256 | 168cf2ebf9b788c952705a62a8ca333f91c894eaa61de2c03e0b7e7e64ec2aae |
| Size | 4,590,976 bytes |
| Licence | BSD 3-clause, see `../COPYING` |

To rebuild it:

```
python make_blob.py rnnoise_data_little.c rnnoise_little.bin
```

Only the arrays the floating-point path reads are kept (the int8 copies are left out).
