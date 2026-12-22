#!/usr/bin/env python3
"""Guest position error against the deck, from the two logs of the starter_ship_crew scenarios.

Usage: crew_pose_error.py <pose_host.csv> <pose_guest.csv>
"""
import bisect
import csv
import math
import sys


def read(path):
    with open(path, newline="") as f:
        return [{k: float(v) for k, v in row.items()} for row in csv.DictReader(f)]


def truth(guest, times, t):
    """The guest's own position at `t` and its flags, None outside the log."""
    i = bisect.bisect_left(times, t)
    if i == 0 or i >= len(guest) or times[i] - times[i - 1] > 0.1:
        return None
    a, b = guest[i - 1], guest[i]
    u = (t - a["t"]) / max(b["t"] - a["t"], 1e-9)
    return [a[k] + (b[k] - a[k]) * u for k in "xyz"], b["turning"] > 0, b["walking"] > 0


def stats(v):
    if not v:
        return "no samples"
    v = sorted(v)
    p95 = v[max(math.ceil(len(v) * 0.95), 1) - 1]
    return f"{sum(v) / len(v) * 1e3:8.1f} {p95 * 1e3:8.1f} {v[-1] * 1e3:8.1f}  {len(v)}"


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    host, guest = read(sys.argv[1]), read(sys.argv[2])
    times = [r["t"] for r in guest]
    rows = [
        ("displayed, matching time", "shown_t", "xyz", ("x", "y", "z")),
        ("displayed, current time", "t", "xyz", ("x", "y", "z")),
        ("raw snapshot, matching time", "raw_t", "raw", ("raw_x", "raw_y", "raw_z")),
        ("raw snapshot, current time", "t", "raw", ("raw_x", "raw_y", "raw_z")),
    ]
    print("guest position against the deck while the ship turns, mm: mean, p95, max, samples")
    for walking in (False, True):
        for what, time, _, keys in rows:
            errors = []
            for r in host:
                at = truth(guest, times, r[time])
                if at and at[1] and at[2] == walking:
                    errors.append(math.dist(at[0], [r[k] for k in keys]))
            print(f"  {'walking' if walking else 'standing':8} {what:28} {stats(errors)}")


if __name__ == "__main__":
    main()
