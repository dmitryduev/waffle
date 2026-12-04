//! Every number the simulator takes from the instrument, and where it came from.
//!
//! Three kinds of provenance, marked on each block:
//! - MEASURED: read from a Robo-AO file or paper; the source is named.
//! - ASSUMED: a plausible value I could not find written down. Changing it changes results.
//! - ENGINEERED: chosen so that a failure mode shows up on a human time scale (docs/DETAILS.md).
//!
//! Sources:
//! - header: FITS header of the Robo-AO M13 observation of 2017-06-04 (github.com/dmitryduev/roboao-astrometry)
//! - archive: `config.ini` [Strehl] and `handy.py` in github.com/dmitryduev/roboao-archive
//! - sserv: `config.json`, `lib/png2.cpp`, `public/*.png` in github.com/dmitryduev/sserv-njs
//! - paper: Jensen-Clem et al., arXiv:1703.08867v1 (March 2017), the preprint of AJ 155, 32 (2018). Every
//!   number here credited to the paper is the preprint's; the journal's abstract quotes another median seeing.
//! - Baranec et al. 2012, arXiv:1210.0532, and 2014, ApJ 790, L8: the instrument papers ("literature")

// ---- telescope and science camera: MEASURED ---------------------------------------------------

/// Primary diameter used by the Robo-AO pipeline for the Kitt Peak 2.1 m [m] (archive, KittPeak D1).
pub const D_PRIMARY_M: f64 = 1.85;
/// Central obstruction [m] (archive, KittPeak D2).
pub const D_SECONDARY_M: f64 = 0.879;
/// Side of the box the pipeline normalises flux in when it computes a Strehl ratio [arcsec]
/// (archive `archive.py`: `boxsize = round(3 / plate_scale)`; paper section 5.1).
pub const STREHL_BOX_ARCSEC: f64 = 3.0;

/// One committed Strehl factor: the diffraction-limited peak pixel over the flux in the 3 arcsec box.
pub struct StrehlFactor {
    pub site: &'static str,
    pub filter: &'static str,
    /// Central wavelength [nm] (archive `handy.py` filter_lambdas).
    pub lambda_nm: f64,
    pub d1_m: f64,
    pub d2_m: f64,
    /// Drizzled pixel scale the factor was computed for [arcsec/px] (archive 'scale_red').
    pub scale_arcsec: f64,
    pub factor: f64,
}

/// The eight single-filter Strehl factors committed in the archive's config (archive, [Strehl]).
/// The broadband lp600 entry is left out: one wavelength does not describe it.
pub const STREHL_FACTORS: [StrehlFactor; 8] = {
    const fn kp(filter: &'static str, lambda_nm: f64, factor: f64) -> StrehlFactor {
        StrehlFactor { site: "KittPeak", filter, lambda_nm, d1_m: 1.85, d2_m: 0.879, scale_arcsec: 0.0175797, factor }
    }
    const fn pal(filter: &'static str, lambda_nm: f64, factor: f64) -> StrehlFactor {
        StrehlFactor { site: "Palomar", filter, lambda_nm, d1_m: 1.524, d2_m: 0.578, scale_arcsec: 0.0215, factor }
    }
    [
        kp("Sg", 475.0, 0.0650379861553),
        kp("Sr", 622.0, 0.0393821289397),
        kp("Si", 763.0, 0.0266019992502),
        kp("Sz", 905.0, 0.0194992892766),
        pal("Sg", 475.0, 0.0751567096096),
        pal("Sr", 622.0, 0.0448855015043),
        pal("Si", 763.0, 0.0301304974759),
        pal("Sz", 905.0, 0.0220061273615),
    ]
};

/// Science wavelengths [nm]. i' is the archive's central wavelength; J is the nominal band centre (ASSUMED).
pub const LAMBDA_I_NM: f64 = 763.0;
pub const LAMBDA_J_NM: f64 = 1250.0;
/// Wavelength at which seeing and r0 are quoted [nm] (paper section 4.2).
pub const LAMBDA_SEEING_NM: f64 = 500.0;

