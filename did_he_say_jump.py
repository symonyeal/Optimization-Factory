"""Jump-freighter planning on EVE static data (SCBench eve_jump_planner)."""

import argparse
import math
from collections import defaultdict, deque
from functools import lru_cache
from pathlib import Path

from eve import Universe, duration, security_text

LY = 9_460_730_472_580_800
POCHVEN = 10000070


def timers(residual, distance, factor):
    """Fatigue and cooldown in minutes, given fatigue after the previous wait."""
    multiplier = 1 + factor * distance
    fatigue = min(300, max(10, residual) * multiplier)
    cooldown = residual / 10 if residual else multiplier
    return fatigue, min(30, cooldown)


def layers(world, start, targets, limit, cloak, stop):
    """BFS layers (Alzalg, §9.3.2). Keep all edges between successive layers.

    One edge is a jump, optionally preceded by one gate. Its origin may differ
    from the docked system. Removing the entire new layer only after processing
    its parents preserves equal-hop alternatives.
    """
    remaining = targets - {start}
    depth = {start: 0}
    parents = defaultdict(list)
    layer = {start}
    while layer and remaining and stop not in depth:
        following = set()
        for u in layer:
            origins = world.neighbors[u] | {u} if cloak else (u,)
            for origin in origins:
                for v in remaining:
                    d = math.dist(world.pos[origin], world.pos[v]) / LY
                    if 0 < d <= limit:
                        parents[v].append((u, origin, d))
                        depth[v] = depth[u] + 1
                        following.add(v)
        layer = following
        remaining -= layer
    return depth, parents


def jumps(start, end, parents, factor, min_wait):
    """Keep labels by (system, residual fatigue), following Ondei et al., pp. 135–137.

    Two prefixes with equal residual fatigue have exactly the same continuations.
    A smaller residual alone cannot justify discarding a label after a fatigue cap.
    In distance mode every prefix uses the same suffix regardless of fatigue.
    """
    if start == end:
        return 0, 0, ()
    edges = defaultdict(list)
    required = {start, end}
    queue = [end]
    while queue:
        v = queue.pop()
        for u, origin, d in parents[v]:
            edges[u].append((v, origin, d))
            if u not in required:
                queue.append(u)
                required.add(u)

    @lru_cache(maxsize=32768)
    def best(u, residual):
        choice = None
        for v, origin, d in edges[u]:
            wait, distance, path = 0, 0, ()
            if v != end:
                fatigue, cooldown = timers(residual, d, factor)
                wait, distance, path = best(v, fatigue - cooldown if min_wait else 0)
                if min_wait:
                    wait += cooldown
            candidate = wait, d + distance, ((v, origin, d), *path)
            if choice is None or candidate < choice:
                choice = candidate
        return choice

    return best(start, 0)


def entrance(world, destination, stations, depth, extra, spec_order, search):
    """Search backward through high-security gates and compare reachable entries."""
    distance = {destination: 0}
    safety = {destination: 0.0}
    successor = {}
    queue = deque([destination])
    entries = []
    while queue:
        v = queue.popleft()
        for u in world.neighbors[v]:
            if round(world.security[u], 1) >= 0.5:
                # BFS finalizes each layer before its predecessors. With equal
                # gate counts choose maximum cumulative security, then name.
                score = safety[v] + (0 if spec_order else world.security[v])
                if u not in distance:
                    distance[u] = distance[v] + 1
                    queue.append(u)
                    safety[u], successor[u] = score, v
                elif distance[u] == distance[v] + 1 and (-score, v) < (
                    -safety[u],
                    successor[u],
                ):
                    safety[u], successor[u] = score, v
            elif u in stations and u in depth:
                entries.append((distance[v] + 1, u, v))
    if not entries:
        raise ValueError("no reachable gate into high security space")
    limit = min(entries)[0] + extra
    # The published examples prioritize jump count and LY inside the gate
    # allowance. The written specification puts the final warp first.
    candidates = []
    for gates, u, v in entries:
        if gates > limit:
            continue
        warp, station = min(
            (math.dist(world.stations[s][1], world.gates[u, v]), s) for s in stations[u]
        )
        priority = (warp, gates, depth[u]) if spec_order else (depth[u],)
        candidates.append((priority, warp, gates, u, v, station))
    best = min(candidates)[0]
    _, _, path, _, _, u, v, station = min(
        (*search(u), warp, gates, u, v, s)
        for priority, warp, gates, u, v, s in candidates
        if priority == best
    )
    route = [u, v]
    while v != destination:
        v = successor[v]
        route.append(v)
    return u, station, route, path


