# A MEMS gyroscope and its read-out

Two engines in one gamma project: **atomsim** reduces the silicon structure
of a vibratory rate gyroscope to a circuit model, and **electronsim** puts
that model on its board.

Start in **Layout** to see the moving silicon, anchors and two electrode
pairs. In **Studies**, run `structure` first and then `readout`. Both study
inputs and their notes open without either engine. The Studies view identifies
the missing engine. The GDS is a plan view of the boxes in the structure
study and can be regenerated with gdstk.

The structure is a 300 µm proof mass, 25 µm thick, on four L-shaped springs.
It moves along x (the drive mode) and along y (the sense mode); electrodes
face its four sides across 2 µm gaps. When the chip turns about z, the
Coriolis force carries the driven motion into the sense mode, and two charge
amplifiers read the sense electrodes.

```bash
pip install atomsim electronsim  # the two engines, in the project's Python environment or on PATH
gamma engines                    # says which engines are installed, and where
gamma study                      # the two studies
gamma study structure --run      # atomsim, about 15 s on a CPU
gamma study readout --run        # electronsim, a few milliseconds
```

| Study | Engine | File | What it gives |
|---|---|---|---|
| `structure` | atomsim | `studies/structure.json` (written by `studies/structure.py`) | the two modes, their Coriolis coupling, the capacitance matrix of the six conductors with its first and second derivatives along each mode |
| `readout` | electronsim | `studies/readout.cir`, which includes `studies/gyroscope.cir` | the response of the board around the drive resonance at 1 rad/s, and the noise at the amplifier outputs |

`studies/gyroscope.cir` is the link: the SPICE subcircuit that
`atomsim.circuits.rom_netlist` writes from the result of the structure study
(`studies/readout.py` does it, as the generator of the read-out study). Each
mode is a loop whose current is the modal velocity; formula sources carry
the electrostatic forces, the Coriolis coupling and the charge on every
electrode. The files written by the two scripts are kept in the repository,
so both studies run without the atomsim Python package.

## What comes out

Structure (59 x 81 x 9 nodes):

| Quantity | Value |
|---|---|
| drive mode (along x) | 24 905 Hz |
| sense mode (along y) | 26 075 Hz |
| capacitance of a drive electrode to the proof mass | 34.6 fF (parallel plates: 26.6 fF; the rest is the fringing field) |

Read-out, with the proof mass at 10 V and 50 mV of drive on each electrode:

| Quantity | Value |
|---|---|
| drive resonance under bias | 24 764 Hz (the bias softens the mode) |
| signal at the amplifier outputs, on the carrier | 22.8 µV per rad/s |
| noise there | 452 nV/√Hz, which is 1.6 deg/s/√Hz |

Set `ccross=5f` in `readout.cir` for 5 fF of coupling between a drive trace
and the sense trace beside it: the output gains 1.25 mV that no rotation
caused, as much as 55 rad/s would give.

## After changing the structure

```bash
gamma build study:structure      # studies/structure.py writes the study file (needs the atomsim Python package)
gamma study structure --run
gamma build study:readout        # studies/readout.py writes gyroscope.cir from that run
gamma study readout --run
```

Set `[python] interpreter` in `gamma.toml` to an environment that has
atomsim installed.
