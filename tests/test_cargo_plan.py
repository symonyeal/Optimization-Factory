import itertools
import unittest
from functools import cache
from types import SimpleNamespace

from cargo_plan import _trips, plan


class Line:
    """One minute per unit of distance. Cargo transfers also take a minute."""

    def __init__(self):
        self.times = {"move_cargo": 60}
        self.world = SimpleNamespace(stations={"A", "B", "C", "D"})

    def leg(self, a, b, ship):
        return SimpleNamespace(seconds=60 * abs(ord(a) - ord(b)), jumps=1, lines=[f"{a} to {b}"])


class Manifest(unittest.TestCase):
    # Reserve space for a waypoint.
    def test_waypoint_space(self):
        result = plan(
            Line(),
            "A",
            "D",
            {"cargo_size": 10},
            {"start_cargo": 15, "waypoints": [{"name": "B", "cargo": 5}]},
        )
        self.assertEqual(
            result,
            [
                "START: A",
                "LOAD: 5.00 m3",
                "A to B",
                "LOAD: 5.00 m3",
                "B to D",
                "UNLOAD: 10.00 m3",
                "[--- TRIP 2 ---]",
                "D to A",
                "LOAD: 10.00 m3",
                "A to D",
                "UNLOAD: 10.00 m3",
                "DONE: 00:14",
                "MOVED: 20.00 m3",
            ],
        )

    # Mandatory visit with no pickup.
    def test_mandatory_visit(self):
        self.assertEqual(
            plan(
                Line(),
                "A",
                "B",
                {"cargo_size": 1},
                {"waypoints": [{"name": "C", "cargo": None}]},
            ),
            ["START: A", "A to C", "C to B", "DONE: 00:03"],
        )

    # Fractional load fills exactly.
    def test_fractional_fill(self):
        result = plan(
            Line(),
            "A",
            "B",
            {"cargo_size": 1},
            {"start_cargo": 0.1, "waypoints": [{"name": "A", "cargo": 0.9}]},
        )
        self.assertEqual(result.count("UNLOAD: 1.00 m3"), 1)
        self.assertEqual(result[-1], "MOVED: 1.00 m3")

    def test_invalid_manifest(self):
        for amount in [-1, float("nan"), float("inf"), False]:
            with self.assertRaises(ValueError):
                plan(Line(), "A", "D", {"cargo_size": 1}, {"start_cargo": amount})

    # Large pickups do not recurse per unit.
    def test_large_pickups(self):
        result = plan(
            Line(),
            "A",
            "D",
            {"cargo_size": 10000},
            {"waypoints": [{"name": "B", "cargo": 1}, {"name": "C", "cargo": 30000}]},
        )
        self.assertEqual(result[-1], "MOVED: 30,001.00 m3")
        self.assertEqual(sum(line.startswith("UNLOAD") for line in result), 4)

    # Fallback conserves all pickups.
    def test_fallback_pickups(self):
        manifest = {"waypoints": [{"name": "B", "cargo": 3}] * 13}
        with self.assertWarns(UserWarning):
            lines = plan(Line(), "A", "D", {"cargo_size": 10}, manifest)
        self.assertEqual(lines.count("UNLOAD: 10.00 m3"), 3)
        self.assertEqual(lines.count("UNLOAD: 9.00 m3"), 1)
        self.assertEqual(lines[-1], "MOVED: 39.00 m3")

    # All small split loads against integer enumeration.
    def test_split_loads(self):
        # Each pickup can transfer any positive integer amount up to free space.
        def leg(a, b):
            return abs(a - b), 1, ()

        @cache
        def exhaustive(left, here, load):
            if not any(left):
                return abs(here) + 1
            choices = []
            if load:
                choices.append(abs(here) + 1 + exhaustive(left, 0, 0))
            for i, q in enumerate(left):
                for units in range(1, min(q, 3 - load) + 1):
                    new = (*left[:i], q - units, *left[i + 1 :])
                    choices.append(abs(here - i - 1) + 1 + exhaustive(new, i + 1, load + units))
            return min(choices)

        for demand in itertools.product(range(1, 5), repeat=3):
            stops = list(enumerate(demand, 1))
            delivered = [0] * 3
            elapsed = 0
            for trip in _trips(leg, 0, 0, stops, 3, 1):
                here = load = 0
                for point, amount in trip:
                    elapsed += abs(point - here) + 1
                    load += amount
                    delivered[point - 1] += amount
                    here = point
                self.assertLessEqual(load, 3)
                elapsed += abs(here) + 1
            self.assertEqual(tuple(delivered), demand)
            self.assertEqual(elapsed, exhaustive(demand, 0, 0), demand)
