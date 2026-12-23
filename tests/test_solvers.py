import unittest
from pathlib import Path
from unittest.mock import patch

import solvers
import spinglass


class SolverInputs(unittest.TestCase):
    # Edges are one based and match header.
    def test_edge_header(self):
        for text in ["2 1 0 1 7", "2 1 1 3 7", "2 1 1 1 7", "2 2 1 2 7", "-1 0"]:
            with (
                self.subTest(text=text),
                patch.object(Path, "read_text", return_value=text),
                self.assertRaises(ValueError),
            ):
                solvers.read("graph")

    # Witness covers isolates and has only bits.
    def test_witness(self):
        solvers.validate_witness(3, "001")
        for sides in ["00", "0010", "0x1", [0, 0, 1]]:
            with self.assertRaises(ValueError):
                solvers.validate_witness(3, sides)

    # Missing witness cannot become a target.
    def test_missing_witness(self):
        failed = {"lower": None, "upper": None, "sides": None}
        self.assertFalse(solvers.certified(failed))
        self.assertTrue(solvers.certified({"lower": 0, "upper": 0, "sides": "00"}))
        row = '{"instance":"g","lower":4,"upper":4,"sides":null}'
        with (
            patch.object(Path, "read_text", return_value=row),
            patch.object(Path, "exists", return_value=True),
        ):
            for check in (spinglass.check, spinglass.targets):
                with self.assertRaisesRegex(ValueError, "incumbent"):
                    check(Path("data"))

    # Target requires a recomputed cut.
    def test_recomputed_cut(self):
        graph = (1, [], [], [], [])
        for sides in ["", "x", "00"]:
            row = '{"instance":"g","lower":4,"upper":4,"sides":"' + sides + '"}'
            with (
                patch.object(Path, "read_text", return_value=row),
                patch.object(Path, "exists", return_value=True),
                patch.object(spinglass, "load", return_value=graph),
                self.assertRaisesRegex(ValueError, "binary witness"),
            ):
                spinglass.targets(Path("data"))

    # All core jobs cannot be nested.
    def test_nested_core(self):
        with self.assertRaisesRegex(ValueError, "all-core"):
            solvers.run(None, "qof-auto-par", [], 10, None, {}, {}, jobs=2)
