"""Writes studies/structure.json: the reduced-order-model study of the gyroscope.

A 300 um silicon proof mass, 25 um thick, hangs on four L-shaped springs so
that it moves along x (drive) and along y (sense). Electrodes face its four
sides across 2 um gaps. The study gives what a circuit needs: the two modes,
their Coriolis coupling and the capacitance matrix with its derivatives.

Run by `gamma build study:structure` (or directly with Python); needs the
atomsim Python package. The file it writes is kept in the repository, so the
study runs without it.
"""

import math
import os
from pathlib import Path

import atomsim as am

um = 1e-6
A, T, G = 300 * um, 25 * um, 2 * um            # side of the proof mass, device layer, electrode gap
LB, WX, WY = 120 * um, 3 * um, 3.06 * um       # spring length; width of the beams that bend in x, in y
LE, WE, AN = 240 * um, 30 * um, 30 * um        # electrode length and width; anchor side
CONDUCTORS = ("anchor", "dp", "dn", "sp", "sn")


def lines(marks, cell):
    """Grid lines through every mark, with cells no larger than `cell`."""
    merged = []
    for v in sorted(marks):
        if not merged or v - merged[-1] > 1e-9:
            merged.append(v)
    out = [merged[0]]
    for a, b in zip(merged, merged[1:]):
        n = max(1, math.ceil((b - a) / cell - 1e-9))
        out.extend(a + (b - a) * (k + 1) / n for k in range(n))
    return out


def gyroscope(cell=8 * um, cell_z=6.25 * um):
    """Each conductor has its own material name, so that a region can name
    it: the moving part is `silicon`, the others `anchor`, `dp`, `dn` (drive
    electrodes at +x and -x), `sp`, `sn` (sense electrodes at +y and -y)."""
    h = A / 2
    si = am.materials.library("silicon")
    model = am.Model(cell=cell)
    model.add(am.Box([-h, -h, 0], [h, h, T]), si)
    xs, ys = [-h, h], [-h, h]
    for sx in (-1, 1):
        for sy in (-1, 1):
            # from a corner of the mass: a beam along y (it bends in x), then a
            # beam along x back over the mass (it bends in y), to an anchor
            x0, x1 = sorted((sx * (h - WX), sx * h))
            y0, y1 = sorted((sy * h, sy * (h + LB)))
            model.add(am.Box([x0, y0, 0], [x1, y1, T]), si)
            xb0, xb1 = sorted((sx * h, sx * (h - LB)))
            yb0, yb1 = sorted((sy * (h + LB), sy * (h + LB + WY)))
            model.add(am.Box([xb0, yb0, 0], [xb1, yb1, T]), si)
            xa0, xa1 = sorted((sx * (h - LB), sx * (h - LB - AN)))
            ya0, ya1 = sorted((sy * (h + LB + WY), sy * (h + LB + WY - AN)))
            model.add(am.Box([xa0, ya0, 0], [xa1, ya1, T]), si.copy(name="anchor"))
            xs += [x0, x1, xb0, xb1, xa0, xa1]
            ys += [y0, y1, yb0, yb1, ya0, ya1]
    for name, axis, s in (("dp", 0, 1), ("dn", 0, -1), ("sp", 1, 1), ("sn", 1, -1)):
        lo, hi = [-LE / 2, -LE / 2, 0], [LE / 2, LE / 2, T]
        lo[axis], hi[axis] = sorted((s * (h + G), s * (h + G + WE)))
        model.add(am.Box(lo, hi), si.copy(name=name))
        # two cells across the gap
        (xs if axis == 0 else ys).extend([lo[axis], hi[axis], s * (h + G / 2)])
        (ys if axis == 0 else xs).extend([-LE / 2, LE / 2])
    pad = 15 * um
    xs += [min(xs) - pad, max(xs) + pad]
    ys += [min(ys) - pad, max(ys) + pad]
    model.set_grid(lines(xs, cell), lines(ys, cell), lines([-10 * um, 0, T, T + 10 * um], cell_z))
    return model


if __name__ == "__main__":
    root = Path(os.environ.get("GAMMA_PROJECT", Path(__file__).resolve().parents[1]))
    fixed = [am.Fixed(am.where(material=n)) for n in CONDUCTORS]
    terminals = [am.Terminal("mass", am.where(material="silicon"))] + [am.Terminal(n, am.where(material=n)) for n in CONDUCTORS]
    spec = am.rom(gyroscope(), fixed, terminals, n_modes=2, device="spec")
    print("wrote", spec.save(root / "studies" / "structure.json"))
