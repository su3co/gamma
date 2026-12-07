"""Plan view of three directional couplers on three silicon strip guides (µm)."""

import math

import gdstk
from gamma_pic import project_root, write_ports

PITCH = 4
WIDTH = 0.45
GAP = 0.22
# (lower rail, parallel length). Nominal optical weights are in three-rail.json.
STAGES = [(0, 8), (1, 5.7), (0, 9.4)]


def main():
    lib = gdstk.Library()
    top = lib.new_cell("photon_walk")
    rails = [[(0, rail * PITCH)] for rail in range(3)]
    x = 2
    for lower, length in STAGES:
        for rail, points in enumerate(rails):
            y = rail * PITCH
            sign = {lower: 1, lower + 1: -1}.get(rail, 0)
            shift = sign * (PITCH - WIDTH - GAP) / 2
            points.append((x, y))
            for i in range(1, 41):
                u = i / 40
                points.append((x + 8 * u, y + shift * (1 - math.cos(math.pi * u)) / 2))
            points.append((x + 8 + length, y + shift))
            for i in range(1, 41):
                u = i / 40
                points.append((x + 8 + length + 8 * u, y + shift * (1 + math.cos(math.pi * u)) / 2))
        x += 16 + length + 2
    ports = []
    for rail, points in enumerate(rails):
        points.append((x, rail * PITCH))
        top.add(*gdstk.FlexPath(points, WIDTH, layer=1).to_polygons())
        for end, pos, angle in [("in", 0, 180), ("out", x, 0)]:
            ports.append(dict(name=f"{end}{rail}", x=pos, y=rail * PITCH,
                              width=WIDTH, orientation=angle, layer=[1, 0]))
    dest = project_root() / "inputs/walk.gds"
    dest.parent.mkdir(exist_ok=True)
    lib.write_gds(dest)
    write_ports(ports)


if __name__ == "__main__":
    main()
