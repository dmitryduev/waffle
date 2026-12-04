//! The one screen. `draw` is a pure function of `App` into a cell buffer, so the same code feeds the
//! terminal, the snapshot tests and the SVG screenshots. Nothing here touches the physics except
//! through `Sim`'s public accessors.

use crate::app::{Action, App, DILATIONS, KNOBS, Knob, STACKS};
use crate::constants::*;
use crate::scene::{self, View};
use crate::sim::Band;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, BorderType, Widget};
use std::fmt::Write as _;
use std::time::{Duration, Instant};

const BG: Color = Color::Rgb(9, 11, 15);
const BORDER: Color = Color::Rgb(62, 70, 86);
const TEXT: Color = Color::Rgb(208, 212, 220);
const DIM: Color = Color::Rgb(118, 128, 144);
const FIRE_ORANGE: Color = Color::Rgb(255, 159, 31);
const GOOD: Color = Color::Rgb(124, 204, 124);
const WARN: Color = Color::Rgb(240, 200, 80);
const DANGER: Color = Color::Rgb(255, 82, 70);
const INFO: Color = Color::Rgb(104, 184, 244);
const LUMPED: Color = Color::Rgb(150, 110, 200);

/// The dashboard's colour table at index 0..=255: white, pale yellow, orange, dark red, black.
pub fn fire(index: f64) -> Color {
    let i = index.clamp(0.0, 255.0);
    let seg = FIRE.windows(2).find(|w| i <= w[1].0).unwrap_or(&FIRE[3..]);
    let t = (i - seg[0].0) / (seg[1].0 - seg[0].0);
    let c = |k: usize| (seg[0].1[k] + t * (seg[1].1[k] - seg[0].1[k])).round() as u8;
    Color::Rgb(c(0), c(1), c(2))
}

/// Colour of a mirror cell: the fire table over bias +- 12000 counts (the header's DMMINMAX pair fills most of
/// it), with the dashboard's flag colours on its danger thresholds: green at the bottom stop, blue at the top.
pub fn dm_color(counts: f64) -> Color {
    const WINDOW: f64 = 12000.0;
    if counts <= DM_WARN.0 {
        Color::Rgb(0, 255, 0)
    } else if counts >= DM_WARN.1 {
        Color::Rgb(0, 0, 255)
    } else {
        fire((counts - (DM_BIAS_COUNTS - WINDOW)) / (2.0 * WINDOW) * 255.0)
    }
}

fn put(buf: &mut Buffer, area: Rect, x: u16, y: u16, s: &str, style: Style) {
    if y < area.height && x < area.width {
        buf.set_stringn(area.x + x, area.y + y, s, (area.width - x) as usize, style);
    }
}

fn panel(buf: &mut Buffer, area: Rect, title: &str) -> Rect {
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(BORDER))
        .title(title)
        .title_style(Style::new().fg(FIRE_ORANGE));
    let inner = block.inner(area);
    block.render(area, buf);
    inner
}

/// Paint an RGB image (row 0 at the top) with half-blocks: one cell is one pixel wide and two high.
fn blit(buf: &mut Buffer, area: Rect, rgb: &[[u8; 3]], w: usize) {
    let color = |p: [u8; 3]| Color::Rgb(p[0], p[1], p[2]);
    for cy in 0..area.height as usize {
        for cx in 0..(area.width as usize).min(w) {
            let (top, bottom) = (2 * cy * w + cx, (2 * cy + 1) * w + cx);
            if let (Some(&t), Some(cell)) =
                (rgb.get(top), buf.cell_mut(Position::new(area.x + cx as u16, area.y + cy as u16)))
            {
                cell.set_char('▀').set_fg(color(t)).set_bg(color(*rgb.get(bottom).unwrap_or(&[0; 3])));
            }
        }
    }
}

/// The view for a pane of `w` x `h` image pixels at the app's zoom.
pub fn pane_view(app: &App, w: usize, h: usize) -> View {
    let fit = View::fit(w, h, app.sim.psf_scale_arcsec());
    View { cx: app.view.cx, cy: app.view.cy, k: (fit.k >> app.zoom).max(1) }
}

/// The science pane as an RGB image, row 0 at the top: what the terminal shows and what `p` saves.
pub fn science_rgb(app: &App, w: usize, h: usize) -> Vec<[u8; 3]> {
    let (psf, n) = app.sim.psf(STACKS[app.stack].0);
    let view = pane_view(app, w, h);
    let img = scene::render(psf, n, app.sim.psf_scale_arcsec(), &view, w, h);
    // keep the surface brightness scale when zooming: a pixel k times smaller collects k^2 less light
    let white = app.white * (view.k as f64 / 8.0).powi(2).max(0.02);
    scene::to_rgb(&img, w, white)
}

