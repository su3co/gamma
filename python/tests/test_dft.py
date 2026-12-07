"""QE/phonopy study inputs, dielectric conversion, fit and a live silicon run."""

import json
import os
from pathlib import Path

import pytest

np = pytest.importorskip("numpy")
pytest.importorskip("phonopy")
from ase.io import write

from gamma_dft.fit import fit
from gamma_dft.pseudos import resolve
from gamma_dft.optics import HC_EV_NM, kk_susceptibility, optical_result, plasma_energy
from gamma_dft.runner import band_result, dfpt_skip_reason, grid, k_shift, run, structure

EXAMPLE = Path(__file__).resolve().parents[2] / "examples/silicon-dft/studies/silicon.toml"


@pytest.mark.parametrize("filename,fmt", [("cell.cif", "cif"), ("POSCAR", "vasp"), ("cell.xyz", "extxyz")])
def test_structure_files_and_slab(tmp_path, filename, fmt):
    diamond = structure(dict(element="Si", prototype="diamond", a_angstrom=5.43), tmp_path)
    write(tmp_path / filename, diamond, format=fmt)
    atoms = structure(dict(file=filename), tmp_path)
    assert atoms.get_chemical_formula() == "Si2"
    assert atoms.get_volume() == pytest.approx(diamond.get_volume())
    slab = structure(
        dict(element="Si", prototype="diamond", a_angstrom=5.43, layers=1, vacuum_angstrom=12), tmp_path
    )
    assert slab.cell[2, 2] - np.ptp(slab.positions[:, 2]) == pytest.approx(12)
    with pytest.raises(ValueError, match="integers"):
        grid([1, 0, 1], "mesh")


def test_band_edges_and_metal():
    q = np.array([[0, 0, 0], [0.5, 0, 0]])
    segments = [("GAMMA", "X", q)]
    occ = np.array([[[1, 0]], [[1, 0]]])
    energies = np.array([[3, 6], [2, 4]])
    gap = band_result(energies, occ, segments)
    assert gap == dict(kind="indirect", raw_ev=1.0, direct_ev=2.0, vbm_k=[0, 0, 0], cbm_k=[0.5, 0, 0])
    assert band_result(energies, occ * 0.5, segments)["kind"] == "metallic"


@pytest.fixture
def silicon_xml(tmp_path):
    xml = tmp_path / "nscf.xml"
    xml.write_text("""<espresso><output><atomic_structure><cell>
    <a1>0 5 5</a1><a2>5 0 5</a2><a3>5 5 0</a3>
    </cell></atomic_structure><band_structure><nelec>8</nelec><occupations_kind>fixed</occupations_kind>
    <ks_energies><eigenvalues>0 0.2</eigenvalues><occupations>1 0</occupations></ks_energies>
    </band_structure></output></espresso>""")
    return xml


def test_optics_and_passive_fit(tmp_path, silicon_xml):
    energy = np.linspace(0, 2, 201)
    eps = 2 + 4 * 3**2 / (3**2 - energy**2 - 0.2j * energy)
    for key, data in [("epsr", eps.real), ("epsi", eps.imag)]:
        np.savetxt(tmp_path / f"{key}_gamma.dat", np.column_stack([energy, data, data, data]))
    optics = optical_result(tmp_path, silicon_xml)
    assert optics["method"] == "Independent-particle"
    assert "scale_factor" not in optics
    assert optics["wavelength_nm"][0] == pytest.approx(HC_EV_NM / 2)
    nk = np.array(optics["n"]) + 1j * np.array(optics["k"])
    np.testing.assert_allclose(nk**2, eps[:0:-1])
    meta = dict(optics=optics, scissor_ev=0.0, slab=False)
    model = fit(meta, 1000, 2000, 1550)
    assert model["rms_epsilon"] < 1e-5
    for pole in model["poles"]:
        assert pole["gamma"] > 0 and pole["delta_eps"] >= 0
    visible_fit = fit(meta, 1000, 1100, 1550)
    assert visible_fit["index"] == pytest.approx(np.interp(1550, optics["wavelength_nm"], optics["n"]))
    with pytest.raises(ValueError, match="inside the spectrum"):
        fit(meta, 100, 2000, 1550)


