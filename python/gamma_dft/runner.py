"""Run the requested stages, retaining solver inputs, logs and native results."""

import json
import os
import shutil
import sys
import xml.etree.ElementTree as ET
from pathlib import Path, PurePosixPath

import numpy as np
import seekpath
import spglib
from ase import Atoms
from ase.build import bulk, surface
from ase.io import read, write
from ase.units import Hartree
from phonopy import Phonopy
from phonopy.structure.atoms import PhonopyAtoms

from .optics import optical_result
from .qelog import run_logged
from .pseudos import digest, resolve

try:
    import tomllib
except ImportError:
    import tomli as tomllib

def grid(value, name):
    if len(value) != 3 or any(type(i) is not int or i < 1 for i in value):
        raise ValueError(f"{name} requires three positive integers")
    return np.array(value)


def structure(cfg, base):
    if "file" in cfg:
        atoms = read(base / cfg["file"])
    else:
        atoms = bulk(cfg["element"], cfg["prototype"], a=cfg["a_angstrom"], cubic="layers" in cfg)
    if "layers" in cfg:
        if "vacuum_angstrom" not in cfg:
            raise ValueError("specify vacuum_angstrom for a generated slab")
        atoms = surface(atoms, cfg.get("miller", [0, 0, 1]), cfg["layers"], periodic=True)
    if "vacuum_angstrom" in cfg:
        if cfg["vacuum_angstrom"] <= 0:
            raise ValueError("vacuum_angstrom must be positive")
        if not np.allclose(atoms.cell[:2, 2], 0):
            raise ValueError("align the slab surface with the xy plane")
        atoms.center(vacuum=cfg["vacuum_angstrom"] / 2, axis=2)
    if atoms.cell.rank != 3:
        raise ValueError("the structure needs a three-dimensional periodic cell")
    atoms.pbc = True
    return atoms


def kpath(atoms, spacing, slab):
    cell = (atoms.cell.array, atoms.get_scaled_positions(), atoms.numbers)
    path = seekpath.get_explicit_k_path_orig_cell(cell, reference_distance=spacing)
    q = path["explicit_kpoints_rel"]
    segments = []
    for a, b in path["explicit_segments"]:
        points = q[a:b]
        if slab and not np.allclose(points[:, 2], 0):
            continue
        labels = path["explicit_kpoints_labels"]
        segments.append((labels[a], labels[b - 1], points))
    if not segments:
        raise ValueError("seekpath found no in-plane segments for this cell")
    return segments


def eigenvalues(xml):
    bands = ET.parse(xml).getroot().find("output/band_structure")
    rows = bands.findall("ks_energies")
    ev = np.array([np.fromstring(row.findtext("eigenvalues"), sep=" ") for row in rows]) * Hartree
    occ = np.array([np.fromstring(row.findtext("occupations"), sep=" ") for row in rows])
    return bands, ev, occ


def band_result(ev, scf_occ, segments):
    """Identify insulating fillings on the SCF grid, then extrema on the path."""
    energies = ev.reshape(len(ev), scf_occ.shape[1], -1)
    q = np.concatenate([s[2] for s in segments])
    occupied = (scf_occ > 0.5).sum(axis=2)
    gap = {"kind": "metallic", "raw_ev": 0.0}
    if np.all(occupied == occupied[0]) and np.all((scf_occ < 0.01) | (scf_occ > 0.99)):
        valence, conduction = [], []
        for spin, n in enumerate(occupied[0]):
            if n > 0:
                valence.append(energies[:, spin, n - 1])
            if n < energies.shape[2]:
                conduction.append(energies[:, spin, n])
        if not valence or not conduction:
            raise ValueError("more empty bands are needed to measure the gap")
        vb, cb = np.max(valence, axis=0), np.min(conduction, axis=0)
        i, j = int(vb.argmax()), int(cb.argmin())
        width = float(cb[j] - vb[i])
        if width > 0:
            direct = float(np.min(cb - vb))
            is_direct = abs(direct - width) < 1e-5
            if is_direct:
                i = j = int(np.argmin(cb - vb))
            gap = dict(
                kind="direct" if is_direct else "indirect",
                raw_ev=width,
                direct_ev=direct,
                vbm_k=q[i].tolist(),
                cbm_k=q[j].tolist(),
            )
    return gap


