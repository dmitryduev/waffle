//! Transitions and outputs the oracles do not reach. Each test here fails on one one-line regression
//! that the rest of the suite lets through.

use waffle::constants::*;
use waffle::sim::*;

/// No sky, no sensor noise, no leak, loop closed: the mirror moves only when the loop moves it.
fn bench() -> Sim {
    let mut sim = Sim::new(Config { screen_n: 256, science: false, noise: false, ..Config::default() });
    sim.knobs = Knobs { seeing: 1e-9, leak: 0.0, lumped: false, loop_closed: true, ..Knobs::default() };
    sim
}

/// A mirror shape the sensor can see [nm].
fn bumps(n: usize) -> f64 {
    100.0 * (0.7 * n as f64).sin()
}

/// Column of each live actuator on the 12x12 grid, in command order.
fn columns() -> Vec<f64> {
    (0..N_ACT * N_ACT).filter(|&k| !dm_masked(k / N_ACT, k % N_ACT)).map(|k| (k % N_ACT) as f64 - 5.5).collect()
}

#[test]
fn reducing_the_latency_uses_the_newest_measurement() {
    let mut sim = bench();
    (sim.knobs.latency, sim.knobs.gain) = (2, 0.0);
    sim.set_commands(bumps);
    (0..4).for_each(|_| sim.tick()); // two measurements of the bumps are waiting
    sim.set_commands(|_| 0.0);
    (sim.knobs.latency, sim.knobs.gain) = (0, 0.5);
    sim.tick(); // the fresh measurement is of a flat mirror under no sky
    assert!(sim.max_command() < 0.01, "a stale measurement moved the mirror by {} nm", sim.max_command());
}

#[test]
fn an_open_loop_bleeds_the_mirror_at_the_leak_rate() {
    let mut sim = bench();
    (sim.knobs.loop_closed, sim.knobs.leak) = (false, LEAK0);
    sim.set_commands(|_| 100.0);
    (0..10).for_each(|_| sim.tick());
    assert!((sim.max_command() - 100.0 * (1.0 - LEAK0).powi(10)).abs() < 1e-9, "{}", sim.max_command());
}

#[test]
fn the_waffle_filter_takes_effect_on_a_running_loop() {
    let mut sim = Sim::new(Config { screen_n: 256, science: false, seed: 3, ..Config::default() });
    sim.knobs = Knobs { seeing: 1e-9, leak: 0.0, lumped: false, loop_closed: true, ..Knobs::default() };
    let drift = |sim: &mut Sim| {
        let trace: Vec<f64> = (0..4800).map(|_| (sim.tick(), sim.tel.waffle).1).collect();
        (trace.chunks(1200).map(|c| (c[1199] - c[0]).powi(2)).sum::<f64>() / 4.0).sqrt()
    };
    let walking = drift(&mut sim);
    sim.set_waffle_filter(true);
    let filtered = drift(&mut sim);
    println!("a second of waffle drift: {walking:.0} counts, {filtered:.0} after the filter went on");
    assert!(sim.ghost().is_empty() && walking > 500.0 && filtered < 0.2 * walking);
}

#[test]
fn a_stop_forgets_the_measurements_in_the_queue() {
    let mut sim = bench();
    sim.knobs.gain = 0.0;
    sim.set_commands(bumps);
    (0..3).for_each(|_| sim.tick()); // a measurement of the bumps is waiting
    sim.stop();
    sim.close_loop();
    sim.knobs.gain = 0.5;
    sim.tick();
    assert!(
        sim.max_command() < 0.01,
        "a measurement from before the stop moved the mirror by {} nm",
        sim.max_command()
    );
}

#[test]
fn the_noise_term_follows_the_latency() {
    for latency in [0, 2] {
        let mut sim = Sim::new(Config { filter_waffle: true, screen_n: 256, science: false, ..Config::default() });
        sim.knobs = Knobs { seeing: 1e-9, lumped: false, loop_closed: true, latency, ..Knobs::default() };
        sim.step(6.0);
        println!("latency {latency}: residual {:.1} nm, formula {:.1} nm", sim.tel.res_nm, sim.noise_nm());
        assert!((sim.tel.res_nm / sim.noise_nm() - 1.0).abs() < 0.10, "latency {latency}");
    }
}

#[test]
fn the_sensor_frame_is_the_right_way_round_and_in_counts() {
    // a mirror curved along x only: every quad cell is unbalanced left to right and balanced bottom to top
    let mut sim = bench();
    sim.knobs.loop_closed = false;
    let col = columns();
    sim.set_commands(|n| 20.0 * col[n] * col[n]);
    sim.tick();
    let px = |c: usize, r: usize| sim.wfs_frame()[r * WFS_FRAME + c];
    let (mut left_right, mut bottom_top) = (0.0, 0.0);
    for (a, b, _) in sim.subap_list() {
        let (c, r) = (2 + 2 * a, 2 + 2 * b);
        left_right += (px(c + 1, r) + px(c + 1, r + 1) - px(c, r) - px(c, r + 1)).abs();
        bottom_top += (px(c, r + 1) + px(c + 1, r + 1) - px(c, r) - px(c + 1, r)).abs();
    }
    println!("quad-cell imbalance: {left_right:.1} counts left to right, {bottom_top:.1} bottom to top");
    assert!(left_right > 10.0 * bottom_top);
    assert!((sim.tel.intensity - LASER_RETURN0).abs() < 1e-9, "without noise the laser card reads the knob");
}