def test_metal_retains_every_positive_frequency(tmp_path, silicon_xml):
    # epsilon.x moves the lower bound to 0.001 eV for smearing.
    energy = np.array([0.001, 0.01, 0.02])
    eps = 2.0 - 5.0 / (energy**2 + 0.1j * energy)
    for key, values in [("epsr", eps.real), ("epsi", eps.imag)]:
        np.savetxt(tmp_path / f"{key}_gamma.dat", np.column_stack([energy] + [values] * 3))
    optics = optical_result(tmp_path, silicon_xml)
    np.testing.assert_allclose(optics["n"], np.sqrt(eps[::-1]).real)
    np.testing.assert_allclose(optics["k"], np.sqrt(eps[::-1]).imag)
    assert optics["f_sum_window_ev"] == [0.001, 0.02]
    assert "eps_inf" not in optics


def test_dfpt_scaling_and_kk(tmp_path, silicon_xml):
    from ase.units import Hartree

    energy = np.linspace(0, 12, 1201)
    strengths = np.array([2., 4., 6.])
    oscillator = 3.**2 / (3.**2 - energy**2 - 0.28j * energy)
    eps2 = oscillator.imag[:, None] * strengths
    kk = kk_susceptibility(energy, eps2)
    np.testing.assert_allclose(kk, oscillator.real[:, None] * strengths, atol=0.006)
    # Integrate the 1/E³ continuation all the way to infinity, including at zero.
    from scipy.integrate import trapezoid
    static = (2 / np.pi) * (trapezoid(np.vstack([eps2[1] / energy[1], eps2[1:] / energy[1:, None]]),
                                        energy, axis=0) + eps2[-1] / 3)
    np.testing.assert_allclose(kk[0], static)

    for key, values in [("epsr", np.zeros_like(eps2)), ("epsi", eps2)]:
        np.savetxt(tmp_path / f"{key}_gamma.dat", np.column_stack([energy, values]))
    # a vertical transition at zero: nothing below it to remove (see the next test)
    silicon_xml.write_text(silicon_xml.read_text().replace("0 0.2", "0 0"))
    tensor = np.diag([5., 4., 3.])
    optics = optical_result(tmp_path, silicon_xml, tensor)
    np.testing.assert_allclose(np.array(optics["scale_xyz"]) * kk[0] + 1, tensor.diagonal())
    assert optics["eps_inf_mean"] == 4
    assert optics["scale_factor"] == pytest.approx(3 / kk[0].mean())
    np.testing.assert_allclose(optics["eps_real"], 1 + kk[:0:-1] * optics["scale_xyz"])
    np.testing.assert_allclose(optics["eps_imag"], eps2[:0:-1] * optics["scale_xyz"])
    wp2 = Hartree**2 * 4 * np.pi * 8 / 250
    assert plasma_energy(silicon_xml)**2 == pytest.approx(wp2)
    moment = trapezoid(energy * eps2.mean(axis=1), energy)
    assert optics["f_sum_ratio"] == pytest.approx(2 * moment / (np.pi * wp2))


def test_subgap_broadening_is_removed(tmp_path, silicon_xml):
    from ase.units import Hartree

    onset = 0.2 * Hartree  # the fixture's one vertical transition
    energy = np.linspace(0, 12, 1201)
    oscillator = 7.0**2 / (7.0**2 - energy**2 - 0.5j * energy)
    eps2 = np.repeat(oscillator.imag[:, None], 3, axis=1)
    for key, values in [("epsr", np.zeros_like(eps2)), ("epsi", eps2)]:
        np.savetxt(tmp_path / f"{key}_gamma.dat", np.column_stack([energy, values]))
    optics = optical_result(tmp_path, silicon_xml, np.diag([10.0] * 3))
    assert optics["subgap_cut_ev"] == pytest.approx(onset)
    assert 0 < optics["subgap_removed_fraction"] < 0.5
    wl, k = np.array(optics["wavelength_nm"]), np.array(optics["k"])
    assert np.all(k[wl > HC_EV_NM / onset * 1.0001] == 0)
    assert np.any(k[wl < HC_EV_NM / onset] > 0)
    # the static limit still matches the DFPT tensor
    assert optics["eps_real"][-1] == pytest.approx([10.0] * 3, abs=0.01)
    # with a scissor shift the cut moves with the transitions
    shifted = optical_result(tmp_path, silicon_xml, np.diag([10.0] * 3), 0.5)
    assert shifted["subgap_cut_ev"] == pytest.approx(onset + 0.5)


