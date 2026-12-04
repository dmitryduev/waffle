//! The noise term of the budget: its loop gain in closed form at every latency, finite only where the loop is
//! stable; zero at and past the limit; capped at what the residual leaves. And how the total is added up.
use std::collections::VecDeque;
use waffle::sim::{Config, Knobs, Sim, Telemetry, integrator_noise_gain};

#[test]
fn noise_gain_has_no_value_at_or_past_the_stability_limit() {
    // limits for 0, 1 and 2 frames of latency: 1 + a, 1 and (sqrt(a^2 + 4) - a) / 2 with a = 1 - leak
    for (leak, limits) in [(0.0, [2.0, 1.0, 0.618034]), (0.015, [1.985, 1.0, 0.622200])] {
        for (d, limit) in limits.into_iter().enumerate() {
            assert!(integrator_noise_gain(limit - 1e-3, leak, d).is_finite(), "latency {d}: stable just below {limit}");
            for gain in [limit + 1e-5, limit + 0.02] {
                let v = integrator_noise_gain(gain, leak, d);
                assert!(v.is_infinite(), "latency {d}, leak {leak}, gain {gain}: {v} for a loop that does not settle");
            }
        }
    }
    // exactly on the limit the impulse response is 0, 1, 1, 0, -1, -1 for ever
    assert!(integrator_noise_gain(1.0, 0.0, 1).is_infinite());
}

#[test]
fn noise_gain_is_the_sum_of_the_squared_impulse_response_at_every_latency() {
    for (d, g) in [(0, 0.36), (1, 0.36), (2, 0.36), (0, 1.5), (2, 0.55)] {
        let mut hist = VecDeque::from(vec![0.0; d]);
        let (mut c, mut sum) = (0.0f64, 0.0f64);
        for k in 0..100_000 {
            hist.push_back(if k == 0 { 1.0 } else { 0.0 } - c);
            c = 0.985 * c + g * hist.pop_front().unwrap();
            sum += c * c;
        }
        let closed = integrator_noise_gain(g, 0.015, d);
        assert!((closed / sum - 1.0).abs() < 1e-9, "latency {d}, gain {g}: closed form {closed}, sum {sum}");
    }
}

#[test]
fn at_and_past_the_limit_the_noise_term_is_zero_and_the_remainder_takes_it() {
    for gain in [1.0, 1.15] {
        let mut sim = Sim::new(Config { screen_n: 256, science: false, ..Config::default() });
        sim.knobs.gain = gain;
        sim.close_loop();
        sim.step(0.5);
        let t = &sim.tel;
        println!("gain {gain}: residual {:.0}, noise {:.0}, lag+alias {:.0} nm", t.res_nm, t.noise_nm, t.band_nm);
        assert!(sim.noise_nm() == 0.0 && t.noise_nm == 0.0 && t.band_nm > 0.5 * t.res_nm, "gain {gain}");
    }
}

#[test]
fn the_terms_of_the_budget_never_exceed_the_residual() {
    // a faint return, and a gain just under the limit: the cap binds at both, and the four terms are the
    // residual, split
    for (gain, laser_return) in [(0.36, 10.0), (0.98, 95.6)] {
        let mut sim = Sim::new(Config { screen_n: 256, science: false, ..Config::default() });
        (sim.knobs.gain, sim.knobs.laser_return) = (gain, laser_return);
        sim.close_loop();
        sim.step(2.0);
        let t = &sim.tel;
        let parts = t.fit_nm.powi(2) + t.band_nm.powi(2) + t.noise_nm.powi(2) + t.waffle_nm.powi(2);
        println!("gain {gain}, return {laser_return}: residual {:.1} nm, terms {:.1} nm", t.res_nm, parts.sqrt());
        assert!((parts.sqrt() / t.res_nm - 1.0).abs() < 1e-6, "the terms are the residual, split");
    }
}

#[test]
fn total_is_the_residual_and_the_lumped_terms_in_quadrature() {
    // fitting 3 and waffle 4 make a residual of 5: the total may not lose the waffle
    let t = Telemetry { res_nm: 5.0, fit_nm: 3.0, waffle_nm: 4.0, ..Telemetry::default() };
    assert_eq!(t.total_nm(), 5.0);
    assert_eq!(Telemetry { res_nm: 5.0, fa_nm: 12.0, ..Telemetry::default() }.total_nm(), 13.0);
    assert_eq!(Telemetry { res_nm: 3.0, fa_nm: 4.0, other_nm: 12.0, ..Telemetry::default() }.total_nm(), 13.0);
}

#[test]
fn the_noise_term_over_reads_at_faint_returns_and_the_telemetry_caps_it() {
    // no sky, so the residual is the noise: the small-signal formula against it (docs/CONVENTIONS.md)
    for (laser_return, over) in [(20.0, 1.02), (10.0, 1.17), (5.0, 1.50)] {
        let mut sim = Sim::new(Config { filter_waffle: true, screen_n: 256, science: false, ..Config::default() });
        sim.knobs = Knobs { seeing: 1e-9, lumped: false, loop_closed: true, laser_return, ..Knobs::default() };
        sim.step(30.0);
        let ratio = sim.noise_nm() / sim.tel.res_nm;
        println!(
            "return {laser_return}: formula {:.1} nm, residual {:.1} nm, ratio {ratio:.3}",
            sim.noise_nm(),
            sim.tel.res_nm
        );
        assert!((ratio - over).abs() < 0.03, "return {laser_return}: the documents say {over}");
        assert!(sim.tel.noise_nm <= sim.tel.res_nm + 1e-9, "the budget's noise term may not exceed the residual");
    }
}
