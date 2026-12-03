# GPUs of four makes: CUDA, Vulkan and Metal — 2026-12-03

gamma was built from source on four machines and tested on each: the
workspace tests on the CPU, the live run on every GPU against the CPU
(`GAMMA_TEST_DEVICE=<device> cargo test -p gamma-sim --features wgpu
live_run_on_a_gpu`, with `cuda` added for the CUDA devices), and
`scripts/gpu-test.sh` (the fixture against the CPU, then the MMI example of
the quick start: 4.6 million cells, 9000 steps to the shut-off at 1e-5 of
the peak energy). Vulkan and Metal are new in this build; CUDA was there
before.

| Machine | `cargo test --release --workspace --exclude gamma-app` |
|---|---|
| Linux x86-64, AMD Ryzen AI Max+ PRO 495 | passes |
| macOS arm64, Apple M4 Pro | passes |
| Linux arm64, 20 cores, NVIDIA GB10 | passes |
| Linux x86-64, Threadripper 9980X, two RTX PRO 6000 | passes |

## The GPUs against the CPU

Largest relative difference of the flux through the fixture's monitor. Both
runs are in single precision; the order of the sums differs.

| GPU | Device | Live run (test) | `gpu-test.sh` fixture |
|---|---|---|---|
| AMD Radeon 8065S, integrated (Mesa RADV) | `vulkan:0` | 6.3e-9 | 3.6e-8 |
| Apple M4 Pro | `metal:0` | 4.5e-8 | 2.4e-8 |
| NVIDIA GB10 | `cuda:0` | 1.7e-8 | 8.4e-8 |
| NVIDIA RTX PRO 6000 Blackwell | `cuda:0`, `cuda:1` | 1.7e-8 | 8.4e-8 |
| the same card | `vulkan:0` | 6.3e-9 | 3.6e-8 |
| two of these cards | `cuda:0,1` | | 8.4e-8 |

## The MMI example

| Device | Solver time | Gcells/s | The machine's CPU |
|---|---|---|---|
| Radeon 8065S, `vulkan:0` | 15.2 s | 2.72 | 32 threads: 63.7 s, 0.65 |
| M4 Pro, `metal:0` | 30.9 s | 1.34 | 12 threads: 48.5 s, 0.85 |
| GB10, `cuda:0` | 17.2 s | 2.42 | 20 threads: 54.5 s, 0.76 |
| RTX PRO 6000, `cuda:0` | 2.8 s | 14.93 | 128 threads: 99.6 s, 0.42 |
| RTX PRO 6000, `vulkan:0` | 2.9 s | 14.53 | |
| two RTX PRO 6000, `cuda:0,1` | 1.7 s | 24.97 | |

The integrated Radeon and the M4 Pro run the example 4.2 and 1.6 times as
fast as their own CPUs, on the machine gamma itself runs on. Through Vulkan
the RTX card is within 3 % of CUDA.

## What the runs found

- **Two cards differed from one by 2e-3.** The first run of the fixture on
  `cuda:0,1` gave a flux 3.7e-3 off the CPU's where one card was 8e-8 off.
  The CPU engine split into two slabs gave the same number, so the cause
  was in lightsim's plan of a slab and not in a GPU: the fixture's wire is a
  polygon, the normal of its walls is taken from the neighbouring voxels,
  and on the face of a slab the neighbour beyond the cut was taken for
  empty. lightsim 0198ca27 holds the voxel beyond each cut; gamma builds
  with it, and the table above is from that build. Every earlier run split
  over several GPUs with a polygon through a cut carried an error of this
  size.
- **The GB10 does not run through Vulkan.** lightsim's portable backend
  waits a minute for its first submission on the GB10's NVIDIA Vulkan
  driver (arm64, driver 580) and ends with "waiting for NVIDIA GB10: The
  requested Wait timed out". The same wheel's software Vulkan device on
  that machine, and CUDA, work. A CUDA build of gamma lists the card as
  `cuda:0` only, so the set-up view does not offer the device that fails; a
  build without CUDA on such a machine would list `vulkan:0`, and a run on
  it ends with that message.
- **A Mac's CPU and GPU share a name** ("Apple M4 Pro"), and the measured
  throughput was kept by device name: one would have overwritten the
  other's estimate. It is now kept by interface and name for Vulkan and
  Metal devices.
