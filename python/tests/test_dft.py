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
from gamma_dft.runner import HC_EV_NM, band_result, grid, optical_result, run, structure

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


def test_optics_and_passive_fit(tmp_path):
    energy = np.linspace(0, 2, 201)
    eps = 2 + 4 * 3**2 / (3**2 - energy**2 - 0.2j * energy)
    for key, data in [("epsr", eps.real), ("epsi", eps.imag)]:
        np.savetxt(tmp_path / f"{key}_gamma.dat", np.column_stack([energy, data, data, data]))
    optics = optical_result(tmp_path)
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
    assert n > 1 and k >= 0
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
