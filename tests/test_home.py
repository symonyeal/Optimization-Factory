import unittest

import home

SRC = "docs/BIQMAC.md"
QUOTE = "qof certified 42 against SCIP's 34, the better general-purpose solver, in a shifted geometric mean of 5.81 s"


class Formulas(unittest.TestCase):
    def test_values(self):
        """pct_less and times on the fleet and roads inputs, and quoted numbers as written."""
        self.assertAlmostEqual(home.FORMULAS["pct_less"](869.89, 840.15), 3.4188, places=4)
        self.assertAlmostEqual(home.FORMULAS["times"](27900, 12.5), 2232)
        self.assertEqual(home.value("$1,690"), 1690)
        self.assertEqual(home.value("2.79e+04"), 27900)

    def test_fmt(self):
        """Significant figures, then decimals and thousands commas."""
        self.assertEqual(home.fmt(2232, {"sig": 2}), "2,200")
        self.assertEqual(home.fmt(207.0, {"sig": 2}), "210")
        self.assertEqual(home.fmt(3.4188, {"dp": 1}), "3.4")
        self.assertEqual(home.fmt(78.4, {}), "78")


class Quotes(unittest.TestCase):
    def test_claim_numbers(self):
        """A claim passes only when its quote holds each of its numbers."""
        home.check(SRC, QUOTE, "42 against 34")
        with self.assertRaises(SystemExit):
            home.check(SRC, QUOTE, "42 against 35")
        with self.assertRaises(SystemExit):
            home.check(SRC, QUOTE + " (altered)", "42")

    def test_derived(self):
        """A derived figure's inputs must be quoted; its slot is filled and not checked against the quote."""
        calc = [{"f": "times", "args": ["42", "34"], "dp": 2}]
        self.assertEqual(home.claim("{0} times SCIP", calc, SRC, QUOTE), "1.24 times SCIP")
        with self.assertRaises(SystemExit):
            home.claim("{0} times", [{"f": "times", "args": ["42", "33"]}], SRC, QUOTE)
        with self.assertRaises(SystemExit):
            home.claim("{0} times, 7 more", calc, SRC, QUOTE)

    def test_band_fields(self):
        """Every visible line of a band is checked against the headline quote, the tile included."""
        e = {
            "title": "Max-Cut",
            "use": "x",
            "how": "y",
            "number": "42",
            "unit": "against 34",
            "tile": "against 35",
            "headline_src": SRC,
            "headline_quote": QUOTE,
        }
        with self.assertRaises(SystemExit):
            home.texts(e)
        e["tile"] = "against 34"
        self.assertEqual(home.texts(e)["number"], "42")


if __name__ == "__main__":
    unittest.main()
