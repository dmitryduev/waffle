//! waffle: `waffle` for the screen, `waffle --tour` for the attract mode, `waffle help` for the rest.

use std::collections::BTreeMap;
use std::io::{IsTerminal, Write};
use waffle::app::{App, Knob, SCENARIOS, tune};
use waffle::constants::*;
use waffle::sim::{Band, Config, Knobs, Sim};
use waffle::{scene, ui};

const HELP: &str = "\
waffle                 the screen (q quits)
waffle --tour          scripted attract mode, for screen recording
waffle --seed N        a different night [1]
    keys: space loop, s stop, ↑↓ pick a knob, ←→ turn it (with shift: five clicks), t time, z x zoom, h j k l pan,
          v view, b band, u lumped terms, w waffle filter, [ ] brightness, p saves the pane as waffle-TIME.png,
          1-3 scenarios, 0 tour, r reset

waffle run             headless: one JSON line of telemetry per short exposure, on stdout [--seconds 10]
    --seconds S  --gain G  --leak L  --seeing A  --wind V  --laser R  --latency N  --band i|J
    gain 0-2.2 [0.36]  leak 0-0.1 [0.015]  seeing 0.4-3 [1.31]  wind 0-40 [10]  laser 5-400 [95.6021]  latency 0-2 [1]
    --open  --no-noise  --no-lumped  --filter-waffle  --mean  --every N  --seed N
waffle shot            the screen without a terminal: --svg FILE [--size 200x60], and the science pane: --png FILE
    after --seconds S [6] with the run flags (but --every), or of --scenario N, or after --tour S of the tour;
    a scenario and the tour set their own knobs, and take --no-noise, --mean and (the tour) --seed
    --zoom N (0-5; the view stops at 0.037 arcsec a pixel)  --cx X --cy Y (arcsec, -18 to 18)
    --view instant|frame|sum|stack    (none of these four with --tour, which sets its own)
    the last exposure's telemetry goes to stderr
waffle calibrate       the numbers of the first two tables of docs/CALIBRATION.md [--seed 1 --seconds 30, six runs]
waffle par             recompute the scenario pars with the auto-tuner
waffle export [DIR]    phase screens and what the simulator makes of them, for tools/hcipy_check.py [out] (--seed N)
waffle update          install the latest release over this one, if the installer put this one here; --check only asks
waffle help            this list (also --help); --version
";

/// What each command takes: (command, switches, options with a value). The first row is the screen.
#[rustfmt::skip]
const TAKES: [(&str, &[&str], &[&str]); 8] = [
    ("", &["tour"], &["seed"]),
    ("run", &["open", "no-noise", "no-lumped", "filter-waffle", "mean"],
        &["seed", "seconds", "gain", "leak", "seeing", "wind", "laser", "latency", "band", "every"]),
    ("shot", &["open", "no-noise", "no-lumped", "filter-waffle", "mean"],
        &["seed", "seconds", "gain", "leak", "seeing", "wind", "laser", "latency", "band", "tour", "scenario",
          "size", "svg", "png", "zoom", "cx", "cy", "view"]),
    ("calibrate", &[], &["seed", "seconds"]),
    ("par", &[], &[]),
    ("export", &[], &["seed"]),
    ("update", &["check"], &[]),
    ("help", &[], &[]),
];

/// Input this program cannot use: one line and exit status 2.
fn fail(msg: &str) -> ! {
    eprintln!("waffle: {msg}");
    std::process::exit(2)
}

/// `println!` that ends the program quietly when the reader has gone away (`waffle run | head`);
/// any other failure to write (a full disk) is an error like the rest.
macro_rules! say {
    ($($t:tt)*) => {
        match writeln!(std::io::stdout(), $($t)*) {
            Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => std::process::exit(0),
            written => written?,
        }
    };
}

fn main() {
    if let Err(e) = run() {
        eprintln!("waffle: {e}");
        std::process::exit(1)
    }
}

