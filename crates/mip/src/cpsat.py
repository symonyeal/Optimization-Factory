"""The CP-SAT arm of mip. Reads the integer form of a model as JSON on stdin (crates/mip/src/cpsat.rs)
and prints arm reports {arm, st, z, zb, nodes, secs, x}: a new best point as a limit report without
a bound, at most one per 0.5 s, and the final report last. The race runs this directly, so a killed
arm leaves no solver behind."""

import json
import math
import sys
import time

t0 = time.time()
from ortools.sat.python import cp_model

d = json.load(sys.stdin)
m = cp_model.CpModel()
y = [None if v is not None else m.new_int_var(lo, hi, "") for v, lo, hi in zip(d["fix"], d["l"], d["u"])]
for lo, hi, j, a in d["rows"]:
    e = cp_model.LinearExpr.weighted_sum([y[k] for k in j], a)
    m.add_linear_constraint(e, cp_model.INT_MIN if lo is None else lo, cp_model.INT_MAX if hi is None else hi)
c = d["c"]
if c is not None:
    free = [k for k in range(len(y)) if y[k] is not None and c[k] != 0]
    m.minimize(cp_model.LinearExpr.weighted_sum([y[k] for k in free], [c[k] for k in free]))

s = cp_model.CpSolver()
s.parameters.num_workers = 1
s.parameters.max_time_in_seconds = max(0.0, d["tau"] - (time.time() - t0))
for k, v in d["set"]:
    if not s.parameters.merge_text_format(f"{k}: {v}"):
        sys.exit(f"{d['arm']}: unknown CP-SAT setting {k}: {v}")


def report(st, x, zb=None, nodes=None):
    # z is the model objective of x, so an incumbent replays whether or not c is exact.
    z = d["c0"] + sum(a * v for a, v in zip(d["obj"], x)) if x else None
    out = {"arm": d["arm"], "st": st, "z": z, "zb": zb, "nodes": nodes, "secs": time.time() - t0, "x": x}
    print(json.dumps(out), flush=True)


def values(value):
    return [float(v if v is not None else value(y[k])) for k, v in enumerate(d["fix"])]


class Points(cp_model.CpSolverSolutionCallback):
    last = -math.inf

    def on_solution_callback(self):
        if time.time() - self.last >= 0.5:
            report("limit", values(self.value))
            self.last = time.time()


r = s.solve(m, Points())

found = r in (cp_model.OPTIMAL, cp_model.FEASIBLE)
# Without an exact objective the form decides feasibility only, so OPTIMAL proves nothing.
st = {cp_model.OPTIMAL: "optimal" if c is not None else "limit", cp_model.INFEASIBLE: "infeasible"}
st = st.get(r, "error" if r == cp_model.MODEL_INVALID else "limit")


def z(v):
    return d["z0"] + d["s"] * v / d["f"] if math.isfinite(v) else None


zb = z(s.best_objective_bound) if c is not None and st in ("optimal", "limit") else None
report(st, values(s.value) if found else [], zb, s.num_branches)
