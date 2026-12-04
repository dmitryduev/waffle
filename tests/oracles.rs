//! Oracles: closed forms and constants the simulator did not write, checked against what it computes.
//! Run with `cargo test --release`; in a debug build the minute-long loops take much longer.

use std::f64::consts::{PI, TAU};
use waffle::constants::*;
use waffle::num::{C64, Fft2, Rng};
use waffle::sim::*;

fn quiet(screen_n: usize) -> Config {
    Config { screen_n, science: false, ..Config::default() }
}

/// Modified Bessel function K_nu(x) from its integral: the integral of exp(-x cosh t) cosh(nu t) over t >= 0.
fn bessel_k(nu: f64, x: f64) -> f64 {
    let h = 1e-3;
    (0..40_000).map(|k| (k as f64 + 0.5) * h).map(|t| (-x * t.cosh()).exp() * (nu * t).cosh() * h).sum()
}

/// Bessel J1 from its integral: (1/pi) times the integral of cos(t - x sin t) over 0..pi.
fn bessel_j1(x: f64) -> f64 {
    let n = 2000;
    (0..n).map(|k| (k as f64 + 0.5) * PI / n as f64).map(|t| (t - x * t.sin()).cos()).sum::<f64>() / n as f64
}

/// Von Karman structure function for r0 = 1 m: D(r) = 2 sigma^2 [1 - 2^(1/6)/Gamma(5/6) (kr)^(5/6) K_5/6(kr)],
/// k = 2 pi / L0, sigma^2 = 0.022896 * 2 pi * (3/5) * L0^(5/3) (the integral of the spectrum over the plane).
fn von_karman_d(r: f64) -> f64 {
    let sigma2 = 0.022896 * TAU * 0.6 * OUTER_SCALE_M.powf(5.0 / 3.0);
    let kr = TAU * r / OUTER_SCALE_M;
    const GAMMA_5_6: f64 = 1.128_787_029_908_126;
    2.0 * sigma2 * (1.0 - 2f64.powf(1.0 / 6.0) / GAMMA_5_6 * kr.powf(5.0 / 6.0) * bessel_k(5.0 / 6.0, kr))
}

#[test]
fn phase_screens_follow_the_von_karman_structure_function() {
    // the closed form must itself approach Kolmogorov's 6.88 r^(5/3) at small separations, with the known
    // first correction for a finite outer scale, 1 - 1.485 (r / L0)^(1/3)
    let kolmogorov = 6.88 * 0.001f64.powf(5.0 / 3.0) * (1.0 - 1.485 * (0.001 / OUTER_SCALE_M).powf(1.0 / 3.0));
    println!("closed form at 1 mm over corrected Kolmogorov: {:.4}", von_karman_d(0.001) / kolmogorov);
    assert!((von_karman_d(0.001) / kolmogorov - 1.0).abs() < 0.01);
    let n = SCREEN_N;
    let mut rng = Rng::new(7);
    let screens: Vec<Vec<f32>> = (0..6).flat_map(|_| make_screens(n, &mut rng)).collect();
    for sep in [4usize, 8, 16, 32, 64, 88] {
        let mut sum = 0.0;
        for s in &screens {
            for j in (0..n).step_by(3) {
                for i in (0..n).step_by(3) {
                    let here = s[j * n + i] as f64;
                    sum += (s[j * n + (i + sep) % n] as f64 - here).powi(2)
                        + (s[(j + sep) % n * n + i] as f64 - here).powi(2);
                }
            }
        }
        let measured = sum / (2 * screens.len() * n.div_ceil(3).pow(2)) as f64;
        let theory = von_karman_d(sep as f64 * DX);
        println!(
            "D({:.3} m): measured {measured:.4} theory {theory:.4} rad^2, ratio {:.3}",
            sep as f64 * DX,
            measured / theory
        );
        assert!((measured / theory - 1.0).abs() < 0.05, "structure function off by more than 5% at {sep} px");
    }
}

