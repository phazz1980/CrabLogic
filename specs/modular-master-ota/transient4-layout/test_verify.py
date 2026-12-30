"""Negative layout checks: ensure valid-looking but unsafe maps are rejected."""
import tempfile
import unittest
from pathlib import Path
import verify


class LayoutTests(unittest.TestCase):
    def setUp(self):
        self.text = (verify.HERE / "partitions.esp32c6.csv").read_text(
            encoding="utf-8-sig")

    def bad(self, before, after):
        self.assertIn(before, self.text)
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "bad.csv"
            path.write_text(self.text.replace(before, after, 1), encoding="utf-8")
            with self.assertRaises(ValueError):
                verify.geometry("esp32c6", path)

    def test_overlap_duplicate_and_alignment(self):
        self.bad("0x332000, 0x1000", "0x331000, 0x1000")
        self.bad("ota_jrn_b,", "ota_jrn_a,")
        self.bad("0x270000, 0xC0000", "0x270001, 0xC0000")

    def test_preserve_nvs_and_zigbee(self):
        self.bad("0x9000,   0x6000", "0x9000,   0x5000")
        self.bad("zb_storage,  data, fat", "zb_storage,  data, nvs")
        self.bad("zb_fct,      data, fat", "zb_fct,      data, nvs")
        self.bad("data, coredump", "data, nvs")

    def test_reject_lease_as_data_and_wrong_journal(self):
        self.bad("app, ota_1", "data, nvs")
        self.bad("0x42, 0x02", "0x40, 0x00")
        self.bad("0x334000, 0x6000,", "0x334000, 0x6000,encrypted")


if __name__ == "__main__":
    unittest.main()
