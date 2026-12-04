//! The adaptive-optics loop. Everything the screen, the JSON runner and the tests know about the
//! physics comes through `Sim`: turn `knobs`, call `step(dt)`, read `tel` and the image accessors.
//! Conventions (grids, units, signs, order of operations within a step) are in docs/CONVENTIONS.md.

use crate::constants::*;
use crate::num::{C64, Fft2, Rng, cholesky_solve, erf, sym_eigen};
use serde::Serialize;
use std::collections::VecDeque;
use std::f64::consts::{PI, TAU};

const DT: f64 = 1.0 / LOOP_HZ;
const NLIVE: usize = N_ACT * N_ACT - 24;
const NOISE_SALT: u64 = 0x5EED_0FAB_AD5E_7000;
/// Smoothing applied before a short exposure's peak is located [PSF px]. The faint-object pipeline used
/// 5 px on noisy frames; these frames are noiseless, so a core-sized kernel finds the core.
const REG_SMOOTH_PX: f64 = 1.5;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize)]
pub enum Band {
    I,
    J,
}

impl Band {
    pub fn lambda_nm(self) -> f64 {
        match self {
            Band::I => LAMBDA_I_NM,
            Band::J => LAMBDA_J_NM,
        }
    }
    /// FFT size: chosen so both bands land on (nearly) the same 0.0374 arcsec pixel.
    pub fn n_fft(self) -> usize {
        match self {
            Band::I => 200,
            Band::J => 328,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Band::I => "i'",
            Band::J => "J",
        }
    }
}

/// Things fixed for the life of a `Sim`.
#[derive(Clone, Debug)]
pub struct Config {
    pub seed: u64,
    /// Side of the phase screens [px]. Tests that switch the atmosphere off use a small one.
    pub screen_n: usize,
    /// Photon and read noise on the quad cells.
    pub noise: bool,
    /// Compute PSFs and science frames. Off, a step costs a third as much and the image accessors stay empty.
    pub science: bool,
    /// Short exposures the stacks remember; `usize::MAX` makes them, and the one-second averages of the
    /// telemetry, plain means over the run.
    pub stack_frames: usize,
    /// Give the reconstructor a calibration matrix without the waffle ghost (what it should have had).
    pub filter_waffle: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            seed: 1,
            screen_n: SCREEN_N,
            noise: true,
            science: true,
            stack_frames: STACK_FRAMES,
            filter_waffle: false,
        }
    }
}

/// Things the operator turns. Changes take effect on the next step.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Knobs {
    pub gain: f64,
    pub leak: f64,
    /// Seeing at 500 nm along the line of sight [arcsec]; r0 = 0.98 lambda / seeing.
    pub seeing: f64,
    /// Effective wind speed [m/s].
    pub wind: f64,
    /// Mean count of a fully lit pixel of the 26x26 frame.
    pub laser_return: f64,
    /// Extra frames between a measurement and its use (0, 1 or 2). The integrator itself always costs one.
    pub latency: usize,
    pub loop_closed: bool,
    /// Add the preprint's two error terms that the simulator does not compute to the science path.
    pub lumped: bool,
}

impl Default for Knobs {
    fn default() -> Self {
        Knobs {
            gain: GAIN0,
            leak: LEAK0,
            seeing: SEEING0_ARCSEC,
            wind: WIND0_MS,
            laser_return: LASER_RETURN0,
            latency: 1,
            loop_closed: false,
            lumped: true,
        }
    }
}

/// What the loop reports. One of these per science frame is the headless runner's JSON line.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Telemetry {
    pub t: f64,
    pub step: u64,
    pub stopped: bool,
    /// Residual wavefront after the mirror, tip-tilt removed, without the lumped terms [nm rms], averaged over about 1 s.
    pub res_nm: f64,
    /// Strehl of the instantaneous science wavefront with tip-tilt removed (coherent energy), at the science band.
    pub strehl_inst: f64,
    /// Strehl of the last short exposure, of the plain sum and of the registered stack, by the Robo-AO
    /// pipeline's definition: peak over the flux in a 3 arcsec box, relative to the diffraction-limited value.
    pub strehl_frame: f64,
    pub strehl_sum: f64,
    pub strehl_reg: f64,
    /// FWHM of the plain sum and of the registered stack [arcsec].
    pub fwhm_sum: f64,
    pub fwhm_reg: f64,
    pub frames: u64,
    /// Mirror positions [counts], and how many actuators have touched the dashboard's danger bands
    /// (the stroke limits) during the current short exposure.
    pub dm_min: f64,
    pub dm_median: f64,
    pub dm_max: f64,
    pub saturated: usize,
    /// Amplitude of the checkerboard in the mirror commands [counts].
    pub waffle: f64,
    /// Mean count of a fully lit pixel in the last wavefront-sensor frame.
    pub intensity: f64,
    /// r0 at 500 nm [m].
    pub r0: f64,
    /// Error budget [nm rms]: computed terms, then the two lumped ones (zero when switched off).
    pub fit_nm: f64,
    pub band_nm: f64,
    pub noise_nm: f64,
    pub waffle_nm: f64,
    pub fa_nm: f64,
    pub other_nm: f64,
    /// One-axis image motion left inside a short exposure, which shift-and-add cannot remove [mas rms].
    pub tilt_mas: f64,
}

impl Telemetry {
    /// Total high-order error [nm rms]: the measured loop residual and the two lumped terms, in quadrature.
    pub fn total_nm(&self) -> f64 {
        self.res_nm.hypot(self.fa_nm).hypot(self.other_nm)
    }
}

struct Subap {
    a: usize,
    b: usize,
    frac: f64,
    /// (index on the phase grid, weight); the weights sum to one.
    px: Vec<(usize, f64)>,
}

pub struct Sim {
    pub cfg: Config,
    pub knobs: Knobs,
    pub tel: Telemetry,
    band: Band,
    rng: Rng,
    // pupil
    w: Vec<f64>,
    lit: Vec<usize>,
    sum_w: f64,
    sum_wx2: f64,
    // atmosphere: four unit screens (two layers, the focal-anisoplanatism stand-in, a spare) and where each layer is
    screens: Vec<Vec<f32>>,
    pos: [(f64, f64); 3],
    static_map: Vec<f64>,
    fa_unit_rms: f64,
    // mirror
    gx: Vec<f64>,
    live: Vec<usize>,
    sign: Vec<f64>,
    cmd: [f64; N_ACT * N_ACT],
    touched: [bool; NLIVE],
    // sensor and reconstructor
    subaps: Vec<Subap>,
    recon: Vec<f64>,
    /// Singular values of the true interaction matrix, largest first [nm/m of slope per nm of unit-norm command].
    pub singular: Vec<f64>,
    ghost: Vec<f64>,
    queue: VecDeque<Vec<f64>>,
    wfs: Vec<f64>,
    // budget helpers
    fplus: Vec<f64>,
    kappa: Vec<f64>,
    waffle_rms_per_nm: f64,
    /// The checkerboard minus the part of it the kept modes can see and therefore cancel, and that part's share.
    waffle_net: Vec<f64>,
    waffle_seen: f64,
    ema_res: f64,
    ema_n: f64,
    ema_waffle: f64,
    waffle_now: f64,
    ema_fit: f64,
    ema_tilt: f64,
    tilt_acc: [f64; 5],
    // work buffers on the phase grid
    atm: Vec<f64>,
    surf: Vec<f64>,
    res: Vec<f64>,
    sci: Vec<f64>,
    acc_dt: f64,
    // science camera
    fft: Fft2,
    field: Vec<C64>,
    dl_ratio: f64,
    psf_now: Vec<f64>,
    psf_acc: Vec<f64>,
    psf_n: usize,
    score: (f64, u64),
    psf_live: Vec<f64>,
    psf_sum: Vec<f64>,
    psf_reg: Vec<f64>,
}

