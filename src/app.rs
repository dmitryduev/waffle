//! Everything the operator can do, as data. Keys, scenarios and the tour all go through `Action`, and
//! `App::update` is the only place the screen's state advances, so a scripted run and a live one agree.

use crate::constants::*;
use crate::scene::View;
use crate::sim::{Band, Config, Knobs, Sim, Stack};
use std::collections::VecDeque;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Knob {
    Gain,
    Leak,
    Seeing,
    Wind,
    Laser,
    Latency,
}

impl Knob {
    /// The lowest and the highest a knob goes, on the screen and on the command line.
    pub fn range(self) -> (f64, f64) {
        match self {
            Knob::Gain => (0.0, 2.2),
            Knob::Leak => (LEAKS[0], LEAKS[LEAKS.len() - 1]),
            Knob::Seeing => (0.4, 3.0),
            Knob::Wind => (0.0, 40.0),
            Knob::Laser => (5.0, 400.0),
            Knob::Latency => (0.0, 2.0),
        }
    }
}

pub const KNOBS: [Knob; 6] = [Knob::Gain, Knob::Leak, Knob::Seeing, Knob::Wind, Knob::Laser, Knob::Latency];
/// Leak has a short list of stops instead of a step: the interesting values span two decades.
const LEAKS: [f64; 10] = [0.0, 0.001, 0.002, 0.005, 0.01, 0.015, 0.02, 0.03, 0.05, 0.1];
/// Simulated seconds per wall second.
pub const DILATIONS: [(f64, &str); 3] = [(1.0, "1x"), (0.1, "1/10"), (0.01, "1/100")];
pub const STACKS: [(Stack, &str); 4] = [
    (Stack::Instant, "instant"),
    (Stack::Live, "short exposure"),
    (Stack::Sum, "simple sum"),
    (Stack::Registered, "registered stack"),
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    ToggleLoop,
    Stop,
    /// Turn a knob by a number of clicks.
    Turn(Knob, i32),
    Set(Knob, f64),
    /// Index into `DILATIONS`.
    Dilation(usize),
    /// Zoom in (+) or out (-) by a factor of two per step.
    Zoom(i32),
    /// Move the view by a fraction of the pane.
    Pan(f64, f64),
    /// Centre the view on a point of the field [arcsec].
    Look(f64, f64),
    Show(Stack),
    Band(Band),
    Lumped(bool),
    FilterWaffle(bool),
    /// Brightness of the science pane: clicks of a factor 1.5 in the white level.
    Brightness(i32),
    Reset,
}

/// A scripted starting point with something to find. No medals: the par is what a tuner got.
pub struct Scenario {
    pub name: &'static str,
    pub brief: &'static str,
    pub seed: u64,
    pub start: fn(&mut Knobs),
    /// Simulated seconds over which the mean instantaneous Strehl is taken.
    pub seconds: f64,
    /// Which knobs the tuner turned, what it found and what that scored (`waffle par` recomputes them).
    pub tuned: &'static str,
    pub par_gain: f64,
    pub par_leak: f64,
    pub par: f64,
}

pub const SCENARIOS: [Scenario; 3] = [
    Scenario {
        name: "Close the loop on M13",
        brief: "The loop is open and the cluster is a smear. Close it (space): the clock starts then. Can gain and leak do better than the header's?",
        seed: 1,
        start: |_| {},
        seconds: 15.0,
        tuned: "gain, then leak",
        par_gain: 0.34,
        par_leak: 0.009,
        par: 0.1516,
    },
    Scenario {
        name: "Faint laser return: find the gain",
        brief: "The beacon is a third of its usual brightness. Every frame is noisier; how hard should the loop believe it?",
        seed: 1,
        start: |k| {
            k.laser_return = 30.0;
            k.loop_closed = true;
        },
        seconds: 15.0,
        tuned: "gain",
        par_gain: 0.21,
        par_leak: 0.015,
        par: 0.1096,
    },
    Scenario {
        name: "Leak zero: watch waffle grow",
        brief: "The leak is off. Watch the checkerboard build on the mirror, hit stop (s) before it saturates, then give the loop a leak.",
        seed: 5,
        start: |k| {
            k.leak = 0.0;
            k.loop_closed = true;
        },
        seconds: 45.0,
        tuned: "leak",
        par_gain: 0.36,
        par_leak: 0.007,
        par: 0.1558,
    },
];

/// Mean instantaneous Strehl of a scenario run hands-off with the loop closed from the start.
pub fn evaluate(sim: &mut Sim, sc: &Scenario, gain: f64, leak: f64) -> f64 {
    sim.reset();
    sim.knobs = Knobs::default();
    (sc.start)(&mut sim.knobs);
    (sim.knobs.gain, sim.knobs.leak) = (gain, leak);
    sim.close_loop();
    sim.step(sc.seconds);
    sim.score()
}