/// The dashboard's rule for a mirror position.
fn dm_level(counts: f64) -> Color {
    if (DM_OK.0..=DM_OK.1).contains(&counts) {
        GOOD
    } else if counts <= DM_WARN.0 || counts >= DM_WARN.1 {
        DANGER
    } else {
        WARN
    }
}

/// Telemetry cards in order of importance: (label, value, colour). The intensity and mirror thresholds are
/// the dashboard's; the waffle and saturation ones are this program's.
fn cards(app: &App) -> Vec<(&'static str, String, Color)> {
    let (t, k) = (&app.sim.tel, &app.sim.knobs);
    let pct = |s: f64| format!("{:.1}%", 100.0 * s);
    vec![
        (
            "loop",
            (if t.stopped {
                "STOPPED"
            } else if k.loop_closed {
                "CLOSED"
            } else {
                "OPEN"
            })
            .to_string(),
            if t.stopped {
                DANGER
            } else if k.loop_closed {
                GOOD
            } else {
                WARN
            },
        ),
        ("Strehl", pct(t.strehl_reg), INFO),
        ("FWHM", format!("{:.2}\"", t.fwhm_reg), INFO),
        (
            "laser",
            format!("{:.0}", t.intensity),
            if t.intensity >= INTENSITY_OK {
                GOOD
            } else if t.intensity < INTENSITY_DANGER {
                DANGER
            } else {
                WARN
            },
        ),
        // one or two is an edge actuator outside the pupil reaching for a passing ripple; more is trouble
        (
            "at stop",
            t.saturated.to_string(),
            if t.saturated == 0 {
                GOOD
            } else if t.saturated < 3 {
                WARN
            } else {
                DANGER
            },
        ),
        (
            "waffle",
            format!("{:+.0}", t.waffle),
            if t.waffle.abs() < 1500.0 {
                GOOD
            } else if t.waffle.abs() < 6000.0 {
                WARN
            } else {
                DANGER
            },
        ),
        ("DM min", format!("{:.0}", t.dm_min), dm_level(t.dm_min)),
        ("DM med", format!("{:.0}", t.dm_median), dm_level(t.dm_median)),
        ("DM max", format!("{:.0}", t.dm_max), dm_level(t.dm_max)),
        ("residual", format!("{:.0} nm", t.res_nm), INFO),
        ("r0", format!("{:.1} cm", 100.0 * t.r0), INFO),
        ("tilt", format!("{:.0} mas", t.tilt_mas), INFO),
    ]
}

/// Total high-order error [nm] and the Strehl Marechal's exp(-sigma^2) gives for it at the science band.
/// Tilt is not in it: what the image motion inside an exposure costs depends on how the stack is registered.
pub fn budget_strehl(app: &App) -> (f64, f64) {
    let total = app.sim.tel.total_nm();
    (total, (-(std::f64::consts::TAU * total / app.sim.band().lambda_nm()).powi(2)).exp())
}

/// The smallest screen on which all six knobs show whole numbers: columns, rows.
pub const MIN_SIZE: (u16, u16) = (56, 15);

