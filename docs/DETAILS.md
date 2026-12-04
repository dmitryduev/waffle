# How waffle works, what was checked, and what was made up

Grids, units and signs are in [CONVENTIONS.md](CONVENTIONS.md); every instrument number and its
source is in [`src/constants.rs`](../src/constants.rs); the comparison with the instrument's
reported performance is in [CALIBRATION.md](CALIBRATION.md). This page is the rest.

Commands are written `waffle …`; from a checkout that is `cargo run --release -- …`.

## What is simulated

Each loop step, 1200 times a simulated second:

1. Two frozen von Kármán phase screens slide over a 1.85 m pupil with a 0.879 m hole in it.
2. A deformable mirror with 120 Gaussian influence functions subtracts its shape.
3. An 11 × 11 Shack-Hartmann sensor measures the mean wavefront gradient over each of its 76 lit
   subapertures. The laser cannot tell it about tip-tilt, so the mean slope is thrown away. Each
   slope then goes through a quad cell with photon and read noise, which is where the 26 × 26
   frame on screen comes from.
4. A reconstructor turns 152 slopes into 120 actuator increments, and a leaky integrator applies
   them one frame late.

Every fourth step the residual wavefront is Fourier transformed into a point-spread function at
the science wavelength. 35 of those make one short exposure; short exposures are summed as they
are (the *simple sum*) and after re-centring each one (the *registered stack*). The M13 picture is
273 peaks from a star list, each stamped with the current PSF.

## What is not

- **The beacon's cone effect and static aberrations.** A laser focused at 10 km does not sample
  the same air as a star, and no optical train is perfect. Neither is modelled. Their size is taken
  from the error budget in the instrument paper's preprint (124 nm and 68 nm at 1.31 arcsec) and added to the
  science path as phase the sensor never sees: the first as a moving turbulence-like screen that
  scales with seeing, the second as one fixed map. Press `u` to switch them off and see what the
  computed terms alone would deliver. This is why the screen says PLANNING GRADE.
- **Anisoplanatism.** One PSF serves the whole 36 arcsec field. Real stars far from the axis are
  blurrier.
- **Everything about the laser** beyond its brightness: spot elongation, range gating, uplink
  jitter. The unit of the header's laser-return number is not known; the photon scale was set so
  the simulated measurement noise matches the paper's 44 nm.
- **Hardware manners**: actuator hysteresis and voltage-squared response, detector artefacts,
  dropped frames, telescope vibration, dispersion.
- **Noise on the science camera.** The science frames have no photon, read or sky noise, so
  shift-and-add registers perfect images of a bright star. On a faint target the real pipeline
  does worse than this one.
- **A sensor with an exposure time.** The sensor reads the wavefront at one instant per step. A
  real one averages over its exposure, which is worth about half a frame of extra lag.
