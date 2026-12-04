//! Thirteen of the numbers the README and docs/CALIBRATION.md quote from `waffle calibrate` (seed 1, 30 s a
//! row), pinned through the library: the Strehl ratios 8.3, 30.5, 21.9, 6.7 and 1.8 %, the widths 0.14 and
//! 0.31 arcsec, the total of 173 nm and, from the other rows of the budget, 68, 58, 44 and 7 nm and 58 mas of
//! tilt. The other cells of the two tables are quoted from the command by hand: no test reads the tables it
//! prints. Not an oracle: the simulator is compared with its own earlier output, so that the documents
//! cannot drift from the code unnoticed. The tolerances leave room for another machine's arithmetic.

use waffle::constants::*;
use waffle::sim::{Band, Config, Sim, Telemetry};

fn row(band: Band, seeing: f64, lumped: bool, closed: bool) -> Telemetry {
    let mut sim = Sim::new(Config { stack_frames: usize::MAX, ..Config::default() });
    (sim.knobs.seeing, sim.knobs.lumped, sim.knobs.loop_closed) = (seeing, lumped, closed);
    sim.set_band(band);
    sim.step(30.0);
    sim.tel.clone()
}

fn pinned(what: &str, got: f64, documented: f64, tolerance: f64) {
    println!("{what}: {got:.2}, documented {documented}");
    assert!((got - documented).abs() <= tolerance, "{what} is {got:.2}; the documents say {documented}");
}

#[test]
fn i_band_and_the_error_budget_at_the_preprint_seeing() {
    let t = row(Band::I, SEEING0_ARCSEC, true, true);
    pinned("Strehl in i', percent", 100.0 * t.strehl_reg, DOC_STREHL_I, 0.6);
    pinned("core width in i', arcsec", t.fwhm_reg, DOC_FWHM_I, 0.01);
    let total = t.total_nm();
    pinned("total high-order error, nm", total, DOC_TOTAL_NM, 5.0);
    // the rows above the total, as the library gives them (the command's own table is not run here)
    for (what, got, documented) in [
        ("fitting, nm", t.fit_nm, 68.0),
        ("lag and aliasing, nm", t.band_nm, 58.0),
        ("measurement noise, nm", t.noise_nm, 44.0),
        ("waffle, nm", t.waffle_nm, 7.0),
        ("tilt inside an exposure, mas", t.tilt_mas, 58.0),
    ] {
        pinned(what, got, documented, 3.0);
    }
}

#[test]
fn j_band_at_the_preprint_seeing() {
    pinned("Strehl in J, percent", 100.0 * row(Band::J, SEEING0_ARCSEC, true, true).strehl_reg, DOC_STREHL_J, 1.5);
}

#[test]
fn i_band_from_the_computed_terms_alone() {
    pinned(
        "Strehl in i', lumped terms off",
        100.0 * row(Band::I, SEEING0_ARCSEC, false, true).strehl_reg,
        DOC_UNLUMPED_I,
        1.5,
    );
}

#[test]
fn i_band_at_the_journal_seeing() {
    pinned(
        "Strehl in i' at 1.44 arcsec",
        100.0 * row(Band::I, AJ_SEEING_ARCSEC, true, true).strehl_reg,
        DOC_STREHL_I_AJ,
        0.6,
    );
}

#[test]
fn i_band_with_the_loop_open() {
    let t = row(Band::I, SEEING0_ARCSEC, true, false);
    pinned("Strehl in i', loop open", 100.0 * t.strehl_reg, DOC_STREHL_I_OPEN, 0.15);
    pinned("width of the registered stack, loop open", t.fwhm_reg, DOC_FWHM_I_OPEN, 0.02);
}

// what the documents say
const DOC_STREHL_I: f64 = 8.3;
const DOC_FWHM_I: f64 = 0.14;
const DOC_TOTAL_NM: f64 = 173.0;
const DOC_STREHL_J: f64 = 30.5;
const DOC_UNLUMPED_I: f64 = 21.9;
const DOC_STREHL_I_AJ: f64 = 6.7;
const DOC_STREHL_I_OPEN: f64 = 1.8;
const DOC_FWHM_I_OPEN: f64 = 0.31;
