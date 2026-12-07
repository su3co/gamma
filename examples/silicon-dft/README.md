# Silicon from crystal to FDTD

This project measures the electronic bands, density of states, independent-particle dielectric response and phonon bands of diamond silicon. A second study constructs an ideal, unpassivated (001) slab. The FDTD example sends a pulse through 220 nm of the material named `silicon` and records the flux behind it.

Install Quantum ESPRESSO with `pw.x`, `dos.x` and `epsilon.x`. On Ubuntu the package is `quantum-espresso`. From the repository root, install the helper in the Python environment used by gamma. Fetch the single norm-conserving PBE pseudopotential from Quantum ESPRESSO and verify its pinned SHA-256 with the example script.

```sh
python -m pip install "./python[dft]"
cd examples/silicon-dft
python fetch_pseudo.py
gamma study silicon --run
gamma study film --run
gamma study silicon --material silicon --min-nm 1200 --max-nm 1700
gamma run film-pulse --device cpu
```

In **Studies**, the same fit is available as **Use as material** beneath the optical run. The stack starts with a reference index of 3.476. Saving the fit replaces that material’s optical properties. The CPU worker receives the fitted poles in its run’s `spec.json`. The flux is unnormalized.

## Silicon checks

These runs used a fixed lattice constant of 5.43 Å and no scissor shift. The small example uses 30 Ry, a 6 × 6 × 6 grid, 16 bands for optics and a 2 × 2 × 2 phonon supercell. It takes about one minute on one CPU core in the tested environment.

| Quantity | Small example, QE 7.6 | Comparison |
|---|---:|---|
| Indirect gap | 0.5803 eV | Typical PBE result 0.5–0.6 eV. Experiment about 1.12 eV near room temperature. |
| Lowest direct gap on the path | 2.5706 eV | The indirect transition runs from Γ to (0.4231, 0, 0.4231) in the input reciprocal basis. |
| Optical triplet at Γ | 15.395 THz | About 15.3 THz in PBE and 15.5 THz experimentally. |
| n + ik at 1550 nm | 8.240 + 0.0298i | The measured index is about 3.48. This calculation substantially overestimates it. |

With identical inputs QE 6.7 gave 4.553 + 0.0158i at 1550 nm. Raising the sampling to 10 × 10 × 10, the cutoff to 35 Ry and the number of bands to 24 gave 7.421 + 0.0230i with QE 7.6 and 4.126 + 0.0122i with QE 6.7. Both runs still overestimate the index. The reported fit residual measures agreement with the chosen QE spectrum. It does not estimate accuracy against experiment. QE changed its dipole matrix-element calculation between these releases. [QE optical implementation change](https://gitlab.com/QEF/q-e/-/merge_requests/2790) · [Measured silicon index at 1550 nm](https://link.springer.com/article/10.1007/s00340-025-08554-4)

The phonon calculation subtracts the undisplaced supercell forces. Its three acoustic frequencies at Γ are within 0.000001 THz of zero. The film uses 12 Å total vacuum and a 4 × 4 × 1 mesh. Surface termination, relaxation, thickness and vacuum affect its spectrum. A slab’s calculated permittivity includes the vacuum fraction.

## Study settings

Paths in the study file are relative to that file. As an alternative to the named ASE bulk prototype, use `[structure]` with `file = "crystal.cif"`, `"POSCAR"` or an extended XYZ with lattice vectors. For a file that already contains a slab and vacuum, set `slab = true` in `[structure]` to keep its cell and sample the in-plane paths. Set top-level `relax = true` for an ionic relaxation at fixed cell before the SCF stage. The runner always performs SCF. Select additional stages with `calculations`.

| Under `[settings]` | Meaning |
|---|---|
| `ecutwfc_ry`, `ecutrho_ry`, `conv_thr_ry` | Wavefunction and density cutoffs and electronic convergence threshold in Ry. |
| `k_grid`, `nbnd` | Three integer mesh sizes and the number of states per spin for bands, DOS and optics. Include empty states. |
| `functional`, `pseudo_dir`, `pseudos` | QE functional and local UPF selection by element. Choose matching pseudopotentials. `GAMMA_DFT_PSEUDO_DIR` overrides the folder. |
| `family = "sssp-efficiency"` | Use the cached SSSP 1.3.0 PBE efficiency family and its recommended cutoffs. Install explicitly with `python -m gamma_dft fetch-sssp`. QE releases through 7.5 require norm-conserving UPFs for optics. SSSP silicon is ultrasoft. |
| `smearing`, `degauss_ry`, `spin`, `moments` | QE smearing and width, collinear spin and initial magnetic moments in Bohr magnetons by element. For a magnetic metal, set smearing and a physically motivated initial moment. |
| `path_spacing_inv_angstrom` | Approximate spacing along the seekpath route in the input cell’s reciprocal basis. |
| `scissor_ev` | Positive rigid shift applied to the reported corrected gap and to optical transition energies. Plotted bands, the raw gap and DOS retain the unshifted energies. |
| `optics_points`, `optics_max_ev`, `broadening_ev` | Number of samples, maximum photon energy and interband broadening for epsilon.x. |
| `supercell`, `displacement_angstrom` | Three diagonal phonopy repeat counts and the finite displacement length. |