def test_dfpt_eligibility_and_mesh_offsets(silicon_xml):
    assert dfpt_skip_reason(silicon_xml, {}) is None
    assert "metallic" in dfpt_skip_reason(silicon_xml, {"kind": "metallic"})
    source = silicon_xml.read_text()
    silicon_xml.write_text(source.replace("fixed", "smearing"))
    assert "smearing" in dfpt_skip_reason(silicon_xml, {})
    silicon_xml.write_text(source.replace("0 0.2", "0.2 0"))
    assert "overlap" in dfpt_skip_reason(silicon_xml, {})
    assert k_shift({}, False) == (0, 0, 0)
    assert k_shift({}, False, optics=True) == (1, 1, 1)
    assert k_shift({}, True, optics=True) == (1, 1, 0)
    assert k_shift({"k_shift": [0, 0, 0]}, False, optics=True) == (0, 0, 0)
    for invalid in ([1, 2, 0], [1], True, [False, 0, 0], [0, 0, 1]):
        with pytest.raises(ValueError, match="k_shift"):
            k_shift({"k_shift": invalid}, True)


def test_sssp_checks_cached_file(tmp_path, monkeypatch):
    from gamma_dft.pseudos import cache

    monkeypatch.setenv("GAMMA_DATA_DIR", str(tmp_path))
    folder = cache()
    folder.mkdir(parents=True)
    (folder / "catalog.json").write_text(json.dumps({"Si": {"filename": "Si.UPF", "md5": "bad"}}))
    (folder / "Si.UPF").write_bytes(b"incomplete")
    with pytest.raises(ValueError, match="checksum"):
        resolve(dict(family="sssp-efficiency"), tmp_path, ["Si"])


@pytest.mark.skipif(
    not os.environ.get("GAMMA_TEST_DFT_PYTHON"), reason="requires QE and the example silicon UPF"
)
def test_silicon_with_qe(tmp_path):
    meta = run(EXAMPLE, tmp_path / "run")
    assert meta["gap"]["kind"] == "indirect"
    assert meta["gap"]["raw_ev"] == pytest.approx(0.58, abs=0.08)
    assert max(meta["gamma_thz"]) == pytest.approx(15.4, abs=0.6)
    assert all(abs(f) < 0.01 for f in meta["gamma_thz"][:3])
    n, k = meta["nk_1550_nm"]
    assert 3.3 < n < 4.3 and k >= 0
    optics = meta["optics"]
    assert optics["eps_inf_mean"] == pytest.approx(13.0, abs=0.2)
    assert optics["k_shift"] == [1, 1, 1] and meta["k_shift"] == [0, 0, 0]
    assert optics["method"] == "DFPT-normalized Kramers–Kronig"
    assert optics["f_sum_ratio"] > 0 and optics["scale_factor"] > 0
    assert fit(meta, 1200, 1700, 1550)["index"] == pytest.approx(n, abs=0.001)
    assert json.loads((tmp_path / "run/meta.json").read_text())["qe_version"] == meta["qe_version"]
    with pytest.raises(ValueError, match="empty"):
        run(EXAMPLE, tmp_path / "run")


def test_qe_log_limit_stops_a_flood_and_reports_distinct_errors(tmp_path):
    import sys
    from gamma_dft.qelog import run_logged

    inp, log = tmp_path / "stage.in", tmp_path / "stage.out"
    inp.touch()
    command = [
        sys.executable, "-c",
        "import os\nwhile True: os.write(2, b'cannot register memory\\nerror allocating buffer\\n' * 5000)",
    ]
    with pytest.raises(ValueError, match="exceeded max_log_mb") as error:
        run_logged(command, inp, log, os.environ, 1 / 64)
    assert log.stat().st_size == 16384
    assert str(error.value).endswith("cannot register memory | error allocating buffer")
