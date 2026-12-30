"""Measure four local release ELFs without writing an archive."""
import argparse
import io
from pathlib import Path
import zipfile
import zlib


def measure(root):
    files = sorted(root.glob("stage-*/firmware/*/crab-master-rs.elf"))
    if len(files) != 4 or {p.parent.name for p in files} != {"esp32", "esp32c3", "esp32c6", "esp32s3"}:
        raise ValueError("Expected exactly one ELF per target")
    buffer = io.BytesIO()
    raw = compressed = 0
    with zipfile.ZipFile(buffer, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=6) as archive:
        for path in files:
            data = path.read_bytes()
            compressor = zlib.compressobj(6, zlib.DEFLATED, -15)
            packed = compressor.compress(data) + compressor.flush()
            name = path.parent.name + "/crab-master-rs.elf"
            archive.writestr(zipfile.ZipInfo(name, (2020, 1, 1, 0, 0, 0)), data,
                             compress_type=zipfile.ZIP_DEFLATED, compresslevel=6)
            print(path.parent.name, len(data), len(packed))
            raw += len(data)
            compressed += len(packed)
    print("raw", raw, "deflate6", compressed, "zip", len(buffer.getvalue()))


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("release", type=Path)
    measure(parser.parse_args().release)