/// Draw the whole screen. Returns the cells of the science image.
pub fn draw(app: &App, buf: &mut Buffer, area: Rect) -> Rect {
    buf.set_style(area, Style::new().bg(BG).fg(TEXT));
    if area.width < MIN_SIZE.0 || area.height < MIN_SIZE.1 {
        put(buf, area, 0, 0, "waffle needs at least 56x15 (q quits)", Style::new().fg(WARN));
        return Rect::default();
    }
    let (t, k) = (&app.sim.tel, &app.sim.knobs);
    let bold = Style::new().add_modifier(Modifier::BOLD);

    // top bar
    let state = if t.stopped {
        ("STOPPED", DANGER)
    } else if k.loop_closed {
        ("loop CLOSED", GOOD)
    } else {
        ("loop OPEN", WARN)
    };
    put(buf, area, 1, 0, "waffle", bold.fg(FIRE_ORANGE));
    // a narrow screen keeps the state of the loop and gives up the subtitle: the badge would cover the state
    if area.width >= 72 {
        put(buf, area, 9, 0, "Robo-AO at the Kitt Peak 2.1 m", Style::new().fg(DIM));
    }
    put(buf, area, if area.width >= 72 { 42 } else { 9 }, 0, state.0, bold.fg(state.1));
    if area.width >= 110 {
        let clock = format!("t {:7.2} s   time {} ({:.2}x)", t.t, DILATIONS[app.dilation].1, app.speed);
        put(buf, area, 56, 0, &clock, Style::new().fg(TEXT));
    }
    let badge = " PLANNING GRADE ";
    put(buf, area, area.width.saturating_sub(badge.len() as u16 + 1), 0, badge, bold.fg(Color::Black).bg(WARN));

    // bottom: caption (two lines) and keys
    let body = Rect { y: area.y + 1, height: area.height - 4, ..area };
    let foot = Rect { y: area.y + area.height - 3, height: 3, ..area };
    let mut line = 0;
    let mut rest = app.caption.as_str();
    while !rest.is_empty() && line < 2 {
        let width = foot.width as usize - 2;
        let cut = if rest.chars().count() <= width {
            rest.len()
        } else {
            let limit = rest.char_indices().nth(width).map_or(rest.len(), |c| c.0);
            rest[..limit].rfind(' ').unwrap_or(limit)
        };
        put(buf, foot, 1, line, &rest[..cut], Style::new().fg(TEXT));
        rest = rest[cut..].trim_start();
        line += 1;
    }
    // the longest legend that fits; the shortest fits the narrowest screen, and `waffle help` has every key
    let keys = [
        "space loop  s STOP  ↑↓ knob  ←→ turn  t time  z/x zoom  hjkl pan  v view  b band  u lumped  w filter  1-3 scenario  0 tour  r reset  q quit",
        "space loop  s STOP  ↑↓←→ knobs  t time  z/x zoom  hjkl pan  v view  b band  r reset  q quit  also u w 1-3 0",
        "q quit  space loop  s STOP  ↑↓←→ knobs  t time  z/x zoom  0 tour  1-3 scenario",
        "q quit  space loop  s STOP  ↑↓←→ knobs  t time  0 tour",
    ];
    let fit = keys.iter().find(|k| k.chars().count() + 2 <= foot.width as usize).unwrap_or(&keys[3]);
    put(buf, foot, 1, 2, fit, Style::new().fg(DIM));

    // science pane: at least half the terminal
    let sci_w = if body.width >= 160 { body.width * 3 / 5 } else { body.width / 2 };
    let sci = Rect { width: sci_w, ..body };
    let right = Rect { x: body.x + sci_w, width: body.width - sci_w, ..body };
    let band = app.sim.band().name();
    let inner_probe = Rect { x: 0, y: 0, width: sci.width.saturating_sub(2), height: sci.height.saturating_sub(2) };
    let view = pane_view(app, inner_probe.width as usize, 2 * inner_probe.height as usize);
    let (stack, scale) = (STACKS[app.stack].1, view.k as f64 * app.sim.psf_scale_arcsec());
    // the longest title that fits: a narrow pane keeps the scale and its unit, and gives up the names
    let titles = [
        format!(" M13 · {band} · {stack} · {scale:.2}\"/px "),
        format!(" {band} · {stack} · {scale:.2}\"/px "),
        format!(" {band} · {scale:.2}\"/px "),
    ];
    let title = titles.iter().find(|t| t.chars().count() + 2 <= sci.width as usize).unwrap_or(&titles[2]);
    let sci = panel(buf, sci, title);
    let (w, h) = (sci.width as usize, 2 * sci.height as usize);
    if w > 0 && h > 0 {
        blit(buf, sci, &science_rgb(app, w, h), w);
        if !k.lumped {
            // whole or shorter, like the labels below: never cut
            let off = if w >= 44 { " lumped terms off: the computed terms only " } else { " lumped terms off " };
            put(buf, sci, 1, 0, off, Style::new().fg(Color::Black).bg(LUMPED));
        }
    }

    // right column: what fits, most important first
    let avail = right.height;
    let (mirrors_h, cards_h, knobs_h, budget_h) = if avail >= 36 {
        (15, 6, 9, 6)
    } else if avail >= 20 {
        (8, 3, 9, 0)
    } else {
        (0, 3, avail.saturating_sub(3).min(9), 0)
    };
    let chart_h = avail.saturating_sub(mirrors_h + cards_h + knobs_h + budget_h);
    let chart_h = if chart_h >= 5 { chart_h } else { 0 };
    let mut y = right.y;
    let mut take = |h: u16| {
        let r = Rect { y, height: h, ..right };
        y += h;
        r
    };
    let (mirrors, cards_area, chart, budget, knobs) =
        (take(mirrors_h), take(cards_h), take(chart_h), take(budget_h), take(knobs_h));

    if mirrors.height >= 15 {
        draw_mirror(buf, Rect { width: 26.min(mirrors.width), height: 14, ..mirrors }, app, false);
        if mirrors.width >= 54 {
            draw_sensor(buf, Rect { x: mirrors.x + 26, width: 28, ..mirrors }, app);
        }
        if mirrors.width >= 70 {
            draw_stop(buf, Rect { x: mirrors.x + 54, width: mirrors.width - 54, ..mirrors }, app);
        }
    } else if mirrors.height >= 8 {
        draw_mirror(buf, Rect { width: 14.min(mirrors.width), ..mirrors }, app, true);
        if mirrors.width >= 30 {
            draw_stop(buf, Rect { x: mirrors.x + 14, width: mirrors.width - 14, ..mirrors }, app);
        }
    }

    // cards
    let framed = cards_area.height >= 6;
    let inner = if framed { panel(buf, cards_area, " telemetry ") } else { cards_area };
    let rows = (inner.height / 2).max(1) as usize;
    // as many cards to a row as show their numbers whole (the longest is seven characters, the longest label eight)
    let per_row = (inner.width / if framed { 9 } else { 10 }).clamp(1, 6) as usize;
    let cw = inner.width / per_row as u16;
    for (i, (label, value, colour)) in cards(app).into_iter().take(rows * per_row).enumerate() {
        let (cx, cy) = ((i % per_row) as u16 * cw + 1, (i / per_row) as u16 * 2);
        let cell = Rect { x: inner.x + cx, y: inner.y + cy, width: cw.saturating_sub(1), height: 2 };
        put(buf, cell, 0, 0, label, Style::new().fg(DIM));
        put(buf, cell, 0, 1, &value, bold.fg(colour));
    }

    if chart.height > 0 {
        draw_chart(buf, chart, app);
    }
    if budget.height > 0 {
        draw_budget(buf, budget, app);
    }
    if knobs.height >= 3 {
        draw_knobs(buf, knobs, app);
    }
    sci
}

