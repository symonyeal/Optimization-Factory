"""Capacitated pickup and delivery for the EVE contracts command.

Wagner, Integer Optimization for Quantum Computing, section 3.1, models a
route as a depot cycle. Here the hold changes at both ends of each contract,
so feasibility is checked after each action, including on the return leg.
"""

import json
import math
from dataclasses import dataclass
from decimal import Decimal
from functools import cache

from eve import duration

M = 1_000_000


@dataclass(frozen=True)
class Contract:
    id: int
    issuer: str
    start: str
    end: str
    volume: Decimal
    value: Decimal
    reward: Decimal


def read(path):
    jobs = []
    with path.open(encoding="utf-8") as f:
        for i, line in enumerate(f, 1):
            if not line.strip():
                continue
            row = json.loads(line, parse_float=Decimal)
            if any(
                not isinstance(row[field], (Decimal, int))
                or isinstance(row[field], bool)
                for field in ("m3", "actual_value", "reward")
            ):
                raise ValueError(f"invalid numeric field on contract {i}")
            job = Contract(
                i,
                row["issuer"],
                row["start"],
                row["end"],
                Decimal(row["m3"]),
                Decimal(row["actual_value"]),
                Decimal(row["reward"]),
            )
            if job.value < 0:
                raise ValueError(f"negative cargo value on contract {i}")
            if job.volume > 0 and job.reward > 0:
                jobs.append(job)
    return sorted(jobs, key=lambda c: (c.issuer, c.id))


def plan(router, start, path, config, target_iph=None, max_time=None):
    """Maximize reward, then minimize total elapsed seconds including the return."""
    jobs = read(path)
    move = config["times"]["move_cargo"]
    minimum = config.get("min_isk_per_jump", 0)
    limit = 60 * max_time if max_time is not None else math.inf
    best = None
    answer = ["No Good Contracts"]
    for name, ship in config["ships"].items():
        ehp = ship.get(
            "ehp",
            {"Freighter": 300000, "Deep Space Transport": 60000}.get(ship["type"], 0),
        )
        cap = ship["cargo_size"]
        insured = math.inf
        if ship["type"] != "Blockade Runner" and "max_isk_per_ehp" in config:
            insured = config["max_isk_per_ehp"] * ehp

        @cache
        def leg(a, b, ship=ship):
            if a == b:
                return 0, 0, []
            try:
                route = router.leg(a, b, ship)
            except ValueError:
                return None
            return route.seconds, route.jumps, route.lines

        offers = [c for c in jobs if c.volume <= cap and c.value <= insured]
        for seconds, actions, profit in tours(
            start, offers, leg, cap, insured, move, minimum, limit
        ):
            if target_iph and profit * 3600 < Decimal(str(target_iph * M * seconds)):
                continue
            rank = (-profit, seconds, -ehp, name, actions)
            if best is None or rank < best:
                best = rank
                answer = report(name, start, offers, actions, leg, seconds, profit)
    return answer


def tours(start, jobs, leg, cap, insured, move, minimum, limit):
    """Dynamic program over (station, held mask, delivered mask).

    Every action advances a contract once from unpicked to held to delivered.
    For the same state, only the earliest arrival can improve the reward or
    duration. Return time affects profitability but not the delivery deadline.
    """
    layer = {(start, 0, 0): (0, ())}
    while layer:
        following = {}
        for (at, held, done), (elapsed, actions) in layer.items():
            home = leg(at, start)
            if not held and done and home is not None:
                profit = sum(c.reward for i, c in enumerate(jobs) if done >> i & 1)
                yield elapsed + home[0], actions, profit
            onboard = [c for i, c in enumerate(jobs) if held >> i & 1]
            volume = sum(c.volume for c in onboard)
            value = sum(c.value for c in onboard)
            # Interchangeable contracts have the same effect on every future
            # constraint. Visit just the first available ID for each action.
            seen = set()
            for i, c in enumerate(jobs):
                bit = 1 << i
                if done & bit:
                    continue
                unload = bool(held & bit)
                key = (unload, c.start, c.end, c.volume, c.value, c.reward)
                if key in seen:
                    continue
                seen.add(key)
                stop = c.end if unload else c.start
                trip = leg(at, stop)
                if trip is None:
                    continue
                t = elapsed + trip[0] + move
                if t > limit:
                    continue
                if not unload:
                    if volume + c.volume > cap or value + c.value > insured:
                        continue
                    if minimum:
                        delivery, back = leg(c.start, c.end), leg(c.end, start)
                        if delivery is None or back is None or home is None:
                            continue
                        # Compare an insertion before the return to the direct
                        # return. A shared delivery already aboard adds no leg.
                        extra = trip[1] + delivery[1] + back[1] - home[1]
                        if at == c.start and any(
                            other.end == c.end for other in onboard
                        ):
                            extra = 0
                        if c.reward < minimum * extra:
                            continue
                state = stop, held ^ bit, done | (bit if unload else 0)
                # On a tie, finish local operations before leaving the station.
                candidate = t, (*actions, (stop != at, not unload, i))
                if state not in following or candidate < following[state]:
                    following[state] = candidate
        layer = following


def report(name, start, jobs, actions, leg, seconds, profit):
    at = start
    jumps = 0
    loaded = {}
    volume = Decimal(0)
    lines = [f"SHIP: {name}", f"START: {start}"]
    trip = 1
    delivered = 0
    for _, pickup, i in actions:
        c = jobs[i]
        unload = not pickup
        stop = c.end if unload else c.start
        _, count, travel = leg(at, stop)
        if pickup and not loaded and delivered and (at == start or stop == start):
            trip += 1
            header = [f"[--- TRIP {trip} ---]", f"START: {start}"]
            travel = header + travel if at == start else travel + header
        lines.extend(travel)
        jumps += count
        at = stop
        if unload:
            delivered += 1
            action = "UNLOAD"
            info = f"{jumps - loaded.pop(i)} Jumps"
            volume += c.volume
        else:
            action = "LOAD"
            loaded[i] = jumps
            info = f"{c.reward / M:.2f}M ISK"
        lines.append(f"{action} {c.issuer} (id={c.id}): {info} | {c.volume:,.2f} m3")
    _, count, travel = leg(at, start)
    lines.extend(travel)
    jumps += count
    rate = profit * 3600 / Decimal(str(seconds)) / M if seconds else 0
    lines.extend(
        [
            f"DONE: {duration(seconds)}",
            f"MOVED: {volume:,.2f} m3",
            f"NUM CONTRACTS: {delivered}",
            f"PROFIT: {profit / M:.2f}M",
            f"ISK/M3: {profit / volume:.2f}",
            f"ISK/Jump: {profit / M / max(jumps, 1):.2f}M",
            f"ISK/Hour: {rate:.2f}M",
        ]
    )
    return lines