#[test]
fn sky_moves_at_the_wind_speed() {
    // frozen flow: a point of the pupil sees each layer's screen at a separation of wind x time, so the
    // temporal structure function is the layers' sum of the spatial one. Nothing else pins the time axis
    // without going through the loop.
    let mut sim = Sim::new(quiet(SCREEN_N));
    let k = sim.knobs;
    let r0 = 0.98 * LAMBDA_SEEING_NM * 1e-9 / (k.seeing * ARCSEC);
    // short lags, 6 to 30 cm of sky: at longer ones a minute of wind is too few independent patches
    for lag in [12usize, 24] {
        let (mut sum, mut n) = (0.0, 0usize);
        for _ in 0..300 {
            sim.tick();
            let before = sim.atmosphere().to_vec();
            (0..lag).for_each(|_| sim.tick());
            for (a, b) in before.iter().zip(sim.atmosphere()).step_by(7) {
                sum += ((a - b) * TAU / LAMBDA_SEEING_NM).powi(2);
                n += 1;
            }
        }
        let tau = lag as f64 / LOOP_HZ;
        let theory = r0.powf(-5.0 / 3.0)
            * LAYERS.iter().map(|&(frac, speed, _)| frac * von_karman_d(k.wind * speed * tau)).sum::<f64>();
        let measured = sum / n as f64;
        println!(
            "{:.0} ms apart: measured {measured:.3} theory {theory:.3} rad^2, ratio {:.3}",
            1e3 * tau,
            measured / theory
        );
        // twice or half the wind would give a ratio near 3 or 0.3
        assert!((measured / theory - 1.0).abs() < 0.15, "the sky is not moving at the wind speed");
    }
}

#[test]
fn curvature_along_one_axis_gives_slopes_along_that_axis() {
    // the reconstructor is built from the same routine as the measurement, so the loop closes just as well
    // with x and y swapped, or a sign flipped; this and the HCIPy run would notice either, and the
    // sensor-frame test of tests/transitions.rs notices the swap
    let sim = Sim::new(quiet(256));
    let subs = sim.subap_list();
    let n = subs.len();
    let full: Vec<usize> = (0..n).filter(|&k| subs[k].2 == 1.0).collect();
    let c = 3.0; // nm per m^2: the slope along the axis is 2 c x, and central differences are exact for it
    for axis in 0..2 {
        let at = |p: usize| ([p % NG, p / NG][axis] as f64 - (NG as f64 - 1.0) / 2.0) * DX;
        let opd: Vec<f64> = (0..NG * NG).map(|p| c * at(p).powi(2)).collect();
        let s = sim.slopes_of(&opd);
        let (along, across) = if axis == 0 { (&s[..n], &s[n..]) } else { (&s[n..], &s[..n]) };
        assert!(across.iter().all(|v| v.abs() < 1e-9), "axis {axis}: slopes across the curvature");
        for &k in &full {
            // the mean slope is removed, so compare differences: 2 c x pitch per subaperture, rising with x (or y)
            let cell = |k: usize| [subs[k].0, subs[k].1][axis] as f64;
            let expected = 2.0 * c * PITCH * (cell(k) - cell(full[0]));
            assert!((along[k] - along[full[0]] - expected).abs() < 1e-9, "axis {axis}, subaperture {k}");
        }
    }
}

#[test]
fn open_loop_long_exposure_has_the_seeing_limited_width() {
    for seeing in [0.8, 1.31, 2.0] {
        let mut sim = Sim::new(Config { stack_frames: usize::MAX, seed: 3, ..Config::default() });
        sim.knobs = Knobs { seeing, wind: 60.0, lumped: false, loop_closed: false, ..Knobs::default() };
        sim.step(60.0 * SCI_FRAME_STEPS as f64 / LOOP_HZ);
        // Tokovinin 2002: 0.976 lambda / r0, narrowed by the outer scale
        let r0 = 0.98 * LAMBDA_SEEING_NM * 1e-9 / (seeing * ARCSEC) * (LAMBDA_I_NM / LAMBDA_SEEING_NM).powf(1.2);
        let theory = 0.976 * LAMBDA_I_NM * 1e-9 / r0 / ARCSEC * (1.0 - 2.183 * (r0 / OUTER_SCALE_M).powf(0.356)).sqrt();
        println!(
            "seeing {seeing}: FWHM in i' {:.3} arcsec, theory {theory:.3}, ratio {:.3}",
            sim.tel.fwhm_sum,
            sim.tel.fwhm_sum / theory
        );
        assert!((sim.tel.fwhm_sum / theory - 1.0).abs() < 0.10);
    }
}

