//! What the simulator makes of a few phase screens, written out for an independent check (tools/hcipy_check.py).

use crate::constants::*;
use crate::sim::{Config, Sim};
use serde_json::{Value, json};

/// Six independent patches of sky at the default seeing, and for each: the geometric slopes, the best-fit
/// residual of the mirror, and the PSF core of the same shape scaled down to 60 nm rms.
pub fn export(seed: u64) -> Value {
    let mut sim = Sim::new(Config { seed, science: false, ..Config::default() });
    sim.knobs.wind = 400.0;
    let flat_peak = sim.psf_of(&vec![0.0; NG * NG]).into_iter().fold(0.0, f64::max);
    let n = sim.band().n_fft();
    let cases: Vec<Value> = (0..6)
        .map(|_| {
            (0..40).for_each(|_| sim.tick());
            let opd = sim.atmosphere().to_vec();
            let (detilted, rms) = sim.detilted(&opd);
            let small: Vec<f64> = detilted.iter().map(|v| v * 60.0 / rms).collect();
            let psf = sim.psf_of(&small);
            let core: Vec<f64> =
                (0..15 * 15).map(|k| psf[(n / 2 + k / 15 - 7) * n + n / 2 + k % 15 - 7] / flat_peak).collect();
            json!({
                "opd_nm": opd,
                "slopes_nm_per_m": sim.slopes_of(&opd),
                "rms_detilted_nm": rms,
                "fit_residual_nm": sim.fit_residual(&opd).0,
                "small_opd_nm": small,
                "small_strehl": psf.iter().cloned().fold(0.0, f64::max) / flat_peak,
                "small_psf_core_15x15_over_flat_peak": core,
            })
        })
        .collect();
    json!({
        "about": "waffle export: see docs/CONVENTIONS.md for grids, units and signs",
        "grid_px": NG, "pixel_m": DX, "margin_px": MARGIN, "d_primary_m": D_PRIMARY_M, "d_secondary_m": D_SECONDARY_M,
        "n_subapertures_across": N_SUB, "px_per_subaperture": PX_PER_SUB, "pitch_m": PITCH,
        "n_actuators_across": N_ACT, "coupling": DM_COUPLING, "lit_fraction": LIT_FRACTION,
        "lambda_nm": sim.band().lambda_nm(), "n_fft": n, "psf_scale_arcsec": sim.psf_scale_arcsec(),
        "pupil_weights": sim.pupil(),
        "subapertures_col_row_fraction": sim.subap_list(),
        "cases": cases,
    })
}
