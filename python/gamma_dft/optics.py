"""Macroscopic optical response from QE's Cartesian dielectric components."""

import xml.etree.ElementTree as ET

import numpy as np
from ase.units import Hartree
from scipy.constants import c, electron_volt, h
from scipy.integrate import trapezoid

HC_EV_NM = h * c / electron_volt * 1e9


def plasma_energy(xml):
    """QE schema cell vectors are in bohr. Return ℏωp in eV."""
    output = ET.parse(xml).getroot().find("output")
    nelec = float(output.findtext("band_structure/nelec"))
    cell = output.find("atomic_structure/cell")
    volume = abs(np.linalg.det([np.fromstring(cell.findtext(a), sep=" ") for a in ("a1", "a2", "a3")]))
    return Hartree * np.sqrt(4 * np.pi * nelec / volume)


def direct_onset(xml):
    """The lowest vertical (same-k) transition on the sampled mesh, in eV.

    Independent-particle absorption starts there; below it, epsilon.x's
    spectrum holds only the tails of its broadening.
    """
    bands = ET.parse(xml).getroot().find("output/band_structure")
    rows = bands.findall("ks_energies")
    ev = np.array([np.fromstring(row.findtext("eigenvalues"), sep=" ") for row in rows]) * Hartree
    occ = np.array([np.fromstring(row.findtext("occupations"), sep=" ") for row in rows])
    spins = 2 if bands.findtext("lsda", "").strip() == "true" else 1
    ev, filled = ev.reshape(len(ev), spins, -1), occ.reshape(len(occ), spins, -1) > 0.5
    steps = [
        ev[k, s][~filled[k, s]].min() - ev[k, s][filled[k, s]].max()
        for k in range(len(ev))
        for s in range(spins)
        if filled[k, s].any() and not filled[k, s].all()
    ]
    if not steps:
        raise ValueError("optics needs occupied and empty bands at every sampled point")
    return float(min(steps))


def kk_susceptibility(energy, imag):
    """Principal-value KK transform, with a matched E^-3 absorption tail."""
    # Beyond the final transition a broadened Lorentz oscillator decays as E^-3.
    # Its static integral from the last sample to infinity is eps2(Emax)/3.
    e = energy[:, None]
    static = trapezoid(np.vstack([imag[1] / e[1], imag[1:] / e[1:]]), energy, axis=0) + imag[-1] / 3
    result = np.empty_like(imag)
    result[0] = static
    f = e * imag
    derivative = np.gradient(f, energy, axis=0, edge_order=2)
    for i, w in enumerate(energy[1:], 1):
        # Subtract f(w) under the integral. PV int_0^inf dx/(x²-w²) = 0.
        denominator = (e - w) * (e + w)
        denominator[i] = 1
        regular = (f - f[i]) / denominator
        regular[i] = derivative[i] / (2 * w)
        # With t=w/Emax and u=Emax/E the remaining tail integral is
        # int_0^1 (eps2(Emax)*u² - t*eps2(w))/(1-t²*u²) du.
        t = w / energy[-1]
        if i == len(energy) - 1:
            tail = -imag[-1]
        else:
            j = np.arctanh(t) / t
            second_moment = (j - 1) / t**2 if t > 1e-3 else 1 / 3 + t**2 / 5
            tail = imag[-1] * second_moment - t * imag[i] * j
        result[i] = trapezoid(regular, energy, axis=0) + tail
    return (2 / np.pi) * result


def optical_result(folder, xml, eps_inf=None, scissor_ev=0.0):
    real = np.loadtxt(folder / "epsr_gamma.dat", ndmin=2)
    imag = np.loadtxt(folder / "epsi_gamma.dat", ndmin=2)
    if real.shape != imag.shape or real.shape[1] != 4 or not np.array_equal(real[:, 0], imag[:, 0]):
        raise ValueError("epsilon.x returned inconsistent frequency grids")
    energy, real, imag = real[:, 0], real[:, 1:], imag[:, 1:]
    if len(energy) < 3 or energy[0] < 0 or not np.all(np.diff(energy) > 0):
        raise ValueError("optics needs an increasing, nonnegative energy grid")
    positive = energy > 0
    if not np.isfinite(real[positive]).all() or not np.isfinite(imag[positive]).all():
        raise ValueError("epsilon.x returned nonfinite optical constants at positive energy")

    plasma_ev = plasma_energy(xml)
    moment = energy[positive, None] * imag[positive]
    # E*eps2 vanishes at zero in an insulator. A damped Drude term can
    # be singular there; use the first positive sample for its limiting product.
    if energy[0] == 0:
        at_zero = np.where(np.isfinite(imag[0]), 0, moment[0])
        moment = np.vstack([at_zero, moment])
    f_sum = (2 / np.pi) * trapezoid(moment, energy, axis=0) / plasma_ev**2
    result = dict(
        source="epsilon.x",
        method="Independent-particle",
        plasma_energy_ev=plasma_ev,
        f_sum_ratio=f_sum.mean(),
        f_sum_window_ev=[energy[0], energy[-1]],
    )
    if eps_inf is not None:
        if energy[0] != 0 or not np.allclose(imag[0], 0):
            raise ValueError("insulating KK transform requires zero absorption at zero energy")
        # Below the first vertical transition the spectrum is only broadening: an
        # insulator does not absorb there (in this approximation), so remove it
        # before the transform rather than hand lightsim a lossy material.
        onset = direct_onset(xml) + scissor_ev
        below = energy < onset
        # its share of the static (Kramers-Kronig) weight, for the record
        weight = np.where((energy > 0)[:, None], imag / np.where(energy > 0, energy, 1)[:, None], 0)
        removed = float(
            trapezoid(np.where(below[:, None], weight, 0), energy, axis=0).sum()
            / max(trapezoid(weight, energy, axis=0).sum(), 1e-300)
        )
        imag = np.where(below[:, None], 0.0, imag)
        result.update(subgap_cut_ev=onset, subgap_removed_fraction=removed)
        chi = kk_susceptibility(energy, imag)
        target = np.diag(eps_inf) - 1
        if np.any(chi[0] <= 0) or np.any(target < 0):
            raise ValueError("DFPT normalization needs positive optical susceptibility")
        scale = target / chi[0]
        real, imag = 1 + scale * chi, scale * imag
        result.update(
            method="DFPT-normalized Kramers–Kronig",
            kk_tail="Matched inverse-cube absorption above the energy window",
            scale_factor=target.mean() / chi[0].mean(),
            scale_xyz=scale.tolist(),
            eps_inf=eps_inf.tolist(),
            eps_inf_mean=float(np.trace(eps_inf) / 3),
        )
    eps = (real[positive] + 1j * imag[positive])[::-1]
    nk = np.sqrt(eps.mean(axis=1))
    result.update(
        wavelength_nm=(HC_EV_NM / energy[positive][::-1]).tolist(),
        eps_real=eps.real.tolist(),
        eps_imag=eps.imag.tolist(),
        n=nk.real.tolist(),
        k=nk.imag.tolist(),
    )
    return result
