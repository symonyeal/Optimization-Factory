"""Retrieve the seven E instances from the pinned upstream revision."""

from hashlib import sha256
from pathlib import Path
from urllib.request import urlopen

REV = "16d3499799ab7aa7bc3f11a5eaf8604947389462"
URL = f"https://raw.githubusercontent.com/NeiH4207/evrp-python/{REV}/benchmarks/"
for line in Path("data/evrp.sha256").read_text().splitlines():
    digest, name = line.split()
    if not name.startswith("evrp-2019/E-"):
        continue
    path = Path("data/fetched") / name
    if path.exists() and sha256(path.read_bytes()).hexdigest() == digest:
        continue
    with urlopen(URL + name, timeout=30) as response:
        data = response.read()
    if sha256(data).hexdigest() != digest:
        raise ValueError(name)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data)
    print(name)
