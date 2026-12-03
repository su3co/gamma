"""Writes studies/gyroscope.cir, the circuit model of the structure, from the
latest run of the `structure` study.

`readout.cir` includes that file, so after the structure changes: run the
structure study, then `gamma build study:readout`, then the read-out study.
Needs the atomsim Python package; the file it writes is kept in the
repository, so the read-out runs without it.
"""

import os
from pathlib import Path

import atomsim as am

root = Path(os.environ.get("GAMMA_PROJECT", Path(__file__).resolve().parents[1]))
runs = sorted((root / "results" / "studies" / "structure").glob("*/results.json"))
if not runs:
    raise SystemExit("the structure study has no run yet: run it first (gamma study structure --run)")
netlist = am.circuits.rom_netlist(runs[-1], name="gyro", q=[1000.0, 1000.0], modes=[0, 1])
head = ("* A vibratory rate gyroscope as a circuit: the reduced-order model of the structure study,\n"
        "* written by studies/readout.py with atomsim. Pins: the proof mass, the anchors, the drive\n"
        "* electrodes (+x, -x), the sense electrodes (+y, -y), and the rotation rate of the chip\n"
        "* about x, y, z (1 V is 1 rad/s).\n")
(root / "studies" / "gyroscope.cir").write_text(head + netlist)
print("wrote studies/gyroscope.cir from run", runs[-1].parent.name)
