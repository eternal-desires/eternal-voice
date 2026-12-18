"""Builds rnnoise_little.bin from Xiph's official RNNoise model release.

Usage: python make_blob.py <path to rnnoise_data_little.c> <output .bin>

The source file comes from https://media.xiph.org/rnnoise/models/rnnoise_data-<hash>.tar.gz, where <hash> is the
model_version of the RNNoise repository (0a8755f8e2d834eff6a54714ecc7d75f9932e845df35f8b59bc52a7cfe6e8b37 here,
which is also the tarball's SHA-256). Only the arrays that RNNoise's floating-point path reads are kept. The output
uses RNNoise's own weight blob layout (write_weights.c): per array a 64-byte header ("DNNw", version 0, type, size,
block size, 44-byte name) followed by the data, padded to a multiple of 64 bytes.
"""
import re
import struct
import sys

KEEP = ["conv1_weights_float", "conv1_bias", "conv2_weights_float", "conv2_bias"]
for g in ("gru1", "gru2", "gru3"):
    for part in ("input", "recurrent"):
        KEEP += [f"{g}_{part}_weights_float", f"{g}_{part}_weights_idx", f"{g}_{part}_bias"]
    KEEP.append(f"{g}_recurrent_weights_diag")
KEEP += ["dense_out_weights_float", "dense_out_bias", "vad_dense_weights_float", "vad_dense_bias"]

TYPES = {"float": (0, "f"), "int": (1, "i")}


def main():
    src = open(sys.argv[1], encoding="ascii").read()
    found = {}
    pattern = r"static const (float|int) (\w+)\[(\d+)\] = \{(.*?)\};"
    for m in re.finditer(pattern, src, re.S):
        ctype, name, count, body = m.group(1), m.group(2), int(m.group(3)), m.group(4)
        if name not in KEEP:
            continue
        values = [v for v in re.split(r"[,\s]+", body) if v]
        assert len(values) == count, name
        code, fmt = TYPES[ctype]
        if fmt == "f":
            data = struct.pack(f"<{count}f", *(float(v.rstrip("f")) for v in values))
        else:
            data = struct.pack(f"<{count}i", *(int(v) for v in values))
        found[name] = (code, data)
    missing = [k for k in KEEP if k not in found]
    assert not missing, missing
    with open(sys.argv[2], "wb") as out:
        for name in KEEP:
            code, data = found[name]
            block = (len(data) + 63) // 64 * 64
            out.write(b"DNNw" + struct.pack("<4i", 0, code, len(data), block) + name.encode().ljust(44, b"\0"))
            out.write(data + b"\0" * (block - len(data)))


if __name__ == "__main__":
    main()
