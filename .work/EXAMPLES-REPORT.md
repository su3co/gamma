# Five bundled gamma examples

The start page, `gamma examples` and `examples_list` share the hub's catalog.
Opening a card, running `gamma examples open NAME` or calling `example_open`
creates a writable project in the configured projects folder. Each copy has
automatic builds enabled and a first Git checkpoint containing its sources
and prepared inputs. Repeated opens get numbered folders. MCP tools continue
in the newly opened copy.

All five projects include notes, a GDS layout, simulation or study inputs
and a 640 × 400 PNG rendered by `gamma view`. The MMI picture shows its
simulated core-plane field. The gyroscope plan comes from its atomsim boxes
and the silicon film footprint comes from its FDTD input. The three-rail
layout follows the quantum circuit's coupler sequence. The tap's 3-D view
shows its heater contacts above the silicon guides.

## CPU measurements

| Experiment | Time | Result |
|---|---:|---|
| Two photons at the first coupler, 13 delays | 0.31 s | Coincidence probability 0.500 at ±24 ps and 0.020 at zero delay, with 96% visibility. |
| Two photons in the three-rail circuit | 0.30 s | Six outcomes summing to one. The most likely occupation was (1, 1, 0), with probability 0.681615. |
| Heater driver, 19 DC bias points | 0.08 s | At 1.8 V the heater received 1.66154 V and 9.23077 mA, or 15.34 mW. |
| Heated tap, preview | 0.46 s | 6,118 FDTD steps. The cross port collected 12.60% of the two output fluxes at 1550 nm. |
| Heated tap, finer grid | 1.07 s | 8,921 steps and 12.76% cross-port fraction. The same grid with zero heater bias gave 14.34%. |
| MMI splitter | 37 s preview, 155 s full | Both CPU runs completed with the bundled port profiles. |
| Silicon bulk and slab | 69 s bulk, 68 s slab | Serial Quantum ESPRESSO and phonopy. Fitting the bulk optical response gave n = 3.68238 at 1550 nm. |
| Pulse through the fitted film | 0.17 s | The lightsim worker completed 7,418 steps. |

The quantum times include the hub call and engine process. FDTD times are
worker elapsed times. The heater uses the generic gdsfactory kit and a planar
effective-index model. Its assumed thermal resistance and index slope are
documented in Notes. The quantum coupler weights are nominal design values.

## Verification

- Formatting, release Clippy with warnings denied and all 82 Rust tests passed with the desktop shell excluded. Live PDK and serial DFT integration tests ran. The CLI/MCP reference was regenerated and checked.
- The end-to-end test listed the five projects, fetched their PNGs, opened each project, read its layout and simulation setup, and checked the first checkpoint. Editing one copy preserved the bundled README and the next copy's original contents.
- The interface type check and production build passed. Chromium loaded the five cards and opened project copies with mouse and touch. The smoke suite passed in both themes, including a run with optional engines absent. Chromium used the software renderer.
- The example scripts passed Python bytecode compilation. Both new circuit documents, the driver study and the tap simulation ran through the hub.
- Tauri staged all 51 listed files. Byte comparisons matched the source, and the largest example was 1.02 MiB. The staged payload contains no run results or downloaded pseudopotentials. With read-only resources, the CLI found all five examples beside the executable and in the macOS and Linux resource directory layouts. Concurrent opens obtained different names. An MCP session started outside a project, opened the photon walk and inspected its two circuits.
- The native desktop installers and their platform-specific installation flows were not built on this host. The Linux, macOS and Windows packaging paths use the shared Tauri resources configuration. Checkpoint creation uses the Git executable.

## Worktree index

The linked worktree's ordinary Git index was mounted read-only. Commits
were made on the current branch using a temporary index and the writable
shared branch ref. The files match the branch tip. The ordinary index still
reflects the starting commit. Once writable, `git restore --staged -- .`
in this worktree refreshes that index from the tip while preserving files.
