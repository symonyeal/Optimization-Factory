"""SCBench EVE hauling. Search arrival gates, since arrival position changes the next warp."""

import argparse
import math
import sys
from collections import deque
from dataclasses import dataclass
from functools import lru_cache
from heapq import heappop, heappush
from pathlib import Path

import yaml

from eve import Universe, duration, security_text

AU = 149597870700


@dataclass
class Leg:
    seconds: float
    jumps: int
    lines: list[str]


def positive(x, zero=False):
    if (
        isinstance(x, bool)
        or not isinstance(x, (float, int))
        or not math.isfinite(x)
        or x < 0
        or (not zero and x == 0)
    ):
        raise ValueError("invalid numeric parameter")
    return x


def warp(distance, align, top, speed):
    """Elapsed seconds including alignment. At zero top speed use a 1 m/s dropout floor."""
    if not distance:
        return 0.0
    decel = min(speed / 3, 2)
    cruise = AU * (1 + speed / decel)
    peak = min(speed * AU, distance * speed * decel / (speed + decel))
    drop = min(top / 2, 100) or 1
    return align + max(
        0.0,
        math.log(peak / speed) / speed
        + math.log(peak / drop) / decel
        + max(0, distance - cruise) / (speed * AU),
    )


class Router:
    def __init__(self, world, times):
        self.hops = lru_cache(maxsize=32)(self.hops)
        self._leg = lru_cache(maxsize=4096)(self._leg)
        self.world = world
        self.times = times
        self.dock = positive(times["dock"])
        self.gate = positive(times["gate"])
        self.high = {n for n, x in world.security.items() if x >= 0.5}

    def location(self, name):
        if name in self.world.stations:
            return self.world.stations[name]
        if name not in self.world.pos:
            raise ValueError(f"unknown location {name}")
        return name, None

    def leg(self, start, end, ship):
        return self._leg(
            start,
            end,
            positive(ship["align"]),
            positive(ship["top_speed"], True),
            positive(ship["warp_speed"]),
            ship.get("type") == "Freighter",
        )

    def hops(self, end, safe):
        """Reverse BFS on the relaxed system graph bounds remaining gate charges."""
        q = deque([end])
        hops = {end: 0}
        while q:
            a = q.popleft()
            for b in self.world.neighbors[a]:
                if b not in hops and (not safe or b in self.high):
                    hops[b] = hops[a] + 1
                    q.append(b)
        return hops

    def _leg(self, start, end, align, top, speed, freighter):
        a, origin = self.location(start)
        b, finish = self.location(end)
        w = self.world
        if start == end:
            return Leg(0.0, 0, [])
        safe = freighter and a in self.high and b in self.high
        hops = self.hops(b, safe)
        if a not in hops and safe:
            hops = self.hops(b, False)
        if a not in hops:
            raise ValueError(f"no route from {a} to {b}")
        lines = []
        elapsed = 0.0
        if origin is None:
            if not w.neighbors[a]:
                raise ValueError("system has no gates")
            origin = w.gates[a, min(w.neighbors[a])]
        else:
            lines.append("UNDOCK")
            elapsed = self.dock
        root = (a, "")
        costs = {root: elapsed}
        parent = {}
        heap = [(elapsed, elapsed, root)]
        best = math.inf
        while heap:
            bound, t, state = heappop(heap)
            if bound >= best:
                break
            if t != costs[state]:
                continue
            u, prev = state
            pos = w.gates[state] if prev else origin
            if u == b:
                total = (
                    t
                    if finish is None
                    else t + self.dock + warp(math.dist(pos, finish), align, top, speed)
                )
                if total < best:
                    best, last = total, state
                continue
            for v in w.neighbors[u]:
                if v not in hops:
                    continue
                wait = 21600 if u == "Zarzakh" and prev and v != prev else 0
                # The lock restricts gate use, so travel to the gate overlaps it.
                travel = warp(math.dist(pos, w.gates[u, v]), align, top, speed)
                arrival = t + max(wait, travel) + self.gate
                node = (v, u)
                if arrival < costs.get(node, math.inf):
                    costs[node] = arrival
                    parent[node] = state
                    heappush(heap, (arrival + hops[v] * self.gate, arrival, node))
        if not math.isfinite(best):
            raise ValueError("no route")
        path = [last[0]]
        while last in parent:
            last = parent[last]
            path.append(last[0])
        if len(path) > 1:
            lines.append(
                "GO: "
                + " -> ".join(
                    f"{n} ({security_text(w.security[n])})" for n in reversed(path)
                )
            )
        if finish is not None:
            lines.append(f"DOCK: {end}")
        return Leg(best, len(path) - 1, lines)


def main(argv):
    contracts = argv[:1] == ["contracts"]
    p = argparse.ArgumentParser()
    p.add_argument("start")
    p.add_argument("end")
    p.add_argument("--sde", required=True, type=Path)
    p.add_argument("--config", type=Path, required=contracts)
    if contracts:
        p.add_argument("--target-iph", type=float)
        p.add_argument("--max-time", type=int)
    else:
        p.add_argument("--ship")
        p.add_argument("--manifest", type=Path)
        for name in ["align", "top-speed", "warp-speed", "dock-time", "gate-time"]:
            p.add_argument("--" + name, type=float)
    args = p.parse_args(argv[1:] if contracts or argv[:1] == ["plan"] else argv)
    if args.config:
        config = yaml.safe_load(args.config.read_text(encoding="utf8"))
        times = config["times"]
        positive(times["move_cargo"])
        for ship in config["ships"].values():
            positive(ship["cargo_size"])
    else:
        args.align = math.ceil(positive(args.align))
        times = {"dock": args.dock_time, "gate": args.gate_time}
    router = Router(Universe(args.sde), times)
    if contracts:
        from contracts import plan

        lines = plan(
            router, args.start, Path(args.end), config, args.target_iph, args.max_time
        )
    else:
        ship = config["ships"][args.ship] if args.config else vars(args)
        if args.manifest:
            from cargo_plan import plan

            manifest = yaml.safe_load(args.manifest.read_text(encoding="utf8"))
            lines = plan(router, args.start, args.end, ship, manifest)
        else:
            leg = router.leg(args.start, args.end, ship)
            lines = [
                "START: " + args.start,
                *leg.lines,
                "DONE: " + duration(leg.seconds),
            ]
    print("\n".join(lines))


if __name__ == "__main__":
    try:
        main(sys.argv[1:])
    except (KeyError, ValueError, TypeError, OSError, yaml.YAMLError) as e:
        sys.exit(f"invalid plan: {e}")