#[test]
fn diffraction_psf_matches_the_annular_airy_pattern() {
    let mut sim = Sim::new(quiet(256));
    for band in [Band::I, Band::J] {
        sim.set_band(band);
        let psf = sim.psf_of(&vec![0.0; NG * NG]);
        let n = band.n_fft();
        let (eps, peak) = (D_SECONDARY_M / D_PRIMARY_M, psf[n / 2 * n + n / 2]);
        let mut worst: f64 = 0.0;
        for j in 0..n {
            for i in 0..n {
                let r = (i as f64 - (n / 2) as f64).hypot(j as f64 - (n / 2) as f64);
                if r > 0.0 && r < 60.0 {
                    let x = PI * D_PRIMARY_M * r * sim.psf_scale_arcsec() * ARCSEC / (band.lambda_nm() * 1e-9);
                    let amp =
                        (2.0 * bessel_j1(x) / x - eps * eps * 2.0 * bessel_j1(eps * x) / (eps * x)) / (1.0 - eps * eps);
                    worst = worst.max((psf[j * n + i] / peak - amp * amp).abs());
                }
            }
        }
        // The peak itself: of the light an ideal pupil passes, the central sample holds (pupil area) (pixel /
        // lambda)^2. The sampled pupil passes w^2 instead of w of the light in its edge pixels, and the PSF
        // is normalised to what it passes.
        let (sum_w, sum_w2) = sim.pupil().iter().fold((0.0, 0.0), |(a, b), w| (a + w, b + w * w));
        let area = PI / 4.0 * (D_PRIMARY_M.powi(2) - D_SECONDARY_M.powi(2));
        let central = area * (sim.psf_scale_arcsec() * ARCSEC / (band.lambda_nm() * 1e-9)).powi(2);
        println!(
            "annular PSF in {}: worst deviation {worst:.4} of the peak; central sample {:.5} of the light, analytic {central:.5}",
            band.name(),
            peak * sum_w2 / sum_w
        );
        assert!(worst < 0.01 && (peak * sum_w2 / sum_w / central - 1.0).abs() < 0.002);
        // and the simulator's own Strehl factor on this grid is that peak over what the 3 arcsec box holds
        let boxed = sim.diffraction_ratio();
        assert!(boxed > peak && boxed < 1.1 * peak, "3 arcsec box should hold over 90% of a diffraction-limited star");
    }
}

#[test]
fn strehl_box_and_width_measure_what_they_say() {
    // a spike on a flat floor: the box is 80 pixels on a side at 0.0375 arcsec per pixel, [peak - 40, peak + 40)
    let n = 200;
    let mut img = vec![0.001; n * n];
    img[70 * n + 120] = 1.0;
    let (ratio, pi, pj) = peak_over_box(&img, n, 0.0375);
    assert_eq!((pi, pj), (120, 70));
    assert!((ratio - 1.0 / (1.0 + 0.001 * 6399.0)).abs() < 1e-12);
    // near a corner the box is cut by the edge of the image
    img[70 * n + 120] = 0.001;
    img[10 * n + 195] = 1.0;
    assert!((peak_over_box(&img, n, 0.0375).0 - 1.0 / (1.0 + 0.001 * (45.0 * 50.0 - 1.0))).abs() < 1e-12);
    // Gaussians of known width, on and off the pixel grid
    for (fwhm, cx, cy) in [(2.5, 100.0, 100.0), (2.5, 100.5, 99.5), (4.3, 100.3, 100.0), (27.0, 99.7, 100.2)] {
        let sigma: f64 = fwhm / (8.0 * 2f64.ln()).sqrt();
        let g: Vec<f64> = (0..n * n)
            .map(|p| (-(((p % n) as f64 - cx).powi(2) + ((p / n) as f64 - cy).powi(2)) / (2.0 * sigma * sigma)).exp())
            .collect();
        let measured = fwhm_px(&g, n);
        println!("Gaussian of FWHM {fwhm} px at ({cx}, {cy}): measured {measured:.3}");
        assert!((measured / fwhm - 1.0).abs() < 0.05);
    }
}