impl Sim {
    pub fn new(cfg: Config) -> Sim {
        assert!(cfg.screen_n.is_power_of_two() && cfg.screen_n >= 2 * NG);
        let c = (NG as f64 - 1.0) / 2.0;
        // pupil: fraction of each pixel inside the annulus, from 8x8 sub-samples
        let mut w = vec![0.0; NG * NG];
        for j in 0..NG {
            for i in 0..NG {
                let mut inside = 0;
                for v in 0..8 {
                    for u in 0..8 {
                        let x = (i as f64 - c + (u as f64 + 0.5) / 8.0 - 0.5) * DX;
                        let y = (j as f64 - c + (v as f64 + 0.5) / 8.0 - 0.5) * DX;
                        let r = x.hypot(y);
                        inside += (D_SECONDARY_M / 2.0..=D_PRIMARY_M / 2.0).contains(&r) as u32;
                    }
                }
                w[j * NG + i] = inside as f64 / 64.0;
            }
        }
        let lit: Vec<usize> = (0..NG * NG).filter(|&p| w[p] > 0.0).collect();
        let sum_w: f64 = w.iter().sum();
        let sum_wx2: f64 = (0..NG * NG).map(|p| w[p] * (((p % NG) as f64 - c) * DX).powi(2)).sum();

        // subapertures in use, each with its normalised pixel weights
        let mut subaps = Vec::new();
        for b in 0..N_SUB {
            for a in 0..N_SUB {
                let px: Vec<(usize, f64)> = (0..PX_PER_SUB * PX_PER_SUB)
                    .map(|k| (MARGIN + b * PX_PER_SUB + k / PX_PER_SUB) * NG + MARGIN + a * PX_PER_SUB + k % PX_PER_SUB)
                    .map(|p| (p, w[p]))
                    .collect();
                let total: f64 = px.iter().map(|x| x.1).sum();
                let frac = total / (PX_PER_SUB * PX_PER_SUB) as f64;
                if frac >= LIT_FRACTION {
                    let px = px.into_iter().filter(|x| x.1 > 0.0).map(|(p, wp)| (p, wp / total)).collect();
                    subaps.push(Subap { a, b, frac, px });
                }
            }
        }

        // mirror: separable Gaussian influence functions, normalised so a uniform command moves the surface by itself
        let lattice: f64 = (-6..=6).map(|k| DM_COUPLING.powi(k * k)).sum();
        let mut gx = vec![0.0; N_ACT * NG];
        for m in 0..N_ACT {
            for i in 0..NG {
                let u = ((i as f64 - c) * DX - (m as f64 - 5.5) * PITCH) / PITCH;
                gx[m * NG + i] = (DM_COUPLING.ln() * u * u).exp() / lattice;
            }
        }
        let live: Vec<usize> = (0..N_ACT * N_ACT).filter(|&k| !dm_masked(k / N_ACT, k % N_ACT)).collect();
        let sign: Vec<f64> =
            live.iter().map(|&k| if (k / N_ACT + k % N_ACT).is_multiple_of(2) { 1.0 } else { -1.0 }).collect();

        let mut rng = Rng::new(cfg.seed);
        let mut screens = make_screens(cfg.screen_n, &mut rng);
        screens.extend(make_screens(cfg.screen_n, &mut rng));
        let noise_rng = Rng::new(cfg.seed ^ NOISE_SALT);

        let band = Band::I;
        let mut sim = Sim {
            knobs: Knobs::default(),
            tel: Telemetry::default(),
            band,
            rng: noise_rng,
            w,
            lit,
            sum_w,
            sum_wx2,
            screens,
            pos: [(0.0, 0.0); 3],
            static_map: vec![0.0; NG * NG],
            fa_unit_rms: 1.0,
            gx,
            live,
            sign,
            cmd: [0.0; N_ACT * N_ACT],
            touched: [false; NLIVE],
            subaps,
            recon: Vec::new(),
            singular: Vec::new(),
            ghost: Vec::new(),
            queue: VecDeque::new(),
            wfs: vec![0.0; WFS_FRAME * WFS_FRAME],
            fplus: Vec::new(),
            kappa: Vec::new(),
            waffle_rms_per_nm: 0.0,
            waffle_net: Vec::new(),
            waffle_seen: 0.0,
            ema_res: 0.0,
            ema_n: 0.0,
            ema_waffle: 0.0,
            waffle_now: 0.0,
            ema_fit: 0.0,
            ema_tilt: 0.0,
            tilt_acc: [0.0; 5],
            atm: vec![0.0; NG * NG],
            surf: vec![0.0; NG * NG],
            res: vec![0.0; NG * NG],
            sci: vec![0.0; NG * NG],
            acc_dt: 0.0,
            fft: Fft2::new(band.n_fft()),
            field: Vec::new(),
            dl_ratio: 1.0,
            psf_now: Vec::new(),
            psf_acc: Vec::new(),
            psf_n: 0,
            score: (0.0, 0),
            psf_live: Vec::new(),
            psf_sum: Vec::new(),
            psf_reg: Vec::new(),
            cfg,
        };
        sim.build_reconstructor();
        sim.build_budget_helpers();
        sim.build_lumped();
        sim.set_band(band);
        sim.reset();
        sim
    }

    /// Back to t = 0 with a flat mirror, the same atmosphere and the same noise sequence. Knobs are kept.
    pub fn reset(&mut self) {
        self.rng = Rng::new(self.cfg.seed ^ NOISE_SALT);
        self.pos = [(0.0, 0.0), (0.0, 0.0), (self.cfg.screen_n as f64 / 2.0, self.cfg.screen_n as f64 / 3.0)];
        self.cmd = [0.0; N_ACT * N_ACT];
        self.touched = [false; NLIVE];
        self.queue.clear();
        self.acc_dt = 0.0;
        (self.ema_res, self.ema_fit, self.ema_tilt, self.ema_waffle, self.ema_n) = (0.0, 0.0, 0.0, 0.0, 0.0);
        self.tel = Telemetry::default();
        self.score = (0.0, 0);
        self.reset_stacks();
        self.update_mirror_telemetry();
    }

    pub fn reset_stacks(&mut self) {
        let n2 = self.band.n_fft().pow(2);
        for buf in [&mut self.psf_now, &mut self.psf_acc, &mut self.psf_live, &mut self.psf_sum, &mut self.psf_reg] {
            buf.clear();
            buf.resize(n2, 0.0);
        }
        self.psf_n = 0;
        self.tilt_acc = [0.0; 5];
        self.tel.frames = 0;
    }

    /// Give the reconstructor back the truncated pseudo-inverse it should have had (true), or the waffle row (false).
    pub fn set_waffle_filter(&mut self, on: bool) {
        if on != self.cfg.filter_waffle {
            self.cfg.filter_waffle = on;
            self.build_reconstructor();
            self.build_budget_helpers();
        }
    }

    pub fn band(&self) -> Band {
        self.band
    }

    pub fn set_band(&mut self, band: Band) {
        self.band = band;
        let n = band.n_fft();
        self.fft = Fft2::new(n);
        self.field = vec![C64::default(); n * n];
        self.reset_stacks();
        let t = &mut self.tel;
        (t.strehl_frame, t.strehl_sum, t.strehl_reg, t.fwhm_sum, t.fwhm_reg) = (0.0, 0.0, 0.0, 0.0, 0.0);
        // the diffraction-limited reference for the pipeline's Strehl: peak over the flux in the 3 arcsec box
        self.sci.fill(0.0);
        let mut dl = vec![0.0; n * n];
        self.psf_into(&mut dl, 1.0);
        self.dl_ratio = peak_over_box(&dl, n, self.psf_scale_arcsec()).0;
    }