#[test]
fn tilt_inside_an_exposure_is_a_one_axis_rms() {
    // the mirror tilted along x one way for half an exposure and the other way for the rest: +a, -a, nothing along y
    let mut sim = bench();
    sim.knobs.loop_closed = false;
    let (col, a) = (columns(), 100.0); // nm/m
    for (sign, ticks) in [(1.0, 68), (-1.0, 72)] {
        sim.set_commands(|n| sign * a * col[n] * PITCH);
        (0..ticks).for_each(|_| sim.tick());
    }
    let expected = a / 2f64.sqrt() * 1e-9 / ARCSEC * 1e3;
    println!("tilt {:.2} mas, expected {expected:.2}", sim.tel.tilt_mas);
    assert!((sim.tel.tilt_mas / expected - 1.0).abs() < 0.10);
}

#[test]
fn camera_buffers_hold_unit_flux_and_the_frame_strehl_is_the_last_frame() {
    let mut sim = Sim::new(Config { screen_n: 256, ..Config::default() });
    sim.close_loop();
    sim.step(3.0 * SCI_FRAME_STEPS as f64 / LOOP_HZ);
    for which in [Stack::Live, Stack::Sum, Stack::Registered] {
        let total: f64 = sim.psf(which).0.iter().sum();
        assert!((total - 1.0).abs() < 1e-9, "{which:?} holds {total} of the light");
    }
    let (live, n) = sim.psf(Stack::Live);
    let frame = peak_over_box(live, n, sim.psf_scale_arcsec()).0 / sim.diffraction_ratio();
    assert!(sim.tel.strehl_frame == frame && frame != sim.tel.strehl_sum);
}

#[test]
fn only_focal_anisoplanatism_follows_the_seeing() {
    let mut sim = Sim::new(Config { screen_n: 256, science: false, ..Config::default() });
    sim.close_loop();
    for seeing in [SEEING0_ARCSEC, 2.0] {
        sim.knobs.seeing = seeing;
        (0..4).for_each(|_| sim.tick());
        let fa = PAPER_FOCAL_ANISOPLANATISM_NM * (seeing / SEEING0_ARCSEC).powf(5.0 / 6.0);
        assert!(sim.tel.other_nm == PAPER_OTHER_HIGH_ORDER_NM && (sim.tel.fa_nm - fa).abs() < 1e-9);
    }
    // and it is the beacon's error: an open loop uses no beacon
    sim.knobs.loop_closed = false;
    (0..4).for_each(|_| sim.tick());
    assert!(sim.tel.fa_nm == 0.0 && sim.tel.other_nm == PAPER_OTHER_HIGH_ORDER_NM);
}

#[test]
fn a_band_change_late_in_an_exposure_publishes_no_frame() {
    let mut sim = Sim::new(Config { screen_n: 256, ..Config::default() });
    sim.close_loop();
    (0..SCI_FRAME_STEPS + 137).for_each(|_| sim.tick());
    sim.set_band(Band::J);
    (0..3).for_each(|_| sim.tick()); // the exposure ends here, with one sample of it in J
    assert!(sim.tel.frames == 0 && sim.tel.strehl_frame == 0.0, "a frame of one sample was published");
    (0..SCI_FRAME_STEPS).for_each(|_| sim.tick());
    let total: f64 = sim.psf(Stack::Registered).0.iter().sum();
    assert!(sim.tel.frames == 1 && (total - 1.0).abs() < 1e-9, "the first whole exposure in J is the stack");
}

#[test]
fn a_cut_exposure_leaves_no_tilt_samples_behind() {
    let run = |cut_at: usize| {
        let mut sim = Sim::new(Config { screen_n: 256, ..Config::default() });
        sim.close_loop();
        (0..cut_at).for_each(|_| sim.tick());
        sim.set_band(Band::J);
        (cut_at..3 * SCI_FRAME_STEPS).for_each(|_| sim.tick());
        (sim.tel.frames, sim.tel.tilt_mas)
    };
    // changed on the boundary of the second exposure, and three steps before it: the third is the same exposure
    assert_eq!(run(2 * SCI_FRAME_STEPS), run(2 * SCI_FRAME_STEPS - 3));
}

#[test]
fn a_ringing_mirror_stays_inside_its_count_range() {
    let mut sim = Sim::new(Config { screen_n: 256, science: false, ..Config::default() });
    sim.knobs.gain = 1.15;
    sim.close_loop();
    // eighteen whole exposures: the count of actuators at a stop is that of a whole exposure
    sim.step(2.1);
    assert!(sim.tel.saturated >= 10 && sim.tel.dm_min >= 0.0 && sim.tel.dm_max <= DM_MAX_COUNTS);
}
