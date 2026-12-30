import unittest
from validate import HERE, read_rows, validate_rows


class LayoutTests(unittest.TestCase):
    def test_candidates(self):
        for name, mib in (("legacy4", 4), ("legacy4-c6", 4), ("ota8", 8),
                          ("ota8-c6", 8), ("ota16", 16), ("ota16-c6", 16)):
            with self.subTest(name=name):
                validate_rows(read_rows(HERE / f"{name}.csv"), mib,
                              name.startswith("ota"), name.endswith("-c6"))

    def test_reject_overlap(self):
        rows = read_rows(HERE / "ota8.csv")
        rows[3] = (*rows[3][:3], "0x280000", *rows[3][4:])
        with self.assertRaises(ValueError):
            validate_rows(rows, 8, True, False)

    def test_reject_app_misalignment(self):
        rows = read_rows(HERE / "ota8.csv")
        rows[2] = (*rows[2][:3], "0x11000", *rows[2][4:])
        with self.assertRaises(ValueError):
            validate_rows(rows, 8, True, False)

    def test_reject_capacity(self):
        with self.assertRaises(ValueError):
            validate_rows(read_rows(HERE / "ota8.csv"), 4, True, False)

    def test_reject_gap(self):
        rows = read_rows(HERE / "ota16-c6.csv")
        rows[8] = (*rows[8][:4], "0x6d9000", rows[8][5])
        with self.assertRaises(ValueError):
            validate_rows(rows, 16, True, True)

    def test_reject_missing_zigbee(self):
        with self.assertRaises(ValueError):
            validate_rows(read_rows(HERE / "ota8.csv"), 8, True, True)

    def test_reject_required_partition_changes(self):
        for name in ("nvs", "phy_init", "coredump", "zb_storage", "zb_fct"):
            rows = read_rows(HERE / "ota8-c6.csv")
            index = next(i for i, row in enumerate(rows) if row[0] == name)
            rows[index] = (rows[index][0], "0x41", *rows[index][2:])
            with self.subTest(name=name), self.assertRaises(ValueError):
                validate_rows(rows, 8, True, True)

    def test_reject_zigbee_size_change(self):
        rows = read_rows(HERE / "ota8-c6.csv")
        index = next(i for i, row in enumerate(rows) if row[0] == "zb_storage")
        rows[index] = (*rows[index][:4], "0xf000", rows[index][5])
        with self.assertRaises(ValueError):
            validate_rows(rows, 8, True, True)

    def test_reject_unequal_slots(self):
        rows = read_rows(HERE / "ota8.csv")
        rows[2] = (*rows[2][:4], "0x270000", rows[2][5])
        with self.assertRaises(ValueError):
            validate_rows(rows, 8, True, False)


if __name__ == "__main__":
    unittest.main()