    /// Flatten the mirror, open the loop, and stay that way until `close_loop`.
    pub fn stop(&mut self) {
        self.knobs.loop_closed = false;
        self.tel.stopped = true;
        self.cmd = [0.0; N_ACT * N_ACT];
        self.queue.clear();
        self.update_mirror_telemetry();
    }

    pub fn close_loop(&mut self) {
        self.knobs.loop_closed = true;
        self.tel.stopped = false;
    }

    /// Advance by `dt` seconds of simulated time in whole loop steps; the remainder carries over.
    /// Returns the number of steps taken. The same sequence of calls always gives the same state.
    pub fn step(&mut self, dt: f64) -> usize {
        self.acc_dt += dt;
        let n = (self.acc_dt / DT + 1e-9).floor() as usize;
        self.acc_dt -= n as f64 * DT;
        (0..n).for_each(|_| self.tick());
        n
    }

    /// One loop step, 1/1200 s.
    pub fn tick(&mut self) {
        let k = self.knobs;
        if self.tel.step.is_multiple_of(SCI_FRAME_STEPS as u64) {
            self.touched = [false; NLIVE]; // a new short exposure
        }
        let r0 = 0.98 * LAMBDA_SEEING_NM * 1e-9 / (k.seeing * ARCSEC);
        // nm of path per unit of a unit screen (which holds radians at 500 nm for r0 = 1 m)
        let nm_per_unit = r0.powf(-5.0 / 6.0) * LAMBDA_SEEING_NM / TAU;

        // 1. atmosphere at this instant
        self.atm.fill(0.0);
        for (l, &(frac, speed, dir)) in LAYERS.iter().enumerate() {
            let v = k.wind * speed * DT / DX;
            self.pos[l].0 += v * dir.to_radians().cos();
            self.pos[l].1 += v * dir.to_radians().sin();
            sample_screen(&mut self.atm, &self.screens[l], self.cfg.screen_n, self.pos[l], frac.sqrt() * nm_per_unit);
        }
        let v = k.wind * LAYERS[1].1 * DT / DX;
        self.pos[2].0 += v * 250f64.to_radians().cos();
        self.pos[2].1 += v * 250f64.to_radians().sin();

        // 2. residual = atmosphere - mirror; the sensor looks at it
        let mut surf = std::mem::take(&mut self.surf);
        self.surface(&self.cmd, &mut surf);
        for (res, (atm, surf)) in self.res.iter_mut().zip(self.atm.iter().zip(&surf)) {
            *res = atm - surf;
        }
        self.surf = surf;
        let slopes = self.measure();

        // 3. integrator, with the measurement from `latency` frames ago
        self.queue.push_back(slopes);
        let ns = 2 * self.subaps.len();
        while self.queue.len() > k.latency + 1 {
            self.queue.pop_front();
        }
        let delayed = if self.queue.len() == k.latency + 1 { self.queue.pop_front() } else { None };
        if self.tel.stopped {
            self.cmd = [0.0; N_ACT * N_ACT];
        } else {
            let (lo, hi) = (-DM_BIAS_COUNTS / COUNTS_PER_NM, (DM_MAX_COUNTS - DM_BIAS_COUNTS) / COUNTS_PER_NM);
            for (n, &g) in self.live.iter().enumerate() {
                let mut c = (1.0 - k.leak) * self.cmd[g];
                if let (true, Some(s)) = (k.loop_closed, &delayed) {
                    let row = &self.recon[n * ns..(n + 1) * ns];
                    c += k.gain * row.iter().zip(s).map(|(r, s)| r * s).sum::<f64>();
                }
                self.cmd[g] = c.clamp(lo, hi);
            }
        }

        // 4. telemetry, and the science camera every few steps
        self.tel.step += 1;
        self.tel.t = self.tel.step as f64 * DT;
        self.tel.r0 = r0;
        if self.tel.step.is_multiple_of(PSF_EVERY as u64) {
            self.sample_science();
        }
        if self.tel.step.is_multiple_of(SCI_FRAME_STEPS as u64) {
            self.end_frame();
        }
        self.update_mirror_telemetry();
    }

    // ---- mirror ------------------------------------------------------------------------------

    /// Optical path the mirror adds for a command grid [nm], on the phase grid.
    fn surface(&self, cmd: &[f64; N_ACT * N_ACT], out: &mut [f64]) {
        let mut t = [[0.0; NG]; N_ACT];
        for n in 0..N_ACT {
            for m in 0..N_ACT {
                let c = cmd[n * N_ACT + m];
                if c != 0.0 {
                    let g = &self.gx[m * NG..(m + 1) * NG];
                    t[n].iter_mut().zip(g).for_each(|(t, g)| *t += c * g);
                }
            }
        }
        for j in 0..NG {
            let row = &mut out[j * NG..(j + 1) * NG];
            row.fill(0.0);
            for n in 0..N_ACT {
                let g = self.gx[n * NG + j];
                row.iter_mut().zip(&t[n]).for_each(|(r, t)| *r += g * t);
            }
        }
    }

    fn update_mirror_telemetry(&mut self) {
        let mut counts: Vec<f64> = self.live.iter().map(|&g| DM_BIAS_COUNTS + self.cmd[g] * COUNTS_PER_NM).collect();
        let waffle_nm = self.live.iter().zip(&self.sign).map(|(&g, s)| s * self.cmd[g]).sum::<f64>() / NLIVE as f64;
        self.tel.waffle = waffle_nm * COUNTS_PER_NM;
        self.waffle_now = waffle_nm.abs() * self.waffle_rms_per_nm;
        for (touched, &c) in self.touched.iter_mut().zip(&counts) {
            *touched |= c <= DM_WARN.0 || c >= DM_WARN.1;
        }
        self.tel.saturated = self.touched.iter().filter(|&&t| t).count();
        counts.sort_by(f64::total_cmp);
        (self.tel.dm_min, self.tel.dm_max) = (counts[0], counts[NLIVE - 1]);
        self.tel.dm_median = 0.5 * (counts[NLIVE / 2 - 1] + counts[NLIVE / 2]);
    }

    /// Mirror positions on the 12x12 grid [counts]; `None` for the 24 corner cells.
    pub fn dm_counts(&self) -> Vec<Option<f64>> {
        (0..N_ACT * N_ACT)
            .map(|k| (!dm_masked(k / N_ACT, k % N_ACT)).then(|| DM_BIAS_COUNTS + self.cmd[k] * COUNTS_PER_NM))
            .collect()
    }

    // ---- sensor ------------------------------------------------------------------------------

    /// Mean gradient of a phase map over each lit subaperture [nm/m]: x slopes, then y slopes.
    fn gradients(&self, phase: &[f64]) -> Vec<f64> {
        let n = self.subaps.len();
        let mut s = vec![0.0; 2 * n];
        for (k, sub) in self.subaps.iter().enumerate() {
            for &(p, wp) in &sub.px {
                s[k] += wp * (phase[p + 1] - phase[p - 1]);
                s[n + k] += wp * (phase[p + NG] - phase[p - NG]);
            }
        }
        s.iter_mut().for_each(|x| *x /= 2.0 * DX);
        remove_mean(&mut s);
        s
    }

