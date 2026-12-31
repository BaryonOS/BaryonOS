import unittest

from charge_report import summarize


class Charge(unittest.TestCase):
    def setUp(self):
        self.data = [
            "uptime,charge_uAh,health,temp_dC,voltage_uV,usb_online,usb_type,settled_uA,pd_active,orientation,status,input_uA",
            "10,700000,Good,241,4000000,1,USB_PD,500000,1,1,Charging,485000",
            "610,760000,Good,241,4000000,1,USB_PD,500000,1,1,Charging,483000",
            "complete",
        ]

    def test_units(self):
        r = summarize(self.data)[0]
        self.assertEqual(
            (r["mean_net_mA"], r["estimated_gain_mWh"], r["median_input_uA"]),
            (360, 240, 484000),
        )

    def test_change(self):
        self.data[2] = self.data[2].replace("USB_PD", "USB")
        rows = summarize(self.data)
        self.assertEqual(len(rows), 2)
        for row in rows:
            self.assertNotIn("mean_net_mA", row)

    def test_discontinuity(self):
        for old, new in [
            ("610,", "9,"),
            ("760000", "400000"),
            ("Good", "Unknown"),
            ("241", "NA"),
        ]:
            with self.assertRaises(ValueError):
                summarize(self.data[:2] + [self.data[2].replace(old, new), "complete"])
        with self.assertRaises(ValueError):
            summarize(self.data[:-1])

    def test_incomplete_or_duplicate_columns(self):
        for field in ("unused", "input_uA,uptime"):
            data = self.data.copy()
            data[0] = data[0].replace("input_uA", field)
            with self.assertRaises(ValueError):
                summarize(data)

    def test_no_private_columns_or_source_strings_in_output(self):
        data = [self.data[0] + ",private"]
        data += [
            row.replace("USB_PD", "sensitive") + ",private-value"
            for row in self.data[1:3]
        ]
        output = str(summarize(data + ["complete"]))
        self.assertNotIn("private-value", output)
        self.assertNotIn("sensitive", output)