/// The auto-tuner: golden-section search over the knobs the scenario leaves free. Returns (gain, leak, score).
pub fn tune(sc: &Scenario) -> (f64, f64, f64) {
    let mut sim = Sim::new(Config { seed: sc.seed, science: false, ..Config::default() });
    let mut knobs = Knobs::default();
    (sc.start)(&mut knobs);
    let mut golden = |lo: f64, hi: f64, f: &mut dyn FnMut(&mut Sim, f64) -> f64| {
        const R: f64 = 0.618_033_988_749_895;
        let (mut a, mut b) = (lo, hi);
        let (mut c, mut d) = (b - R * (b - a), a + R * (b - a));
        let (mut fc, mut fd) = (f(&mut sim, c), f(&mut sim, d));
        for _ in 0..9 {
            if fc > fd {
                (b, d, fd) = (d, c, fc);
                c = b - R * (b - a);
                fc = f(&mut sim, c);
            } else {
                (a, c, fc) = (c, d, fd);
                d = a + R * (b - a);
                fd = f(&mut sim, d);
            }
        }
        if fc > fd { (c, fc) } else { (d, fd) }
    };
    let (mut gain, mut leak) = (knobs.gain, if knobs.leak == 0.0 { LEAK0 } else { knobs.leak });
    let mut score = 0.0;
    if sc.tuned.contains("gain") {
        (gain, score) = golden(0.05, 0.95, &mut |sim, g| evaluate(sim, sc, g, leak));
    }
    if sc.tuned.contains("leak") {
        (leak, score) = golden(0.0, 0.05, &mut |sim, l| evaluate(sim, sc, gain, l));
    }
    (gain, leak, score)
}

pub enum Step {
    Say(&'static str),
    Do(Action),
    /// Hold until the checkerboard on the mirror exceeds this many counts, or this many seconds pass.
    UntilWaffle(f64, f64),
}

/// The attract mode: (seconds to wait before the step, step). Uses nothing an operator could not do by hand.
pub fn tour() -> Vec<(f64, Step)> {
    use Action::*;
    use Step::*;
    // each caption goes up first, then the actions it describes
    vec![
        (0.0, Do(Reset)),
        (
            0.0,
            Say(
                "Robo-AO on the Kitt Peak 2.1 m, looking at the core of M13. The loop is open: this is the seeing, 1.3 arcsec.",
            ),
        ),
        (0.0, Do(Show(Stack::Sum))),
        (7.0, Say("Closer. Each blob is a star; the faint ones are lost in their neighbours.")),
        (0.0, Do(Look(-7.2, 0.6))),
        (0.0, Do(Zoom(1))),
        (6.0, Say("Loop closed. An ultraviolet laser, 76 lenslets, 120 actuators, 1200 corrections a second.")),
        (0.0, Do(ToggleLoop)),
        (0.0, Do(Show(Stack::Registered))),
        (
            8.0,
            Say(
                "Cores about 0.15 arcsec wide on a 1 arcsec halo, and a Strehl under ten percent in i'. The real one delivered four.",
            ),
        ),
        (0.0, Do(Zoom(1))),
        (8.0, Say("One short exposure, 0.12 s. Sharp, but it jitters: a laser cannot see tip-tilt.")),
        (0.0, Do(Show(Stack::Live))),
        (6.0, Say("Add the exposures as they are and the jitter smears the cores.")),
        (0.0, Do(Show(Stack::Sum))),
        (5.0, Say("Register each one first, then add. That is shift-and-add, and it is the image you keep.")),
        (0.0, Do(Show(Stack::Registered))),
        (6.0, Say("The same wavefront in J band, 1.25 micron, where the Robo-AO preprint quotes a Strehl of 29%.")),
        (0.0, Do(Band(crate::sim::Band::J))),
        (8.0, Say("Back to i'.")),
        (0.0, Do(Band(crate::sim::Band::I))),
        (
            4.0,
            Say(
                "Time slowed 100x, gain 1.1. With one frame of latency the limit is 1: the mirror rings every six frames.",
            ),
        ),
        (0.0, Do(Dilation(2))),
        (0.0, Do(Set(Knob::Gain, 1.1))),
        (12.0, Say("Gain back to 0.36, time back to normal.")),
        (0.0, Do(Set(Knob::Gain, GAIN0))),
        (0.0, Do(Dilation(0))),
        (5.0, Say("A faint laser return. The sensor frame gets grainy and the loop chases noise.")),
        (0.0, Do(Set(Knob::Laser, 30.0))),
        (
            7.0,
            Say("Less gain averages the noise away, at the price of lag. There is a best value; the tuner finds it."),
        ),
        (0.0, Do(Set(Knob::Gain, 0.21))),
        (
            7.0,
            Say(
                "Now the leak to zero, laser still faint. Noise writes waffle, a checkerboard the sensor cannot see. Engineered here, by one bad row of the reconstructor.",
            ),
        ),
        (0.0, Do(Set(Knob::Gain, GAIN0))),
        (0.0, Do(Set(Knob::Leak, 0.0))),
        // long enough to read that caption: a recording travels without the docs
        (6.0, UntilWaffle(6000.0, 60.0)),
        (0.0, Say("Actuators are hitting their stops, and every star has grown four satellites. Emergency stop.")),
        (4.0, Say("Loop open, mirror flat. This is what the leak in a leaky integrator is for.")),
        (0.0, Do(Stop)),
        (
            5.0,
            Say(
                "Leak 0.015, laser back, loop closed. PLANNING GRADE: docs/CALIBRATION.md says what is computed and what is lumped.",
            ),
        ),
        (0.0, Do(Set(Knob::Leak, LEAK0))),
        (0.0, Do(Set(Knob::Laser, LASER_RETURN0))),
        (0.0, Do(ToggleLoop)),
        (9.0, Do(Zoom(-2))),
        (0.0, Do(Look(0.0, 0.0))),
    ]
}

type Tour = (Vec<(f64, Step)>, usize, f64);

pub struct App {
    pub sim: Sim,
    pub view: View,
    /// Zoom steps in from the widest view (`View::fit`); the pane size decides what that means in pixels.
    pub zoom: i32,
    pub stack: usize,
    pub white: f64,
    pub knob: usize,
    pub dilation: usize,
    pub caption: String,
    /// (scenario index, score once finished)
    pub scenario: Option<(usize, Option<f64>)>,
    /// When the scenario's clock started: the first step with the loop closed, so that a scenario that
    /// starts open is scored over the same stretch as its par.
    scored_from: Option<f64>,
    /// (script, next step, seconds waited for it)
    tour: Option<Tour>,
    /// (time, instantaneous Strehl, stack Strehl, stack FWHM) for the strip chart
    pub history: VecDeque<(f64, f64, f64, f64)>,
    /// Simulated seconds per wall second actually achieved.
    pub speed: f64,
}

impl App {
    pub fn new(cfg: Config) -> App {
        App {
            sim: Sim::new(cfg),
            view: View { cx: 0.0, cy: 0.0, k: 8 },
            zoom: 0,
            stack: 3,
            white: 0.05,
            knob: 0,
            dilation: 0,
            caption: String::new(),
            scenario: None,
            scored_from: None,
            tour: None,
            history: VecDeque::new(),
            speed: 0.0,
        }
    }