    /// Slopes of the residual as the quad cells report them, and the 26x26 frame they came from.
    fn measure(&mut self) -> Vec<f64> {
        let n = self.subaps.len();
        let mut s = self.gradients(&self.res);
        let sigma = SPOT_FWHM_ARCSEC * ARCSEC / (8.0 * 2f64.ln()).sqrt();
        let quad_gain = sigma * (PI / 2.0).sqrt();
        self.wfs.fill(0.0);
        let mut lit_sum = 0.0;
        for k in 0..n {
            let sub = &self.subaps[k];
            let electrons = 4.0 * self.knobs.laser_return * sub.frac * E_PER_COUNT;
            let fx = 0.5 * (1.0 + erf(s[k] * 1e-9 / (2f64.sqrt() * sigma)));
            let fy = 0.5 * (1.0 + erf(s[n + k] * 1e-9 / (2f64.sqrt() * sigma)));
            // left-bottom, right-bottom, left-top, right-top
            let mut q = [(1.0 - fx) * (1.0 - fy), fx * (1.0 - fy), (1.0 - fx) * fy, fx * fy].map(|f| f * electrons);
            if self.cfg.noise {
                q = q.map(|e| self.rng.poisson(e) + READ_NOISE_E * self.rng.gauss());
            }
            // Differences over the subaperture's mean flux, not over this frame's sum: with a few tens of
            // photoelectrons (a faint return) the per-frame ratio has heavy tails that kick the edge actuators
            // into the stops.
            let total: f64 = q.iter().sum();
            let qx = ((q[1] + q[3] - q[0] - q[2]) / electrons).clamp(-1.0, 1.0);
            let qy = ((q[2] + q[3] - q[0] - q[1]) / electrons).clamp(-1.0, 1.0);
            (s[k], s[n + k]) = (quad_gain * qx * 1e9, quad_gain * qy * 1e9);
            for (i, e) in q.iter().enumerate() {
                let (col, row) = (2 + 2 * sub.a + i % 2, 2 + 2 * sub.b + i / 2);
                self.wfs[row * WFS_FRAME + col] = (e / E_PER_COUNT).max(0.0);
            }
            lit_sum += total / E_PER_COUNT / (4.0 * sub.frac);
        }
        self.tel.intensity = lit_sum / n as f64;
        for (col, row) in [(1, 0), (24, 0), (1, 25), (24, 25)] {
            self.wfs[row * WFS_FRAME + col] = WFS_FIDUCIAL;
        }
        remove_mean(&mut s);
        s
    }

    /// The last 26x26 wavefront-sensor frame [counts], row 0 at the bottom.
    pub fn wfs_frame(&self) -> &[f64] {
        &self.wfs
    }

    pub fn n_subaps(&self) -> usize {
        self.subaps.len()
    }

    // ---- reconstructor -----------------------------------------------------------------------

    fn build_reconstructor(&mut self) {
        let ns = 2 * self.subaps.len();
        // true interaction matrix: slopes per nm of command, one column per live actuator
        let mut a = vec![0.0; ns * NLIVE];
        let mut surf = vec![0.0; NG * NG];
        for (n, &g) in self.live.iter().enumerate() {
            let mut poke = [0.0; N_ACT * N_ACT];
            poke[g] = 1.0;
            self.surface(&poke, &mut surf);
            for (j, s) in self.gradients(&surf).into_iter().enumerate() {
                a[j * NLIVE + n] = s;
            }
        }
        let mut gram = vec![0.0; NLIVE * NLIVE];
        for row in a.chunks(NLIVE) {
            for p in 0..NLIVE {
                for q in 0..NLIVE {
                    gram[p * NLIVE + q] += row[p] * row[q];
                }
            }
        }
        let (eig, vecs) = sym_eigen(&gram, NLIVE);
        self.singular = eig.iter().map(|e| e.max(0.0).sqrt()).collect();
        let (s_max, s_med) = (self.singular[0], self.singular[NLIVE / 2]);

        // A truncated pseudo-inverse: modes the sensor sees at less than TRUNCATE_REL of the best one are dropped
        // (18 of them: actuators under the obstruction and off the edge, piston, tip-tilt, and nearly all of the
        // checkerboard, which Fried geometry hides from the sensor). Left alone it barely commands waffle.
        let mut r = vec![0.0; NLIVE * ns];
        self.waffle_net = self.sign.clone();
        self.waffle_seen = 0.0;
        for mode in (0..NLIVE).filter(|&m| self.singular[m] > TRUNCATE_REL * s_max) {
            let v: Vec<f64> = (0..NLIVE).map(|q| vecs[q * NLIVE + mode]).collect();
            let on_waffle: f64 = v.iter().zip(&self.sign).map(|(v, s)| v * s).sum();
            self.waffle_net.iter_mut().zip(&v).for_each(|(w, v)| *w -= on_waffle * v);
            self.waffle_seen += on_waffle * on_waffle / NLIVE as f64;
            for (j, row) in a.chunks(NLIVE).enumerate() {
                let u_over_s = row.iter().zip(&v).map(|(a, v)| a * v).sum::<f64>() / eig[mode];
                (0..NLIVE).for_each(|p| r[p * ns + j] += v[p] * u_over_s);
            }
        }
        // ENGINEERED: one extra row. The reconstructor is told that the checkerboard shows up as one particular
        // slope pattern, the "ghost": of all the patterns the mirror cannot make, the one that turbulence excites
        // least (found here from 3000 sample screens). The atmosphere and the mirror therefore barely touch this
        // row; sensor noise does, and nothing but the leak takes the result off the mirror (docs/DETAILS.md).
        self.ghost.clear();
        if !self.cfg.filter_waffle {
            // unit slope patterns the mirror can make, one per mode it has any authority over
            let reach: Vec<Vec<f64>> = (0..NLIVE)
                .filter(|&m| self.singular[m] > 1e-9 * s_max)
                .map(|m| {
                    a.chunks(NLIVE)
                        .map(|row| (0..NLIVE).map(|q| row[q] * vecs[q * NLIVE + m]).sum::<f64>() / self.singular[m])
                        .collect()
                })
                .collect();
            let mut cov = vec![0.0; ns * ns];
            let mut patch = vec![0.0; NG * NG];
            let n = self.cfg.screen_n;
            for k in 0..3000 {
                patch.fill(0.0);
                let at = ((k % 50 * n / 50) as f64 + 0.37 * k as f64, (k / 50 % 30 * n / 30) as f64 + 0.61 * k as f64);
                sample_screen(&mut patch, &self.screens[k % 2], n, at, 1.0);
                let mut s = self.gradients(&patch);
                for u in &reach {
                    let dot: f64 = u.iter().zip(&s).map(|(u, s)| u * s).sum();
                    s.iter_mut().zip(u).for_each(|(s, u)| *s -= dot * u);
                }
                for p in 0..ns {
                    for q in 0..ns {
                        cov[p * ns + q] += s[p] * s[q];
                    }
                }
            }
            // push the directions that are not candidates (reachable ones and the two means) to the top of the spectrum
            let big = 10.0 * (0..ns).map(|p| cov[p * ns + p]).sum::<f64>();
            let mut excluded = reach;
            for half in 0..2 {
                excluded
                    .push((0..ns).map(|j| if j / (ns / 2) == half { (2.0 / ns as f64).sqrt() } else { 0.0 }).collect());
            }
            for u in &excluded {
                for p in 0..ns {
                    for q in 0..ns {
                        cov[p * ns + q] += big * u[p] * u[q];
                    }
                }
            }
            let (_, cvecs) = sym_eigen(&cov, ns);
            let ghost: Vec<f64> = (0..ns).map(|j| cvecs[j * ns + ns - 1]).collect();
            self.ghost = ghost.clone();
            for (p, sign) in self.sign.iter().enumerate() {
                let w = sign / (NLIVE as f64).sqrt();
                (0..ns).for_each(|j| r[p * ns + j] += w * ghost[j] / (GHOST_REL * s_med));
            }
        }
        // The laser cannot see tip-tilt and nothing sees piston: keep all three off the mirror.
        let mut planes: Vec<Vec<f64>> = Vec::new();
        for f in [|_: usize| 1.0, |g: usize| (g % N_ACT) as f64 - 5.5, |g: usize| (g / N_ACT) as f64 - 5.5] {
            let mut v: Vec<f64> = self.live.iter().map(|&g| f(g)).collect();
            for u in &planes {
                let dot: f64 = u.iter().zip(&v).map(|(a, b)| a * b).sum();
                v.iter_mut().zip(u).for_each(|(v, u)| *v -= dot * u);
            }
            let norm = v.iter().map(|x| x * x).sum::<f64>().sqrt();
            planes.push(v.iter().map(|x| x / norm).collect());
        }
        for j in 0..ns {
            for u in &planes {
                let dot: f64 = (0..NLIVE).map(|p| u[p] * r[p * ns + j]).sum();
                (0..NLIVE).for_each(|p| r[p * ns + j] -= dot * u[p]);
            }
        }
        self.recon = r;
    }

