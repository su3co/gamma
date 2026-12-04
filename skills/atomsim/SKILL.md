---
name: atomsim
description: Structures and MEMS (mechanics, vibration modes, electrostatic actuation and pull-in, piezoelectricity, heat, acoustics, reduced-order models for circuits) with atomsim in a gamma project. Use when the project lists [[study]] entries with engine = "atomsim" or the person asks about resonators, suspended waveguides, actuators, membranes, stress, thermal drift or a MEMS device's circuit model.
---

# atomsim in gamma

A study is a JSON file named under `[[study]]` in `gamma.toml`:

```toml
[[study]]
name = "beam"
engine = "atomsim"
file = "studies/beam.json"
generator = "studies/beam.py"   # optional: a script that writes the file
device = "cpu"                  # cpu, cuda:0, vulkan:0, metal:0 or auto
```

The file holds a `model` and a `study`, in SI units (m, kg, s, V, K):

```json
{
  "model": {
    "grid": {"min": [0, 0, 0], "max": [200e-6, 10e-6, 2e-6], "cell": [2.5e-6, 5e-6, 1e-6]},
    "bodies": [{"type": "box", "min": [0, 0, 0], "max": [200e-6, 10e-6, 2e-6], "material": "polysilicon"}]
  },
  "study": {"type": "modal", "n_modes": 4, "fixed": [{"region": {"min": [0, -1, -1], "max": [0, 1, 1]}}]}
}
```

- Bodies are painted in order on a structured grid of bricks: `box` (`min`,
  `max`), `prism` (`polygon`, `span`, `axis`), `cylinder` (`center`,
  `radius`, `span`, `inner_radius`, `axis`), `sphere`. Grid lines snap to the
  flat faces; `cell` is the largest cell (one number or one per axis). Two
  cells across a gap and across a thin beam are the least that gives the
  right field and bending.
- Materials come from the library by name (`silicon`, `si_110`, `si_iso`,
  `polysilicon`, `sio2`, `si3n4`, `aluminum`, `gold`, `copper`, `nickel`,
  `tungsten`, `molybdenum`, `platinum`, `su8`, `pdms`, `aln`, `pzt5h`, `zno`,
  `air`, `water`, `vacuum`), or are defined under `model.materials`. Give
  each conductor its own material name so that a region can name it.
- A region is `{"min", "max", "material"}`, each optional; constraints are
  `{"region", "dofs": "xyz"}`; terminals `{"name", "region", "voltage"}`.
- Study types: `static`, `modal`, `harmonic`, `transient`, `electrostatics`,
  `pull_in`, `bias`, `rom`, `piezo` (`static`, `modal`, `admittance`),
  `thermal`, `joule`, `acoustic` (`modal`, `harmonic`).

The Python package writes the same file: build the model, then call any
study function with `device="spec"` and save it, which is what a generator
script does:

```python
import atomsim as am
model = am.Model(cell=[2.5e-6, 5e-6, 1e-6])
model.add(am.Box([0, 0, 0], [200e-6, 10e-6, 2e-6]), "polysilicon")
am.modal(model, [am.Fixed(am.where(x=0))], n_modes=4, device="spec").save("studies/beam.json")
```

## Tools

`study_list`, `study_view` (what the file contains, without running it),
`study_run` (waits; returns tables and plots: frequencies, masses,
capacitances, the pull-in curve, bias sweeps, the response at each probe),
`study_results` (the latest run, the files it left and its `fields`),
`study_field` (one plane of a field: the range of the values and where the
largest is; `index` picks a mode, `part` one of `magnitude x y z`, `normal`
and `position` the plane; `values=true` adds the numbers). `build` with
target `study:<name>` runs the generator. `engines_list` says whether
atomsim is installed here (`pip install atomsim` in the project's Python
environment installs it).

From a terminal: `gamma study NAME --field modes --cut index=1 --cut part=z`
prints the same for the latest run.

A run keeps `results.json` (scalars and small tables), `log.txt` and
`fields/` (`.npy` arrays, `fields.vtk` for ParaView) under
`results/studies/<name>/<run>/`. Read arrays with NumPy:
`atomsim.Result.load("results/studies/beam/<run>/fields", "studies/beam.json")`.

## With the other engines

- **Into a circuit**: a `rom` study reduces a device to its modes, their
  Coriolis coupling and the capacitance matrix of its terminals with its
  derivatives. `atomsim.circuits.rom_netlist("results/studies/<name>/<run>/results.json", name="mems")`
  writes it as a SPICE subcircuit that an electronsim study includes
  (`.include`): bias, drive, amplifiers and noise are then a circuit problem.
  A single resonance seen from one electrode is a Butterworth-Van Dyke
  branch (`bias` with `motional`, or `atomsim.circuits.bvd_fit` on a piezo
  admittance).
- **With light**: a suspended waveguide, a tunable gap or a membrane is
  mechanics here and optics in lightsim. Solve the displacement at the drive
  here, move the geometry of the lightsim simulation by it, and run that.

State the mesh and the expected run time before a large study; the CPU runs
models of a few hundred thousand nodes in seconds to minutes, larger ones
belong on a GPU (`device: auto` takes the one the machine has; `cuda:0`,
`vulkan:0` and `metal:0` name it).