def plan(world, args):
    if args.start not in world.stations or args.end not in world.stations:
        raise ValueError("start and end must name stations")
    start, end = (world.stations[s][0] for s in (args.start, args.end))
    stations = defaultdict(list)
    for station, (system, _) in world.stations.items():
        if (
            system != "Zarzakh"
            and world.region[system] != POCHVEN
            and round(world.security[system], 1) < 0.5
        ):
            stations[system].append(station)
    high = round(world.security[end], 1) >= 0.5
    if not high and end not in stations:
        raise ValueError("invalid jump destination")
    depth, parents = layers(
        world, start, set(stations), args.range, args.cloak, None if high else end
    )
    factor = (100 - args.reduction) / 100

    def search(target):
        return jumps(start, target, parents, factor, args.spec_order)

    if high:
        end, dock, route, path = entrance(
            world, end, stations, depth, args.max_extra_gates, args.spec_order, search
        )
    else:
        if end not in depth:
            raise ValueError("no path within jump range")
        dock, route = args.end, []
        _, _, path = search(end)

    def go(systems):
        return "GO: " + " -> ".join(
            f"{s} ({security_text(world.security[s])})" for s in systems
        )

    lines = [f"START: {args.start}"]
    current = start
    fatigue = cooldown = wait = distance = 0
    for v, origin, d in path:
        lines.append("UNDOCK")
        if current != origin:
            lines.append(go((current, origin)))
        fuel = math.ceil(d * args.fuel / 1000)
        lines.append(f"JUMP {d:.2f} LY: {v} ({fuel}K isotopes)")
        lines.append(f"DOCK: {dock if v == end else min(stations[v])}")
        wait += cooldown
        fatigue, cooldown = timers(fatigue - cooldown, d, factor)
        distance += d
        current = v
    if route:
        lines.extend(("UNDOCK", go(route), f"DOCK: {args.end}"))
    elif not path and args.start != args.end:
        lines.extend(("UNDOCK", f"DOCK: {args.end}"))
    lines.extend(
        (
            "SUMMARY:",
            f"  End Cooldown: {duration(cooldown * 60)}",
            f"  End Fatigue: {duration(fatigue * 60)}",
            f"  Isotopes Used: {math.ceil(distance * args.fuel / 1000):,}K",
            f"  Time Waiting: {duration(wait * 60)}",
            f"  Total LY: {distance:.2f}",
        )
    )
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--start", required=True)
    parser.add_argument("--end", required=True)
    parser.add_argument("--sde", type=Path, required=True)
    parser.add_argument("--range", type=int, choices=range(5, 11), default=10)
    parser.add_argument("--fuel", type=int, default=10000)
    parser.add_argument("--reduction", type=int, default=90)
    parser.add_argument("--cloak", action="store_true")
    parser.add_argument("--max-extra-gates", "-gates", type=int, default=0)
    parser.add_argument(
        "--spec-order",
        action="store_true",
        help="rank high-security entrances by warp and gate count first, then jumps, continuous waiting time and LY",
    )
    args = parser.parse_args()
    if (
        not 1 <= args.fuel <= 10000
        or not 0 <= args.reduction <= 100
        or args.max_extra_gates < 0
    ):
        parser.error(
            "expected fuel 1..10000, reduction 0..100 and nonnegative extra gates"
        )
    try:
        print(plan(Universe(args.sde), args))
    except (ValueError, OSError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