    // ---- error budget ------------------------------------------------------------------------

    /// Remove piston and tip-tilt (pupil-weighted least squares); returns the tilts [nm/m].
    fn detilt(&self, phase: &mut [f64]) -> (f64, f64) {
        let c = (NG as f64 - 1.0) / 2.0;
        let (mut p0, mut px, mut py) = (0.0, 0.0, 0.0);
        for &p in &self.lit {
            let v = self.w[p] * phase[p];
            p0 += v;
            px += v * ((p % NG) as f64 - c) * DX;
            py += v * ((p / NG) as f64 - c) * DX;
        }
        let (p0, tx, ty) = (p0 / self.sum_w, px / self.sum_wx2, py / self.sum_wx2);
        for &p in &self.lit {
            phase[p] -= p0 + tx * ((p % NG) as f64 - c) * DX + ty * ((p / NG) as f64 - c) * DX;
        }
        (tx, ty)
    }

    fn rms(&self, phase: &[f64]) -> f64 {
        (self.lit.iter().map(|&p| self.w[p] * phase[p] * phase[p]).sum::<f64>() / self.sum_w).sqrt()
    }

    fn build_budget_helpers(&mut self) {
        let (npx, ns) = (self.lit.len(), 2 * self.subaps.len());
        // F: influence functions on the lit pixels. F+ = (F^T W F)^-1 F^T W projects a phase onto the mirror.
        let mut f = vec![0.0; NLIVE * npx];
        let mut surf = vec![0.0; NG * NG];
        for (n, &g) in self.live.iter().enumerate() {
            let mut poke = [0.0; N_ACT * N_ACT];
            poke[g] = 1.0;
            self.surface(&poke, &mut surf);
            for (q, &p) in self.lit.iter().enumerate() {
                f[n * npx + q] = surf[p];
            }
        }
        let mut m = vec![0.0; NLIVE * NLIVE];
        for a in 0..NLIVE {
            for b in a..NLIVE {
                let dot: f64 = (0..npx).map(|q| self.w[self.lit[q]] * f[a * npx + q] * f[b * npx + q]).sum();
                (m[a * NLIVE + b], m[b * NLIVE + a]) = (dot, dot);
            }
        }
        let ridge = 1e-9 * (0..NLIVE).map(|a| m[a * NLIVE + a]).sum::<f64>() / NLIVE as f64;
        (0..NLIVE).for_each(|a| m[a * NLIVE + a] += ridge);
        let mut fplus = f;
        for n in 0..NLIVE {
            for q in 0..npx {
                fplus[n * npx + q] *= self.w[self.lit[q]];
            }
        }
        cholesky_solve(&mut m, NLIVE, &mut fplus, npx);
        self.fplus = fplus;

        // kappa[j]: wavefront variance (tip-tilt removed) per unit variance of slope j, through the
        // reconstructor, leaving out the waffle row, which has no feedback and is budgeted from the mirror state
        let mut kappa = vec![0.0; ns];
        for (j, kj) in kappa.iter_mut().enumerate() {
            let col: Vec<f64> = (0..NLIVE).map(|n| self.recon[n * ns + j]).collect();
            let wdot: f64 = col.iter().zip(&self.sign).map(|(c, s)| c * s).sum::<f64>() / NLIVE as f64;
            let mut cmd = [0.0; N_ACT * N_ACT];
            for (n, &g) in self.live.iter().enumerate() {
                cmd[g] = col[n] - wdot * self.sign[n];
            }
            self.surface(&cmd, &mut surf);
            self.detilt(&mut surf);
            *kj = self.rms(&surf).powi(2);
        }
        self.kappa = kappa;
        // what a unit of checkerboard is worth on the wavefront once the loop has cancelled the part it can see
        let mut cmd = [0.0; N_ACT * N_ACT];
        self.live.iter().zip(&self.waffle_net).for_each(|(&g, w)| cmd[g] = *w);
        self.surface(&cmd, &mut surf);
        self.detilt(&mut surf);
        self.waffle_rms_per_nm = self.rms(&surf) / (1.0 - self.waffle_seen).max(0.1);
    }

    /// Expected wavefront error from sensor noise [nm rms] for the current knobs: slope noise variance,
    /// through the reconstructor, times the closed-loop gain of a leaky integrator on white noise.
    pub fn noise_nm(&self) -> f64 {
        if !self.cfg.noise || !self.knobs.loop_closed {
            return 0.0;
        }
        let sigma = SPOT_FWHM_ARCSEC * ARCSEC / (8.0 * 2f64.ln()).sqrt();
        let quad_gain = sigma * (PI / 2.0).sqrt() * 1e9;
        let n = self.subaps.len();
        let var: f64 = (0..2 * n)
            .map(|j| {
                let e = 4.0 * self.knobs.laser_return * self.subaps[j % n].frac * E_PER_COUNT;
                self.kappa[j] * quad_gain.powi(2) * (e + 4.0 * READ_NOISE_E.powi(2)) / (e * e).max(1e-12)
            })
            .sum();
        // above the stability limit the formula has no value: report nothing and let the ringing show in the remainder
        let gain = integrator_noise_gain(self.knobs.gain, self.knobs.leak, self.knobs.latency);
        if gain.is_finite() { (var * gain).sqrt() } else { 0.0 }
    }

    // ---- lumped terms ------------------------------------------------------------------------

    fn build_lumped(&mut self) {
        // "other high order" errors: one fixed map, tip-tilt removed, scaled to the preprint's rms
        let n = self.cfg.screen_n;
        let mut map = vec![0.0; NG * NG];
        sample_screen(&mut map, &self.screens[3], n, (0.0, 0.0), 1.0);
        self.detilt(&mut map);
        let rms = self.rms(&map);
        self.static_map = map.iter().map(|v| v * PAPER_OTHER_HIGH_ORDER_NM / rms).collect();
        // focal anisoplanatism stand-in: its tip-tilt-removed rms over the pupil for a unit screen, from 64 patches
        let mut var = 0.0;
        for k in 0..64 {
            map.fill(0.0);
            let at = ((k % 8 * n / 8) as f64, (k / 8 * n / 8) as f64);
            sample_screen(&mut map, &self.screens[2], n, at, 1.0);
            self.detilt(&mut map);
            var += self.rms(&map).powi(2) / 64.0;
        }
        self.fa_unit_rms = var.sqrt();
    }

    /// Focal anisoplanatism at the current seeing [nm rms]: the preprint's value, scaled as turbulence scales.
    /// It is the error of a measurement made on the beacon, so an open loop, which uses none, has none.
    fn fa_nm(&self) -> f64 {
        if !self.knobs.loop_closed {
            return 0.0;
        }
        PAPER_FOCAL_ANISOPLANATISM_NM * (self.knobs.seeing / SEEING0_ARCSEC).powf(5.0 / 6.0)
    }

    // ---- science camera ----------------------------------------------------------------------

    /// Pixel scale of the PSF grid [arcsec].
    pub fn psf_scale_arcsec(&self) -> f64 {
        self.band.lambda_nm() * 1e-9 / (self.band.n_fft() as f64 * DX) / ARCSEC
    }

