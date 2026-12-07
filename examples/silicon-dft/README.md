# Silicon from crystal to FDTD

This project measures the electronic bands, density of states, clamped-ion dielectric tensor, optical constants and phonon bands of diamond silicon. A second study constructs an ideal, unpassivated (001) slab. The FDTD example sends a pulse through 220 nm of the material named `silicon` and records the flux behind it.

Start in **Set-up** with `film-pulse` and select a plane through the film
normal. The pulse runs on gamma's included lightsim CPU engine with the
reference silicon already in the stack. The ready-made GDS shows the film
footprint. The material studies and Notes open before Quantum ESPRESSO or
the DFT Python helper are installed. Studies identifies missing dependencies.

Allow a few minutes on a laptop CPU for each QE study, and a few seconds
for the pulse. A serial CPU run with the example settings took about
69 s for bulk silicon and 68 s for the film. Fetch the UPF in your project
copy before running either study.

Install Quantum ESPRESSO with `pw.x`, `ph.x`, `dos.x` and `epsilon.x` in one folder. The example was tested with the conda-forge `qe=7.6` package. From the repository root, install the helper in the Python environment used by gamma. Fetch the single norm-conserving PBE pseudopotential from Quantum ESPRESSO and verify its pinned SHA-256 with the example script.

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

Both bulk runs used QE 7.6, PBE, the FHI norm-conserving Si potential, a 5.43 Å lattice constant and zero scissor shift. The optical energy window was 0–12 eV in 0.01 eV steps, with 0.1 eV interband broadening. The finite-displacement supercell was 2 × 2 × 2.

| Quantity | Example (6 × 6 × 6, 30 Ry, 16 bands) | Denser mesh (10 × 10 × 10, 40 Ry, 24 bands) |
|---|---:|---:|
| Clamped-ion ε∞ (trace / 3) | 13.00524 | 12.94590 |
| Raw f-sum / valence f-sum, 0–12 eV | 3.30141 | 3.28993 |
| ε₂ scale factor | 0.252860 | 0.248080 |
| n at 1550 nm | 3.68238 | 3.67477 |
| k at 1550 nm | 0 | 0 |
| First vertical transition on the optical mesh (eV) | 2.732 | 2.683 |
| Indirect gap (eV) | 0.58029 | 0.57922 |
| Lowest direct gap on the path (eV) | 2.57055 | 2.57364 |
| Γ optical triplet (THz) | 15.39535 | 15.34406 |

Both optical meshes use half-step shifts in all three directions. To reproduce the denser run, set `k_grid = [10, 10, 10]`, `k_shift = [1, 1, 1]`, `ecutwfc_ry = 40` and `nbnd = 24`. The small example keeps its ground-state and force meshes unshifted. The sampled gap in both cases runs from Γ to (0.4231, 0, 0.4231) in the input reciprocal basis. Typical silicon PBE values are 0.5–0.6 eV for the gap and about 15.3 THz for the optical phonon. Room-temperature measurements give about 1.12 eV and 15.5 THz.