    pub fn start_tour(&mut self) {
        self.scenario = None;
        self.tour = Some((tour(), 0, 0.0));
    }

    /// Index of the next step of the tour, if one is playing.
    pub fn tour_position(&self) -> Option<usize> {
        self.tour.as_ref().map(|t| t.1)
    }

    pub fn start_scenario(&mut self, index: usize) {
        let sc = &SCENARIOS[index];
        self.tour = None;
        if self.sim.cfg.seed != sc.seed {
            self.sim = Sim::new(Config { seed: sc.seed, ..self.sim.cfg.clone() });
        }
        self.apply(Action::Reset); // the par was tuned in i' with the waffle row in: start there
        (sc.start)(&mut self.sim.knobs);
        self.scenario = Some((index, None));
        self.scored_from = None;
        self.caption = sc.brief.to_string();
    }

    /// The operator's reset (r): the tour's own first step is `Action::Reset`, so leaving the tour is separate.
    pub fn reset(&mut self) {
        self.tour = None;
        self.apply(Action::Reset);
    }

    pub fn apply(&mut self, action: Action) {
        let k = &mut self.sim.knobs;
        match action {
            Action::ToggleLoop => {
                if k.loop_closed {
                    k.loop_closed = false
                } else {
                    self.sim.close_loop()
                }
            }
            Action::Stop => self.sim.stop(),
            Action::Turn(knob, clicks) => {
                let (c, (lo, hi)) = (clicks as f64, knob.range());
                match knob {
                    Knob::Gain => k.gain = (k.gain + 0.02 * c).clamp(lo, hi),
                    Knob::Leak => {
                        let at = LEAKS.iter().position(|&l| l >= k.leak - 1e-12).unwrap_or(LEAKS.len() - 1) as i32;
                        k.leak = LEAKS[(at + clicks).clamp(0, LEAKS.len() as i32 - 1) as usize];
                    }
                    Knob::Seeing => k.seeing = (k.seeing + 0.05 * c).clamp(lo, hi),
                    Knob::Wind => k.wind = (k.wind + c).clamp(lo, hi),
                    Knob::Laser => k.laser_return = (k.laser_return * 1.25f64.powf(c)).clamp(lo, hi),
                    Knob::Latency => k.latency = (k.latency as f64 + c).clamp(lo, hi) as usize,
                }
            }
            Action::Set(knob, v) => match knob {
                Knob::Gain => k.gain = v,
                Knob::Leak => k.leak = v,
                Knob::Seeing => k.seeing = v,
                Knob::Wind => k.wind = v,
                Knob::Laser => k.laser_return = v,
                Knob::Latency => k.latency = v as usize,
            },
            Action::Dilation(i) => self.dilation = i.min(DILATIONS.len() - 1),
            Action::Zoom(steps) => self.zoom = (self.zoom + steps).clamp(0, 5),
            Action::Pan(dx, dy) => {
                // a pane is about the field's width at zoom 0 and halves with each step
                let span = 2.0 * crate::scene::FIELD_HALF_ARCSEC / f64::from(1 << self.zoom);
                self.view.cx = (self.view.cx + dx * span).clamp(-18.0, 18.0);
                self.view.cy = (self.view.cy + dy * span).clamp(-18.0, 18.0);
            }
            Action::Look(x, y) => (self.view.cx, self.view.cy) = (x, y),
            Action::Show(stack) => self.stack = STACKS.iter().position(|s| s.0 == stack).unwrap(),
            Action::Band(band) => {
                if band != self.sim.band() {
                    self.sim.set_band(band)
                }
            }
            Action::Lumped(on) => k.lumped = on,
            Action::FilterWaffle(on) => self.sim.set_waffle_filter(on),
            Action::Brightness(clicks) => self.white = (self.white / 1.5f64.powi(clicks)).clamp(1e-4, 10.0),
            Action::Reset => {
                self.sim.reset();
                self.sim.knobs = Knobs::default();
                if self.sim.band() != Band::I {
                    self.sim.set_band(Band::I);
                }
                self.sim.set_waffle_filter(false);
                (self.zoom, self.view.cx, self.view.cy, self.dilation, self.scenario) = (0, 0.0, 0.0, 0, None);
                self.white = 0.05;
                self.stack = 3; // the registered stack, as at the start
                self.history.clear();
                self.caption.clear();
            }
        }
    }