#[test]
fn small_aberrations_follow_marechal() {
    let mut sim = Sim::new(Config { seed: 5, ..quiet(512) });
    sim.tick();
    let (shape, rms) = sim.detilted(sim.atmosphere());
    let flat_peak = sim.psf_of(&vec![0.0; NG * NG]).into_iter().fold(0.0, f64::max);
    for sigma in [0.2, 0.4, 0.6] {
        let opd: Vec<f64> = shape.iter().map(|v| v / rms * sigma * LAMBDA_I_NM / TAU).collect();
        let strehl = sim.psf_of(&opd).into_iter().fold(0.0, f64::max) / flat_peak;
        println!("sigma {sigma} rad: Strehl {strehl:.4}, exp(-sigma^2) {:.4}", (-sigma * sigma).exp());
        assert!((strehl / (-sigma * sigma).exp() - 1.0).abs() < 0.10);
    }
}

/// Largest root magnitude of z^(d+1) - (1 - leak) z^d + gain (Durand-Kerner).
fn spectral_radius(gain: f64, leak: f64, d: usize) -> f64 {
    let n = d + 1;
    let poly = |z: C64| z.powu(n as u32) - z.powu(d as u32) * (1.0 - leak) + gain;
    let mut roots: Vec<C64> = (0..n).map(|k| C64::from_polar(0.9, 0.4 + TAU * k as f64 / n as f64)).collect();
    for _ in 0..500 {
        for k in 0..n {
            let denom: C64 = (0..n).filter(|&m| m != k).map(|m| roots[k] - roots[m]).product();
            let step = poly(roots[k]) / denom;
            roots[k] -= step;
        }
    }
    roots.iter().map(|z| z.norm()).fold(0.0, f64::max)
}

fn bisect(mut lo: f64, mut hi: f64, mut unstable: impl FnMut(f64) -> bool) -> f64 {
    for _ in 0..12 {
        let mid = 0.5 * (lo + hi);
        if unstable(mid) { hi = mid } else { lo = mid }
    }
    0.5 * (lo + hi)
}

#[test]
fn loop_goes_unstable_at_the_gain_the_z_domain_predicts() {
    // no sky, no noise: a small kick either dies or grows
    let mut sim = Sim::new(Config { noise: false, ..quiet(256) });
    for (leak, textbook) in [(0.0, Some([2.0, 1.0, 0.6180])), (LEAK0, None)] {
        for d in 0..3 {
            let predicted = bisect(0.2, 2.5, |g| spectral_radius(g, leak, d) > 1.0);
            if let Some(t) = textbook {
                assert!((predicted - t[d]).abs() < 2e-3, "root finder disagrees with the textbook limit");
            }
            let mut rng = Rng::new(11);
            let kick: Vec<f64> = (0..120).map(|_| 1e-3 * rng.gauss()).collect();
            let measured = bisect(0.2, 2.5, |g| {
                sim.reset();
                sim.knobs = Knobs {
                    gain: g,
                    leak,
                    latency: d,
                    seeing: 1e-9,
                    lumped: false,
                    loop_closed: true,
                    ..Knobs::default()
                };
                sim.set_commands(|n| kick[n]);
                let before = sim.max_command();
                (0..2000).for_each(|_| sim.tick());
                sim.max_command() > 10.0 * before
            });
            println!("leak {leak}, latency {d}: unstable above gain {measured:.4}, predicted {predicted:.4}");
            assert!((measured / predicted - 1.0).abs() < 0.03);
        }
    }
}