fn draw_mirror(buf: &mut Buffer, area: Rect, app: &App, compact: bool) {
    let inner = panel(buf, area, if compact { " mirror " } else { " mirror 12x12 " });
    let counts = app.sim.dm_counts();
    // row 0 of the grid is the bottom of the pupil; the 24 corner cells are white, as on the dashboard
    let color =
        |row: usize, col: usize| counts[(N_ACT - 1 - row) * N_ACT + col].map_or(Color::Rgb(255, 255, 255), dm_color);
    if compact {
        for cy in 0..(N_ACT / 2).min(inner.height as usize) {
            for cx in 0..N_ACT.min(inner.width as usize) {
                if let Some(cell) = buf.cell_mut(Position::new(inner.x + cx as u16, inner.y + cy as u16)) {
                    cell.set_char('▀').set_fg(color(2 * cy, cx)).set_bg(color(2 * cy + 1, cx));
                }
            }
        }
    } else {
        for row in 0..N_ACT.min(inner.height as usize) {
            for col in 0..N_ACT.min(inner.width as usize / 2) {
                let style = Style::new().bg(color(row, col));
                buf.set_string(inner.x + 2 * col as u16, inner.y + row as u16, "  ", style);
            }
        }
    }
}

fn draw_sensor(buf: &mut Buffer, area: Rect, app: &App) {
    let inner = panel(buf, area, " sensor 26x26 ");
    // grey = value / 255, as the dashboard drew it; row 0 of the frame is the bottom
    let rgb: Vec<[u8; 3]> =
        app.sim.wfs_frame().chunks(WFS_FRAME).rev().flatten().map(|&v| [v.clamp(0.0, 255.0) as u8; 3]).collect();
    blit(buf, inner, &rgb, WFS_FRAME);
}