    /// |FFT|^2 of the pupil field for the science-path phase in `self.sci` [nm], normalised to unit sum and
    /// centred on (n/2, n/2), added to `out` with weight `weight`.
    fn psf_into(&mut self, out: &mut [f64], weight: f64) {
        let n = self.band.n_fft();
        let k = TAU / self.band.lambda_nm();
        self.field.fill(C64::default());
        let mut sum_w2 = 0.0;
        for &p in &self.lit {
            self.field[(p / NG) * n + p % NG] = C64::from_polar(self.w[p], k * self.sci[p]);
            sum_w2 += self.w[p] * self.w[p];
        }
        self.fft.run(&mut self.field, false, NG);
        let scale = weight / (sum_w2 * (n * n) as f64);
        let h = n / 2;
        for v in 0..n {
            let row = (v + h) % n * n;
            for u in 0..n {
                out[row + (u + h) % n] += scale * self.field[v * n + u].norm_sqr();
            }
        }
    }

    fn sample_science(&mut self) {
        // loop residual, tip-tilt removed: the high-order error the budget is about
        let mut hi = self.res.clone();
        let (tx, ty) = self.detilt(&mut hi);
        // averages over about one second, plain means until a second has passed (and over the whole run
        // when the stacks are plain means too: headless calibration)
        let memory = if self.cfg.stack_frames == usize::MAX { f64::INFINITY } else { LOOP_HZ / PSF_EVERY as f64 };
        self.ema_n = (self.ema_n + 1.0).min(memory);
        let a = 1.0 / self.ema_n;
        self.ema_res += a * (self.rms(&hi).powi(2) - self.ema_res);
        self.tel.res_nm = self.ema_res.sqrt();
        for (acc, v) in self.tilt_acc.iter_mut().zip([1.0, tx, ty, tx * tx, ty * ty]) {
            *acc += v;
        }

        // fitting error: what is left of the atmosphere after the best the mirror could do
        if self.tel.step.is_multiple_of((4 * PSF_EVERY) as u64) {
            self.ema_fit += (4.0 * a).min(1.0) * (self.fit_residual(&self.atm).0.powi(2) - self.ema_fit);
        }
        self.tel.fit_nm = self.ema_fit.sqrt();
        // what is left after fitting and noise is the checkerboard on the mirror, then everything else the
        // loop gets wrong: servo lag, aliasing, and the part of the best fit its truncated modes cannot reach
        // and the checkerboard's share, averaged over the same second as the residual it is part of
        self.ema_waffle += a * (self.waffle_now.powi(2) - self.ema_waffle);
        self.tel.waffle_nm = self.ema_waffle.sqrt();
        // the noise formula is a small-signal one: near the gain limit and at faint returns the quad cells
        // clip and it asks for more than the residual holds, so it is capped at what is left
        let noise = self.noise_nm().min((self.ema_res - self.ema_fit - self.ema_waffle).max(0.0).sqrt());
        self.tel.noise_nm = noise;
        self.tel.band_nm = (self.ema_res - self.ema_fit - noise * noise - self.ema_waffle).max(0.0).sqrt();
        (self.tel.fa_nm, self.tel.other_nm) =
            if self.knobs.lumped { (self.fa_nm(), PAPER_OTHER_HIGH_ORDER_NM) } else { (0.0, 0.0) };

        // science path: the residual with its tilt, plus the lumped terms the sensor never sees
        self.sci.copy_from_slice(&self.res);
        if self.knobs.lumped {
            let mut fa = vec![0.0; NG * NG];
            sample_screen(&mut fa, &self.screens[2], self.cfg.screen_n, self.pos[2], 1.0);
            self.detilt(&mut fa);
            let scale = self.fa_nm() / self.fa_unit_rms;
            for &p in &self.lit {
                self.sci[p] += scale * fa[p] + self.static_map[p];
            }
        }
        let mut flat = self.sci.clone();
        self.detilt(&mut flat);
        let k = TAU / self.band.lambda_nm();
        let (re, im) = self.lit.iter().fold((0.0, 0.0), |(re, im), &p| {
            let (s, c) = (k * flat[p]).sin_cos();
            (re + self.w[p] * c, im + self.w[p] * s)
        });
        self.tel.strehl_inst = (re * re + im * im) / (self.sum_w * self.sum_w);

        self.score.0 += self.tel.strehl_inst;
        self.score.1 += 1;

        if self.cfg.science {
            let mut now = std::mem::take(&mut self.psf_now);
            now.fill(0.0);
            self.psf_into(&mut now, 1.0);
            self.psf_acc.iter_mut().zip(&now).for_each(|(acc, p)| *acc += p);
            self.psf_now = now;
            self.psf_n += 1;
        }
    }

    fn end_frame(&mut self) {
        // a band change part-way through an exposure leaves the camera a few samples of one: not a frame
        if self.cfg.science && self.psf_n < SCI_FRAME_STEPS / PSF_EVERY {
            (self.psf_n, self.tilt_acc) = (0, [0.0; 5]);
            self.psf_acc.fill(0.0);
            return;
        }
        // image motion inside the frame: what shift-and-add cannot take out
        let [n, sx, sy, sxx, syy] = self.tilt_acc;
        if n > 1.0 {
            let var = 0.5 * ((sxx / n - (sx / n).powi(2)) + (syy / n - (sy / n).powi(2)));
            let memory = if self.cfg.stack_frames == usize::MAX { u64::MAX } else { 8 };
            self.ema_tilt += (var - self.ema_tilt) / (self.tel.frames + 1).min(memory) as f64;
            self.tel.tilt_mas = self.ema_tilt.max(0.0).sqrt() * 1e-9 / ARCSEC * 1e3;
        }
        self.tilt_acc = [0.0; 5];
        self.tel.frames += 1;
        if !self.cfg.science || self.psf_n == 0 {
            return;
        }
        let n = self.band.n_fft();
        let scale = self.psf_scale_arcsec();
        let inv = 1.0 / self.psf_n as f64;
        for (live, acc) in self.psf_live.iter_mut().zip(&mut self.psf_acc) {
            *live = *acc * inv;
            *acc = 0.0;
        }
        self.psf_n = 0;
        let beta = 1.0 / (self.tel.frames as f64).min(self.cfg.stack_frames as f64);
        let (dx, dy) = locate(&self.psf_live, n, REG_SMOOTH_PX);
        let shifted = fourier_shift(&self.psf_live, &mut self.fft, &mut self.field, -dx, -dy);
        for (p, shifted) in shifted.iter().enumerate() {
            self.psf_sum[p] += beta * (self.psf_live[p] - self.psf_sum[p]);
            self.psf_reg[p] += beta * (shifted - self.psf_reg[p]);
        }
        self.tel.strehl_frame = peak_over_box(&self.psf_live, n, scale).0 / self.dl_ratio;
        self.tel.strehl_sum = peak_over_box(&self.psf_sum, n, scale).0 / self.dl_ratio;
        self.tel.strehl_reg = peak_over_box(&self.psf_reg, n, scale).0 / self.dl_ratio;
        self.tel.fwhm_sum = fwhm_px(&self.psf_sum, n) * scale;
        self.tel.fwhm_reg = fwhm_px(&self.psf_reg, n) * scale;
    }

    /// The instantaneous PSF, the last short exposure, the plain sum and the registered stack: n x n, unit total flux, centred on
    /// (n/2, n/2), `psf_scale_arcsec()` per pixel, row 0 at the bottom.
    pub fn psf(&self, which: Stack) -> (&[f64], usize) {
        let buf = match which {
            Stack::Instant => &self.psf_now,
            Stack::Live => &self.psf_live,
            Stack::Sum => &self.psf_sum,
            Stack::Registered => &self.psf_reg,
        };
        (buf, self.band.n_fft())
    }

    /// PSF of an arbitrary phase map [nm] on the pupil, for tests and the export: same layout as `psf`.
    pub fn psf_of(&mut self, opd: &[f64]) -> Vec<f64> {
        self.sci.copy_from_slice(opd);
        let mut out = vec![0.0; self.band.n_fft().pow(2)];
        self.psf_into(&mut out, 1.0);
        out
    }

