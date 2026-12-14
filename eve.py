"""Shared reader for the SCBench EVE Static Data Export. Positions are metres."""

import bz2
import csv
import hashlib
import json
import math
import os
from collections import defaultdict
from functools import cached_property
from pathlib import Path


def security_text(value):
    return f"{value:.1f}"


def duration(seconds):
    h, m = divmod(math.ceil(seconds / 60), 60)
    return f"{h:02d}:{m:02d}"


def xyz(row):
    return tuple(float(row[k]) for k in "xyz")


class Universe:
    def __init__(self, path):
        self.path = Path(path)
        self.pos = {}
        self.security = {}
        self.region = {}
        names = {}
        for r in self.rows("mapSolarSystems"):
            name = r["solarSystemName"]
            names[r["solarSystemID"]] = name
            self.pos[name] = xyz(r)
            self.security[name] = float(r["security"])
            self.region[name] = int(r["regionID"])
        self.names = names
        self.stations = {
            r["stationName"]: (names[r["solarSystemID"]], xyz(r))
            for r in self.rows("staStations")
        }
        self.neighbors = defaultdict(set)
        for r in self.rows("mapSolarSystemJumps"):
            a, b = (names[r[k + "SolarSystemID"]] for k in ("from", "to"))
            self.neighbors[a].add(b)
            self.neighbors[b].add(a)

    def rows(self, table):
        with bz2.open(
            self.path / (table + ".csv.bz2"), "rt", encoding="utf-8-sig"
        ) as f:
            yield from csv.DictReader(f)

    @cached_property
    def gates(self):
        # A caller-owned cache avoids repeatedly decompressing the celestial catalogue.
        cache = os.getenv("EVE_GATE_CACHE")
        index = None
        if cache:
            with (self.path / "mapDenormalize.csv.bz2").open("rb") as f:
                index = Path(cache) / (
                    hashlib.file_digest(f, "sha256").hexdigest() + ".json"
                )
        if index and index.exists():
            rows = json.loads(index.read_text(encoding="utf8"))
        else:
            rows = [
                (
                    r["solarSystemID"],
                    r["itemName"].removeprefix("Stargate (").removesuffix(")"),
                    xyz(r),
                )
                for r in self.rows("mapDenormalize")
                if r["groupID"] == "10"
            ]
            if index:
                index.parent.mkdir(parents=True, exist_ok=True)
                tmp = index.with_suffix(f".{os.getpid()}.tmp")
                tmp.write_text(json.dumps(rows), encoding="utf8")
                tmp.replace(index)
        gates = {(self.names[i], n): tuple(p) for i, n, p in rows}
        if any(
            (a, b) not in gates
            for a, neighbors in self.neighbors.items()
            for b in neighbors
        ):
            raise ValueError("missing stargate coordinates")
        return gates
