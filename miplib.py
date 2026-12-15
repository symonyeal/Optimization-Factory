"""Fetch MIPLIB 2017 instances, uncompressed, with the benchmark list and reference values, for `mip bench`.

    python miplib.py DIR                      # the 240 benchmark instances, benchmark-v2.test, miplib2017-v38.solu
    python miplib.py DIR --names a b          # selected instances only

Downloads run in parallel and skip files already present, so a rerun resumes. DIR/sha256.txt records the
SHA-256 of every uncompressed instance; MIPLIB publishes none, so it pins what a benchmark run read.
"""

import argparse
import gzip
import hashlib
import ssl
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from urllib.request import urlopen

import truststore

SITE = "https://miplib.zib.de"
LIST = "benchmark-v2.test"
SOLU = "miplib2017-v38.solu"
CTX = truststore.SSLContext(ssl.PROTOCOL_TLS_CLIENT)


def get(url):
    with urlopen(url, context=CTX, timeout=600) as r:
        return r.read()


def fetch(d, name):
    """Write DIR/name.mps from the instance page's .mps.gz; return its SHA-256."""
    p = d / f"{name}.mps"
    if not p.exists():
        part = p.with_suffix(".part")
        part.write_bytes(gzip.decompress(get(f"{SITE}/WebData/instances/{name}.mps.gz")))
        part.replace(p)
    h = hashlib.sha256()
    with p.open("rb") as f:
        for b in iter(lambda: f.read(1 << 20), b""):
            h.update(b)
    return h.hexdigest()


def main():
    a = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    a.add_argument("dir", type=Path)
    a.add_argument("--names", nargs="*", help="instance names; default: every name in the benchmark list")
    a.add_argument("--jobs", type=int, default=8, help="parallel downloads")
    o = a.parse_args()
    o.dir.mkdir(parents=True, exist_ok=True)
    for f in (LIST, SOLU):
        if not (o.dir / f).exists():
            (o.dir / f).write_bytes(get(f"{SITE}/downloads/{f}"))
    names = o.names or [l.strip().removesuffix(".gz").removesuffix(".mps") for l in (o.dir / LIST).read_text().split()]
    with ThreadPoolExecutor(o.jobs) as ex:
        hashes = dict(zip(names, ex.map(lambda n: fetch(o.dir, n), names)))
    old = o.dir / "sha256.txt"
    if old.exists():
        for l in old.read_text().splitlines():
            h, n = l.split()
            hashes.setdefault(n.removesuffix(".mps"), h)
    old.write_text("".join(f"{h}  {n}.mps\n" for n, h in sorted(hashes.items())))
    print(f"{len(names)} instances in {o.dir}")


if __name__ == "__main__":
    main()