fn draw_stop(buf: &mut Buffer, area: Rect, app: &App) {
    let t = &app.sim.tel;
    let w = area.width.saturating_sub(2).min(22);
    let button = Rect {
        x: area.x + 1 + (area.width.saturating_sub(2) - w) / 2,
        y: area.y + 1,
        width: w,
        height: 5.min(area.height.saturating_sub(1)),
    };
    let (bg, fg) = if t.stopped { (Color::Rgb(90, 20, 16), TEXT) } else { (DANGER, Color::Black) };
    buf.set_style(button, Style::new().bg(bg).fg(fg).add_modifier(Modifier::BOLD));
    let centre = |buf: &mut Buffer, y: u16, s: &str| {
        put(
            buf,
            button,
            (button.width.saturating_sub(s.chars().count() as u16)) / 2,
            y,
            s,
            Style::new().bg(bg).fg(fg).add_modifier(Modifier::BOLD),
        )
    };
    centre(buf, 1, "EMERGENCY");
    centre(buf, 2, if t.stopped { "STOPPED" } else { "STOP" });
    let again = if w >= 15 { "space re-closes" } else { "[ space ]" };
    centre(buf, 3, if t.stopped { again } else { "[ s ]" });
    let below = Rect { y: button.y + button.height + 1, height: area.height.saturating_sub(button.height + 2), ..area };
    let lines = [
        format!("{} subapertures", app.sim.n_subaps()),
        "120 actuators".to_string(),
        format!("{:.0} Hz, latency {}", LOOP_HZ, app.sim.knobs.latency),
        format!("{:.1} Hz exposures", LOOP_HZ / SCI_FRAME_STEPS as f64),
        if app.sim.cfg.filter_waffle { "waffle filtered".to_string() } else { "waffle row: on".to_string() },
    ];
    for (i, l) in lines.iter().filter(|l| l.len() + 2 <= below.width as usize).enumerate() {
        put(buf, below, 2, i as u16, l, Style::new().fg(DIM));
    }
}

