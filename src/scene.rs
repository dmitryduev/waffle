//! The science pane: the core of M13 as a list of stars, convolved with whatever PSF the loop delivers.
//! One PSF serves the whole field (isoplanatic), which flatters stars far from the axis.

use std::sync::OnceLock;

pub struct Star {
    /// Offset from the field centre [arcsec], x to the right, y up.
    pub x: f64,
    pub y: f64,
    /// Relative flux; the brightest star is 1.
    pub flux: f64,
}

/// Positions and fluxes derived from a Robo-AO image of M13 (see data/m13_stars.csv for the credit).
pub fn stars() -> &'static [Star] {
    static STARS: OnceLock<Vec<Star>> = OnceLock::new();
    STARS.get_or_init(|| {
        include_str!("../data/m13_stars.csv")
            .lines()
            .filter(|l| l.starts_with(|c: char| c == '-' || c.is_ascii_digit()))
            .map(|l| {
                let mut v = l.split(',').map(|x| x.parse::<f64>().expect("m13_stars.csv"));
                Star { x: v.next().unwrap(), y: v.next().unwrap(), flux: v.next().unwrap() }
            })
            .collect()
    })
}

/// Half-width of the star field [arcsec].
pub const FIELD_HALF_ARCSEC: f64 = 18.0;

/// What part of the sky the pane shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// Centre of the pane [arcsec].
    pub cx: f64,
    pub cy: f64,
    /// PSF pixels per image pixel: 1 is the camera's own sampling, larger is zoomed out.
    pub k: usize,
}

impl View {
    /// The widest zoom whose pixels are a whole number of PSF pixels and at which the field still fills a pane
    /// of `w` x `h` image pixels. Rounded down, so the pane may crop the field's edge: at 200x60 it shows
    /// 35 x 32 arcsec of 36, and 41 of the 273 catalogue entries fall outside.
    pub fn fit(w: usize, h: usize, psf_scale: f64) -> View {
        let k = (2.0 * FIELD_HALF_ARCSEC / (psf_scale * w.min(h).max(1) as f64)).floor().max(1.0) as usize;
        View { cx: 0.0, cy: 0.0, k }
    }
}

/// Image of the star field through `psf` (n x n, `scale` arcsec per pixel, centred on (n/2, n/2), unit sum):
/// `w` x `h` pixels of `view.k * scale` arcsec, row 0 at the bottom, in units of the brightest star's flux.
pub fn render(psf: &[f64], n: usize, scale: f64, view: &View, w: usize, h: usize) -> Vec<f64> {
    let k = view.k as i64;
    // The PSF binned to image pixels, for q x q sub-pixel positions of a star.
    let q = k.min(4);
    let m0 = (n as i64 / 2 + k - 1) / k;
    let m = (2 * m0 + 2) as usize;
    let mut stamps = vec![0.0; (q * q) as usize * m * m];
    for qy in 0..q {
        for qx in 0..q {
            let stamp = &mut stamps[(qy * q + qx) as usize * m * m..][..m * m];
            for v in 0..n as i64 {
                let row = ((v - n as i64 / 2 + qy * k / q).div_euclid(k) + m0) as usize * m;
                for u in 0..n as i64 {
                    stamp[row + ((u - n as i64 / 2 + qx * k / q).div_euclid(k) + m0) as usize] +=
                        psf[(v * n as i64 + u) as usize];
                }
            }
        }
    }
    let px = view.k as f64 * scale;
    let (left, bottom) = (view.cx - 0.5 * w as f64 * px, view.cy - 0.5 * h as f64 * px);
    let mut img = vec![0.0; w * h];
    for star in stars() {
        let (xs, ys) = ((star.x - left) / px, (star.y - bottom) / px);
        let (xi, yi) = (xs.floor(), ys.floor());
        let (qx, qy) = (((xs - xi) * q as f64) as i64, ((ys - yi) * q as f64) as i64);
        let (x0, y0) = (xi as i64 - m0, yi as i64 - m0);
        if x0 >= w as i64 || y0 >= h as i64 || x0 + (m as i64) <= 0 || y0 + (m as i64) <= 0 {
            continue;
        }
        let stamp = &stamps[(qy * q + qx) as usize * m * m..][..m * m];
        for sy in (-y0).max(0)..(h as i64 - y0).min(m as i64) {
            let (src, dst) = (sy as usize * m, (y0 + sy) as usize * w);
            for sx in (-x0).max(0)..(w as i64 - x0).min(m as i64) {
                img[dst + (x0 + sx) as usize] += star.flux * stamp[src + sx as usize];
            }
        }
    }
    img
}