#[test]
fn committed_strehl_factors_follow_from_the_aperture_and_pixel_scale() {
    // The pipeline's factor: peak pixel of the diffraction-limited PSF over its flux in the 3 arcsec box.
    // Sampled 5x finer than the drizzled pixel, then binned, with the peak in the middle of a pixel.
    let (n, over) = (2048usize, 5i64);
    let mut fft = Fft2::new(n);
    for f in &STREHL_FACTORS {
        let d_px = f.scale_arcsec / over as f64 * ARCSEC * n as f64 * f.d1_m / (f.lambda_nm * 1e-9);
        let side = d_px.ceil() as usize + 2;
        let mut field = vec![C64::default(); n * n];
        for j in 0..side {
            for i in 0..side {
                let mut inside = 0;
                for v in 0..8 {
                    for u in 0..8 {
                        let x = i as f64 + (u as f64 + 0.5) / 8.0 - side as f64 / 2.0;
                        let y = j as f64 + (v as f64 + 0.5) / 8.0 - side as f64 / 2.0;
                        inside += (d_px / 2.0 * f.d2_m / f.d1_m..=d_px / 2.0).contains(&x.hypot(y)) as u32;
                    }
                }
                field[j * n + i] = C64::new(inside as f64 / 64.0, 0.0);
            }
        }
        fft.run(&mut field, false, side);
        let at =
            |i: i64, j: i64| field[j.rem_euclid(n as i64) as usize * n + i.rem_euclid(n as i64) as usize].norm_sqr();
        let pixel = |ci: i64, cj: i64| {
            (-2..=2)
                .flat_map(|dj| (-2..=2).map(move |di| (di, dj)))
                .map(|(di, dj)| at(over * ci + di, over * cj + dj))
                .sum::<f64>()
        };
        // archive.py: boxsize = round(3 / scale); the box is [peak - round(boxsize / 2), peak + round(boxsize / 2))
        let half = ((STREHL_BOX_ARCSEC / f.scale_arcsec).round() / 2.0).round_ties_even() as i64;
        let boxed: f64 =
            (-half..half).flat_map(|cj| (-half..half).map(move |ci| (ci, cj))).map(|(ci, cj)| pixel(ci, cj)).sum();
        let factor = pixel(0, 0) / boxed;
        println!(
            "{} {}: computed {factor:.5}, committed {:.5}, ratio {:.3}",
            f.site,
            f.filter,
            f.factor,
            factor / f.factor
        );
        assert!((factor / f.factor - 1.0).abs() < 0.05);
    }
}