fn draw_chart(buf: &mut Buffer, area: Rect, app: &App) {
    let inner = panel(buf, area, " Strehl and FWHM ");
    let (w, h) = (inner.width as usize * 2, inner.height as usize * 4);
    if w == 0 || h == 0 {
        return;
    }
    // full scale follows the stack; the instantaneous value is a cloud around it and may leave the top
    let top = (app.history.iter().map(|s| 2.5 * s.2).fold(0.2, f64::max) * 10.0).ceil() / 10.0;
    const FWHM_TOP: f64 = 0.6;
    let mut dots = vec![(0u8, DIM); inner.width as usize * inner.height as usize];
    let mut dot = |x: usize, y: f64, color: Color| {
        let yi = ((1.0 - y.clamp(0.0, 1.0)) * (h - 1) as f64) as usize;
        const BIT: [[u8; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];
        let cell = &mut dots[yi / 4 * inner.width as usize + x / 2];
        cell.0 |= BIT[yi % 4][x % 2];
        cell.1 = color;
    };
    let skip = app.history.len().saturating_sub(w);
    for (x, s) in app.history.iter().skip(skip).enumerate() {
        if s.1 <= top {
            dot(x, s.1 / top, FIRE_ORANGE);
        }
        dot(x, s.3 / FWHM_TOP, INFO);
        dot(x, s.2 / top, TEXT);
    }
    for (i, (bits, color)) in dots.into_iter().enumerate() {
        if bits != 0
            && let Some(cell) = buf.cell_mut(Position::new(
                inner.x + (i % inner.width as usize) as u16,
                inner.y + (i / inner.width as usize) as u16,
            ))
        {
            cell.set_char(char::from_u32(0x2800 + bits as u32).unwrap()).set_fg(color);
        }
    }
    put(buf, inner, 0, 0, &format!("{:.0}%", 100.0 * top), Style::new().fg(DIM));
    put(buf, inner, 6, 0, "instant", Style::new().fg(FIRE_ORANGE));
    put(buf, inner, 15, 0, "stack", Style::new().fg(TEXT));
    let fwhm = format!("FWHM ({FWHM_TOP}\" full scale)");
    put(buf, inner, 22, 0, if inner.width >= 44 { &fwhm } else { "FWHM" }, Style::new().fg(INFO));
}

fn draw_budget(buf: &mut Buffer, area: Rect, app: &App) {
    let inner = panel(buf, area, " error budget (nm rms) ");
    let t = &app.sim.tel;
    let terms = [
        ("fit", t.fit_nm, FIRE_ORANGE),
        ("lag+alias", t.band_nm, Color::Rgb(254, 126, 0)),
        ("noise", t.noise_nm, Color::Rgb(255, 223, 96)),
        ("waffle", t.waffle_nm, DANGER),
        ("FA*", t.fa_nm, LUMPED),
        ("other*", t.other_nm, Color::Rgb(110, 90, 160)),
    ];
    // widths in proportion to variance, which is what adds
    let var: f64 = terms.iter().map(|x| x.1 * x.1).sum::<f64>().max(1e-9);
    let (mut x, mut acc) = (0u16, 0.0);
    for (_, nm, color) in terms {
        acc += nm * nm / var;
        let end = (acc * inner.width as f64).round() as u16;
        buf.set_style(
            Rect { x: inner.x + x, y: inner.y, width: end.saturating_sub(x), height: 1 },
            Style::new().bg(color),
        );
        x = end;
    }
    let notes = [
        "* focal anisoplanatism, other: from the paper's Table 2, not simulated",
        "* paper's Table 2, not simulated",
        "* not simulated",
    ];
    // on a narrow terminal the terms that do not fit on their row move down to the footnote's row, whole:
    // half a number is a wrong number. A star and its footnote go up together or not at all, so down there
    // a starred term needs room for the shortest footnote after it.
    let (mut x, mut y, mut starred) = (0, 1, false);
    for (name, nm, color) in terms {
        let s = format!("{name} {nm:.0}");
        let w = s.chars().count() as u16 + 2;
        if x + w > inner.width && y == 1 {
            (x, y) = (0, 3);
        }
        let star = name.ends_with('*');
        let room = if star && y == 3 { w + 2 + notes[2].len() as u16 } else { w };
        if x + room > inner.width {
            break;
        }
        starred |= star;
        put(buf, inner, x, y, "■", Style::new().fg(color));
        put(buf, inner, x + 2, y, &s, Style::new().fg(TEXT));
        x += w + 2;
    }
    let (total, strehl) = budget_strehl(app);
    // the longest total that fits, shedding whole clauses
    let (pct, tilt, stack) = (100.0 * strehl, t.tilt_mas, 100.0 * t.strehl_reg);
    let short = format!("{total:.0} nm => {pct:.1}%");
    let lines = [
        format!(
            "total {total:.0} nm => {pct:.1}% in {} before tilt ({tilt:.0} mas); the stack measures {stack:.1}%",
            app.sim.band().name()
        ),
        format!("{short}; tilt {tilt:.0} mas; stack {stack:.1}%"),
        format!("{short}; tilt {tilt:.0} mas"),
    ];
    let line = lines.iter().find(|l| l.chars().count() <= inner.width as usize).unwrap_or(&short);
    put(buf, inner, 0, 2, line, Style::new().fg(TEXT));
    // the longest footnote that fits beside whatever the legend left on that row
    let x = if y == 3 { x } else { 0 };
    if let Some(note) = notes.iter().filter(|_| starred).find(|n| x + n.chars().count() as u16 <= inner.width) {
        put(buf, inner, x, 3, note, Style::new().fg(LUMPED));
    }
}

fn draw_knobs(buf: &mut Buffer, area: Rect, app: &App) {
    let inner = panel(buf, area, " knobs ");
    let k = &app.sim.knobs;
    let intensity_band = if k.laser_return >= INTENSITY_OK {
        ""
    } else if k.laser_return < INTENSITY_DANGER {
        "  danger band"
    } else {
        "  warning band"
    };
    // a narrow panel keeps a knob's number and gives up what follows it, whole
    let room = inner.width.saturating_sub(17) as usize;
    let with = |value: String, more: String| if value.len() + more.len() <= room { value + &more } else { value };
    for (i, knob) in KNOBS.iter().enumerate() {
        let (name, value) = match knob {
            Knob::Gain => ("gain", format!("{:.2}", k.gain)),
            Knob::Leak => ("leak", format!("{:.3}", k.leak)),
            Knob::Seeing => (
                "seeing",
                with(
                    format!("{:.2}\"", k.seeing),
                    format!("   r0 {:.1} cm", 98.0 * LAMBDA_SEEING_NM * 1e-9 / (k.seeing * ARCSEC)),
                ),
            ),
            Knob::Wind => ("wind", format!("{:.0} m/s", k.wind)),
            Knob::Laser => ("laser return", with(format!("{:.1}", k.laser_return), intensity_band.to_string())),
            Knob::Latency => ("latency", format!("{} frame{}", k.latency, if k.latency == 1 { "" } else { "s" })),
        };
        let selected = i == app.knob;
        let style =
            if selected { Style::new().fg(FIRE_ORANGE).add_modifier(Modifier::BOLD) } else { Style::new().fg(TEXT) };
        put(buf, inner, 1, i as u16, if selected { "▸" } else { " " }, style);
        put(buf, inner, 3, i as u16, name, style);
        put(buf, inner, 17, i as u16, &value, style);
    }
    let mut extra = String::new();
    for part in [
        format!("time {}", DILATIONS[app.dilation].1),
        format!("band {}", app.sim.band().name()),
        format!("lumped {}", if k.lumped { "on" } else { "off" }),
    ] {
        let gap = if extra.is_empty() { "" } else { "   " };
        if 3 + extra.len() + gap.len() + part.len() > inner.width as usize {
            break;
        }
        extra = extra + gap + &part;
    }
    put(buf, inner, 3, KNOBS.len() as u16, &extra, Style::new().fg(DIM));
}

fn rgb(c: Color, default: (u8, u8, u8)) -> (u8, u8, u8) {
    match c {
        Color::Rgb(r, g, b) => (r, g, b),
        Color::Black => (0, 0, 0),
        _ => default,
    }
}

/// The frame as a standalone SVG. Block and Braille characters become rectangles so the picture does not
/// depend on the viewer's fonts; everything else is monospace text.
pub fn svg(buf: &Buffer) -> String {
    const CW: f64 = 8.0;
    const CH: f64 = 16.0;
    let (cols, rows) = (buf.area.width as usize, buf.area.height as usize);
    let hex = |c: (u8, u8, u8)| format!("#{:02x}{:02x}{:02x}", c.0, c.1, c.2);
    let (bg0, fg0) = (rgb(BG, (0, 0, 0)), rgb(TEXT, (0, 0, 0)));
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w} {h}\" width=\"{w}\" height=\"{h}\" \
         font-family=\"'JetBrains Mono','SF Mono',Menlo,Consolas,'DejaVu Sans Mono',monospace\" font-size=\"13\">\n\
         <rect width=\"{w}\" height=\"{h}\" fill=\"{}\"/>\n",
        hex(bg0),
        w = cols as f64 * CW,
        h = rows as f64 * CH
    );
    for y in 0..rows {
        let top = y as f64 * CH;
        let cell = |x: usize| &buf.content[y * cols + x];
        let mut x = 0;
        while x < cols {
            let (bg, start) = (rgb(cell(x).bg, bg0), x);
            while x < cols && rgb(cell(x).bg, bg0) == bg {
                x += 1;
            }
            if bg != bg0 {
                let _ = writeln!(
                    out,
                    "<rect x=\"{}\" y=\"{top}\" width=\"{}\" height=\"{CH}\" fill=\"{}\"/>",
                    start as f64 * CW,
                    (x - start) as f64 * CW,
                    hex(bg)
                );
            }
        }
        for x in 0..cols {
            let (fg, left) = (hex(rgb(cell(x).fg, fg0)), x as f64 * CW);
            let ch = cell(x).symbol().chars().next().unwrap_or(' ');
            match ch {
                ' ' => {}
                '▀' => {
                    let _ = writeln!(
                        out,
                        "<rect x=\"{left}\" y=\"{top}\" width=\"{CW}\" height=\"{}\" fill=\"{fg}\"/>",
                        CH / 2.0
                    );
                }
                '\u{2801}'..='\u{28ff}' => {
                    for (bit, (dx, dy)) in
                        [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2), (0, 3), (1, 3)].into_iter().enumerate()
                    {
                        if (ch as u32 - 0x2800) >> bit & 1 == 1 {
                            let (px, py) = (left + 1.0 + 4.0 * dx as f64, top + 1.0 + 4.0 * dy as f64);
                            let _ =
                                writeln!(out, "<rect x=\"{px}\" y=\"{py}\" width=\"2\" height=\"2\" fill=\"{fg}\"/>");
                        }
                    }
                }
                _ => {
                    let text = match ch {
                        '<' => "&lt;".to_string(),
                        '>' => "&gt;".to_string(),
                        '&' => "&amp;".to_string(),
                        c => c.to_string(),
                    };
                    let weight = if cell(x).modifier.contains(Modifier::BOLD) { " font-weight=\"bold\"" } else { "" };
                    let _ =
                        writeln!(out, "<text x=\"{left}\" y=\"{}\" fill=\"{fg}\"{weight}>{text}</text>", top + 12.0);
                }
            }
        }
    }
    out.push_str("</svg>\n");
    out
}