// ---- wavefront sensor, mirror, loop: MEASURED -------------------------------------------------

/// Shack-Hartmann lenslets across the pupil (paper section 2: "11x11").
pub const N_SUB: usize = 11;
/// Actuators across the mirror grid; Fried geometry puts them on the lenslet corners (sserv png2.cpp: 12x12).
pub const N_ACT: usize = 12;
/// Side of the wavefront-sensor frame the control room showed: the 80x80 CCD39 binned by 3
/// (sserv png2.cpp and wfs.png: 26x26; literature for the detector).
pub const WFS_FRAME: usize = 26;
/// Value of the four fiducial pixels near the corners of the reference frame (sserv public/wfs.png).
pub const WFS_FIDUCIAL: f64 = 109.0;
/// Loop rate [Hz]: 1.2 kHz (Baranec et al. 2012, arXiv:1210.0532). The header's AO_RATE = 7.92476E-07 has no
/// stated unit; its digits are those of a 792 microsecond period (1262 Hz), but only if the unit is a thousand
/// seconds. Not used.
pub const LOOP_HZ: f64 = 1200.0;
/// Integrator gain and reconstructor leak (header AO_GAIN, AO_LEAK).
pub const GAIN0: f64 = 0.36;
pub const LEAK0: f64 = 0.015;
/// "Intensity of laser return" (header LAZRETRN). Unit unverified; treated as the mean count in a fully lit
/// pixel of the 26x26 frame, which is what the reference frame's values look like.
pub const LASER_RETURN0: f64 = 95.6021;
/// Median seeing at 500 nm at zenith [arcsec] (preprint abstract and Table 2; the AJ abstract says 1.44),
/// used here as the seeing along the line of sight.
pub const SEEING0_ARCSEC: f64 = 1.31;
/// Median seeing in the abstract of the journal version, AJ 155, 32 [arcsec]: one row of `waffle calibrate`.
pub const AJ_SEEING_ARCSEC: f64 = 1.44;

/// True for the 24 corner cells of the 12x12 grid that are not driven (sserv png2.cpp). The mirror has 140
/// actuators (paper, section 2); the loop uses 120 of them.
pub const fn dm_masked(row: usize, col: usize) -> bool {
    let (r, c) = (if row > 5 { 11 - row } else { row }, if col > 5 { 11 - col } else { col });
    r + c < 3
}

// ---- dashboard thresholds: MEASURED (sserv config.json, "AO system" block) --------------------

/// Mirror position bands [counts]: fine inside `DM_OK`, danger outside `DM_WARN`.
pub const DM_OK: (f64, f64) = (1000.0, 44000.0);
pub const DM_WARN: (f64, f64) = (100.0, 44900.0);
/// Top of the dashboard's danger band: the largest mirror value it had a colour for.
pub const DM_MAX_COUNTS: f64 = 45000.0;
/// "Average Intensity": fine at or above the first, danger below the second.
pub const INTENSITY_OK: f64 = 100.0;
pub const INTENSITY_DANGER: f64 = 75.0;

/// The dashboard's fire colour table (sserv png2.cpp cm_fire), as five anchors: white, pale yellow,
/// orange, dark red, black. Linear interpolation between them is within 2/255 of all 256 entries.
pub const FIRE: [(f64, [f64; 3]); 5] = [
    (0.0, [255.0, 255.0, 255.0]),
    (64.0, [255.0, 255.0, 128.0]),
    (128.0, [254.0, 126.0, 0.0]),
    (192.0, [128.0, 0.0, 0.0]),
    (255.0, [0.0, 0.0, 0.0]),
];

// ---- the preprint's error budget at 1.31 arcsec, zenith angle 20 deg: MEASURED (paper Table 2) --

/// The two terms the simulator does not compute. They enter as unsensed phase in the science path.
pub const PAPER_FOCAL_ANISOPLANATISM_NM: f64 = 124.0;
pub const PAPER_OTHER_HIGH_ORDER_NM: f64 = 68.0;
/// The terms it does compute, kept here for the calibration note and its test.
pub const PAPER_FITTING_NM: f64 = 82.0;
pub const PAPER_BANDWIDTH_NM: f64 = 67.0;
pub const PAPER_MEASUREMENT_NM: f64 = 44.0;
pub const PAPER_TOTAL_HIGH_ORDER_NM: f64 = 182.0;
pub const PAPER_TILT_MAS: f64 = 31.0;