    /// Advance by `wall` seconds of the operator's time.
    pub fn update(&mut self, wall: f64) {
        let mut due = Vec::new();
        if let Some((steps, next, wait)) = &mut self.tour {
            *wait += wall;
            while let Some((delay, step)) = steps.get(*next) {
                let hold = match step {
                    Step::UntilWaffle(counts, max) => {
                        *wait < *delay || (self.sim.tel.waffle.abs() < *counts && *wait < *max)
                    }
                    _ => *wait < *delay,
                };
                if hold {
                    break;
                }
                *wait = 0.0;
                *next += 1;
                match step {
                    Step::Say(text) => self.caption = text.to_string(),
                    Step::Do(action) => due.push(*action),
                    Step::UntilWaffle(..) => {}
                }
                if matches!(step, Step::Do(_)) {
                    break; // one action per update keeps the order of effects obvious
                }
            }
            if *next >= steps.len() && *wait > 8.0 {
                (*next, *wait) = (0, 0.0); // attract mode: start over
            }
        }
        due.into_iter().for_each(|a| self.apply(a));

        let before = self.sim.tel.step;
        self.sim.step(wall * DILATIONS[self.dilation].0);
        if self.sim.tel.step != before {
            let t = &self.sim.tel;
            self.history.push_back((t.t, t.strehl_inst, t.strehl_reg, t.fwhm_reg));
            if self.history.len() > 600 {
                self.history.pop_front();
            }
        }
        if self.scenario.is_some() && self.scored_from.is_none() && self.sim.knobs.loop_closed {
            self.scored_from = Some(self.sim.tel.t);
            self.sim.score_reset();
        }
        if let (Some((index, score @ None)), Some(from)) = (&mut self.scenario, self.scored_from)
            && self.sim.tel.t >= from + SCENARIOS[*index].seconds
        {
            *score = Some(self.sim.score());
            let sc = &SCENARIOS[*index];
            self.caption = format!(
                "{}: mean Strehl {:.1}%. The tuner turned {} and got {:.1}% (gain {:.2}, leak {:.3}).",
                sc.name,
                100.0 * self.sim.score(),
                sc.tuned,
                100.0 * sc.par,
                sc.par_gain,
                sc.par_leak
            );
        }
    }
}
