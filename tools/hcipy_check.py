"""Independent check of waffle's exported numbers against HCIPy.

Written from docs/CONVENTIONS.md alone, without reading the Rust sources. For the
pupil and the six phase screens in the export it recomputes and compares:
  A. the pupil area;
  B. the Strehl ratio and the PSF core of the 60 nm screen (Fraunhofer propagation);
  C. the rms left after the best fit of the 120 Gaussian influence functions;
  D. the Shack-Hartmann slopes, from the spots of a diffractive lenslet array
     instead of geometric gradients.

    uv run tools/hcipy_check.py out/export.json

Prints one line per comparison and a JSON summary; exits with status 1 on failure.
"""
# /// script
# requires-python = ">=3.11"
# dependencies = ["hcipy==0.7.1", "numpy"]
# ///
import json
import sys

import hcipy as hp
import numpy as np

TOL_AREA = 0.01  # relative
TOL_STREHL = 0.02  # relative
TOL_CORE = 0.02  # absolute, in units of the unaberrated peak
TOL_FIT = 0.05  # relative
MIN_CORR = 0.97
TOL_SLOPE = 0.10  # regression slope within this of 1


def main(path):
    with open(path) as fh:
        ex = json.load(fh)
    n, dx = ex["grid_px"], ex["pixel_m"]
    diameter, lam = ex["d_primary_m"], ex["lambda_nm"] * 1e-9
    cases = ex["cases"]

    # A. Pupil. make_pupil_grid puts pixel i at (i - 47.5) dx with x running fastest
    # and y increasing: the export's row-major, row-0-at-the-bottom layout as is.
    grid = hp.make_pupil_grid(n, n * dx)
    aperture = hp.make_obstructed_circular_aperture(diameter, ex["d_secondary_m"] / diameter)
    pupil = hp.evaluate_supersampled(aperture, grid, 8)
    w = np.asarray(pupil)
    w_ex = np.array(ex["pupil_weights"])
    area, area_ex = w.sum() * dx**2, w_ex.sum() * dx**2
    print(
        f"A pupil: area {area:.6f} m2 (HCIPy) vs {area_ex:.6f} m2 (export), "
        f"ratio {area / area_ex:.6f}, max pixel difference {np.abs(w - w_ex).max():.1e}"
    )

    # B. PSF. The focal grid is in radians (focal length 1). has_center=True puts the
    # optical axis on pixel (n_fft/2, n_fft/2) of the even-sized grid, which is where
    # the Rust FFT has it, so there is no half-pixel offset to correct.
    # Phase is +2 pi OPD / lambda; the opposite sign would mirror the PSF.
    nf, scale = ex["n_fft"], np.deg2rad(ex["psf_scale_arcsec"] / 3600)
    focal = hp.make_uniform_grid([nf, nf], nf * scale, has_center=True)
    to_focus = hp.FraunhoferPropagator(grid, focal)

    def psf(opd_m):
        field = pupil * np.exp(2j * np.pi * opd_m / lam)
        return np.asarray(to_focus(hp.Wavefront(field, lam)).intensity.shaped)

    flat_peak = psf(np.zeros(grid.size)).max()
    core = slice(nf // 2 - 7, nf // 2 + 8)
    d_strehl, d_core = [], []
    for i, c in enumerate(cases):
        image = psf(np.array(c["small_opd_nm"]) * 1e-9) / flat_peak
        core_ex = np.reshape(c["small_psf_core_15x15_over_flat_peak"], (15, 15))
        d_strehl.append(abs(image.max() / c["small_strehl"] - 1))
        d_core.append(np.abs(image[core, core] - core_ex).max())
        print(
            f"B case {i}: Strehl {image.max():.6f} vs {c['small_strehl']:.6f} "
            f"(rel {d_strehl[-1]:.1e}), 15x15 core max |diff| {d_core[-1]:.1e}"
        )

    # C. Mirror fit. HCIPy's make_gaussian_influence_functions matches the geometry
    # as is: its actuators sit at (m - 5.5) pitch and `crosstalk` is the value one
    # pitch away. It truncates at 3 pitches, where the function is 0.15^9 = 4e-8.
    # The dead actuators are taken to be the 6-cell triangle in each corner.
    na = ex["n_actuators_across"]
    modes = hp.make_gaussian_influence_functions(grid, na, ex["pitch_m"], crosstalk=ex["coupling"])
    to_edge = np.minimum(np.arange(na), na - 1 - np.arange(na))
    live = (to_edge[:, None] + to_edge[None, :] > 2).ravel()
    assert live.sum() == 120
    influence = modes.transformation_matrix.toarray()[:, live]
    plane = np.stack([np.ones(grid.size), grid.x, grid.y], axis=1)

    def unfitted(basis, v):
        """What a pupil-weighted least-squares fit of `basis` leaves of `v`."""
        sw = np.sqrt(w)
        coef = np.linalg.lstsq(basis * sw[:, None], v * sw, rcond=None)[0]
        return v - basis @ coef

    def rms(v):
        return np.sqrt((w * v**2).sum() / w.sum())

    d_detilt, d_fit = [], []
    for i, c in enumerate(cases):
        detilted = unfitted(plane, np.array(c["opd_nm"]))
        fit = rms(unfitted(plane, unfitted(influence, detilted)))
        d_detilt.append(abs(rms(detilted) / c["rms_detilted_nm"] - 1))
        d_fit.append(abs(fit / c["fit_residual_nm"] - 1))
        print(
            f"C case {i}: detilted rms {rms(detilted):.4f} vs {c['rms_detilted_nm']:.4f} nm "
            f"(rel {d_detilt[-1]:.1e}), fit residual {fit:.4f} vs {c['fit_residual_nm']:.4f} nm "
            f"(rel {d_fit[-1]:.1e})"
        )

    # D. Slopes from HCIPy's diffractive Shack-Hartmann: lenslet array, Fresnel
    # propagation to its focal plane, centroid of each lenslet's own pixels.
    # - Each phase pixel becomes 4 x 4 pixels of constant phase (32 across a lenslet).
    # - Fresnel number d^2 / (lambda f) = 8: a spot is lambda F# = 4 fine pixels wide
    #   and the lenslet edges fall on zeros of its sinc^2, which keeps the centroid
    #   over the lenslet unbiased (odd Fresnel numbers lose about 10 %).
    # - 10 um wavelength: the largest atmospheric slope moves a spot by < 0.1 lambda/d,
    #   so the response is linear and centroid / f is the slope, with no scaling back.
    # - The centroids of a flat wavefront are subtracted, as on a real sensor: light
    #   diffracted by the pupil edges biases the spots by up to 0.006 lambda/d, which
    #   at this wavelength is a few hundred nm/m.
    up, fresnel, lam_wfs = 4, 8, 10e-6
    nl = ex["n_subapertures_across"]
    d_sub = diameter / nl
    fine = hp.make_pupil_grid(n * up, n * dx)
    f_number = d_sub / (fresnel * lam_wfs)
    sensor = hp.SquareShackHartmannWavefrontSensorOptics(fine, f_number, nl, diameter)
    subs = np.array(ex["subapertures_col_row_fraction"])
    full = subs[:, 2] == 1
    centres = (subs[full, :2] - (nl - 1) / 2) * d_sub
    lenslets = sensor.mla_grid  # HCIPy lays lenslets out to +-diameter; pick ours
    ours = np.zeros(lenslets.size, dtype=bool)
    for cx, cy in centres:
        ours[np.argmin(np.hypot(lenslets.x - cx, lenslets.y - cy))] = True
    estimator = hp.ShackHartmannWavefrontSensorEstimator(lenslets, sensor.mla_index, ours)
    assert np.allclose(estimator.estimation_grid.points, centres)  # same order as the export
    amplitude = hp.evaluate_supersampled(aperture, fine, 2)

    def slopes_nm_per_m(opd_m):
        field = amplitude * np.exp(2j * np.pi * opd_m / lam_wfs)
        spots = sensor(hp.Wavefront(field, lam_wfs)).power
        return np.asarray(estimator.estimate([spots])) / (f_number * d_sub) * 1e9

    reference = slopes_nm_per_m(np.zeros(fine.size))
    corrs, gains = [], []
    for i, c in enumerate(cases):
        opd = np.kron(np.reshape(c["opd_nm"], (n, n)), np.ones((up, up))).ravel() * 1e-9
        ours_xy = slopes_nm_per_m(opd) - reference
        theirs_xy = np.reshape(c["slopes_nm_per_m"], (2, -1))[:, full]
        # Remove the mean x and y slope over the fully lit subapertures from both.
        a = (ours_xy - ours_xy.mean(axis=1, keepdims=True)).ravel()
        b = (theirs_xy - theirs_xy.mean(axis=1, keepdims=True)).ravel()
        corrs.append(np.corrcoef(a, b)[0, 1])
        gains.append((a @ b) / (b @ b))  # HCIPy = gain x export
        print(
            f"D case {i}: {full.sum()} fully lit subapertures, export rms {b.std():.0f} nm/m, "
            f"correlation {corrs[-1]:.4f}, regression slope {gains[-1]:.4f}"
        )

    summary = {
        "pupil_area_ratio": float(area / area_ex),
        "strehl_rel_diff_max": float(max(d_strehl)),
        "psf_core_abs_diff_max": float(max(d_core)),
        "detilted_rms_rel_diff_max": float(max(d_detilt)),
        "fit_residual_rel_diff_max": float(max(d_fit)),
        "slope_correlation_min": float(min(corrs)),
        "slope_regression_worst": float(max(gains, key=lambda g: abs(g - 1))),
    }
    ok = bool(
        abs(summary["pupil_area_ratio"] - 1) < TOL_AREA
        and summary["strehl_rel_diff_max"] < TOL_STREHL
        and summary["psf_core_abs_diff_max"] < TOL_CORE
        and summary["detilted_rms_rel_diff_max"] < TOL_FIT
        and summary["fit_residual_rel_diff_max"] < TOL_FIT
        and summary["slope_correlation_min"] > MIN_CORR
        and abs(summary["slope_regression_worst"] - 1) < TOL_SLOPE
    )
    print(json.dumps({"ok": ok, **summary}))
    return 0 if ok else 1


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    sys.exit(main(sys.argv[1]))