- **Error bars.** Every number from `waffle calibrate` is one seed and 30 simulated seconds, and
  is quoted without an uncertainty. [CALIBRATION.md](CALIBRATION.md#how-much-the-seed-matters)
  has the spread over five seeds.

## Oracles

`cargo test --release` runs all of these but the last, which has to be asked for. "Measured" is
what one run printed, on 2026-11-30 and again on 2026-12-04; the tests fail at the tolerance, not
at the measured figure.

| check | against | tolerance | measured |
|---|---|---|---|
| Phase-screen structure function at 0.08–1.85 m | von Kármán closed form (Bessel K₅⁄₆), itself checked against 6.88 r^(5/3) with the first outer-scale correction | 5 % | 1.3 to 2.3 % low |
| Open-loop long-exposure FWHM in i′ at 0.8, 1.31, 2.0 arcsec | 0.976 λ/r0 with Tokovinin's outer-scale factor | 10 % | 6.4 %, 3.3 %, 2.1 % wide (the telescope's own diffraction, which the formula leaves out) |
| Diffraction-limited PSF, i′ and J | analytic Airy pattern of a 0.475 annulus; central sample against (pupil area)(pixel/λ)², after allowing for the edge pixels (the raw sample is 1.4 % above it) | 1 % of the peak; 0.2 % | 0.01 % of the peak; 0.01 % |
| Strehl box and width estimators | a spike on a flat floor; Gaussians of known width on and off the pixel grid | exact; 5 % | exact; under 2 % |
| Strehl of small aberrations (0.2, 0.4, 0.6 rad) | Maréchal, exp(−σ²) | 10 % | within 0.5 % |
| Gain at which the loop goes unstable, latency 0, 1, 2 frames | roots of z^(d+1) − (1 − leak) z^d + g on the unit circle: 2 − leak, 1, 0.618 at zero leak | 3 % | 2.0005, 1.0021, 0.6220 at zero leak; 1.9854, 1.0033, 0.6248 at 0.015 (the test's own root search, good to 0.0006, says 1.9848, 0.9999, 0.6220; the closed forms are 1.985, 1 and 0.6222): within 0.7 % |
| Eight Strehl factors committed in the Robo-AO archive's config | recomputed from D1, D2, wavelength and pixel scale alone | 5 % | 0.954 to 0.991 of the committed values |
| Two headless runs with the same seed | each other | identical bytes | identical |
| Zero-leak waffle drift per second, no sky | closed-form random walk from quad-cell noise | 20 % | predicted 1937 counts, measured 2005 (3.5 % high) |
| Waffle rms at leak 0.015 | the same walk bounded by the leak, x / √(2·leak − leak²) | 25 % | predicted 324 counts, measured 336 |
| Measurement-noise wavefront error | closed-form propagation through the reconstructor and the loop; and the paper's 44 nm | 10 %; 5 % | 43.7 nm simulated, 43.9 nm formula, 44 nm paper |
| Shift-and-add registration | injected sub-pixel shifts | 0.1 px | 0.012 px |
| Temporal structure function of the sky at one point, 10 and 20 ms apart | frozen flow: the layers' sum of the von Kármán form at wind × time | 15 % | 2.0 % and 6.4 % low |
| Slopes of a wavefront curved along x only, then along y only | 2c × the subaperture's position along that axis, nothing across it | exact | exact |
| Phase screens through HCIPy (PSF core, mirror fit, diffractive Shack-Hartmann centroids); needs `uv` | the same quantities from the Rust side | see below | passes; see below |

`tests/calibration.rs` also pins thirteen of the numbers that the README and the calibration
note quote from `waffle calibrate`: 8.3 %, 30.5 %, 21.9 %, 6.7 %, 1.8 %, the widths 0.14″ and
0.31″, 173 nm, and from the other rows of the budget 68, 58, 44 and 7 nm and 58 mas of tilt.
Each has room for another machine's arithmetic: 0.6 of a percentage point for the 8.3 %, 1.5
for the 30.5 %, 5 nm for the total, 3 nm or 3 mas for another row of the budget. They are pinned
through the library. The other cells of the two tables are quoted from the command by hand, and
no test reads the tables it prints. That is the simulator against its own earlier output: it
keeps the documents honest about the code and says nothing about the sky.

Three more files are not oracles either. `tests/transitions.rs` holds twelve things the table
does not reach: what a stop forgets, the leak with the loop open, the queue behind the latency
knob, which way round the sensor frame is and in what unit, what the camera buffers hold. Ten
are there because a one-line bug planted in the loop passed everything else. The other two hold
the exposure that a change of band cuts short: it publishes no frame (a bug found in the code)
and leaves no tilt samples behind (a planted bug again). `tests/budget.rs` holds the noise
term's loop gain to its closed form and to its stability limits at each latency, and the term
itself to zero at and past the limit (at the default latency) and to its cap. `tests/cli.rs`
holds what the command line refuses, that it takes both ends of every range its help gives, and
that nothing given means the defaults.

Some things in that table deserve a remark.

**The Strehl factors** are the only oracle the simulator's author did not choose. They are
constants a different pipeline computed years ago to turn peak pixels into Strehl ratios. All
eight come back within 5 %, but all eight come back low, by 1 to 5 %. The originals were
combined over each filter's bandpass and resampled; I have not reproduced that recipe and do
not know whether it accounts for the difference. The test recomputes them from a pupil of its
own, so it checks the optics and the box logic of the method, not the simulator's PSF code;
that is what the Airy and box rows are for. (The Fourier transform routine is the simulator's.)

**The waffle rows** take the ghost pattern, the singular value and the quad-cell noise formula
from the simulator. What they check is the dynamics, that the extra row integrates white noise
with no feedback and that the leak bounds it as an integrator should; an error in those three
inputs would cancel.

**The fitting error is not in the table** because the textbook number does not apply. A
least-squares fit of the 120 influence functions to Kolmogorov turbulence leaves
0.20 (d/r0)^(5/3) rad² here, not the 0.28 quoted for an unbounded mirror: the annulus is only
74 subaperture-areas of glass and the fit has 120 actuators to spend on it, including the ones
under the secondary and off the edge. The test checks that the coefficient lands between 0.17
and 0.26, and that it is the same on screens read between their pixels as on their pixels
(68.2 against 69.1 nm): the first version interpolated bilinearly and quietly lost 12 % of this
variance (64.7 nm, planted in today's code, where this test now fails on it). The loop cannot use all of the fit's freedom, and the difference turns up in the next
term.

**"Lag + aliasing"** on the error-budget bar is a remainder: what is left of the residual after
fitting, noise and waffle. With the wind at zero it is still 45 nm (aliasing, the part of the
best fit that the truncated reconstructor cannot reach, and the 4 % of a standing error that
the leak leaves uncorrected), so of the 58 nm at the default
10 m/s about 37 nm is servo lag proper: 27 to 41 nm over five seeds, since a sky that does not
move is one frozen screen per seed.

**The HCIPy run** (`tools/hcipy_check.py`, written from CONVENTIONS.md without sight of the
Rust) recomputes four things for six exported phase screens. The pupil and the PSF core agree
to rounding error, which checks conventions more than physics, since both sides do the same
Fourier transform. The mirror fit, done with HCIPy's own Gaussian influence functions, leaves
the same residual to 1 part in 10⁵. The comparison that could have failed is the slopes:
HCIPy's diffractive Shack-Hartmann, with real spots and centroids, against the geometric mean
gradient used here, over the 32 fully lit subapertures. Correlation 0.997 to 0.999, regression
slope 0.976 to 1.002. The 44 partly lit subapertures are not covered by that comparison.
The test needs [uv](https://docs.astral.sh/uv/), which fetches HCIPy on first use, so it runs
only when asked: `cargo test --release -- --ignored`. Asked, it fails if the comparison cannot
run. CI asks.

**The slope rows** exist because the reconstructor is built from the same routine as the
measurement: swap x and y there, or flip a sign, and the loop closes exactly as before. The
curvature check and the HCIPy run would notice either; the sensor-frame test notices the swap.

**Speed.** `waffle run --seconds 20` takes 5.6 s of one core of an Apple M4 Max, start-up
(0.7 s) included; the loop itself runs at four times real time. One screen frame at 200 × 60,
drawing plus 1/20 s of loop, takes 14 ms.

## Waffle is engineered

Waffle is the checkerboard: every other actuator up, the rest down. In Fried geometry each
lenslet sits between four actuators, two up and two down, so the checkerboard tilts nothing and
the sensor is blind to it. In this simulator the pupil's edges spoil that a little: the sensor
sees the pure checkerboard at 7 % of the strength of its best mode. 3 % of the pattern lies in
modes the reconstructor keeps, and nearly all the rest in two dropped modes at 1 and 2 % of the
largest singular value.

A competent reconstructor knows this. The one here is a truncated pseudo-inverse that drops the
18 modes the sensor sees worst (waffle, piston, tip-tilt, and the actuators under the secondary
and off the edge), and with it **waffle does not grow**: the test runs 30 s at zero leak with
the filter on and the checkerboard stays at 52 counts rms.

It is tempting to think waffle would appear if the reconstructor were merely under-regularised:
keep the weak modes and let the noise in. It does not, and the reason is worth a paragraph. A least-squares
reconstructor built from the true interaction matrix is self-consistent: either it gives a weak
mode enough gain to matter, in which case it also sees the mode and corrects it (noisily, but
the leak is irrelevant), or it gives it no gain and never commands it. For a mode to drift, the
reconstructor must believe in a signature that the mode does not actually produce. On a real
instrument that belief comes from a measured interaction matrix whose weakest columns are mostly
calibration noise.

So that is what is built in, as one extra row of the reconstructor
([`build_reconstructor`](../src/sim.rs)):

- The row says: "this pattern of slopes means waffle." The pattern (the *ghost*) is chosen at
  start-up as the slope pattern that the mirror cannot make and that turbulence excites least,
  from 3000 sample screens. The mirror cannot make it and the sky barely does, so the row reads
  sensor noise and little else. A test with the noise switched off confirms the sky contributes under a fifth of the
  drift's variance.
- The row's gain is 1 / (0.6 × the median singular value): about what an ordinary mode gets.
  That number, `GHOST_REL`, is the one knob of the engineering. It was set so that the drift is
  watchable.

Every frame, noise then adds a small random amount of checkerboard to the mirror, and since the
sensor cannot see it, nothing takes it off again. It is a random walk of 56 counts per frame,
which is the closed form the test checks. Two things can stop it.

- **The leak.** With the 0.015 from the M13 header the walk settles at a predicted 324 counts rms
  (measured: 336), a tenth of the 3700 counts rms the atmosphere asks of the mirror, and
  optically negligible. This is the honest reason a leaky integrator has a leak.
- **The stroke limits.** With the leak at zero the checkerboard grows until actuators hit their
  stops: three or more are at a stop within 1 to 23 seconds over eight seeds at the default
  noise level (the first one within 1 to 3). From then on the
  stops themselves bound it (it peaked at 8 000 to 11 000 counts within 45 s), with actuators
  flickering green and blue on the mirror pane, the loop's residual up by 60 to 100 % at its
  worst and by 10 to 50 % on average over the last 15 s (eight seeds, 45 s each), and four
  satellite spots around every bright star, on the diagonals, 0.66 arcsec from it in i′
  (0.47 arcsec along each axis: the diffraction orders of a checkerboard with twice the actuator
  pitch). A
  fainter laser makes it faster, because the walk is fed by noise.

The emergency stop flattens the mirror, which is the only way to get rid of the pattern with the
leak at zero: opening the loop just freezes it. Press `w` to give the reconstructor the filter
it should have had.

## The other failure: too much gain

Raising the gain does not produce waffle. It makes every sensed mode ring. A leaky integrator
with one frame of latency is stable for gain below 1 whatever the leak; just above it the mirror
oscillates with a period of six frames, 200 Hz. At 1200 frames a second that is a blur, which is
what time dilation (`t`) is for: at 1/100 you can count the frames. At gain 1.15 the ringing
reaches the stops (twenty or more actuators touch one in every exposure) and the loop's
residual is four to five times normal (480 nm against 100 nm over 30 s). The noise term of the budget is zero at and above the limit, where
it has no value, and everything goes into the remainder; below the limit it is a small-signal
estimate, capped at what the residual leaves.

## Edge actuators

Thirty-two of the 120 actuators sit on or outside the pupil edge and are constrained only by
the subapertures on one side. They move about one and a half times as much as the others (1.46
in rms, from a run through the library; no command prints it), and a few times a minute one of
them touches a stop for a few frames while reaching for a ripple at the edge.
The "at stop" card goes yellow for one or two actuators and red from three. A real system would
slave these actuators to their neighbours; this one does not.

## Scenarios

Three starting points (`1`, `2`, `3`), each scored by the mean instantaneous Strehl over a fixed
stretch of simulated time. There are no medals. The par is what a golden-section search over
the free knob found (`waffle par` recomputes it, a few minutes), hands-off from t = 0.

| scenario | free knob | tuner's answer | par | starting knobs |
|---|---|---|---|---|
| Close the loop on M13 (15 s from closing) | gain, then leak | gain 0.34, leak 0.009 | 15.2 % | 15.1 % |
| Faint laser return, 30 instead of 96 (15 s) | gain | gain 0.21 | 11.0 % | 9.0 % |
| Leak zero (45 s) | leak | leak 0.007 | 15.6 % | 10.7 % |

The answers are a continuous optimum, not settings of the knobs: gain 0.21 and leaks 0.009 and
0.007 are between their stops. The nearest stops score within 0.02 points of the par (scored
once, through the library; no command prints it).

In the first one the tuner cannot beat the header's own 0.36 and 0.015 by more than a tenth of a
percentage point, which is either a coincidence or somebody at the telescope having done this
already.

## The tour

`waffle --tour` plays a fixed script through the same actions the keys trigger, with captions,
and starts over when it ends: about two minutes, meant for a screen recorder. A test
plays it without a terminal and checks that the loop does what the captions that make a claim
about it say. The caption
that introduces the checkerboard says it is engineered, on a screen of 79 columns or more,
since a recording travels without this page.

## Pixels

The science pane is drawn with half-blocks, one image pixel per half cell. The `p` key and
`waffle shot --png` write the same view to a PNG, though not the pane's own pixels: always
240 × 224 of them, each drawn 2 × 2, around the pane's centre and at its zoom. At zoom 0 that is
the field at 0.15 arcsec a pixel, where the pane of a 200 × 60 terminal has 0.30. Zoomed in, the
file reaches 0.037 arcsec a pixel at zoom 2 and stays there, covering 9.0 × 8.4 arcsec: a pane
at that scale with fewer pixels shows less sky than the file. `p` names its file after the
simulated time and never writes over one that is there. The screen needs 56 × 15 cells and
colour: on a smaller one, or with `NO_COLOR` set, it says so in one line. The strip chart is
drawn in braille.

## Data and credits

- **M13**: `data/m13_stars.csv`, 273 positions and relative fluxes derived by
  `tools/extract_m13.py` from a Robo-AO image taken on the Kitt Peak 2.1 m on 2017-06-04 in
  SDSS i′ (in [roboao-astrometry](https://github.com/dmitryduev/roboao-astrometry)). The image is
  not bundled. Credit: the Robo-AO team; Jensen-Clem et al. 2018.
- **Instrument numbers**: the header of that image, the Robo-AO archive's
  [configuration](https://github.com/dmitryduev/roboao-archive) and the control-room dashboard
  ([sserv-njs](https://github.com/dmitryduev/sserv-njs)): thresholds, the layout of the mirror
  grid, and the fire colour table of its mirror display, as values.
- **Performance and error budget**: R. Jensen-Clem, D. A. Duev, R. Riddle, M. Salama,
  C. Baranec, N. M. Law, S. R. Kulkarni, A. N. Ramprakash, "The Performance of the Robo-AO Laser
  Guide Star Adaptive Optics System at the Kitt Peak 2.1 m Telescope", AJ 155, 32 (2018). Every
  number used here (the median seeing of 1.31 arcsec, the Strehl ratios, Table 2) is from its
  preprint, [arXiv:1703.08867v1](https://arxiv.org/abs/1703.08867v1) of March 2017. The journal
  abstract quotes a median seeing of 1.44 arcsec; I have not compared the rest of the two
  versions.
- **The instrument** (11 × 11 sensor, 1.2 kHz loop, beacon focused at 10 km): C. Baranec et al.,
  "Robo-AO: autonomous and replicable laser-adaptive-optics and science system",
  [arXiv:1210.0532](https://arxiv.org/abs/1210.0532) (2012), and "High-efficiency Autonomous
  Laser Adaptive Optics", ApJ 790, L8 (2014).
- **Closed forms**: the seeing formula with an outer scale is from A. Tokovinin, PASP 114, 1156
  (2002); the rest is in any adaptive-optics textbook (Hardy 1998; Roddier 1999).
- **HCIPy** (E. H. Por et al., Proc. SPIE 10703, 2018; MIT licence) is used at test time only, by
  `tools/hcipy_check.py`. Nothing from it, or from any other simulator, is in the crate.
