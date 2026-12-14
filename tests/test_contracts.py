import io
import json
import unittest
from types import SimpleNamespace
from unittest.mock import Mock

from contracts import plan


def offer(issuer, volume, reward, start="A", end="B"):
    return {
        "issuer": issuer,
        "m3": volume,
        "reward": reward * 1_000_000,
        "actual_value": 200,
        "start": start,
        "end": end,
    }


class Courier:
    def leg(self, a, b, ship):
        return SimpleNamespace(seconds=ship["seconds"], jumps=1, lines=[f"{a} to {b}"])


class Contracts(unittest.TestCase):
    def setUp(self):
        self.config = {
            "times": {"move_cargo": 1},
            "ships": {
                "Small": {
                    "type": "Deep Space Transport",
                    "cargo_size": 10,
                    "seconds": 40,
                }
            },
        }

    def haul(self, *offers, **limits):
        path = Mock()
        path.open.return_value = io.StringIO("\n".join(map(json.dumps, offers)))
        return plan(Courier(), "A", path, self.config, **limits)

    def test_deadline_applies_before_return_and_capacity_is_not_divisible(self):
        result = self.haul(
            offer("One", 8, 8), offer("Two", 5, 5), offer("Three", 5, 6), max_time=1
        )
        self.assertIn("NUM CONTRACTS: 2", result)
        self.assertIn("PROFIT: 11.00M", result)
        self.assertIn("ISK/Jump: 5.50M", result)
        self.assertIn("DONE: 00:02", result)
        self.assertEqual(result.count("A to B"), 1)
        self.assertEqual(result.count("B to A"), 1)

    def test_ehp_capacity_and_blockade_runner_exemption(self):
        self.config["max_isk_per_ehp"] = 0.005
        offers = [offer("X", 5, 4), offer("Y", 5, 5)]
        self.assertIn("PROFIT: 5.00M", self.haul(*offers, max_time=1))
        self.config["ships"]["Fast"] = {
            "type": "Blockade Runner",
            "cargo_size": 10,
            "seconds": 30,
        }
        result = self.haul(*offers, max_time=1)
        self.assertEqual(result[0], "SHIP: Fast")
        self.assertIn("PROFIT: 9.00M", result)

    def test_return_load_shares_return_cost(self):
        self.config["min_isk_per_jump"] = 1_000_000
        result = self.haul(offer("X", 10, 3), offer("Y", 10, 0.5, "B", "A"))
        self.assertIn("PROFIT: 3.50M", result)
        self.assertIn("ISK/Jump: 1.75M", result)
        self.assertEqual(result.count("A to B"), 1)

    def test_duplicate_contracts_keep_their_original_ids(self):
        result = self.haul(offer("X", 20, 1), *[offer("Y", 10, 3)] * 20)
        self.assertIn("NUM CONTRACTS: 20", result)
        self.assertIn("LOAD Y (id=21): 3.00M ISK | 10.00 m3", result)

    def test_no_profitable_contract(self):
        self.assertEqual(
            self.haul(offer("X", 10, 1), target_iph=100), ["No Good Contracts"]
        )

    def test_single_local_contract_cannot_be_paid_twice(self):
        result = self.haul(offer("Local", 1, 1, end="A"))
        self.assertIn("NUM CONTRACTS: 1", result)
        self.assertIn("PROFIT: 1.00M", result)
        self.assertIn("UNLOAD Local (id=1): 0 Jumps | 1.00 m3", result)

    def test_shared_outbound_and_distinct_dropoffs(self):
        result = self.haul(offer("Y", 5, 6), offer("Z", 5, 7, end="C"), max_time=2)
        self.assertIn("PROFIT: 13.00M", result)
        self.assertIn("NUM CONTRACTS: 2", result)
        self.assertEqual(sum(" to " in line for line in result), 3)

    def test_same_cost_contract_tie_uses_issuer_then_file_index(self):
        result = self.haul(
            offer("Zulu", 9, 1), offer("Alpha", 9, 1), offer("Alpha", 9, 1), max_time=1
        )
        self.assertIn("LOAD Alpha (id=2): 1.00M ISK | 9.00 m3", result)

    def test_extra_jumps_charged_once_for_a_shared_stop(self):
        self.config["min_isk_per_jump"] = 1_000_000
        result = self.haul(offer("X", 5, 3), offer("Y", 5, 0.5))
        self.assertIn("PROFIT: 3.50M", result)

    def test_negative_value_cannot_create_extra_capacity(self):
        with self.assertRaises(ValueError):
            self.haul(offer("X", 10, 1) | {"actual_value": -1})
