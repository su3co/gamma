# Heater-trimmed optical tap

A 12 µm interaction section brings two 500 nm silicon guides to a 300 nm gap.
A resistive strip over the upper guide connects to two contact pads on one
side. The generic gdsfactory kit supplies the optical coupler and heater
rectangles. Follow the metal in **3-D**, then run `driver` in **Studies**.

The driver sweeps 0–1.8 V through 15 Ω of series resistance into a nominal
180 Ω heater. Electronsim took 0.08 s. At 1.8 V it gave 1.66154 V across
the heater and 9.23077 mA delivered, or 15.34 mW. The optical model uses
that operating point with an assumed 3.2 K/mW thermal resistance and
1.6 × 10⁻⁴/K index slope. This adds 0.00785 to the upper guide's effective
index beneath the strip. The thermal resistance is a lumped design assumption.

In **Run**, select `tap`, CPU and Preview. Read the flux spectra at `o3`
(cross) and `o4` (through) in **Results**. At 1550 nm the fraction
o3 / (o3 + o4) was **12.60%** on the 48 nm preview grid and **12.76%** at
32 nm. This ratio compares collected output powers. The dipole excitation
gives the individual fluxes an arbitrary scale.

| Run | CPU time measured | Laptop CPU allowance |
|---|---:|---:|
| Driver DC sweep | 0.08 s | Under a second |
| Optical preview, 6,118 steps | 0.46 s | A few seconds |
| Finer optical grid, 8,921 steps | 1.07 s | Several seconds |

To compare against the cold device, set `BIAS = 0` in `sims/tap_field.py`,
rebuild and repeat on the same grid. At zero bias the finer grid sent
14.34% to the cross port, compared with 12.76% at 1.8 V. The simulation uses the kit's core
polygons, a vertical slab effective index of 2.85, oxide cladding and a
single periodic cell in z. Metal absorption and vertical heat flow are
outside this planar model.

Gamma includes the lightsim FDTD engine. The layout and both optical inputs
ship ready to use. Install the separate driver engine with
`python -m pip install electronsim` in the project environment. Without it
you can inspect the netlist, read the notes and run the optical simulation.
To rebuild after editing the design, install gdsfactory 9 and gamma-pic
(the helper in gamma's `python/` directory).
