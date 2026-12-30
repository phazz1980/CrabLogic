"""Validate candidate layouts and run the ESP-IDF partition generator."""
import argparse
import csv
import importlib.util
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
HERE = Path(__file__).resolve().parent
SIZES = {"legacy4": 4, "legacy4-c6": 4, "ota8": 8, "ota8-c6": 8,
         "ota16": 16, "ota16-c6": 16}
CHIPS = ("esp32", "esp32c3", "esp32s3", "esp32c6")


def read_rows(path):
    with path.open(encoding="utf-8", newline="") as f:
        return [tuple(field.strip() for field in row) for row in csv.reader(f)
                if row and not row[0].lstrip().startswith("#")]


def validate_rows(rows, mib, ota, c6):
    entries = {}
    end = 0x9000
    for row in rows:
        if len(row) != 6:
            raise ValueError(f"Invalid CSV row: {row}")
        name, kind, subtype, offset, size, flags = row
        start, length = int(offset, 0), int(size, 0)
        if name in entries or not name or len(name.encode()) > 16:
            raise ValueError(f"Invalid or duplicate name: {name}")
        if start != end or length <= 0 or start % 0x1000 or length % 0x1000:
            raise ValueError(f"Gap, overlap or sector alignment: {name}")
        if kind == "app" and start % 0x10000:
            raise ValueError(f"App alignment: {name}")
        entries[name] = (kind, subtype, start, length, flags)
        end = start + length
    if end != mib * 1024 * 1024:
        raise ValueError("Layout does not fill declared flash capacity")
    if ("zb_storage" in entries) != c6 or ("zb_fct" in entries) != c6:
        raise ValueError("Incorrect Zigbee partition selection")
    for name, subtype, size in (("nvs", "nvs", 0x6000),
                                ("phy_init", "phy", 0x1000),
                                ("coredump", "coredump", 0x10000)):
        if name not in entries or entries[name][:2] != ("data", subtype) or entries[name][3] != size:
            raise ValueError(f"Invalid required partition: {name}")
    if c6:
        for name, size in (("zb_storage", 0x10000), ("zb_fct", 0x1000)):
            if entries[name][:2] != ("data", "fat") or entries[name][3] != size:
                raise ValueError(f"Invalid Zigbee partition: {name}")
    if ota:
        for name, kind, subtype in (("ota_0", "app", "ota_0"),
                                    ("ota_1", "app", "ota_1"),
                                    ("otadata", "data", "ota"),
                                    ("sysmeta", "0x42", "0x00"),
                                    ("sysmod", "0x41", "0x00"),
                                    ("crabmod", "0x40", "0x00")):
            if name not in entries or entries[name][:2] != (kind, subtype):
                raise ValueError(f"Missing or invalid {name}")
        if entries["ota_0"][3] != entries["ota_1"][3]:
            raise ValueError("Unequal OTA slots")
        if entries["otadata"][3] != 0x2000 or entries["sysmeta"][3] < 0x4000:
            raise ValueError("Insufficient metadata")
        if mib == 16:
            expected = 0x16f000 if c6 else 0x1e0000
            if entries["crabmod"][3] != expected or "reserved" not in entries:
                raise ValueError("16 MiB layout requires legacy-sized mapping and reserved space")
            if entries["reserved"][:2] != ("0x43", "0x00"):
                raise ValueError("Invalid reserved partition type")
    elif "factory" not in entries or "otadata" in entries:
        raise ValueError("Invalid legacy layout")
    return entries


def load_idf(path):
    spec = importlib.util.spec_from_file_location("gen_esp32part", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    module.offset_part_table = 0x8000
    return module


def validate_all(idf_path):
    idf = load_idf(idf_path)
    for name, mib in SIZES.items():
        path = HERE / f"{name}.csv"
        rows = read_rows(path)
        validate_rows(rows, mib, name.startswith("ota"), name.endswith("-c6"))
        table = idf.PartitionTable.from_csv(path.read_text(encoding="utf-8"))
        table.verify()
        table.verify_size_fits(mib * 1024 * 1024)
        binary = table.to_binary()
        decoded = idf.PartitionTable.from_binary(binary)
        decoded.verify()
        if decoded.to_binary() != binary:
            raise ValueError(f"IDF binary round trip failed: {name}")
        if name.startswith("legacy"):
            chips = ("esp32c6",) if name.endswith("-c6") else CHIPS[:-1]
            for chip in chips:
                original = ROOT / "firmware" / chip / "partitions.csv"
                if read_rows(original) != rows:
                    raise ValueError(f"Legacy differs from {original}")
        print(f"{name}: IDF verified, {len(table)} partitions, {len(binary)} binary bytes")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--idf", type=Path, required=True, help="Path to ESP-IDF gen_esp32part.py")
    validate_all(parser.parse_args().idf)