/// Grey levels for an image from `render`: asinh stretch, `white` maps to full scale; row 0 of the result is the top.
pub fn to_rgb(img: &[f64], w: usize, white: f64) -> Vec<[u8; 3]> {
    const SOFT: f64 = 0.004; // where the stretch turns from linear to logarithmic, as a fraction of white
    let norm = (1.0 / SOFT).asinh();
    let level = |v: f64| ((v.max(0.0) / (SOFT * white)).asinh() / norm).min(1.0);
    img.chunks(w)
        .rev()
        .flatten()
        .map(|&v| {
            let l = level(v);
            // a slightly warm white, like the control room monitor
            [(255.0 * l) as u8, (255.0 * l.powf(1.04)) as u8, (255.0 * l.powf(1.12)) as u8]
        })
        .collect()
}

/// Write an RGB image as PNG, each pixel blown up to `zoom` x `zoom`.
pub fn write_png(path: &std::path::Path, rgb: &[[u8; 3]], w: usize, zoom: usize) -> std::io::Result<()> {
    let h = rgb.len() / w;
    let mut data = Vec::with_capacity(rgb.len() * 3 * zoom * zoom);
    for row in rgb.chunks(w) {
        let line: Vec<u8> = row.iter().flat_map(|p| std::iter::repeat_n(*p, zoom)).flatten().collect();
        (0..zoom).for_each(|_| data.extend_from_slice(&line));
    }
    let mut encoder =
        png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(path)?), (w * zoom) as u32, (h * zoom) as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&data)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn star_list_loads_and_render_conserves_flux() {
        assert_eq!(stars().len(), 273);
        assert!(stars()[0].flux == 1.0 && stars().iter().all(|s| s.x.abs() < FIELD_HALF_ARCSEC && s.flux > 0.0));
        // a one-pixel PSF: every star inside the pane lands in exactly one pixel with its whole flux
        let n = 200;
        let mut psf = vec![0.0; n * n];
        psf[n / 2 * n + n / 2] = 1.0;
        for k in [1, 3, 8] {
            let view = View { cx: 1.0, cy: -2.0, k };
            let (w, h, scale) = (120, 112, 0.0374);
            let img = render(&psf, n, scale, &view, w, h);
            let px = k as f64 * scale;
            let inside: f64 = stars()
                .iter()
                .filter(|s| {
                    (s.x - view.cx).abs() < 0.5 * w as f64 * px - px && (s.y - view.cy).abs() < 0.5 * h as f64 * px - px
                })
                .map(|s| s.flux)
                .sum();
            let total: f64 = img.iter().sum();
            assert!(total >= inside - 1e-9 && total < inside + 0.5, "k = {k}: {total} vs {inside}");
            // the brightest star is where its coordinates say, to the stamp's quarter-pixel quantisation
            let s = &stars()[0];
            let (ex, ey) = ((s.x - view.cx) / px + 0.5 * w as f64, (s.y - view.cy) / px + 0.5 * h as f64);
            if ex > 1.0 && ey > 1.0 && ex < w as f64 - 1.0 && ey < h as f64 - 1.0 {
                assert!(img[ey as usize * w + ex as usize] >= 1.0, "k = {k}: brightest star not at ({ex:.1}, {ey:.1})");
            }
        }
    }
}
