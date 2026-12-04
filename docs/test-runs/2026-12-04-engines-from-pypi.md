# The engines installed from PyPI — 2026-12-04

lightsim, atomsim and electronsim 0.1.0 are on PyPI, and each package
installs its command. This record is of gamma running them from a project's
Python environment, and of the three packages as PyPI serves them on four
kinds of machine.

## gamma with the engines of a project's environment

gamma built from source (Linux x86-64). A new virtual environment with

```bash
pip install lightsim==0.1.0 atomsim==0.1.0 electronsim==0.1.0
```

and a copy of `examples/mems-gyroscope` whose `gamma.toml` names that
environment's interpreter under `[python]`. None of the three programs was
on PATH and no `GAMMA_*` variable was set.

| Step | Result |
|---|---|
| `gamma engines` | quantum 0.1.0, atomsim 0.1.0, electronsim 0.1.0, each with the program in the environment's `bin` |
| `gamma study structure --run` (atomsim, CPU) | 5.4 s; modes at 24 904.5 Hz and 26 074.7 Hz, as the example's page gives them |
| `gamma study readout --run` (electronsim) | 0.13 s; operating point and the two sweeps |
| a `[[circuit]]` with lightsim's `hom_dip.json`, run through the hub | finishes; the dip is plotted |

The end-to-end test `engines_of_the_projects_python_environment` does the
same with stand-in programs on Linux and macOS in CI.

## The packages from PyPI on four machines

A new environment on each machine, the three packages installed from PyPI,
then each package's smoke test, its installed command, and its checks on
the CPU and on the machine's GPU.

| Machine | lightsim 0.1.0 | atomsim 0.1.0 | electronsim 0.1.0 |
|---|---|---|---|
| Linux x86-64, Radeon 8065S (Vulkan) | smoke test; `lightsim quantum validate`: 118 cases; device tests on `vulkan:0` | `atomsim validate`: 20 of 20 on the CPU and on `vulkan:0`; its tests | its tests; a sweep on `vulkan:0` equals the CPU's |
| macOS arm64, M4 Pro (Metal) | the same on `metal:0` | 20 of 20 on the CPU, 18 of 18 on `metal:0` (single precision); its tests | its tests |
| Linux x86-64, two RTX PRO 6000 (CUDA, Vulkan) | the same on `cuda:0` and `vulkan:0` | 20 of 20 on the CPU, `cuda:0` and `vulkan:0`; its tests | its tests; a sweep on `vulkan:0` |
| Linux arm64, GB10 (CUDA) | the same on `cuda:0` | 20 of 20 on the CPU and `cuda:0`; its tests | its tests |

Everything passed. The complete test suites ran before the release on the
same machines with the wheels the release workflows had built from the
same commits.

## What the runs found

- **On the GB10 a Vulkan device name could change its meaning.** NVIDIA's
  Vulkan driver for that GPU (arm64, driver 580) stops listing it after
  about a dozen driver instances in one process, and the engines made a new
  instance at every request for the device list: `vulkan:0` then meant the
  next device, the software one. A test session of 23 minutes showed it
  (runs that should have been refused went through, slowly and with the
  right numbers). lightsim 0.1.1, published the same day and checked from
  PyPI on the four machines, takes the list once per process, and so do
  atomsim and electronsim from their next release; gamma is built with
  lightsim 0.1.1, so a hub that runs for days keeps its device names.
  CUDA, the default on that machine, was not affected.
- **Which backend on the GB10.** atomsim's validation suite takes 11 s on
  `cuda:0` and 63 s on `vulkan:0` there; lightsim runs on `cuda:0` only (it
  refuses that GPU through Vulkan at once, with the reason). `auto` takes
  CUDA in both.
