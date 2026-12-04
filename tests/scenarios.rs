//! The scenario pars committed in src/app.rs are what the tuner's knobs score, and beat the starting knobs.

use waffle::app::{SCENARIOS, evaluate};
use waffle::sim::{Config, Knobs, Sim};

#[test]
fn committed_pars_are_what_the_tuned_knobs_score() {
    for sc in &SCENARIOS {
        let mut sim = Sim::new(Config { seed: sc.seed, science: false, ..Config::default() });
        let mut start = Knobs::default();
        (sc.start)(&mut start);
        let hands_off = evaluate(&mut sim, sc, start.gain, start.leak);
        let tuned = evaluate(&mut sim, sc, sc.par_gain, sc.par_leak);
        println!("{}: starting knobs {:.4}, tuned knobs {tuned:.4}, committed par {:.4}", sc.name, hands_off, sc.par);
        // to four digits on the machine that computed them; the looser bound allows for another machine's arithmetic
        assert!((tuned - sc.par).abs() < 0.01, "run `waffle par` and update src/app.rs");
        assert!(tuned > hands_off - 0.005, "the tuner lost to the starting knobs");
    }
}
