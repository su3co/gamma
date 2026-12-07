---
name: dft
description: Run Quantum ESPRESSO and phonopy studies of chip crystals and thin films in gamma. Use for electronic bands, DOS, optical constants, lattice vibrations or a dispersive lightsim material from a DFT study.
---

# Material studies

Read `study_view` for the structure, calculations and settings. Check the
project Python and Quantum ESPRESSO with `engines_list`. The study is a TOML
file named by a `[[study]]` entry with `engine = "dft"`. A structure file
(CIF, POSCAR or extended XYZ) is relative to the study file. The silicon
example also shows a primitive bulk prototype and a (001) slab.

Run `study_run` and read `study_results`. Keep the pseudopotential family,
functional, cutoffs in Ry, k-grid and empty-band count with quoted numbers.
Converge the observable against the cutoffs and sampling. For optics, vary
empty bands, broadening and k-grid. For phonons, vary supercell, force
tolerance and displacement. For a film, converge thickness and vacuum with
one k-point along its normal.

Band extrema refer to the sampled path in the input cell's reciprocal basis.
PBE generally underestimates gaps. Report the raw gap and any scissor shift
separately. Negative phonon frequencies denote imaginary modes. Check
force convergence before interpreting a soft mode.

Compare optical constants against a measured reference where available. The
independent-particle spectrum omits excitons and phonon-assisted absorption.
Slab permittivity includes vacuum. The scalar fit uses the mean of the three
diagonal dielectric components. With `study_material`, specify the finished
run, stack material name and wavelength interval in nm including the stack
wavelength. Inspect the returned RMS error in complex permittivity. Use that
name on the intended layer and rebuild any generated port profiles.
