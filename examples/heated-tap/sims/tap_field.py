"""Draw the planar optical model from the generic-kit cell, in SI units."""

import sys
from pathlib import Path

from gamma_pic import mesh_scale, write_sim

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "layout"))
from tap import GAP, LENGTH, tap

BIAS = 1.8  # V, the last point of studies/driver.cir
R_HEATER, R_OUT = 180, 15  # ohms
THERMAL_RESISTANCE = 3200  # K/W, assumed lumped heater-to-core response
DN_DT = 1.6e-4  # effective-index change per K
N_CORE, N_CLAD = 2.85, 1.444  # vertical slab TE effective index and cladding
UM = 1e-6


def box(name, medium, x0, y0, x1, y1):
    return dict(name=name, medium=medium, shape=dict(type="box",
                min=[x0 * UM, y0 * UM, -UM], max=[x1 * UM, y1 * UM, UM]))


def main():
    cell = tap()
    guides = cell.get_polygons_points(by="tuple", merge=True)[(1, 0)]
    structures = [dict(name=f"guide{i}", medium="core", shape=dict(type="poly_slab",
                       vertices=(points * UM).round(13).tolist(), slab_min=-UM, slab_max=UM))
                  for i, points in enumerate(guides)]
    ports = {p.name: p.center for p in cell.ports if p.port_type == "optical"}
    left, right = ports["o1"][0], ports["o4"][0]
    # Continue the ports through the absorbing boundaries.
    for name, (x, y) in ports.items():
        x0, x1 = (x - 4, x) if x == left else (x, x + 4)
        structures.append(box(name, "core", x0, y - 0.25, x1, y + 0.25))
    y_top = 0.5 + GAP
    structures.append(box("heated section", "warm", 0, y_top - 0.25, LENGTH, y_top + 0.25))
    power = R_HEATER * (BIAS / (R_HEATER + R_OUT)) ** 2
    n_hot = N_CORE + DN_DT * THERMAL_RESISTANCE * power
    freqs = [299792458 / (nm * 1e-9) for nm in (1500, 1525, 1550, 1575, 1600)]
    monitors = []
    for name in ("o3", "o4"):
        x, y = ports[name]
        x = (x + 0.8) * UM
        monitors.append(dict(type="flux", name=name, axis=0, position=x,
                             min=[x, (y - 0.75) * UM, 0], max=[x, (y + 0.75) * UM, 0.1 * UM], freqs=freqs))
    dx = 0.032 * UM * mesh_scale()
    pml = [dict(type="pml", layers=12)] * 2
    write_sim(dict(name="tap", region=dict(min=[(left - 3) * UM, -4 * UM, 0],
                                           max=[(right + 3) * UM, 4.8 * UM, 0.1 * UM]),
                   mesh=dict(type="uniform", dx=[dx, dx, 0.1 * UM]),
                   boundaries=dict(x=pml, y=pml, z=[dict(type="periodic")] * 2),
                   run_time=0.65e-12, background="oxide",
                   media=[dict(name=name, eps=[n * n] * 3) for name, n in
                          [("oxide", N_CLAD), ("core", N_CORE), ("warm", n_hot)]],
                   structures=structures,
                   sources=[dict(type="point_dipole", name="launch", polarization="Ey",
                                 position=[(left - 1) * UM, ports["o1"][1] * UM, 0.05 * UM],
                                 signal=dict(type="gaussian_pulse", freq0=freqs[2], fwidth=3e13))],
                   monitors=monitors), "tap")


if __name__ == "__main__":
    main()
