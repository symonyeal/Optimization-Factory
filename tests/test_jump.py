import itertools
import unittest
from types import SimpleNamespace

from did_he_say_jump import LY, jumps, layers, plan, timers


class JumpPlanning(unittest.TestCase):
    def test_shortest_path_keeps_tradeoff_between_wait_and_length(self):
        # The long first leg saves distance overall, but its cooldown is longer.
        parents = {
            "A": [("S", "S", 3)],
            "B": [("S", "S", 1)],
            "T": [("A", "A", 7), ("B", "B", 10)],
        }
        self.assertEqual(jumps("S", "T", parents, 0.1, False)[1], 10)
        wait, distance, path = jumps("S", "T", parents, 0.1, True)
        self.assertEqual((wait, distance, path[0][0]), (1.1, 11, "B"))

    def test_labels_against_exhaustive_paths(self):
        # Three reconvergences expose any loss of alternative fatigue states.
        parents = {}
        for i in range(3):
            parents[2 * i + 1] = [(2 * i, j, d) for j, d in enumerate((1, 5, 10))]
            parents[2 * i + 2] = [(2 * i + 1, j, d) for j, d in enumerate((3, 8))]
        for factor in (0, 0.1, 0.5, 1):
            values = []
            for legs in itertools.product(*parents.values()):
                wait = fatigue = cooldown = 0
                for _, _, d in legs:
                    wait += cooldown
                    f = fatigue - cooldown
                    cooldown = f / 10 if f else 1 + factor * d
                    fatigue = min(300, max(f, 10) * (1 + factor * d))
                values.append((wait, sum(d for _, _, d in legs)))
            wait, distance, _ = jumps(0, 6, parents, factor, True)
            self.assertAlmostEqual(wait, min(values)[0])
            self.assertEqual(distance, min(values)[1])
        self.assertEqual(timers(300, 9, 1), (300, 30))

    def test_cloak_allows_only_one_gate_per_jump(self):
        world = SimpleNamespace(
            pos={s: (x * LY, 0, 0) for s, x in zip("SABT", [0, 3, 8, 13])},
            neighbors={"S": {"A"}, "A": {"B"}},
        )
        depth, _ = layers(world, "S", {"T"}, 5, True, "T")
        self.assertNotIn("T", depth)
        depth, _ = layers(world, "S", {"T"}, 10, True, "T")
        self.assertEqual(depth["T"], 1)

    def test_gate_allowance_and_ranking_policy(self):
        # E has a direct gate. S also reaches high security, at one extra gate.
        world = SimpleNamespace(
            pos={"S": (0,), "E": (LY,)},
            neighbors={"S": {"H"}, "H": {"S", "T"}, "T": {"E", "H"}, "E": {"T"}},
            stations={
                "Source": ("S", (10,)),
                "Entry": ("E", (1,)),
                "Sink": ("T", (0,)),
            },
            security={"S": 0.2, "E": 0.3, "T": 0.9, "H": 0.7},
            region=dict.fromkeys("SEHT", 1),
            gates={("E", "T"): (0,), ("S", "H"): (0,)},
        )
        args = SimpleNamespace(
            start="Source",
            end="Sink",
            reduction=90,
            range=10,
            cloak=False,
            max_extra_gates=0,
            spec_order=False,
            fuel=10000,
        )
        self.assertIn("DOCK: Entry", plan(world, args))
        args.max_extra_gates = 1
        self.assertNotIn("JUMP", plan(world, args))
        args.spec_order = True
        self.assertIn("DOCK: Entry", plan(world, args))
