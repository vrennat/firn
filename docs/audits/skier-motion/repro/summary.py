"""Sums up probe output: python3 -I summary.py DIR, where DIR/*/pose.tsv exists.

One line per case. `knee` is the least spacing of the knees along the hip line in
cm, negative when they have swapped sides. `boot off` is the most an ankle was from
its place on a ski that was still attached, in cm. `ski turn` is the most such a ski
turned in one frame, in degrees. `pole tip` is the most a tip moved in one frame
against the hips, in cm. With contacts run first, it also counts the skiing and
flying frames in which body parts and gear cross.
"""

import math
import pathlib
import sys

PAIRS = (
    "bootL-bootR skiL-skiR legL-legR skiL-armR skiL-legR legL-helmet legR-helmet "
    "legL-poleL legR-poleL bootL-poleL poleL-coat"
).split()


def cross(a, b):
    return (
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    )


def rotate(q, v):
    t = [2 * i for i in cross(q[:3], v)]
    k = cross(q[:3], t)
    return [v[i] + q[3] * t[i] + k[i] for i in range(3)]


def table(path):
    lines = path.read_text().splitlines()
    head = lines[0].split("\t")
    return {int(r[0]): dict(zip(head, r)) for r in (l.split("\t") for l in lines[1:])}


def poses(path):
    for line in path.read_text().splitlines():
        try:
            row = [float(x) for x in line.split()]
        except ValueError:
            continue
        groups = [row[i : i + 8] for i in range(1, len(row), 8)]
        yield int(row[0]), [g[:3] for g in groups], [g[3:7] for g in groups]


def summary(case):
    state = table(case / "state.tsv")
    knee, off, turn, tip = [], [(0, 0)], [(0, 0)], [(0, 0)]
    last = None
    for f, at, q in poses(case / "pose.tsv"):
        hips = [a - b for a, b in zip(at[14], at[17])]
        wide = math.hypot(*hips) or 1
        gap = sum((a - b) * h for a, b, h in zip(at[15], at[18], hips)) / wide
        knee.append((100 * gap, f))
        for ankle, ski, flag in ((16, 23, "attachedL"), (19, 30, "attachedR")):
            if state[f][flag] != "true":
                continue
            seat = [a + b for a, b in zip(at[ski], rotate(q[ski], (0, 0.14, -0.03)))]
            off.append((100 * math.dist(at[ankle], seat), f))
            if last:
                dot = abs(sum(a * b for a, b in zip(q[ski], last[1][ski])))
                turn.append((math.degrees(2 * math.acos(min(1, dot))), f))
        if last:
            for t in (50, 51):
                now = [a - b for a, b in zip(at[t], at[0])]
                was = [a - b for a, b in zip(last[0][t], last[0][0])]
                tip.append((100 * math.dist(now, was), f))
        last = at, q
    text = f"{case.name:10} knee {min(knee)[0]:6.1f} at {min(knee)[1]:3}, swapped "
    text += f"{sum(k < 0 for k, _ in knee):2}"
    for name, v in (("boot off", off), ("ski turn", turn), ("pole tip", tip)):
        text += f" | {name} {max(v)[0]:5.1f} at {max(v)[1]:3}"
    hits = case / "hitsNear.txt"
    if hits.exists():
        count = dict.fromkeys(PAIRS, 0)
        for row in (l.split() for l in hits.read_text().splitlines()):
            if state[int(row[0])]["mode"] in ("Skiing", "Airborne"):
                for name, value in (x.rsplit("=", 1) for x in row[1:]):
                    if name in count and float(value) < 0:
                        count[name] += 1
        text += " | " + " ".join(f"{k}:{n}" for k, n in count.items() if n)
    return text


for path in sorted(pathlib.Path(sys.argv[1]).glob("*/pose.tsv")):
    print(summary(path.parent))