The denser calculation gives a static electronic index of √12.94590 = 3.598. Dispersion raises it to 3.675 at 1550 nm, where the measured index is about 3.48. PBE overestimates the silicon dielectric constant by about 10% against the experimental 11.7. Below the first vertical transition on the optical mesh the spectrum holds only the tails of the 0.1 eV broadening; the runner sets that absorption to zero (it carried 6 % of the static weight in the example, 4 % on the denser mesh), so k is 0 at 1550 nm. Phonon-assisted absorption across the indirect gap is not part of the independent-particle approximation. [Silicon dielectric data](https://www.ioffe.ru/SVA/NSM/Semicond/Si/optic.html) · [Absolute refractive index measurements](https://arxiv.org/abs/physics/0606168)

For fixed occupations and a gap, `ph.x` supplies the electronic static tensor. Each diagonal ε₂ from `epsilon.x` is rescaled to match its DFPT component in the zero-energy Kramers–Kronig limit. The transformed spectrum supplies n, k and the lightsim material. The f-sum ratio measures oscillator strength in the **raw** energy window against the valence-electron count. With the same small example, QE 6.7 gave a raw ratio of 0.98887 (QE 7.6: 3.30141), a scale factor of 0.852139 and n = 3.68203: after the normalisation the two versions agree to 0.0004. A fit over 1200–1700 nm for QE 7.6 reproduces n = 3.68238 with an RMS complex-permittivity error of 0.0000028.

A QE 7.6 comparison with the nonlocal commutator in `simple_ip.x` recovered 0.040 of the valence f-sum through 12 eV with the 16-band basis. A tighter optimal basis and a 100 eV integration window gave 0.295. Its optical interpolation grid is Γ-centered. The runner therefore uses `epsilon.x` on the requested mesh and records that choice in each run. [SIMPLE optical method](https://arxiv.org/abs/1901.03175) · [QE interpolation grid](https://github.com/QEF/q-e/blob/qe-7.6/GWW/simple/khamiltonian.f90)

The film uses 12 Å total vacuum and a 4 × 4 × 1 mesh. A slab’s calculated permittivity includes the vacuum fraction. The unpassivated film uses smeared occupations. If optics is requested, the runner keeps its independent-particle spectrum and records why it skipped DFPT.

## Study settings

Paths in the study file are relative to that file. As an alternative to the named ASE bulk prototype, use `[structure]` with `file = "crystal.cif"`, `"POSCAR"` or an extended XYZ with lattice vectors. For a file that already contains a slab and vacuum, set `slab = true` in `[structure]` to keep its cell and sample the in-plane paths. Set top-level `relax = true` for an ionic relaxation at fixed cell before the SCF stage. The runner always performs SCF. Select additional stages with `calculations`.

| Under `[settings]` | Meaning |
|---|---|
| `ecutwfc_ry`, `ecutrho_ry`, `conv_thr_ry` | Wavefunction and density cutoffs and electronic convergence threshold in Ry. |
| `k_grid`, `nbnd` | Three integer mesh sizes and the number of states per spin for bands, DOS and optics. Include empty states. |
| `k_shift` | Three QE half-step flags (0 or 1). An explicit setting applies to every automatic mesh. By default, SCF and forces use zero shift, and optics and DFPT use half steps (in-plane only for slabs). Band-path coordinates stay fixed. DOS shares the optical mesh when requested together. |
| `max_log_mb` | Per-program limit in MiB for combined standard output and error, default 200. A program exceeding it is stopped. |
| `functional`, `pseudo_dir`, `pseudos` | QE functional and local UPF selection by element. Choose matching pseudopotentials. `GAMMA_DFT_PSEUDO_DIR` overrides the folder. |
| `family = "sssp-efficiency"` | Use the cached SSSP 1.3.0 PBE efficiency family and its recommended cutoffs. Install explicitly with `python -m gamma_dft fetch-sssp`. QE releases through 7.5 require norm-conserving UPFs for optics. SSSP silicon is ultrasoft. |
| `smearing`, `degauss_ry`, `spin`, `moments` | QE smearing and width, collinear spin and initial magnetic moments in Bohr magnetons by element. For a magnetic metal, set smearing and a physically motivated initial moment. |
| `path_spacing_inv_angstrom` | Approximate spacing along the seekpath route in the input cell’s reciprocal basis. |
| `scissor_ev` | Positive rigid shift applied to the reported corrected gap and to optical transition energies. Plotted bands, the raw gap, DOS and the DFPT static target retain the unshifted electronic structure. |
| `optics_points`, `optics_max_ev`, `broadening_ev` | Number of samples, maximum photon energy and interband broadening for epsilon.x. |
| `supercell`, `displacement_angstrom` | Three diagonal phonopy repeat counts and the finite displacement length. |
