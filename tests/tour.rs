//! The attract mode, played without a terminal: the script must run to its end and the loop must do what
//! each caption says it is doing. And three things the keys do to the app that need no terminal either.

use waffle::app::{Action, App, Knob};
use waffle::constants::*;
use waffle::sim::{Band, Config, Telemetry};

#[test]
fn tour_plays_through_and_the_loop_does_what_the_captions_say() {
    let mut app = App::new(Config::default());
    app.start_tour();
    // (caption, operator seconds it was on screen, telemetry when it was replaced, most actuators at a stop in one exposure meanwhile)
    let mut log: Vec<(String, f64, Telemetry, usize)> = Vec::new();
    let mut at_stop = 0;
    let (mut shown, mut since, mut furthest, mut wall) = (String::new(), 0.0, 0, 0.0);
    loop {
        let before = app.sim.tel.clone();
        app.update(1.0 / 30.0);
        (since, wall) = (since + 1.0 / 30.0, wall + 1.0 / 30.0);
        if app.caption != shown {
            log.push((std::mem::replace(&mut shown, app.caption.clone()), since, before, at_stop));
            (since, at_stop) = (0.0, 0);
        }
        at_stop = at_stop.max(app.sim.tel.saturated);
        let at = app.tour_position().unwrap();
        if at < furthest {
            break; // wrapped around: the tour is an attract mode
        }
        furthest = at;
        assert!(wall < 400.0, "the tour did not finish");
    }
    log.push((shown, since, app.sim.tel.clone(), at_stop));
    for (caption, seconds, t, _) in &log {
        println!(
            "{seconds:5.1} s  Strehl {:4.1}%  res {:4.0} nm  waffle {:6.0}  at stop {:2}  | {}",
            100.0 * t.strehl_reg,
            t.res_nm,
            t.waffle,
            t.saturated,
            caption
        );
    }
    let end_of = |start: &str| {
        log.iter().find(|l| l.0.starts_with(start)).unwrap_or_else(|| panic!("no caption starting {start:?}"))
    };

    let open = &end_of("Closer.").2;
    let closed = &end_of("Cores about").2;
    assert!(
        closed.strehl_reg > 3.0 * open.strehl_reg && closed.fwhm_reg < 0.5 * open.fwhm_sum,
        "closing the loop should sharpen the stack"
    );
    let ringing = &end_of("Time slowed 100x").2;
    assert!(ringing.res_nm > 1.5 * closed.res_nm, "gain 1.1 should ring");
    let (_, waited, grown, _) = end_of("Now the leak to zero");
    assert!(
        *waited < 59.0 && grown.waffle.abs() >= 6000.0,
        "the checkerboard should grow within a minute, not time out"
    );
    let (_, _, costly, at_stop) = end_of("Actuators are hitting");
    println!("actuators at a stop in one exposure while the stop was pending: {at_stop}");
    assert!(*at_stop >= 1 && costly.res_nm > 1.3 * closed.res_nm, "and by then it should cost stroke and wavefront");
    assert!(end_of("Cores about").3 < 3, "the default loop should stay off the stops");
    let stopped = &end_of("Loop open, mirror flat").2;
    assert!(stopped.stopped && stopped.dm_min == DM_BIAS_COUNTS && stopped.dm_max == DM_BIAS_COUNTS);
    let last = &log.last().unwrap().2;
    assert!(!last.stopped && app.sim.knobs.loop_closed && app.sim.knobs.leak == LEAK0 && last.saturated < 3);
}

#[test]
fn a_scenario_starts_in_i_band_with_the_waffle_row_in_and_r_leaves_the_tour() {
    let mut app = App::new(Config::default());
    app.apply(Action::Band(Band::J));
    app.apply(Action::FilterWaffle(true));
    app.start_scenario(1);
    assert!(app.sim.band() == Band::I && !app.sim.cfg.filter_waffle, "the par was tuned in i' with the row in");
    app.start_tour();
    app.update(1.0);
    app.reset();
    assert!(app.tour_position().is_none(), "r is the operator's: the tour ends");
}

#[test]
fn every_knob_stops_at_both_ends_of_its_range() {
    let mut app = App::new(Config { screen_n: 256, science: false, ..Config::default() });
    let value = |app: &App, knob: Knob| {
        let k = &app.sim.knobs;
        match knob {
            Knob::Gain => k.gain,
            Knob::Leak => k.leak,
            Knob::Seeing => k.seeing,
            Knob::Wind => k.wind,
            Knob::Laser => k.laser_return,
            Knob::Latency => k.latency as f64,
        }
    };
    for (knob, lo, hi) in [
        (Knob::Gain, 0.0, 2.2),
        (Knob::Leak, 0.0, 0.1),
        (Knob::Seeing, 0.4, 3.0),
        (Knob::Wind, 0.0, 40.0),
        (Knob::Laser, 5.0, 400.0),
        (Knob::Latency, 0.0, 2.0),
    ] {
        assert_eq!(knob.range(), (lo, hi), "{knob:?}");
        for (clicks, end) in [(-500, lo), (500, hi)] {
            app.apply(Action::Turn(knob, clicks));
            assert_eq!(value(&app, knob), end, "{knob:?} after {clicks} clicks");
        }
    }
    // every knob at its top, loop closed: the budget must still have a value for each term
    app.apply(Action::ToggleLoop);
    app.update(0.1);
}
