# DFT optical-response validation

Diamond silicon gives **n = 3.68544** at 1550 nm in the small example and **3.67612** on the denser mesh. The earlier small example gave 8.24. The correction happens in the dielectric spectrum before the lightsim fit.

## Silicon measurements

Both QE 7.6 runs used the norm-conserving FHI silicon pseudopotential, a 5.43 Å lattice constant, PBE, fixed occupations, zero scissor shift and 0.1 eV interband broadening. The energy grid covered 0–12 eV in steps of 0.01 eV. The phonon supercell contained 16 atoms.

| Observable | Small example | Denser calculation |
|---|---:|---:|
| Mesh, wavefunction cutoff, optical bands | 6 × 6 × 6, 30 Ry, 16 | 10 × 10 × 10, 40 Ry, 24 |
| Clamped-ion ε∞, trace / 3 | 13.005238 | 12.945900 |
| Raw finite-window f-sum / valence f-sum | 3.301413 | 3.289932 |
| ε₂ scale factor | 0.238453 | 0.238920 |
| n at 1550 nm | 3.685442 | 3.676123 |
| k at 1550 nm | 0.010363 | 0.010213 |
| Indirect gap (eV) | 0.580293 | 0.579217 |
| Lowest direct gap on the path (eV) | 2.570554 | 2.573639 |
| Γ optical triplet (THz) | 15.395349 | 15.344057 |

Both dielectric tensors are isotropic to numerical precision. The dense static electronic index is √12.945900 = 3.598. At finite photon energy, dispersion increases the index. Compared with measured silicon, PBE overestimates ε∞ by 10.6% relative to 11.7, and the dense n at 1550 nm is about 5.6% above 3.48. The gap spans Γ to (0.42308, 0, 0.42308) in both calculations. The acoustic modes at Γ are within 0.000001 THz of zero. [Example inputs and experimental references](../examples/silicon-dft/README.md)

The optical meshes used half-step shifts on all three axes. The small example kept its ordinary SCF and force meshes unshifted. The denser run explicitly shifted all automatic meshes. A separate optics-only run with the small mesh explicitly unshifted gave ε∞ = 16.25064, raw f-sum ratio 3.56439, scale 0.241789 and n = 4.13968. Running the default small example with the conda-forge QE 6.7 build gave ε∞ = 13.00524, raw ratio 0.98887, scale 0.804286, n = 3.68505 and k = 0.01031.

## Optical calculation

- The runner checks the NSCF occupations and band edges, and the band-path gap when available. For an insulator it prepares a separate ground-state restart on the optical mesh and runs a Γ electric-field perturbation with `ph.x`, `epsil=.true.` and `trans=.false.`. It reads the full Cartesian tensor from the native tensor XML. Each QE stage uses the configured executable folder and launcher. [Runner](../python/gamma_dft/runner.py)
- The raw f-sum ratio divides (2/π)∫ E ε₂(E) dE over the native window by the squared valence plasma energy. The two-atom cell has eight valence electrons in 270.107 bohr³, giving a plasma energy of 16.60093 eV. Each diagonal ε₂ receives a constant factor that matches the corresponding DFPT static susceptibility. The numerical principal-value integral gives ε₁, including an analytic contribution from the matched inverse-cube tail. The square root of the mean complex diagonal permittivity supplies n and k. [Optical postprocessing](../python/gamma_dft/optics.py)
- For the eight-atom, 12 Å vacuum slab, the optical mesh shift was (1, 1, 0). The bands were metallic and the occupations smeared. The runner recorded the skip reason and vacuum note. Every n and k value matched the native spectrum, including the first sample at 0.001 eV. Its raw ratio over 0.001–12 eV was 2.92263.
- Studies displays the source, method, tensor, trace mean, scale factors and finite-window ratio. Old result files still supply the original plots. The silicon Rust fixture contains sampled values from the new small run. [Studies summary](../crates/gamma-studies/src/dft.rs) · [Real-run fixture](../crates/gamma-studies/tests/fixtures/silicon.json)

## Independent-particle solver comparison

The QE 7.6 `simple.x` and `simple_ip.x` comparison used the same Si cell, cutoff, 16 bands and 0.1 eV broadening. A 3 × 3 × 3 set including the reciprocal-cell corners supplied the optimal basis. The commutator was enabled in both stages. The native SIMPLE optical interpolation used its Γ-centered 6 × 6 × 6 grid. The ratios below integrate its unscaled interband ε₂ for the insulating cell.

| Optimal-basis threshold | Basis vectors | 0–12 eV | 0–30 eV | 0–100 eV |
|---|---:|---:|---:|---:|
| 0.01 | 100 | 0.03969 | 0.24922 | — |
| 0.001 | 154 | 0.01562 | 0.07787 | 0.29479 |

Neither trial reproduced the valence f-sum at these settings. The runner retains `epsilon.x` for the spectral shape. It accepts the requested shifted full uniform mesh, and each result identifies its source. [SIMPLE method](https://arxiv.org/abs/1901.03175) · [QE optical interpolation grid](https://github.com/QEF/q-e/blob/qe-7.6/GWW/simple/khamiltonian.f90)

## Verification and limits

- A passive Lorentz fit over 1200–1700 nm gave RMS complex-permittivity errors of 0.00000426 and 0.00000691 for the small and dense runs. The small fitted material gave n = 3.685441 at the reference wavelength. The example film-pulse job used it and completed 7,418 CPU FDTD steps.
- The DFT environment passed 11 pytest cases, including the live small silicon index bound, comparison with an analytic Lorentz response, anisotropic normalization, positive-frequency metallic spectra and a flooding child process. The flood stopped at the test limit of 16 KiB and reported both distinct errors. The optional PDK module ran separately with all three tests passing. The production limit is configurable and defaults to 200 MiB per program. [Bounded solver logs](../python/gamma_dft/qelog.py) · [Python tests](../python/tests/test_dft.py)
- Workspace formatting, clippy with warnings denied, and all 80 Rust tests passed with the desktop shell excluded as specified. The live CLI test checked the saved stack index against the normalized spectrum and the actual worker specification against the saved poles. The CLI/MCP reference check passed. The UI dependency install, type check and production build passed. Headless Chromium rendered the normalization table with the measured values.
- CI is configured to install the tested conda-forge QE 7.6 package. The Ubuntu 22.04 QE 6.7 package aborted in its `ph.x` executable while reading the restart in a local compatibility check. Both conda-forge builds completed. Hosted CI and Windows process termination were not exercised in this validation.
- The spectral shape still depends on the pseudopotential, empty states, energy window, broadening and mesh. The extrapolated tail cannot reconstruct missing transitions. In particular, the small subgap k is sensitive to broadening. The static constraint applies to the unshifted electronic structure even when an optical scissor shift is requested. The scalar lightsim material averages the diagonal response. A slab includes the vacuum in its periodic cell.