class Calculation:
    def __init__(self, out, settings, pseudos):
        self.out = out
        self.s = settings
        self.names = {symbol: path.name for symbol, path in pseudos.items()}
        folder = out / "pseudo"
        folder.mkdir()
        for path in pseudos.values():
            shutil.copy2(path, folder / path.name)
        self.prefix = json.loads(os.environ.get("GAMMA_QE_PREFIX", "[]"))
        if not isinstance(self.prefix, list) or not all(isinstance(x, str) for x in self.prefix):
            raise ValueError("GAMMA_QE_PREFIX must be a JSON array of command arguments")
        self.prefix = [arg.replace("{run}", str(out.resolve())) for arg in self.prefix]

    def invoke(self, program, label):
        folder = os.environ.get("GAMMA_QE_BIN")
        container = any(Path(arg).stem in ("docker", "podman") for arg in self.prefix)
        if container:
            exe = str(PurePosixPath(folder or "") / program)
        else:
            if not folder:
                pw = shutil.which("pw.x")
                if pw:
                    folder = Path(pw).parent
                elif not self.prefix:
                    folder = Path(sys.executable).parent
            exe = str(Path(folder).resolve() / program) if folder else program
            if os.name == "nt" and shutil.which(exe + ".exe"):
                exe += ".exe"
        inp, log = self.out / f"{label}.in", self.out / f"{label}.out"
        # Relative paths in solver inputs also work in a bind-mounted container.
        env = os.environ.copy()
        env.setdefault("OMP_NUM_THREADS", "1")
        run_logged([*self.prefix, exe], inp, log, env, self.s.get("max_log_mb", 200))

    def pw(self, atoms, stage, calculation, mesh, prefix="gamma", koffset=(0, 0, 0), **kwargs):
        s = self.s
        system = dict(ecutwfc=s.get("ecutwfc_ry", 40), input_dft=s.get("functional", "PBE"), **kwargs)
        if "ecutrho_ry" in s:
            system["ecutrho"] = s["ecutrho_ry"]
        if "smearing" in s:
            system.update(occupations="smearing", smearing=s["smearing"], degauss=s.get("degauss_ry", 0.01))
        if s.get("spin", False):
            system["nspin"] = 2
            moments = s.get("moments", {})
            atoms.set_initial_magnetic_moments([moments.get(a.symbol, 0) for a in atoms])
        data = dict(
            control=dict(
                calculation=calculation,
                prefix=prefix,
                outdir="./scratch",
                pseudo_dir="./pseudo",
                tprnfor=True,
                verbosity="high",
            ),
            system=system,
            electrons=dict(conv_thr=s.get("conv_thr_ry", 1e-9)),
        )
        write(
            self.out / f"{stage}.in",
            atoms,
            format="espresso-in",
            pseudopotentials=self.names,
            input_data=data,
            kpts=mesh,
            koffset=koffset,
        )
        self.invoke("pw.x", stage)
        # Subsequent bands and NSCF calculations reuse the same restart folder.
        xml = self.out / "scratch" / f"{prefix}.save" / "data-file-schema.xml"
        shutil.copy2(xml, self.out / f"{stage}.xml")

    def dielectric_tensor(self, atoms, mesh, offset):
        # NSCF/bands overwrite the restart data. ph.x needs ground-state
        # wavefunctions on its integration mesh, with the SCF symmetries.
        self.pw(atoms, "dfpt-scf", "scf", tuple(mesh), prefix="dielectric", koffset=offset)
        (self.out / "dfpt.in").write_text(
            "Clamped-ion dielectric response\n&inputph\n prefix='dielectric', outdir='./scratch', "
            "tr2_ph=1.0d-14, epsil=.true., trans=.false.\n/\n0 0 0\n"
        )
        self.invoke("ph.x", "dfpt")
        xml = self.out / "scratch/_ph0/dielectric.phsave/tensors.xml"
        values = ET.parse(xml).findtext(".//DIELECTRIC_CONSTANT", "")
        tensor = np.fromstring(values, sep=" ")
        if tensor.size != 9 or not np.isfinite(tensor).all():
            raise ValueError("ph.x returned an invalid clamped-ion dielectric tensor")
        return tensor.reshape(3, 3)

    def phonons(self, atoms, mesh, segments, slab):
        sc = grid(self.s.get("supercell", [2, 2, 1 if slab else 2]), "supercell")
        if slab and sc[2] != 1:
            raise ValueError("a slab supercell requires one repeat along z")
        unit = PhonopyAtoms(
            symbols=atoms.get_chemical_symbols(),
            cell=atoms.cell,
            scaled_positions=atoms.get_scaled_positions(),
        )
        ph = Phonopy(unit, supercell_matrix=np.diag(sc), primitive_matrix=np.eye(3))
        ph.generate_displacements(distance=self.s.get("displacement_angstrom", 0.01))
        forces = []
        force_mesh = tuple(np.maximum(1, np.ceil(mesh / sc).astype(int)))
        for i, cell in enumerate([ph.supercell, *ph.supercells_with_displacements]):
            displaced = Atoms(
                symbols=cell.symbols, cell=cell.cell, scaled_positions=cell.scaled_positions, pbc=True
            )
            tag = f"force-{i}"
            self.pw(displaced, tag, "scf", force_mesh, prefix=tag, koffset=k_shift(self.s, slab))
            forces.append(read(self.out / f"{tag}.out", format="espresso-out").get_forces())
        ph.forces = np.array(forces[1:]) - forces[0]
        ph.produce_force_constants()
        ph.symmetrize_force_constants()
        ph.run_qpoints([[0, 0, 0]])
        gamma = ph.qpoints.frequencies[0].tolist()
        ph.run_band_structure([s[2] for s in segments])
        return gamma, np.concatenate(ph.band_structure.frequencies)


