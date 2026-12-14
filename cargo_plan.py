"""SCBench route manifest planner. Time includes flying and each cargo transfer.

Use resource labels as in Ondei, Ceselli and Trubian, CTW 2023, pp. 135-137.
The state records remaining volumes, current location and occupied hold. A zero
volume is a required visit, while None means the pickup is complete. Each trip
ends at the destination. The number of states is exponential in pickup count.
"""

import warnings
from decimal import Decimal, InvalidOperation
from functools import cache
from math import isfinite

from eve import duration


def volume(value):
    try:
        amount = Decimal(str(0 if value is None else value))
    except InvalidOperation as exc:
        raise ValueError("invalid cargo volume") from exc
    if not amount.is_finite() or amount < 0:
        raise ValueError("cargo must be finite and nonnegative")
    return amount


def _pack(stops, capacity):
    """Next fit in manifest order. This is optimal for a single pickup."""
    free = capacity
    trip = []
    for point, q in stops:
        while q > free:
            if free:
                trip.append((point, free))
                q -= free
            yield trip
            trip = []
            free = capacity
        trip.append((point, q))
        free -= q
    yield trip


class _SearchLimit(Exception):
    pass


def _trips(leg, start, end, stops, capacity, transfer):
    """Bound the number of resource labels and fall back to a feasible packing."""
    if len(stops) < 2:
        yield from _pack(stops, capacity)
        return
    # Bound subset-sum generation and recursion depth before starting the DP.
    if len(stops) <= 12 and sum(q for _, q in stops) <= 50 * capacity:
        try:
            yield from _search(leg, start, end, stops, capacity, transfer)
            return
        except _SearchLimit:
            pass
    warnings.warn("manifest search budget exceeded, using next fit", stacklevel=2)
    yield from _pack(stops, capacity)


def _search(leg, start, end, stops, capacity, transfer):
    names = tuple(p for p, _ in stops)
    demand = tuple(q for _, q in stops)
    # For a fixed set of trips, source-to-trip loads form a transportation
    # problem. At a vertex the positive edges form a forest (add a dummy
    # source for unused capacity). Cutting an edge leaves one side without
    # the dummy, so its flow is a subset sum of demands modulo capacity,
    # or the complement of such a sum. This avoids stepping through m3.
    amounts = {Decimal(0)}
    if sum(demand) > capacity:
        for q in demand:
            amounts |= {(v + q) % capacity for v in amounts}
    amounts |= {capacity - v for v in amounts}
    amounts.remove(0)

    labels = 0

    @cache
    def best(left, here, load, visited, slack):
        nonlocal labels
        labels += 1
        if labels > 25_000:
            raise _SearchLimit
        # A trip key minimizes negative completed visits, loaded warps, then
        # the sequence of names. Compare successive trips in departure order.
        choices = []
        # Two underfilled trips carrying the same source form a cycle
        # through the dummy source. A vertex solution never needs both.
        if (load and (load == capacity or not visited & slack)) or all(
            q is None for q in left
        ):
            seconds, warps, _ = leg(here, end)
            if load:
                seconds += transfer
            tail, keys, trips = (0, (), ())
            if any(q is not None for q in left):
                next_slack = slack | visited if load < capacity else slack
                tail, keys, trips = best(left, end, Decimal(0), 0, next_slack)
            choices.append(
                (seconds + tail, ((0, warps if load else 0, ()), *keys), ((), *trips))
            )

        free = capacity - load
        remaining = sum(v for v in left if v)
        for i, q in enumerate(left):
            if q is None or visited & (1 << i) or (q and not free):
                continue
            point = names[i]
            seconds, warps, _ = leg(here, point)
            if q:
                seconds += transfer
            limit = min(q, free)
            takes = {limit}
            if remaining > free:
                takes.update(v for v in amounts if v < limit)
            for take in sorted(takes, reverse=True):
                new = (*left[:i], q - take if q > take else None, *left[i + 1 :])
                tail, keys, trips = best(
                    new, point, load + take, visited | (1 << i), slack
                )
                if not trips:
                    continue
                count, loaded, route = keys[0]
                key = (
                    count - (take == q),
                    loaded + (warps if load else 0),
                    (point, *route),
                )
                choices.append(
                    (
                        seconds + tail,
                        (key, *keys[1:]),
                        (((point, take), *trips[0]), *trips[1:]),
                    )
                )
        return min(
            choices,
            default=(float("inf"), (), ()),
            key=lambda item: (round(item[0], 9), item[1]),
        )

    try:
        _, _, trips = best(demand, start, Decimal(0), 0, 0)
        return trips
    finally:
        best.cache_clear()


def plan(router, start, end, ship, manifest):
    """Return the operations for a manifest under the configured ship capacity."""
    if not isinstance(manifest, dict):
        raise TypeError("manifest must be a mapping")
    capacity = volume(ship["cargo_size"])
    if capacity <= 0:
        raise ValueError("cargo_size must be positive")
    initial = volume(manifest.get("start_cargo"))
    stops = [(start, initial)] if initial else []
    waypoints = manifest.get("waypoints", [])
    if not isinstance(waypoints, list):
        raise TypeError("waypoints must be a list")
    for p in waypoints:
        if not isinstance(p, dict) or not isinstance(p.get("name"), str):
            raise TypeError("expected waypoint name")
        stops.append((p["name"], volume(p.get("cargo"))))
    total = sum(q for _, q in stops)
    if total > capacity * 100_000:
        raise ValueError("manifest exceeds 100,000 trips")
    transfer = float(router.times["move_cargo"]) if total else 0
    if total and (not isfinite(transfer) or transfer <= 0):
        raise ValueError("move_cargo must be positive")

    @cache
    def leg(a, b):
        if a == b:
            return 0, 0, ()
        route = router.leg(a, b, ship)
        return route.seconds, route.jumps + int(b in router.world.stations), route.lines

    here = start
    seconds = 0
    lines = [f"START: {start}"]
    for i, trip in enumerate(_trips(leg, start, end, stops, capacity, transfer), 1):
        if i > 1:
            lines.append(f"[--- TRIP {i} ---]")
        load = 0
        for point, amount in trip:
            elapsed, _, ops = leg(here, point)
            lines.extend(ops)
            seconds += elapsed
            here = point
            if amount:
                lines.append(f"LOAD: {amount:,.2f} m3")
                load += amount
                seconds += transfer
        elapsed, _, ops = leg(here, end)
        lines.extend(ops)
        seconds += elapsed
        here = end
        if load:
            lines.append(f"UNLOAD: {load:,.2f} m3")
            seconds += transfer
    lines.append(f"DONE: {duration(seconds)}")
    if total:
        lines.append(f"MOVED: {total:,.2f} m3")
    return lines
