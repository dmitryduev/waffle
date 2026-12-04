//! The screen without a terminal: layout snapshots at three sizes, narrow screens, and a frame-rate budget.

use waffle::app::{Action, App};
use waffle::sim::{Config, Stack};
use waffle::ui;

fn text(app: &App, cols: u16, rows: u16) -> String {
    let buf = ui::offscreen(app, cols, rows);
    let mut out = String::new();
    for y in 0..rows {
        let line: String = (0..cols).map(|x| buf[(x, y)].symbol()).collect();
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

/// Six seconds of closed loop, the same every time.
fn settled() -> App {
    let mut app = App::new(Config::default());
    app.apply(Action::ToggleLoop);
    (0..180).for_each(|_| app.update(1.0 / 30.0));
    app.speed = 1.0;
    app
}

#[test]
fn layout_at_three_sizes() {
    // before the first loop step: every number on screen is a constant, so the snapshot is the layout
    // and nothing else, on any machine
    let app = App::new(Config::default());
    for (cols, rows) in [(80, 24), (120, 40), (200, 60)] {
        let path = format!("{}/tests/snapshots/idle_{cols}x{rows}.txt", env!("CARGO_MANIFEST_DIR"));
        let screen = text(&app, cols, rows);
        // after a deliberate change of layout: WAFFLE_WRITE_FIXTURES=1 cargo test --test screen, then read the diff
        if std::env::var_os("WAFFLE_WRITE_FIXTURES").is_some_and(|v| v == "1") {
            std::fs::write(&path, &screen).unwrap();
        }
        assert_eq!(screen, std::fs::read_to_string(&path).unwrap(), "{path}");
    }
}

#[test]
fn narrow_screens_cut_nothing_in_half_and_leave_no_star_without_its_footnote() {
    // from the narrowest screen that draws to one where everything fits, before the loop runs and after
    for app in [App::new(Config::default()), settled()] {
        for cols in 56..=160 {
            let screen = text(&app, cols, 40);
            let lines: Vec<&str> = screen.lines().collect();
            assert!(lines[1].contains("\"/px "), "{cols} columns: the pane title lost its unit: {}", lines[1]);
            assert!(
                lines[0].contains("loop OPEN ") || lines[0].contains("loop CLOSED "),
                "{cols} columns: {}",
                lines[0]
            );
            let knob = |name: &str| lines.iter().find(|l| l.contains(name)).unwrap_or_else(|| panic!("no {name} knob"));
            let (seeing, laser) = (knob(" seeing "), knob(" laser return "));
            assert!(!seeing.contains("r0") || seeing.contains(" cm"), "{cols} columns: r0 is cut: {seeing}");
            assert!(!laser.contains("warn") || laser.contains("warning band"), "{cols} columns: {laser}");
            let starred = screen.contains("FA* ") || screen.contains("other* ");
            assert_eq!(starred, screen.contains("* ") && screen.contains("not simulated"), "{cols} columns:\n{screen}");
            // the cards: under each label that is drawn, its number whole, with its unit
            if let Some(at) = lines.iter().position(|l| l.contains(" residual ")) {
                let (labels, values) = (lines[at], lines[at + 1]);
                let from = labels.find("residual").unwrap();
                let value: String = values.chars().skip(labels[..from].chars().count()).collect();
                assert!(value.trim_start().split("  ").next().unwrap().ends_with(" nm"), "{cols} columns: {values}");
            }
            for cut in [" CLO ", " CLOS ", " CLOSE ", " OPE ", " resi ", " resid ", " residua ", " DM m ", " Stre "] {
                assert!(!screen.contains(cut), "{cols} columns: a card is cut ({cut}):\n{screen}");
            }
            let total = lines.iter().find(|l| l.contains(" nm => ")).expect("the budget's total line");
            let total = total.trim_end_matches('│').trim_end();
            assert!(total.ends_with('%') || total.ends_with(" mas"), "{cols} columns: the total is cut: {total}");
        }
    }
    // three labels more, on a screen tall enough for the chart and with the lumped terms off: the chart's own,
    // the banner over the picture, the lines under the stop button. Whole, shorter, or not there
    let mut app = settled();
    app.apply(Action::Lumped(false));
    for cols in 56..=200 {
        let screen = text(&app, cols, 46);
        for (start, whole) in [
            ("FWHM (", "FWHM (0.6\" full scale)"),
            ("terms off:", "terms off: the computed terms only "),
            ("Hz, l", "Hz, latency 1"),
            ("Hz e", "Hz exposures"),
            (" subap", " subapertures"),
        ] {
            assert!(!screen.contains(start) || screen.contains(whole), "{cols} columns: {whole} is cut:\n{screen}");
        }
    }
    app.apply(Action::Stop); // and the stopped button's own line, on a small screen and on a tall one
    let cut = |(cols, rows)| text(&app, cols, rows).replace("space re-closes", "").contains("space re");
    assert_eq!((56..=200).flat_map(|c| [(c, 30), (c, 46)]).find(|&at| cut(at)), None, "the stopped button is cut");
}

#[test]
fn science_pane_takes_at_least_half_the_terminal_and_tiny_terminals_do_not_panic() {
    let app = settled();
    for (cols, rows) in [(80u16, 24u16), (120, 40), (200, 60), (300, 90)] {
        let area = ratatui::layout::Rect::new(0, 0, cols, rows);
        let sci = ui::draw(&app, &mut ratatui::buffer::Buffer::empty(area), area);
        assert!(sci.width + 2 >= cols / 2, "{cols}x{rows}: science pane is {} columns", sci.width);
        if cols >= 200 {
            assert!(
                sci.width >= 118 && sci.height * 2 >= 108,
                "{cols}x{rows}: science image is {}x{} pixels",
                sci.width,
                sci.height * 2
            );
        }
    }
    for (cols, rows) in [(1, 1), (10, 3), (39, 11), (40, 12), (41, 13), (60, 15), (79, 20), (500, 20), (50, 200)] {
        ui::offscreen(&app, cols, rows);
    }
}

#[test]
fn renders_at_twenty_frames_a_second_with_the_loop_in_real_time() {
    if cfg!(debug_assertions) {
        println!("SKIP: the frame budget is for release builds");
        return;
    }
    let mut app = settled();
    app.apply(Action::Show(Stack::Instant)); // the view that changes every frame
    // One screen frame at 20 fps: draw 200x60 and advance the loop by 1/20 s. The fastest of 60 frames, so that
    // a busy machine does not fail the test.
    let fastest = (0..60)
        .map(|_| {
            let start = std::time::Instant::now();
            ui::offscreen(&app, 200, 60);
            app.update(1.0 / 20.0);
            start.elapsed().as_secs_f64()
        })
        .fold(f64::MAX, f64::min);
    println!("one frame (draw 200x60 + 1/20 s of loop): {:.1} ms; the budget at 20 fps is 50 ms", 1e3 * fastest);
    // a shared CI runner is not the machine this budget is about
    assert!(fastest < 0.050 || std::env::var_os("CI").is_some());
}