def curves(atoms, segments, values):
    result = []
    offset = 0
    for start, end, points in segments:
        n = len(points)
        wave = points @ (2 * np.pi * atoms.cell.reciprocal())
        x = np.r_[0, np.cumsum(np.linalg.norm(np.diff(wave, axis=0), axis=1))]
        result.append(
            dict(start=start, end=end, distance=x.tolist(), values=values[offset : offset + n].T.tolist())
        )
        offset += n
    return result


def k_shift(settings, slab, optics=False):
    default = [1, 1, 0 if slab else 1] if optics else [0, 0, 0]
    shift = settings.get("k_shift", default)
    if not isinstance(shift, list) or len(shift) != 3 or any(
        type(i) is not int or i not in (0, 1) for i in shift
    ):
        raise ValueError("k_shift requires three integers, each zero or one")
    if slab and shift[2]:
        raise ValueError("a slab k_shift requires zero along z")
    return tuple(shift)


def dfpt_skip_reason(xml, gap):
    bands, ev, occ = eigenvalues(xml)
    if bands.findtext("occupations_kind", "").strip() != "fixed":
        return "the calculation uses smearing or other non-fixed occupations"
    if gap.get("kind") == "metallic" or np.any((occ > 0.01) & (occ < 0.99)):
        return "the sampled states are metallic"
    filled = occ > 0.5
    if filled.all() or not filled.any():
        raise ValueError("optics needs occupied and empty bands to determine the gap")
    spins = 2 if bands.findtext("lsda", "").strip() == "true" else 1
    counts = filled.reshape(len(filled), spins, -1).sum(axis=2)
    if np.any(counts != counts[0]):
        return "the number of occupied bands varies across the mesh"
    if ev[~filled].min() <= ev[filled].max():
        return "the sampled valence and conduction bands overlap"
    return None


