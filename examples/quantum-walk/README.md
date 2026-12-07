# Three-rail photon walk

Inject one photon into each of the bottom two rails at 1550 nm. The first
coupler mixes them equally. Two more couplers let the pair leave on any of
three rails. In **Layout**, follow the close approaches from left to right.
Rail 0 is at the bottom.

Open **Circuit** and run `arrival-delay` first. This isolates the first
coupler and sweeps the arrival time of the second photon from −24 to +24 ps.
Two different Gaussian bandwidths (30 and 40 GHz rms) leave a small
Hong–Ou–Mandel coincidence floor. Lightsim gave 0.500 at either end and
0.020 at zero delay, for 96% visibility. Change both bandwidths to 30 GHz
and run again to see the equal-spectrum limit.

Run `three-rail` for the whole layout, now with indistinguishable photons.
Its three ideal, lossless couplers have nominal cross powers of 50%, 28%
and 64%. The layout marks their order and approximate interaction lengths.
The circuit assumes equal interstage phase and uses these design weights
directly. Calibrating the weights for fabrication would require a field solve.

| Photons on rails 0, 1, 2 | Probability |
|---|---:|
| 1, 1, 0 | 0.681615 |
| 1, 0, 1 | 0.129024 |
| 0, 1, 1 | 0.072576 |
| 0, 2, 0 | 0.072504 |
| 0, 0, 2 | 0.039200 |
| 2, 0, 0 | 0.005080 |

Allow about a second on a laptop CPU for either run. Each took 0.3 s through
the hub in the CPU check. Install the external quantum engine with
`python -m pip install lightsim` in the project environment. Without it,
Layout, Notes and both circuit documents still open and Circuit shows the
installation command. Only rebuilding the GDS needs gdstk and gamma-pic.