    // ---- access for the oracles and the export -------------------------------------------------

    /// Pupil weights on the 96x96 phase grid.
    pub fn pupil(&self) -> &[f64] {
        &self.w
    }
    /// Atmospheric path at the last step [nm] on the phase grid, tilt included.
    pub fn atmosphere(&self) -> &[f64] {
        &self.atm
    }
    /// The unit phase screens (radians at 500 nm for r0 = 1 m), `cfg.screen_n` on a side, `DX` per pixel.
    pub fn screens(&self) -> &[Vec<f32>] {
        &self.screens
    }
    /// Noise-free geometric slopes of a phase map [nm/m], global tilt removed.
    pub fn slopes_of(&self, opd: &[f64]) -> Vec<f64> {
        self.gradients(opd)
    }
    /// (column, row, lit fraction) of the subapertures in use, in slope order.
    pub fn subap_list(&self) -> Vec<(usize, usize, f64)> {
        self.subaps.iter().map(|s| (s.a, s.b, s.frac)).collect()
    }
    /// What is left of a phase map after tip-tilt removal and the best fit of the mirror [nm rms], and the rms before the fit.
    pub fn fit_residual(&self, opd: &[f64]) -> (f64, f64) {
        let mut atm = opd.to_vec();
        self.detilt(&mut atm);
        let before = self.rms(&atm);
        let npx = self.lit.len();
        let mut cmd = [0.0; N_ACT * N_ACT];
        for (n, &g) in self.live.iter().enumerate() {
            cmd[g] = self.fplus[n * npx..(n + 1) * npx].iter().zip(&self.lit).map(|(f, &p)| f * atm[p]).sum();
        }
        let mut fit = vec![0.0; NG * NG];
        self.surface(&cmd, &mut fit);
        self.lit.iter().for_each(|&p| atm[p] -= fit[p]);
        self.detilt(&mut atm);
        (self.rms(&atm), before)
    }
    /// A phase map with piston and tip-tilt removed over the pupil, and its rms there [nm].
    pub fn detilted(&self, opd: &[f64]) -> (Vec<f64>, f64) {
        let mut m = opd.to_vec();
        self.detilt(&mut m);
        let rms = self.rms(&m);
        (m, rms)
    }
    /// The unit slope pattern the reconstructor mistakes for waffle; empty when the filter is on.
    pub fn ghost(&self) -> &[f64] {
        &self.ghost
    }
    /// Set every live actuator's command [nm of path]; for tests that seed a perturbation.
    pub fn set_commands(&mut self, f: impl Fn(usize) -> f64) {
        for (n, &g) in self.live.iter().enumerate() {
            self.cmd[g] = f(n);
        }
        self.update_mirror_telemetry();
    }
    /// Mean instantaneous Strehl since the last `score_reset`: what the scenarios score.
    pub fn score(&self) -> f64 {
        if self.score.1 == 0 { 0.0 } else { self.score.0 / self.score.1 as f64 }
    }
    pub fn score_reset(&mut self) {
        self.score = (0.0, 0);
    }
    /// Largest command magnitude [nm of path].
    pub fn max_command(&self) -> f64 {
        self.cmd.iter().fold(0.0, |m, c| m.max(c.abs()))
    }
    /// Peak over 3 arcsec box flux of the diffraction-limited PSF on this grid: the simulator's own Strehl factor.
    pub fn diffraction_ratio(&self) -> f64 {
        self.dl_ratio
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Stack {
    /// The PSF of the last sampled instant: speckles.
    Instant,
    /// The last finished short exposure.
    Live,
    Sum,
    Registered,
}

fn remove_mean(s: &mut [f64]) {
    let n = s.len() / 2;
    for half in s.chunks_mut(n) {
        let mean = half.iter().sum::<f64>() / n as f64;
        half.iter_mut().for_each(|x| *x -= mean);
    }
}

/// Two independent periodic von Karman screens from one FFT: phase in radians at 500 nm for r0 = 1 m.
/// Spectrum 0.023 r0^(-5/3) (f^2 + 1/L0^2)^(-11/6) with f in cycles per metre; piston removed.
pub fn make_screens(n: usize, rng: &mut Rng) -> Vec<Vec<f32>> {
    let df = 1.0 / (n as f64 * DX);
    let mut buf = vec![C64::default(); n * n];
    for j in 0..n {
        let fy = (if j <= n / 2 { j as f64 } else { j as f64 - n as f64 }) * df;
        for i in 0..n {
            let fx = (if i <= n / 2 { i as f64 } else { i as f64 - n as f64 }) * df;
            let amp = (0.022896 * (fx * fx + fy * fy + OUTER_SCALE_M.powi(-2)).powf(-11.0 / 6.0)).sqrt() * df;
            buf[j * n + i] = C64::new(rng.gauss(), rng.gauss()) * amp;
        }
    }
    buf[0] = C64::default();
    Fft2::new(n).run(&mut buf, true, n);
    vec![buf.iter().map(|c| c.re as f32).collect(), buf.iter().map(|c| c.im as f32).collect()]
}

/// Add `amp` times a periodic screen, shifted by `at` pixels, to a phase-grid buffer. The shift is the same
/// for every pixel, so the interpolation is two passes of a four-tap Catmull-Rom filter. (Bilinear would do
/// for the eye, but it removes 12% of the variance the mirror cannot fit, and that is a number on screen.)
fn sample_screen(out: &mut [f64], screen: &[f32], n: usize, at: (f64, f64), amp: f64) {
    let taps = |t: f64| {
        [
            ((-0.5 * t + 1.0) * t - 0.5) * t,
            (1.5 * t - 2.5) * t * t + 1.0,
            ((-1.5 * t + 2.0) * t + 0.5) * t,
            (0.5 * t - 0.5) * t * t,
        ]
    };
    let (i0, j0) = (at.0.floor(), at.1.floor());
    let (wx, wy) = (taps(at.0 - i0), taps(at.1 - j0));
    let (i0, j0, mask) = (i0 as i64, j0 as i64, n as i64 - 1);
    // rows j0 - 1 ..= j0 + NG + 1 of the screen, filtered along x
    let mut strip = vec![0.0; (NG + 3) * NG];
    let mut line = [0.0; NG + 3];
    for (r, row) in strip.chunks_mut(NG).enumerate() {
        let base = ((r as i64 + j0 - 1) & mask) as usize * n;
        for (c, v) in line.iter_mut().enumerate() {
            *v = screen[base + ((c as i64 + i0 - 1) & mask) as usize] as f64;
        }
        for (i, v) in row.iter_mut().enumerate() {
            *v = wx[0] * line[i] + wx[1] * line[i + 1] + wx[2] * line[i + 2] + wx[3] * line[i + 3];
        }
    }
    for (j, row) in out.chunks_mut(NG).enumerate() {
        for (t, w) in wy.iter().enumerate() {
            let src = &strip[(j + t) * NG..(j + t + 1) * NG];
            row.iter_mut().zip(src).for_each(|(o, v)| *o += amp * w * v);
        }
    }
}

/// Variance of the output of c[k+1] = (1 - leak) c[k] + gain (n[k-d] - c[k-d]) for unit white noise n and
/// d = 0, 1 or 2: the stationary variance of that recurrence. Infinite at and beyond the stability limit.
pub fn integrator_noise_gain(gain: f64, leak: f64, latency: usize) -> f64 {
    let (a, g) = (1.0 - leak, gain);
    let (stable, var) = match latency {
        0 => ((a - g).abs() < 1.0, g * g / (1.0 - (a - g).powi(2))),
        1 => (g < 1.0 && a.abs() < 1.0 + g, g * g * (1.0 + g) / ((1.0 - g) * ((1.0 + g).powi(2) - a * a))),
        2 => (
            g < 1.0 && (a * g).abs() < 1.0 - g * g && g - 1.0 < a && a < 1.0 + g,
            g * g * (1.0 + a * g - g * g) / ((1.0 - (a - g).powi(2)) * (1.0 - a * g - g * g)),
        ),
        _ => unreachable!("latency is 0, 1 or 2"),
    };
    if stable { var } else { f64::INFINITY }
}

/// Peak pixel over the flux in the pipeline's 3 arcsec box around it, and where the peak is.
pub fn peak_over_box(img: &[f64], n: usize, scale_arcsec: f64) -> (f64, usize, usize) {
    let (p, &peak) = img.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap();
    let (pi, pj) = ((p % n) as i64, (p / n) as i64);
    let half = ((STREHL_BOX_ARCSEC / scale_arcsec).round() / 2.0).round() as i64;
    let mut flux = 0.0;
    for j in (pj - half).max(0)..(pj + half).min(n as i64) {
        for i in (pi - half).max(0)..(pi + half).min(n as i64) {
            flux += img[j as usize * n + i as usize];
        }
    }
    (if flux > 0.0 { peak / flux } else { 0.0 }, pi as usize, pj as usize)
}

/// Full width at half maximum [px] from the azimuthal average around the peak. The peak's position and
/// height are refined with a parabola through the logarithms of its neighbours (exact for a Gaussian core),
/// so a core that falls between pixels is not read wide.
pub fn fwhm_px(img: &[f64], n: usize) -> f64 {
    let (p, &max) = img.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap();
    if max <= 0.0 {
        return 0.0;
    }
    let (pi, pj) = ((p % n) as i64, (p / n) as i64);
    let at =
        |di: i64, dj: i64| img[(pj + dj).rem_euclid(n as i64) as usize * n + (pi + di).rem_euclid(n as i64) as usize];
    // (offset of the vertex, factor by which it rises above the brightest pixel)
    let vertex = |l: f64, r: f64| {
        if l <= 0.0 || r <= 0.0 {
            return (0.0, 1.0);
        }
        let (l, r) = ((l / max).ln(), (r / max).ln());
        if l + r < 0.0 { (0.5 * (l - r) / (l + r), (-0.125 * (l - r).powi(2) / (l + r)).exp()) } else { (0.0, 1.0) }
    };
    let ((dx, gx), (dy, gy)) = (vertex(at(-1, 0), at(1, 0)), vertex(at(0, -1), at(0, 1)));
    let (cx, cy, peak) = (pi as f64 + dx, pj as f64 + dy, max * gx * gy);
    // mean value and mean radius of the pixels in rings half a pixel wide
    const BIN: f64 = 0.5;
    let mut rings = vec![(0.0, 0.0, 0.0); n];
    for j in 0..n {
        for i in 0..n {
            let r = (i as f64 - cx).hypot(j as f64 - cy);
            if let Some(ring) = rings.get_mut((r / BIN) as usize) {
                *ring = (ring.0 + img[j * n + i], ring.1 + r, ring.2 + 1.0);
            }
        }
    }
    // first crossing of half the peak, linear between rings
    let (mut prev_r, mut prev_v) = (0.0, peak);
    for (sum, radius, count) in rings {
        if count == 0.0 {
            continue;
        }
        let (r, v) = (radius / count, sum / count);
        if v < 0.5 * peak {
            return 2.0 * (prev_r + (r - prev_r) * (prev_v - 0.5 * peak) / (prev_v - v));
        }
        (prev_r, prev_v) = (r, v);
    }
    n as f64
}

/// Offset of the brightest point from the centre (n/2, n/2) [px], after Gaussian smoothing, to sub-pixel precision.
pub fn locate(img: &[f64], n: usize, sigma: f64) -> (f64, f64) {
    let half = (3.0 * sigma).ceil() as i64;
    let kernel: Vec<f64> = (-half..=half).map(|k| (-0.5 * (k as f64 / sigma).powi(2)).exp()).collect();
    let wrap = |x: i64| x.rem_euclid(n as i64) as usize;
    let mut tmp = vec![0.0; n * n];
    let mut smooth = vec![0.0; n * n];
    for j in 0..n {
        for i in 0..n {
            tmp[j * n + i] =
                (-half..=half).map(|k| kernel[(k + half) as usize] * img[j * n + wrap(i as i64 + k)]).sum();
        }
    }
    for j in 0..n {
        for i in 0..n {
            smooth[j * n + i] =
                (-half..=half).map(|k| kernel[(k + half) as usize] * tmp[wrap(j as i64 + k) * n + i]).sum();
        }
    }
    let p = smooth.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
    let (pi, pj) = ((p % n) as i64, (p / n) as i64);
    let at = |di: i64, dj: i64| smooth[wrap(pj + dj) * n + wrap(pi + di)];
    let vertex =
        |l: f64, c: f64, r: f64| if (l - 2.0 * c + r).abs() > 0.0 { 0.5 * (l - r) / (l - 2.0 * c + r) } else { 0.0 };
    let centre = (n / 2) as f64;
    (
        pi as f64 + vertex(at(-1, 0), at(0, 0), at(1, 0)) - centre,
        pj as f64 + vertex(at(0, -1), at(0, 0), at(0, 1)) - centre,
    )
}

/// Shift a periodic n x n image by (dx, dy) pixels with the Fourier shift theorem.
pub fn fourier_shift(img: &[f64], fft: &mut Fft2, buf: &mut [C64], dx: f64, dy: f64) -> Vec<f64> {
    let n = fft.n;
    buf.iter_mut().zip(img).for_each(|(b, &v)| *b = C64::new(v, 0.0));
    fft.run(buf, false, n);
    let freq = |k: usize| if k < n.div_ceil(2) { k as f64 } else { k as f64 - n as f64 };
    for v in 0..n {
        for u in 0..n {
            // the Nyquist row and column of an even grid have no sign; leave them unshifted
            let (fu, fv) = (if 2 * u == n { 0.0 } else { freq(u) }, if 2 * v == n { 0.0 } else { freq(v) });
            buf[v * n + u] *= C64::from_polar(1.0, -TAU * (fu * dx + fv * dy) / n as f64);
        }
    }
    fft.run(buf, true, n);
    buf.iter().map(|c| c.re / (n * n) as f64).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What docs/DETAILS.md says of the checkerboard: the pupil's edges let the sensor see it a little.
    #[test]
    fn the_sensor_is_all_but_blind_to_the_checkerboard() {
        let sim = Sim::new(Config { screen_n: 256, ..Config::default() });
        let mut cmd = [0.0; N_ACT * N_ACT];
        sim.live.iter().zip(&sim.sign).for_each(|(&g, &s)| cmd[g] = s);
        let mut surf = vec![0.0; NG * NG];
        sim.surface(&cmd, &mut surf);
        let slopes = sim.gradients(&surf).iter().map(|s| s * s).sum::<f64>().sqrt();
        let seen = slopes / (NLIVE as f64).sqrt() / sim.singular[0];
        let rel: Vec<f64> = sim.singular.iter().map(|s| s / sim.singular[0]).collect();
        println!("checkerboard seen at {seen:.4} of the best mode, {:.4} of it in the kept modes", sim.waffle_seen);
        println!("the 18 dropped modes, relative to the best: {:?}", &rel[NLIVE - 18..]);
        assert!((seen - 0.070).abs() < 0.005 && (sim.waffle_seen - 0.032).abs() < 0.005);
        // two dropped modes at 2 % and 1 % of the best, and the four weakest at 3e-5
        assert!(rel.iter().any(|r| (r - 0.021).abs() < 0.002) && rel.iter().any(|r| (r - 0.010).abs() < 0.002));
        assert!(rel[NLIVE - 4..].iter().all(|r| (2e-5..3e-5).contains(r)));
    }
}