/// Render the screen at a given size without a terminal.
pub fn offscreen(app: &App, cols: u16, rows: u16) -> Buffer {
    let area = Rect::new(0, 0, cols, rows);
    let mut buf = Buffer::empty(area);
    draw(app, &mut buf, area);
    buf
}

fn key_action(app: &mut App, code: KeyCode, shift: bool) -> Option<Action> {
    let clicks = if shift { 5 } else { 1 };
    Some(match code {
        KeyCode::Char(' ') => Action::ToggleLoop,
        KeyCode::Char('s') | KeyCode::Char('S') => Action::Stop,
        KeyCode::Up => {
            app.knob = (app.knob + KNOBS.len() - 1) % KNOBS.len();
            return None;
        }
        KeyCode::Down => {
            app.knob = (app.knob + 1) % KNOBS.len();
            return None;
        }
        KeyCode::Left => Action::Turn(KNOBS[app.knob], -clicks),
        KeyCode::Right => Action::Turn(KNOBS[app.knob], clicks),
        KeyCode::Char('t') => Action::Dilation((app.dilation + 1) % DILATIONS.len()),
        KeyCode::Char('z') | KeyCode::Char('+') | KeyCode::Char('=') => Action::Zoom(1),
        KeyCode::Char('x') | KeyCode::Char('-') => Action::Zoom(-1),
        KeyCode::Char('h') => Action::Pan(-0.2, 0.0),
        KeyCode::Char('l') => Action::Pan(0.2, 0.0),
        KeyCode::Char('k') => Action::Pan(0.0, 0.2),
        KeyCode::Char('j') => Action::Pan(0.0, -0.2),
        KeyCode::Char('v') => Action::Show(STACKS[(app.stack + 1) % STACKS.len()].0),
        KeyCode::Char('b') => Action::Band(if app.sim.band() == Band::I { Band::J } else { Band::I }),
        KeyCode::Char('u') => Action::Lumped(!app.sim.knobs.lumped),
        KeyCode::Char('w') => Action::FilterWaffle(!app.sim.cfg.filter_waffle),
        KeyCode::Char('[') => Action::Brightness(-1),
        KeyCode::Char(']') => Action::Brightness(1),
        KeyCode::Char('r') => {
            app.reset();
            return None;
        }
        KeyCode::Char(c @ '1'..='3') => {
            app.start_scenario(c as usize - '1' as usize);
            return None;
        }
        KeyCode::Char('0') => {
            app.start_tour();
            return None;
        }
        KeyCode::Char('p') => {
            let rgb = science_rgb(app, 240, 224);
            let name = format!("waffle-{:08.2}.png", app.sim.tel.t);
            let taken = std::path::Path::new(&name).exists();
            let saved = if taken {
                Err(std::io::ErrorKind::AlreadyExists.into())
            } else {
                scene::write_png(name.as_ref(), &rgb, 240, 2)
            };
            app.caption = match saved {
                Ok(()) => format!("saved {name}"),
                Err(e) => format!("could not save {name}: {e}"),
            };
            return None;
        }
        _ => return None,
    })
}

