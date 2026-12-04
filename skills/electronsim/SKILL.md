---
name: electronsim
description: Electronic circuits (SPICE netlists: operating point, DC sweeps, small-signal, transient, noise, transmission lines, S-parameter blocks, formula sources) with electronsim in a gamma project. Use when the project lists [[study]] entries with engine = "electronsim" or the person asks about drivers, read-out amplifiers, heater or modulator electronics, signal integrity of traces, or the circuit around a MEMS or photonic device.
---

# electronsim in gamma

A study is a SPICE netlist with its analyses, named under `[[study]]` in
`gamma.toml`:

```toml
[[study]]
name = "driver"
engine = "electronsim"
file = "studies/driver.cir"
```

```spice
heater driver
.param vdrive=5
Vdrv drv 0 pulse(0 {vdrive} 1u 10n 10n 40u 80u)
Rout drv pad 50
Cpad pad 0 2n
Rheater pad 0 400
.tran 100n 20u
.print tran v(pad)
.end
```

The first line is the title. Elements: R C L K (coupling), V I (dc, ac,
pulse, sin, pwl, exp), E G F H (controlled sources, also `value=`, `poly(n)`,
`table`), B (formula sources: `V = ...`, `I = ...`, `Q = ...` of node
voltages `v(a)`, `v(a,b)` and currents `i(vname)`), T (ideal transmission
line: `z0=`, `td=`), Y blocks from Touchstone files
(`Yname p1 n1 p2 n2 ... file="x.s2p"`), D Q M (diode, bipolar, MOSFET level
1), S (switch), N (a device of a compact model compiled from Verilog-A: an
OSDI library loaded with `.osdi FILE`, whose modules are model types), X with
`.subckt`, `.model`, `.param`, `.func`, `.include`, `.lib`, and
`.if`/`.else`/`.endif`. Analyses: `.op`, `.dc`, `.ac`, `.tran`, `.noise`,
`.tf`, `.pz` (poles and zeros: `.pz v(out) vin`), `.sp`. Values take SPICE suffixes (`k`, `meg`, `u`, `n`, `p`, `f`);
`{...}` is an expression of the parameters.

S-parameters of a circuit: write its ports as voltage sources with
`portnum N` (and `z0 R` when the reference is not 50 ohm) and add
`.sp dec 20 10meg 10g`; the result has the signals `s11`, `s21`, ...:

```spice
V1 in 0 dc 0 portnum 1
V2 out 0 dc 0 portnum 2
.sp dec 20 10meg 10g
```

`.print`, `.plot`, `.save` or `.probe` name the signals to show
(`.print ac v(out)`); without them gamma draws the node voltages of the
circuit itself that vary most. Every signal is in the run's `results.json`
either way.

## Tools

`study_list`, `study_view` (title, element counts, subcircuits, analyses),
`study_run` (waits; returns the operating point as a table and each sweep as
a plot: frequency responses in dB against log10 of the frequency, transients
against time, noise densities), `study_results`. `engines_list` says whether
electronsim is installed here (`pip install electronsim` in the project's
Python environment installs it).

A run keeps `results.json` (every table: `names`, `sweep`, `data`, `imag`
for complex signals, `meta`) and `log.txt` under
`results/studies/<name>/<run>/`.

## With the other engines

- **A MEMS device in the circuit**: `.include` the subcircuit atomsim writes
  from a `rom` study (see the atomsim skill). Its pins are the device's
  terminals and the rotation rate of the chip; the quality factor of each
  mode is a subcircuit parameter (`X1 ... gyro q0=1000 q1=1000`). The noise
  analysis then holds the Brownian noise of the structure with the noise of
  the electronics.
- **S-parameters**: a block from a Touchstone file (measured, from lightsim
  for an RF line or a modulator electrode, or from another tool) is a `Y`
  element; `export_sparams` writes a lightsim run's S-parameters as
  Touchstone.
- **A resonance at an electrode**: a Butterworth-Van Dyke branch (series R,
  L, C beside C0) from atomsim's `bias` study or piezo admittance.

A transient of a high-Q resonator needs about 200 steps per period (the
trapezoidal rule shifts a resonance by (2 pi / steps)^2 / 12 of its
frequency); prefer the small-signal analysis for narrow resonances.
