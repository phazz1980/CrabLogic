"""Validate the independent transient4-v1 candidate, never write a device."""
import argparse
import csv
import hashlib
import importlib.util
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
FLASH = 4 * 1024 * 1024
SECTOR = 0x1000
LEASE = 0xC0000
FIXED = {
    "otadata": ("data", "ota", 0x2000),
    "ota_jrn_a": ("0x42", "0x01", 0x1000),
    "ota_jrn_b": ("0x42", "0x02", 0x1000),
    "ota_anchor": ("data", "nvs", 0x6000),
}
LEGACY_CHIPS = ("esp32c6", "esp32c3")


def require(ok, message):
    if not ok:
        raise ValueError(message)


def parse(path):
    rows = {}
    cursor = 0x9000
    with path.open(encoding="utf-8-sig", newline="") as src:
        for raw in csv.reader(src):
            if not raw or raw[0].lstrip().startswith("#"):
                continue
            require(len(raw) == 6, f"{path}: bad row: {raw}")
            name, kind, subtype, offset, size, flags = map(str.strip, raw)
            start, length = int(offset, 0), int(size, 0)
            require(name and len(name.encode()) <= 16 and name not in rows,
                    f"{path}: duplicate/invalid name {name}")
            require(start == cursor and length > 0 and length % SECTOR == 0,
                    f"{path}: gap, overlap or invalid sector length at {name}")
            require(start % SECTOR == 0 and
                    (kind != "app" or start % 0x10000 == 0),
                    f"{path}: alignment at {name}")
            require(flags == "", f"{path}: unexpected flags at {name}")
            rows[name] = (kind, subtype, start, length, flags)
            cursor = start + length
    require(cursor == FLASH, f"{path}: does not fill physical 4 MiB")
    return rows


def geometry(chip, path):
    old = parse(ROOT / "firmware" / chip / "partitions.csv")
    new = parse(path)
    preserved = ("nvs", "phy_init", "coredump")
    if chip == "esp32c6":
        preserved += ("zb_storage", "zb_fct")
    for name in preserved:
        require(new[name] == old[name], f"{chip}: moved/changed preserved {name}")
    require(set(new) == set(preserved) | set(FIXED) |
            {"ota_0", "ota_1", "crabmod"}, f"{chip}: unexpected partition")
    require(new["ota_0"] == ("app", "ota_0", *old["factory"][2:]),
            f"{chip}: main geometry changed")
    require(new["ota_1"] == ("app", "ota_1", old["crabmod"][2], LEASE, ""),
            f"{chip}: incompatible transient lease")
    for name, (kind, subtype, size) in FIXED.items():
        row = new[name]
        require(row[:2] == (kind, subtype) and row[3] == size,
                f"{chip}: incompatible {name}")
    require(new["crabmod"][:2] == old["crabmod"][:2] and
            new["crabmod"][2] + new["crabmod"][3] ==
            old["crabmod"][2] + old["crabmod"][3], f"{chip}: invalid permanent module pool")
    overhead = sum(size for _, _, size in FIXED.values())
    idle = new["crabmod"][3] + LEASE
    require(old["crabmod"][3] - idle == overhead,
            f"{chip}: wrong accounting")
    print(f"{chip}: main {new['ota_0'][3]} B, recovery {LEASE} B, "
          f"permanent modules {new['crabmod'][3]} B, idle modules {idle} B, "
          f"permanent overhead {overhead} B")
    return new


def load_sdk(idf):
    spec = importlib.util.spec_from_file_location("gen_esp32part", idf)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    module.offset_part_table = 0x8000
    return module


def definitions(table):
    # Compare every decoded field, including numeric type/subtype and flags.
    return [(e.name, e.type, e.subtype, e.offset, e.size,
             e.encrypted, e.readonly) for e in table]


def sdk_roundtrip(path, idf_path, tmp):
    idf = load_sdk(idf_path)
    binary_path = tmp / f"{path.stem}.bin"
    decoded_path = tmp / f"{path.stem}.decoded.csv"
    command = [sys.executable, str(idf_path), "--offset", "0x8000",
               "--flash-size", "4MB", "--quiet"]
    subprocess.run(command + [str(path), str(binary_path)], check=True)
    subprocess.run(command + [str(binary_path), str(decoded_path)], check=True)
    expected = idf.PartitionTable.from_csv(path.read_text(encoding="utf-8-sig"))
    expected.verify()
    expected.verify_size_fits(FLASH)
    binary = binary_path.read_bytes()
    actual = idf.PartitionTable.from_binary(binary)
    actual.verify()
    actual.verify_size_fits(FLASH)
    decoded_csv = idf.PartitionTable.from_csv(decoded_path.read_text(encoding="utf-8-sig"))
    require(len(binary) == 3072 and actual.to_binary() == binary == expected.to_binary(),
            f"{path.name}: SDK exact bytes differ")
    require(definitions(actual) == definitions(expected) == definitions(decoded_csv),
            f"{path.name}: decoded offsets/type/subtype/size/flags differ")
    print(f"{path.name}: {len(actual)} partitions, {len(binary)} bytes, "
          f"SHA256 {hashlib.sha256(binary).hexdigest()}, CLI+SDK exact roundtrip")


def artifact(label, path, capacity):
    data = path.read_bytes()
    require(len(data) <= capacity, f"{label}: exceeds capacity")
    print(f"{label}: {len(data)} B, spare {capacity-len(data)} B, "
          f"SHA256 {hashlib.sha256(data).hexdigest()} ({path})")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--idf", type=Path, required=True)
    parser.add_argument("--chip", choices=LEGACY_CHIPS, default="esp32c6")
    parser.add_argument("--main", type=Path, action="append", default=[])
    parser.add_argument("--recovery", type=Path, action="append", default=[])
    args = parser.parse_args()
    path = HERE / f"partitions.{args.chip}.csv"
    entries = geometry(args.chip, path)
    # Use system TEMP configured on D: by caller. Temporary .bin/.csv are
    # local verification artifacts only, never flashed or tracked.
    with tempfile.TemporaryDirectory(prefix="transient4-layout-") as directory:
        sdk_roundtrip(path, args.idf.resolve(), Path(directory))
    for image in args.main:
        artifact("main", image, entries["ota_0"][3])
    for image in args.recovery:
        artifact("recovery", image, entries["ota_1"][3])


if __name__ == "__main__":
    main()
