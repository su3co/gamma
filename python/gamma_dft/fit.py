"""Fit a passive scalar Lorentz medium to both parts of the dielectric spectrum."""

import numpy as np
from scipy.constants import c
from scipy.optimize import least_squares


def fit(meta, low_nm, high_nm, reference_nm):
    optics = meta.get("optics")
    if not optics:
        raise ValueError("this run has no dielectric spectrum")
    wl = np.asarray(optics["wavelength_nm"])
    if not wl[0] <= low_nm < high_nm <= wl[-1]:
        raise ValueError(f"select a range inside the spectrum ({wl[0]:g} to {wl[-1]:g} nm)")
    if not low_nm <= reference_nm <= high_nm:
        raise ValueError(f"include the stack wavelength ({reference_nm:g} nm) in the fit")
    keep = (wl >= low_nm) & (wl <= high_nm)
    if keep.sum() < 5:
        raise ValueError("the fit needs at least five sampled wavelengths, increase optics_points or the range")
    x = reference_nm / wl[keep]
    eps = (np.array(optics["eps_real"]) + 1j*np.array(optics["eps_imag"])).mean(axis=1)[keep]

    def response(p, freq):
        strength, resonance, damping = p[1:].reshape(-1, 3).T
        w = np.atleast_1d(freq)[:, None]
        return p[0] + (strength * resonance**2 / (resonance**2 - w**2 - 1j*damping*w)).sum(axis=1)

    def residual(p):
        d = response(p, x) - eps
        return np.r_[d.real, d.imag]

    # Try a pole above the band and a pole near the strongest absorption.
    # Frequencies are scaled to the reference frequency for conditioning.
    peak = x[eps.imag.argmax()]
    candidates = []
    for centers in ([x.max()*1.5], [peak, x.max()*1.8]):
        start = [1.1]
        for center in centers:
            start.extend([max(0.2, np.median(eps.real)/len(centers)), center, 0.15])
        model = least_squares(residual, start, bounds=([1.0]+[0, 0.01, 1e-8]*len(centers),
                              [np.inf]+[np.inf, x.max()*20, np.inf]*len(centers)), max_nfev=1500)
        candidates.append(model)
    best = candidates[0]
    if candidates[1].cost < best.cost * 0.95:
        best = candidates[1]
    p = best.x
    omega = 2*np.pi*c/(reference_nm*1e-9)
    return dict(eps_inf=p[0], poles=[dict(type="lorentz", delta_eps=a, omega0=b*omega, gamma=g*omega)
                for a, b, g in p[1:].reshape(-1, 3)], wavelength_nm=[low_nm, high_nm],
                rms_epsilon=float(np.mean(abs(response(p, x)-eps)**2)**0.5),
                index=float(np.sqrt(response(p, 1))[0].real), scissor_ev=meta["scissor_ev"],
                slab=meta["slab"])