def run(file, out):
    with file.open("rb") as f:
        cfg = tomllib.load(f)
    stages = set(cfg.get("calculations", ["scf"]))
    if stages - {"scf", "bands", "dos", "optics", "phonons"}:
        raise ValueError(f"unknown calculations {stages}")
    s = cfg.get("settings", {})
    atoms = structure(cfg["structure"], file.parent)
    slab = cfg["structure"].get("slab", False) or "vacuum_angstrom" in cfg["structure"]
    mesh = grid(s.get("k_grid", [6, 6, 1 if slab else 6]), "k_grid")
    if slab and mesh[2] != 1:
        raise ValueError("a slab k_grid requires one point along z")
    offset = k_shift(s, slab)
    optics_offset = k_shift(s, slab, optics=True)
    if out.exists() and any(out.iterdir()):
        raise ValueError(f"run folder must be empty: {out}")
    out.mkdir(parents=True, exist_ok=True)
    pseudos, cutoffs = resolve(s, file.parent, set(atoms.get_chemical_symbols()))
    s = {**cutoffs, **s}
    (out / ".gitignore").write_text("pseudo/\nscratch/\n")
    calc = Calculation(out, s, pseudos)
    if cfg.get("relax", False):
        calc.pw(atoms, "relax", "relax", tuple(mesh), koffset=offset)
        text = (out / "relax.out").read_text(errors="replace")
        if "End of BFGS Geometry Optimization" not in text or "bfgs converged" not in text.lower():
            raise ValueError("ionic relaxation did not converge, see relax.out")
        atoms = read(out / "relax.out", format="espresso-out")
    calc.pw(atoms, "scf", "scf", tuple(mesh), koffset=offset)
    xml = out / "scf.xml"
    _, _, occ = eigenvalues(xml)
    spins = 2 if s.get("spin", False) else 1
    occ = occ.reshape(len(occ), spins, -1)
    nbnd = s.get("nbnd", occ.shape[2] + 8)
    shift = float(s.get("scissor_ev", 0))
    if shift < 0 or not np.isfinite(shift):
        raise ValueError("scissor_ev must be finite and nonnegative")
    functional = s.get("functional", "PBE")
    meta = dict(
        engine="dft",
        device="configured" if calc.prefix else "cpu",
        formula=atoms.get_chemical_formula(),
        functional=functional,
        qe_version=ET.parse(xml).getroot().find("general_info/creator").get("VERSION"),
        energy_ev=read(out / "scf.out", format="espresso-out").get_potential_energy(),
        space_group=spglib.get_spacegroup((atoms.cell.array, atoms.get_scaled_positions(), atoms.numbers)),
        k_grid=mesh.tolist(),
        k_shift=list(offset),
        slab=slab,
        scissor_ev=shift,
        settings=s,
        pseudos={key: dict(file=path.name, sha256=digest(path, "sha256")) for key, path in pseudos.items()},
        notes=[],
    )
    if functional.upper() == "PBE":
        meta["notes"].append("PBE generally underestimates semiconductor band gaps.")
    if slab:
        meta["notes"].append("The slab dielectric response includes the vacuum in the periodic cell.")
    if stages & {"bands", "phonons"}:
        segments = kpath(atoms, s.get("path_spacing_inv_angstrom", 0.08), slab)
    if "bands" in stages:
        q = np.concatenate([seg[2] for seg in segments])
        calc.pw(atoms, "bands", "bands", np.c_[q, np.ones(len(q))], nbnd=nbnd, nosym=True, noinv=True)
        _, ev, _ = eigenvalues(out / "bands.xml")
        meta["gap"] = band_result(ev, occ, segments)
        if shift and meta["gap"]["kind"] != "metallic":
            meta["gap"]["scissor_corrected_ev"] = meta["gap"]["raw_ev"] + shift
        meta["bands"] = curves(atoms, segments, ev)
    if stages & {"dos", "optics"}:
        calc.pw(
            atoms, "nscf", "nscf", tuple(mesh), nbnd=nbnd, nosym=True, noinv=True,
            koffset=optics_offset if "optics" in stages else offset,
        )
    if "dos" in stages:
        (out / "dos.in").write_text(
            "&DOS\n prefix='gamma', outdir='./scratch', fildos='dos.dat', "
            "bz_sum='smearing', ngauss=0, degauss=0.01, DeltaE=0.05\n/\n"
        )
        calc.invoke("dos.x", "dos")
        data = np.loadtxt(out / "dos.dat", ndmin=2)
        meta["dos"] = dict(energy_ev=data[:, 0].tolist(), states_per_ev=data[:, 1 : 1 + spins].T.tolist())
    if "optics" in stages:
        # epsilon.x uses the same uniform grid and the empty states of the NSCF run.
        (out / "epsilon.in").write_text(
            "&inputpp\n prefix='gamma', outdir='./scratch', calculation='eps'\n/\n"
            f"&energy_grid\n wmin=0, wmax={float(s.get('optics_max_ev', 12))}, "
            f"nw={int(s.get('optics_points', 1201))}, intersmear={float(s.get('broadening_ev', 0.1))}, "
            f"shift={shift}\n/\n"
        )
        calc.invoke("epsilon.x", "epsilon")
        nscf = out / "nscf.xml"
        skip = dfpt_skip_reason(nscf, meta.get("gap", {}))
        tensor = None
        if skip:
            meta["notes"].append(f"DFPT skipped because {skip}. The independent-particle spectrum is unscaled.")
        else:
            tensor = calc.dielectric_tensor(atoms, mesh, optics_offset)
        meta["optics"] = optical_result(out, nscf, tensor, shift)
        if tensor is not None:
            meta["notes"].append(
                f"Absorption below the first vertical transition ({meta['optics']['subgap_cut_ev']:.2f} eV on the "
                "optical mesh) is the broadening's tail and is set to zero; phonon-assisted (indirect) absorption "
                "is not part of this approximation."
            )
        meta["optics"]["k_shift"] = list(optics_offset)
        wl = meta["optics"]["wavelength_nm"]
        if wl[0] <= 1550 <= wl[-1]:
            meta["nk_1550_nm"] = [float(np.interp(1550, wl, meta["optics"][k])) for k in ("n", "k")]
        meta["notes"].append("n and k use the mean diagonal permittivity.")
    if "phonons" in stages:
        gamma, frequencies = calc.phonons(atoms, mesh, segments, slab)
        meta["gamma_thz"] = gamma
        meta["phonons"] = curves(atoms, segments, frequencies)
    (out / "meta.json").write_text(json.dumps(meta, allow_nan=False))
    return meta