#[test]
fn headless_runs_are_bit_identical() {
    let run = |seed: u64| {
        let mut sim = Sim::new(Config { seed, screen_n: 512, ..Config::default() });
        sim.close_loop();
        (0..12)
            .map(|_| {
                sim.step(SCI_FRAME_STEPS as f64 / LOOP_HZ);
                serde_json::to_string(&sim.tel).unwrap()
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let (a, b, c) = (run(4), run(4), run(5));
    assert!(a == b, "same seed, different output");
    assert!(a != c, "different seeds gave the same output");
    assert!(a.contains("\"frames\":12"));
}

/// Slope noise the quad cells add [nm/m rms] for a subaperture with lit fraction `frac`: gain times sqrt(N + 4 RON^2) / N.
fn slope_noise(frac: f64, laser_return: f64) -> f64 {
    let e = 4.0 * laser_return * frac * E_PER_COUNT;
    let sigma_spot = SPOT_FWHM_ARCSEC * ARCSEC / (8.0 * 2f64.ln()).sqrt();
    sigma_spot * (PI / 2.0).sqrt() * 1e9 * (e + 4.0 * READ_NOISE_E * READ_NOISE_E).sqrt() / e
}

#[test]
fn waffle_is_a_random_walk_that_only_the_leak_bounds() {
    // Closed form for the walk: each frame adds gain * (ghost . noise) / (GHOST_REL * s_med) to the unit-norm
    // checkerboard coefficient; per actuator that is 1/sqrt(120) of it.
    let step_counts = |sim: &Sim| {
        let n = sim.n_subaps();
        let var: f64 = sim
            .ghost()
            .iter()
            .enumerate()
            .map(|(j, u)| (u * slope_noise(sim.subap_list()[j % n].2, LASER_RETURN0)).powi(2))
            .sum();
        GAIN0 * var.sqrt() / (GHOST_REL * sim.singular[60]) / 120f64.sqrt() * COUNTS_PER_NM
    };
    let seconds = 30.0;
    // returns the waffle amplitude at every step, the largest number of actuators at a stop in one exposure, and the sim.
    // The thresholds on runs under the sky are loose on purpose: those depend on one realisation of a random walk.
    let run = |leak: f64, filter: bool, noise: bool, sky: bool| {
        let mut sim = Sim::new(Config { filter_waffle: filter, noise, seed: 3, ..quiet(SCREEN_N) });
        sim.knobs =
            Knobs { leak, seeing: if sky { SEEING0_ARCSEC } else { 1e-9 }, loop_closed: true, ..Knobs::default() };
        sim.step(1.0);
        let mut stops = 0;
        let trace: Vec<f64> = (0..(seconds * LOOP_HZ) as usize)
            .map(|_| {
                sim.tick();
                stops = stops.max(sim.tel.saturated);
                sim.tel.waffle
            })
            .collect();
        (trace, stops, sim)
    };
    let rms = |v: &[f64]| (v.iter().map(|x| x * x).sum::<f64>() / v.len() as f64).sqrt();
    let per_second = |trace: &[f64]| rms(&trace.chunks(1200).map(|c| c[c.len() - 1] - c[0]).collect::<Vec<_>>());

    // no sky: nothing but sensor noise on the ghost, and the walk is the closed form
    let (alone, _, sim) = run(0.0, false, true, false);
    let x = step_counts(&sim);
    println!(
        "predicted walk: {x:.1} counts per frame; a second of it {:.0}, measured without sky {:.0}",
        x * 1199f64.sqrt(),
        per_second(&alone)
    );
    assert!(
        (per_second(&alone) / (x * 1199f64.sqrt()) - 1.0).abs() < 0.20,
        "zero-leak drift is not the predicted random walk"
    );

    // under the sky with zero leak it reaches the stroke limits; the instrument's leak holds it at the predicted level
    let peak = |trace: &[f64]| trace.iter().fold(0.0, |m: f64, w| m.max(w.abs()));
    let (free, stops, _) = run(0.0, false, true, true);
    println!(
        "zero leak under the sky: a second of drift {:.0} counts, peak {:.0} counts, up to {stops} actuators at a stop in one exposure",
        per_second(&free),
        peak(&free)
    );
    assert!(stops >= 1 && peak(&free) > 4000.0, "zero-leak waffle should reach the stroke limits within {seconds} s");
    let (held, stops, _) = run(LEAK0, false, true, true);
    let bound = x / (2.0 * LEAK0 - LEAK0 * LEAK0).sqrt();
    println!(
        "leak {LEAK0}: waffle rms {:.0} counts, predicted {bound:.0}, peak {:.0}; at most {stops} actuators at a stop",
        rms(&held),
        peak(&held)
    );
    assert!((rms(&held) / bound - 1.0).abs() < 0.25, "leak-bounded waffle is not at the predicted level");
    assert!(stops < 3 && peak(&held) < 2500.0, "the default loop should hold the checkerboard down");

    let (dark, _, _) = run(0.0, false, false, true);
    println!(
        "zero leak, no sensor noise: a second of drift {:.0} counts (sky leaking into the ghost)",
        per_second(&dark)
    );
    assert!(per_second(&dark).powi(2) < 0.2 * per_second(&alone).powi(2), "the sky, not the noise, is driving waffle");

    let (filtered, stops, _) = run(0.0, true, true, true);
    println!(
        "zero leak, waffle filtered out of the reconstructor: rms {:.0} counts, a second of drift {:.0}",
        rms(&filtered),
        per_second(&filtered)
    );
    assert!(
        per_second(&filtered).powi(2) < 0.05 * per_second(&alone).powi(2) && stops < 3,
        "without the ghost there should be no walk"
    );
}

#[test]
fn high_gain_instability_is_a_different_failure() {
    let mut sim = Sim::new(quiet(SCREEN_N));
    sim.close_loop();
    sim.step(3.0);
    assert_eq!(sim.tel.saturated, 0, "default loop should not touch the stroke limits");
    let calm = sim.tel.res_nm;
    let swing = |sim: &Sim| {
        (sim.dm_counts().iter().flatten().map(|c| (c - DM_BIAS_COUNTS).powi(2)).sum::<f64>() / 120.0).sqrt()
    };
    println!("default loop: actuators swing {:.0} counts rms about the bias", swing(&sim));
    sim.knobs.gain = 1.15; // above the one-frame-latency limit of 1
    sim.step(1.0);
    // at the limit the roots sit at 60 degrees: the mirror rings with a period of 6 frames, so an actuator's
    // step-to-step change three frames later is its mirror image, and six frames later itself again
    let trace: Vec<f64> = (0..601)
        .map(|_| {
            sim.tick();
            sim.dm_counts()[5 * 12 + 2].unwrap()
        })
        .collect();
    let moves: Vec<f64> = trace.windows(2).map(|w| w[1] - w[0]).collect();
    let power: f64 = moves.iter().map(|m| m * m).sum();
    let corr = |lag: usize| moves.windows(lag + 1).map(|w| w[0] * w[lag]).sum::<f64>() / power;
    println!(
        "gain 1.15: residual {:.0} nm (was {calm:.0}), waffle {:.0} counts, autocorrelation of an actuator's moves at 3 frames {:.2}, at 6 frames {:.2}",
        sim.tel.res_nm,
        sim.tel.waffle,
        corr(3),
        corr(6)
    );
    assert!(sim.tel.res_nm > 2.0 * calm, "the loop should be ringing");
    println!("actuators at a stop in this exposure: {}", sim.tel.saturated);
    assert!(sim.tel.saturated >= 10, "and ringing into the stops");
    assert!(corr(3) < -0.5 && corr(6) > 0.5, "ringing should have a period of six frames");
    let swing = swing(&sim);
    println!("ringing: actuators swing {swing:.0} counts rms; the checkerboard in that is {:.0}", sim.tel.waffle.abs());
    assert!(sim.tel.waffle.abs() < 0.3 * swing, "this is not the checkerboard");
}

#[test]
fn measurement_noise_term_matches_its_formula_and_the_paper() {
    // sky off, noise on, waffle filtered: what is left on the wavefront is sensor noise through the loop
    let mut sim = Sim::new(Config { filter_waffle: true, ..quiet(256) });
    sim.knobs = Knobs { seeing: 1e-9, lumped: false, loop_closed: true, ..Knobs::default() };
    sim.step(6.0);
    println!(
        "noise only: residual {:.1} nm, formula {:.1} nm, paper {PAPER_MEASUREMENT_NM} nm",
        sim.tel.res_nm,
        sim.noise_nm()
    );
    assert!((sim.tel.res_nm / sim.noise_nm() - 1.0).abs() < 0.10);
    assert!(
        (sim.noise_nm() / PAPER_MEASUREMENT_NM - 1.0).abs() < 0.05,
        "E_PER_COUNT no longer calibrates the noise to the paper"
    );
}

#[test]
fn mirror_fits_turbulence_about_as_well_as_the_textbook_says() {
    let mut sim = Sim::new(Config { seed: 9, ..quiet(SCREEN_N) });
    sim.knobs.wind = 400.0; // a new patch of sky every few steps
    let (mut fit2, mut n) = (0.0, 0.0);
    for _ in 0..300 {
        (0..5).for_each(|_| sim.tick());
        fit2 += sim.fit_residual(sim.atmosphere()).0.powi(2);
        n += 1.0;
    }
    let coefficient = (TAU * (fit2 / n).sqrt() / LAMBDA_SEEING_NM).powi(2) / (PITCH / sim.tel.r0).powf(5.0 / 3.0);
    println!(
        "fitting error {:.1} nm = {coefficient:.3} (d/r0)^(5/3) rad^2; textbook 0.28 for an unbounded mirror",
        (fit2 / n).sqrt()
    );
    // Below 0.28: a least-squares fit over this annulus has 120 actuators for about 74 subaperture areas of pupil.
    assert!((0.17..0.26).contains(&coefficient));
    // The sky is read between its pixels; that must not blur away what the mirror cannot fit. With no wind
    // the screens are read on their own pixels, so the two must agree.
    let nm_per_unit = sim.tel.r0.powf(-5.0 / 6.0) * LAMBDA_SEEING_NM / TAU;
    let mut frozen2 = 0.0;
    for k in 0..300 {
        let (at_i, at_j) = (k % 20 * 97, k / 20 * 131);
        let patch: Vec<f64> = (0..NG * NG)
            .map(|p| {
                sim.screens()[k % 2][((p / NG + at_j) % SCREEN_N) * SCREEN_N + (p % NG + at_i) % SCREEN_N] as f64
                    * nm_per_unit
            })
            .collect();
        frozen2 += sim.fit_residual(&patch).0.powi(2) / 300.0;
    }
    println!("the same on unshifted screens: {:.1} nm", frozen2.sqrt());
    assert!(((fit2 / n) / frozen2 - 1.0).abs() < 0.08, "interpolating the screens changes the fitting error");
}

#[test]
fn registration_recovers_injected_shifts() {
    let n = 200;
    let mut fft = Fft2::new(n);
    let mut buf = vec![C64::default(); n * n];
    let blob: Vec<f64> = (0..n * n)
        .map(|p| (-(((p % n) as f64 - 100.0).powi(2) + ((p / n) as f64 - 100.0).powi(2)) / (2.0 * 1.3 * 1.3)).exp())
        .collect();
    for (dx, dy) in [(0.0, 0.0), (3.3, -2.6), (-10.45, 7.5), (0.5, 0.5)] {
        let moved = fourier_shift(&blob, &mut fft, &mut buf, dx, dy);
        let (mx, my) = locate(&moved, n, 1.5);
        println!("shift ({dx}, {dy}) found at ({mx:.3}, {my:.3})");
        assert!((mx - dx).abs() < 0.1 && (my - dy).abs() < 0.1);
    }
}

#[test]
fn closing_the_loop_sharpens_and_stop_flattens() {
    let mut sim = Sim::new(Config::default());
    sim.step(4.0);
    let open = sim.tel.clone();
    sim.close_loop();
    sim.step(6.0);
    let closed = sim.tel.clone();
    println!(
        "open:   Strehl {:.3}%, sum FWHM {:.2}\", stack FWHM {:.2}\", residual {:.0} nm",
        100.0 * open.strehl_reg,
        open.fwhm_sum,
        open.fwhm_reg,
        open.res_nm
    );
    println!(
        "closed: Strehl {:.3}%, sum FWHM {:.2}\", stack FWHM {:.2}\", residual {:.0} nm",
        100.0 * closed.strehl_reg,
        closed.fwhm_sum,
        closed.fwhm_reg,
        closed.res_nm
    );
    assert!(
        closed.strehl_reg > 3.0 * open.strehl_reg
            && closed.fwhm_reg < 0.6 * open.fwhm_reg
            && closed.res_nm < 0.4 * open.res_nm
    );
    println!("closed, plain sum: Strehl {:.3}%", 100.0 * closed.strehl_sum);
    // shift-and-add in the right direction: with the sign of the registration flipped the stack is the worse one
    assert!(closed.strehl_reg > 2.0 * closed.strehl_sum && closed.fwhm_reg < closed.fwhm_sum);
    assert!(
        closed.saturated < 3 && closed.dm_median > DM_OK.0 && closed.dm_median < DM_OK.1,
        "default state should sit in the dashboard's green band"
    );
    sim.stop();
    sim.step(0.1);
    assert!(sim.tel.stopped && !sim.knobs.loop_closed);
    assert!(sim.dm_counts().iter().flatten().all(|&c| c == DM_BIAS_COUNTS), "stop must leave the mirror flat");
    sim.close_loop();
    sim.step(0.5);
    assert!(!sim.tel.stopped && sim.tel.dm_max > DM_BIAS_COUNTS);
}