// ---- ASSUMED ---------------------------------------------------------------------------------

/// Mirror surface stroke over the dashboard's 0..45000 count range [nm]. A Multi-DM class mirror; not verified.
pub const DM_STROKE_NM: f64 = 3500.0;
/// Flat-mirror bias [counts]: about the middle of the header's DMMINMAX (13733, 28328).
pub const DM_BIAS_COUNTS: f64 = 21000.0;
/// Influence-function height at the neighbouring actuator.
pub const DM_COUPLING: f64 = 0.15;
/// Von Karman outer scale [m].
pub const OUTER_SCALE_M: f64 = 25.0;
/// Effective wind speed [m/s]; two layers carry (fraction of turbulence, speed multiplier, direction in degrees).
pub const WIND0_MS: f64 = 10.0;
pub const LAYERS: [(f64, f64, f64); 2] = [(0.65, 0.65, 20.0), (0.35, 1.5, 115.0)];
/// Laser spot FWHM on the quad cells [arcsec] and read noise per binned pixel [e-].
pub const SPOT_FWHM_ARCSEC: f64 = 2.0;
pub const READ_NOISE_E: f64 = 4.0;
/// Photoelectrons per count of the 26x26 frame. Set so that the measurement-noise term at the header's
/// laser return matches the paper's 44 nm (tests/oracles.rs checks it). The unit of LAZRETRN is not known.
pub const E_PER_COUNT: f64 = 0.31;
/// A subaperture is used when at least this fraction of it is inside the pupil.
pub const LIT_FRACTION: f64 = 0.5;

/// Modes the sensor sees at less than this fraction of the best-seen one are dropped from the reconstructor.
/// An ordinary choice, not part of the engineering: the singular values have a gap between 12.6% and 7.5%.
pub const TRUNCATE_REL: f64 = 0.10;

// ---- ENGINEERED (docs/DETAILS.md, "Waffle is engineered") --------------------------------------

/// The reconstructor is given one extra row: it believes the checkerboard shows up as a slope pattern of this
/// strength, in units of the median singular value. The mirror cannot produce that pattern and the sky barely
/// does (a tenth of the drift's variance), so the row reads mostly noise. With 0.6 and no leak, three or more
/// actuators are at a stop within 1 to 23 seconds (the first one within 1 to 3; eight seeds).
pub const GHOST_REL: f64 = 0.6;

// ---- numerical grid (docs/CONVENTIONS.md) ------------------------------------------------------

/// Pixels across one subaperture, and the margin around the pupil on the phase grid.
pub const PX_PER_SUB: usize = 8;
pub const MARGIN: usize = 4;
/// Pupil diameter in pixels (88) and side of the phase grid (96).
pub const NP: usize = N_SUB * PX_PER_SUB;
pub const NG: usize = NP + 2 * MARGIN;
/// Pixel size on the pupil [m].
pub const DX: f64 = D_PRIMARY_M / NP as f64;
/// Subaperture size and actuator pitch [m].
pub const PITCH: f64 = D_PRIMARY_M / N_SUB as f64;
/// Side of a phase screen [px]; 2048 px is 43 m.
pub const SCREEN_N: usize = 2048;
/// Loop steps between samples of the instantaneous PSF, and per science frame (1200 / 140 = 8.57 Hz; the paper's section 2 says 8.6).
pub const PSF_EVERY: usize = 4;
pub const SCI_FRAME_STEPS: usize = 140;
/// Short exposures the live stacks remember (about 2.8 s).
pub const STACK_FRAMES: usize = 24;

pub const ARCSEC: f64 = std::f64::consts::PI / 648000.0;
/// Counts per nanometre of optical path difference (mirror surface counts twice).
pub const COUNTS_PER_NM: f64 = DM_MAX_COUNTS / (2.0 * DM_STROKE_NM);
