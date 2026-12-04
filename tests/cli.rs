//! The command line itself: what it refuses, and that what it prints is the same twice.

use std::process::{Command, Output};
use waffle::app::Knob;
use waffle::sim::Knobs;

/// Cargo's folder for what tests write: a file that a regression lets through lands there, not in the checkout.
const TMP: &str = env!("CARGO_TARGET_TMPDIR");

fn waffle(args: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_waffle")).args(args.split_whitespace()).current_dir(TMP).output().unwrap()
}

#[test]
fn wrong_invocations_exit_2_with_one_line_and_print_nothing() {
    let written = ["x.png", "x.svg"].map(|f| std::path::Path::new(TMP).join(f));
    written.iter().for_each(|f| _ = std::fs::remove_file(f));
    for args in [
        "typo --help",
        "help typo",
        "run --version",
        "run --open false",
        "run --svg x.svg",
        "run --gain",
        "run --gain 0.1 --gain 0.9",
        "run --latency 1.9",
        "run --every 0",
        "run --seed 1.5",
        "run --seed 18446744073709551616",
        "run --laser 0 --no-noise",
        "run --seeing 0",
        "run --seeing 0.3",
        "run --seeing 3.1",
        "run --gain 2.3",
        "run --gain -0.1",
        "run --leak 0.2",
        "run --leak -0.001",
        "run --wind 41",
        "run --wind -1",
        "run --laser 4",
        "run --laser 401",
        "run --latency 3",
        "run --seconds -1",
        "run --seconds nan",
        "run --band K",
        "run --no-science",
        "run --check",
        "update --gain 1",
        "update extra",
        "calibrate --seeing 1.5",
        "calibrate --open",
        "calibrate --seconds 0.1",
        "par --seed 42",
        "shot --seconds 1",
        "shot --png x.png --zoom 6",
        "shot --png x.png --cx 18.1",
        "shot --png x.png --cy -19",
        "shot --png x.png --view both",
        "shot --png x.png --scenario 4",
        "shot --png x.png --width 0",
        "shot --png x.png --scenario 2 --gain 0.4",
        "shot --png x.png --tour 4 --scenario 2",
        "shot --png x.png --tour 4 --zoom 2",
        "shot --png x.png --every 2",
        "shot --svg x.svg --size 55x15",
        "shot --svg x.svg --size 1001x60",
        "shot --svg x.svg --size 56x14",
        "shot --svg x.svg --size 56x501",
        "shot --png x.png --size 80x24",
        "shot --png x.png --tour 4 --gain 0.4",
        "shot --png x.png --scenario 2 --seed 3",
        "shot --svg -h",
        "--band J",
    ] {
        let out = waffle(args);
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "waffle {args}: {err}");
        assert!(
            out.stdout.is_empty() && err.lines().count() == 1 && err.starts_with("waffle: "),
            "waffle {args}: {err}"
        );
    }
    assert!(written.iter().all(|f| !f.exists()), "a refused shot wrote its file");
}

#[test]
fn same_arguments_same_bytes_and_seeds_are_whole_numbers() {
    let run = |args: &str| {
        let out = waffle(args);
        assert!(out.status.success(), "waffle {args}: {}", String::from_utf8_lossy(&out.stderr));
        out.stdout
    };
    let a = run("run --seconds 0.5 --seed 9007199254740992");
    assert_eq!(a, run("run --seconds 0.5 --seed 9007199254740992"));
    assert_ne!(a, run("run --seconds 0.5 --seed 9007199254740993"), "2^53 and 2^53 + 1 are two nights");
    // floor(0.5 * 1200 / 140) exposures, one JSON object each
    let lines: Vec<&str> = std::str::from_utf8(&a).unwrap().lines().collect();
    assert_eq!(lines.len(), 4);
    assert!(lines.iter().all(|l| serde_json::from_str::<serde_json::Value>(l).is_ok()));
    for help in ["help", "--help", "-h", "run --help", "help run", "update --help"] {
        assert!(run(help).starts_with(b"waffle "), "waffle {help}");
    }
    // the knobs' line of the help is the program's: where each knob stops, and where it starts
    let k = Knobs::default();
    let line = [
        ("gain", Knob::Gain, k.gain),
        ("leak", Knob::Leak, k.leak),
        ("seeing", Knob::Seeing, k.seeing),
        ("wind", Knob::Wind, k.wind),
        ("laser", Knob::Laser, k.laser_return),
        ("latency", Knob::Latency, k.latency as f64),
    ]
    .map(|(name, knob, start)| format!("{name} {}-{} [{start}]", knob.range().0, knob.range().1));
    let help = String::from_utf8(run("help")).unwrap();
    assert!(help.contains(&line.join("  ")), "the help does not say: {}", line.join("  "));
    assert_eq!(run("--version"), run("-V"));
    // the tour and a scenario keep what they do not set themselves (and shot's telemetry is for stderr:
    // nothing on stdout)
    let svg = concat!(env!("CARGO_TARGET_TMPDIR"), "/kept.svg");
    assert!(run(&format!("shot --tour 1 --seed 2 --no-noise --mean --svg {svg}")).is_empty());
    assert!(run(&format!("shot --scenario 1 --seconds 1 --no-noise --mean --zoom 2 --svg {svg}")).is_empty());
    assert!(std::fs::metadata(svg).is_ok_and(|m| m.len() > 100_000));
    // both ends of every range the help gives are taken (the refusals are just outside them), and what is not
    // given is the default, written out
    run("run --seconds 0.2 --gain 0 --leak 0 --seeing 0.4 --wind 0 --laser 5 --latency 0");
    run("run --seconds 0.2 --gain 2.2 --leak 0.1 --seeing 3 --wind 40 --laser 400 --latency 2");
    run(&format!("shot --seconds 0.1 --zoom 5 --cx -18 --cy 18 --svg {svg}"));
    run(&format!("shot --seconds 0.1 --zoom 0 --cx 18 --cy -18 --svg {svg}"));
    let written_out = "--gain 0.36 --leak 0.015 --seeing 1.31 --wind 10 --laser 95.6021 --latency 1 --seed 1 --band i";
    assert_eq!(run("run --seconds 0.5"), run(&format!("run --seconds 0.5 {written_out}")));
    let quiet = waffle(&format!("shot --scenario 3 --seconds 1 --no-noise --svg {svg}"));
    assert!(String::from_utf8_lossy(&quiet.stderr).contains("\"noise_nm\":0.0,"), "a scenario kept the noise on");
}

/// A file that may hold one block (512 or 1024 bytes, by the shell), and a help that is longer: the write
/// fails, and that is an error. So is a picture that cannot be written, and its line names the file.
#[cfg(unix)]
#[test]
fn a_write_that_fails_exits_1_with_one_line() {
    let script = r#"trap '' XFSZ; ulimit -f 1; "$0" help > "$1""#;
    let full = concat!(env!("CARGO_TARGET_TMPDIR"), "/full.txt");
    let out = Command::new("sh").args(["-c", script, env!("CARGO_BIN_EXE_waffle"), full]).output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert_eq!((out.status.code(), err.lines().count()), (Some(1), 1), "{err}");
    let out = waffle("shot --seconds 0.1 --svg no-such-folder/x.svg --png x.png");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.code() == Some(1) && err.starts_with("waffle: no-such-folder/x.svg: "), "{err}");
    assert_eq!(err.lines().count(), 1, "{err}");
    let out = waffle("shot --seconds 0.1 --png no-such-folder/x.png");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.code() == Some(1) && err.starts_with("waffle: no-such-folder/x.png: "), "{err}");
}