fn run() -> std::io::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() == 1 && (args[0] == "--version" || args[0] == "-V") {
        say!("waffle {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let command = args.first().filter(|a| !a.starts_with('-')).cloned().unwrap_or_default();
    let takes = |c: &str| TAKES.iter().find(|t| t.0 == c).map(|t| (t.1, t.2));
    let Some((switches, valued)) = takes(&command) else {
        fail(&format!("no such command `{command}`; `waffle help` lists them"))
    };
    let mut rest = args.iter().skip(usize::from(!command.is_empty())).peekable();
    // `export` takes its directory as a bare word, and `help` may be asked about a command
    let word = if command == "export" || command == "help" { rest.next_if(|a| !a.starts_with('-')) } else { None };
    if command == "help" && word.is_some_and(|w| takes(w).is_none()) {
        fail(&format!("no such command `{}`; `waffle help` lists them", word.unwrap()));
    }
    let mut opt: BTreeMap<String, String> = BTreeMap::new();
    while let Some(arg) = rest.next() {
        let key = if arg == "-h" { "help" } else { arg.strip_prefix("--").unwrap_or_default() };
        let val = if key == "help" || switches.contains(&key) {
            String::new()
        } else if valued.contains(&key) {
            // a value does not look like an option, unless it is a negative number (--cx -7.2)
            rest.next_if(|v| !v.starts_with('-') || v.parse::<f64>().is_ok())
                .cloned()
                .unwrap_or_else(|| fail(&format!("{arg} wants a value")))
        } else {
            let sp = if command.is_empty() { "" } else { " " };
            fail(&format!("`waffle{sp}{command}` takes no `{arg}`; `waffle help` lists what it does take"))
        };
        if opt.insert(key.to_string(), val).is_some() {
            fail(&format!("{arg} is there twice"));
        }
    }
    let has = |k: &str| opt.contains_key(k);
    if command == "help" || has("help") {
        say!("{}", HELP.trim_end());
        return Ok(());
    }
    // a duration: nothing negative
    let num = |k: &str, d: f64| match opt.get(k).map(|v| v.parse::<f64>()) {
        None => d,
        Some(Ok(v)) if v.is_finite() && v >= 0.0 => v,
        Some(_) => fail(&format!("--{k} {}: not a number this option can take", opt[k])),
    };
    // a count or a seed: a whole number, and one the program can use
    let int = |k: &str, d: u64, lo: u64, hi: u64| match opt.get(k).map(|v| v.parse::<u64>()) {
        None => d,
        Some(Ok(v)) if (lo..=hi).contains(&v) => v,
        Some(_) if hi == u64::MAX => fail(&format!("--{k} {}: takes a whole number, {lo} or more", opt[k])),
        Some(_) => fail(&format!("--{k} {}: takes a whole number from {lo} to {hi}", opt[k])),
    };
    let cfg = Config {
        seed: int("seed", 1, 0, u64::MAX),
        noise: !has("no-noise"),
        filter_waffle: has("filter-waffle"),
        stack_frames: if has("mean") { usize::MAX } else { STACK_FRAMES },
        ..Config::default()
    };
    // a knob, or where to look: what the keys on the screen can reach, and nothing beyond it
    let within = |k: &str, (lo, hi): (f64, f64), d: f64| match opt.get(k).map(|v| v.parse::<f64>()) {
        None => d,
        Some(Ok(v)) if (lo..=hi).contains(&v) => v,
        Some(_) => fail(&format!("--{k} {}: takes a number from {lo} to {hi}", opt[k])),
    };
    let knobs = |k: &mut Knobs| {
        k.gain = within("gain", Knob::Gain.range(), k.gain);
        k.leak = within("leak", Knob::Leak.range(), k.leak);
        k.seeing = within("seeing", Knob::Seeing.range(), k.seeing);
        k.wind = within("wind", Knob::Wind.range(), k.wind);
        k.laser_return = within("laser", Knob::Laser.range(), k.laser_return);
        k.latency = int("latency", k.latency as u64, 0, 2) as usize;
        k.lumped = !has("no-lumped");
    };
    let band = match opt.get("band").map(|b| b.to_lowercase()).as_deref() {
        None | Some("i") => Band::I,
        Some("j") => Band::J,
        Some(_) => fail("--band takes i or J"),
    };

    match command.as_str() {
        "" => {
            if !std::io::stdout().is_terminal() || !std::io::stdin().is_terminal() {
                fail("the screen needs a terminal; `waffle help` lists what runs without one");
            }
            if std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()) {
                fail(
                    "the screen is a picture in colour and NO_COLOR is set; `waffle help` lists what runs without one",
                );
            }
            let mut app = App::new(cfg);
            if has("tour") {
                app.start_tour();
            }
            ui::run(app)?;
        }
        "run" => {
            let every = int("every", 1, 1, u64::MAX);
            let mut sim = Sim::new(cfg);
            knobs(&mut sim.knobs);
            sim.knobs.loop_closed = !has("open");
            sim.set_band(band);
            let frames = (num("seconds", 10.0) * LOOP_HZ / SCI_FRAME_STEPS as f64) as u64;
            for f in 1..=frames {
                (0..SCI_FRAME_STEPS).for_each(|_| sim.tick());
                if f % every == 0 {
                    say!("{}", serde_json::to_string(&sim.tel)?);
                }
            }
        }
        "shot" => {
            if !has("svg") && !has("png") {
                fail("shot wants --svg FILE, --png FILE or both");
            }
            // the tour and the scenarios set their own knobs, and the tour its own views: say so instead of
            // dropping what was asked for (the tour plays on whatever night it is given; a scenario has its seed)
            let kept = ["seed", "no-noise", "mean", "size", "svg", "png", "seconds", "zoom", "cx", "cy", "view"];
            for (mode, with) in [("tour", &kept[..6]), ("scenario", &kept[1..])] {
                if let Some(k) = opt.keys().find(|k| has(mode) && *k != mode && !with.contains(&k.as_str())) {
                    fail(&format!("--{mode} sets up its own run, and --{k} would be lost"));
                }
            }
            if has("size") && !has("svg") {
                fail("--size is the size of the screen, which only --svg draws");
            }
            let size = |s: &str| s.split_once('x').and_then(|(c, r)| Some((c.parse().ok()?, r.parse().ok()?)));
            let (cols, rows) = match opt.get("size").map(|s| size(s)) {
                None => (200, 60),
                Some(Some((c, r))) if (ui::MIN_SIZE.0..=1000).contains(&c) && (ui::MIN_SIZE.1..=500).contains(&r) => {
                    (c, r)
                }
                Some(_) => fail("--size wants columns x rows, from 56x15 to 1000x500, as in 200x60"),
            };
            let mut app = App::new(cfg);
            knobs(&mut app.sim.knobs);
            app.sim.set_band(band);
            if has("tour") {
                app.start_tour();
            } else if has("scenario") {
                app.start_scenario(int("scenario", 1, 1, SCENARIOS.len() as u64) as usize - 1);
            } else {
                app.sim.knobs.loop_closed = !has("open");
            }
            let field = (-scene::FIELD_HALF_ARCSEC, scene::FIELD_HALF_ARCSEC);
            (app.zoom, app.view.cx, app.view.cy) =
                (int("zoom", 0, 0, 5) as i32, within("cx", field, 0.0), within("cy", field, 0.0));
            if let Some(v) = opt.get("view") {
                app.stack = ["instant", "frame", "sum", "stack"]
                    .iter()
                    .position(|n| n == v)
                    .unwrap_or_else(|| fail("--view takes instant, frame, sum or stack"));
            }
            // the operator's clock, 30 updates a second
            let seconds = if has("tour") { num("tour", 10.0) } else { num("seconds", 6.0) };
            (0..(seconds * 30.0) as usize).for_each(|_| app.update(1.0 / 30.0));
            app.speed = 1.0;
            // with two files asked for, the error says which one could not be written
            let named = |path: &str, e: std::io::Error| std::io::Error::new(e.kind(), format!("{path}: {e}"));
            if let Some(path) = opt.get("svg") {
                std::fs::write(path, ui::svg(&ui::offscreen(&app, cols, rows))).map_err(|e| named(path, e))?;
            }
            if let Some(path) = opt.get("png") {
                let rgb = ui::science_rgb(&app, 240, 224);
                scene::write_png(path.as_ref(), &rgb, 240, 2).map_err(|e| named(path, e))?;
            }
            eprintln!("{}", serde_json::to_string(&app.sim.tel)?);
        }
        "par" => {
            for sc in &SCENARIOS {
                // the tuner's knobs rounded to the digits the screen shows, and what those score
                let (gain, leak, _) = tune(sc);
                let (gain, leak) = ((gain * 100.0).round() / 100.0, (leak * 1000.0).round() / 1000.0);
                let mut sim = Sim::new(Config { seed: sc.seed, science: false, ..Config::default() });
                let par = waffle::app::evaluate(&mut sim, sc, gain, leak);
                say!(
                    "{}: tuned {} -> par_gain: {gain:.2}, par_leak: {leak:.3}, par: {par:.4}  (committed: {:.2}, {:.3}, {:.4})",
                    sc.name,
                    sc.tuned,
                    sc.par_gain,
                    sc.par_leak,
                    sc.par
                );
            }
        }
        "calibrate" => {
            // 30 s per row, stacks and telemetry as plain means over the run, at the preprint's median seeing;
            // one open-loop row, and one row at the median seeing of the journal abstract
            let seconds = num("seconds", 30.0);
            if seconds * LOOP_HZ < SCI_FRAME_STEPS as f64 {
                fail("calibrate measures whole exposures: --seconds takes 0.12 or more");
            }
            say!("| band | seeing | loop | lumped terms | Strehl of the stack | FWHM of the stack | Robo-AO |");
            say!("|---|---|---|---|---|---|---|");
            let mut budget = String::new();
            for (band, seeing, closed, lumped, theirs) in [
                (Band::I, SEEING0_ARCSEC, false, true, ""),
                (Band::I, SEEING0_ARCSEC, true, true, "preprint: 4% on average; 6% predicted (0.12\")"),
                (Band::J, SEEING0_ARCSEC, true, true, "preprint: 29% on average (abstract); 35% predicted"),
                (Band::I, SEEING0_ARCSEC, true, false, ""),
                (Band::J, SEEING0_ARCSEC, true, false, ""),
                (Band::I, AJ_SEEING_ARCSEC, true, true, "AJ abstract: 4%"),
            ] {
                let mut sim = Sim::new(Config { stack_frames: usize::MAX, ..cfg.clone() });
                (sim.knobs.seeing, sim.knobs.loop_closed, sim.knobs.lumped) = (seeing, closed, lumped);
                sim.set_band(band);
                sim.step(seconds);
                let t = &sim.tel;
                say!(
                    "| {} | {seeing}\" | {} | {} | {:.1}% | {:.2}\" | {theirs} |",
                    band.name(),
                    if closed { "closed" } else { "open" },
                    if lumped { "on" } else { "off" },
                    100.0 * t.strehl_reg,
                    t.fwhm_reg
                );
                if closed && lumped && band == Band::I && seeing == SEEING0_ARCSEC {
                    let total = t.total_nm();
                    budget = format!(
                        "| term | waffle | preprint, Table 2 |\n|---|---|---|\n| fitting | {:.0} nm | {PAPER_FITTING_NM} nm |\n| bandwidth (lag and aliasing) | {:.0} nm | {PAPER_BANDWIDTH_NM} nm |\n\
                         | measurement noise | {:.0} nm | {PAPER_MEASUREMENT_NM} nm |\n| waffle | {:.0} nm | |\n| focal anisoplanatism | (lumped) {:.0} nm | {PAPER_FOCAL_ANISOPLANATISM_NM} nm |\n\
                         | other high order | (lumped) {:.0} nm | {PAPER_OTHER_HIGH_ORDER_NM} nm |\n| total high order | {total:.0} nm | {PAPER_TOTAL_HIGH_ORDER_NM} nm |\n\
                         | tilt inside an exposure, one axis | {:.0} mas | {PAPER_TILT_MAS} mas |",
                        t.fit_nm, t.band_nm, t.noise_nm, t.waffle_nm, t.fa_nm, t.other_nm, t.tilt_mas
                    );
                }
            }
            say!("\n{budget}");
        }
        "export" => {
            let dir = std::path::PathBuf::from(word.map_or("out", |w| w.as_str()));
            std::fs::create_dir_all(&dir)?;
            std::fs::write(dir.join("export.json"), serde_json::to_string(&waffle::export::export(cfg.seed))?)?;
            say!("wrote {}", dir.join("export.json").display());
        }
        "update" => say!("{}", waffle::update::update(has("check")).map_err(std::io::Error::other)?),
        _ => unreachable!("checked against TAKES above"),
    }
    Ok(())
}