/// The interactive program.
pub fn run(mut app: App) -> std::io::Result<()> {
    let mut terminal = ratatui::init();
    let result = event_loop(&mut terminal, &mut app);
    ratatui::restore();
    result
}

fn event_loop(terminal: &mut ratatui::DefaultTerminal, app: &mut App) -> std::io::Result<()> {
    let mut last = Instant::now();
    loop {
        let started = Instant::now();
        terminal.draw(|f| {
            let area = f.area();
            draw(app, f.buffer_mut(), area);
        })?;
        while event::poll(Duration::from_millis(33).saturating_sub(started.elapsed()))? {
            if let Event::Key(key) = event::read()?
                && key.kind == KeyEventKind::Press
            {
                if matches!(key.code, KeyCode::Char('q') | KeyCode::Esc)
                    || (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL))
                {
                    return Ok(());
                }
                if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
                    continue;
                }
                if let Some(action) = key_action(app, key.code, key.modifiers.contains(KeyModifiers::SHIFT)) {
                    app.apply(action);
                }
            }
        }
        let wall = last.elapsed().as_secs_f64();
        last = Instant::now();
        let before = app.sim.tel.t;
        app.update(wall.min(0.1));
        // (the tour's reset turns the clock back, and that is not a speed)
        if app.sim.tel.t >= before {
            app.speed += 0.1 * ((app.sim.tel.t - before) / wall.max(1e-6) - app.speed);
        }
    }
}
