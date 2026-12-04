# Numeric conventions

The contract between the simulator, the screen, the JSON runner and the tests. Where a number has a
source, the source is in [`src/constants.rs`](../src/constants.rs), not here.

## Units

| quantity | unit |
|---|---|
| wavefront, mirror command, mirror surface as seen by light | nm of optical path difference (the surface moves half of it) |
| slope | nm/m, which is 10⁻⁹ rad |
| mirror position on screen and in JSON | counts: `21000 + command × 45000 / 7000` |
| seeing | arcsec at 500 nm along the line of sight; `r0 = 0.98 λ / seeing` |
| time | seconds; one loop step is 1/1200 s |
| Strehl | fraction, not percent |

Phase at a wavelength λ is `2π × path / λ`. Nothing in the loop is chromatic; only the science
camera has a wavelength (i′ 763 nm or J 1250 nm).

## Grids

- **Phase grid.** 96 × 96 pixels of 1.85 m / 88 = 21.02 mm. Pixel `(i, j)` has its centre at
  `x = (i − 47.5) dx`, `y = (j − 47.5) dx`; arrays are row-major with index `j × 96 + i`, row 0 at
  the bottom. The pupil is the middle 88 pixels; the 4-pixel margin exists so that slopes can use
  central differences at the pupil edge.
- **Pupil.** Annulus between radii 0.4395 m and 0.925 m. Each pixel carries the fraction of its
  area inside the annulus (from 8 × 8 sub-samples at the centres of an 8 × 8 division of the
  pixel), used as amplitude for the PSF and as weight everywhere else.
- **Subapertures.** 11 × 11, each 8 × 8 pixels (168.2 mm). Subaperture `(a, b)` covers pixels
  `4 + 8a … 4 + 8a + 7` in x and likewise in y. It is used when at least half of it is lit: 76 of
  the 121 are, giving 152 slopes (x slopes first, then y, in row-major subaperture order).
- **Actuators.** 12 × 12 on the subaperture corners (Fried geometry): actuator `(m, n)` sits at
  `x = (m − 5.5) × 168.2 mm`. The 24 corner cells are not driven: the six cells in each corner with
  `min(m, 11 − m) + min(n, 11 − n) ≤ 2`. The 120 live ones are indexed in row-major order
  skipping those.
- **Phase screens.** 2048 × 2048 pixels of the same 21.02 mm (43 m), periodic, read between
  pixels with a separable four-tap Catmull-Rom interpolation.
- **PSF grid.** The pupil field zero-padded to 200 × 200 (i′) or 328 × 328 (J) and Fourier
  transformed: 0.03743 arcsec per pixel in i′, 0.03739 in J, 7.5 and 12.3 arcsec across. The
  field is `weight × exp(+2πi × path / λ)` and the transform is the forward one,
  `Σ f exp(−2πi (ux + vy)/n)`; PSFs are stored row-major with row 0 at the bottom like the pupil,
  with the optical axis at pixel `(n/2, n/2)`, and sum to one.
- **Wavefront-sensor frame.** 26 × 26; subaperture `(a, b)` is the 2 × 2 block at columns
  `2 + 2a`, rows `2 + 2b`. Row 0 is the bottom.

## Signs and the order of one step

`residual = atmosphere − mirror`. A positive command adds path. With `c` the commands, `s` the
measured slopes and `R` the reconstructor, step `k` does, in this order:

1. move the two turbulent layers, each by its own speed × `dt`, and sample the atmosphere;
2. form the residual with the commands `c[k]` and measure its slopes `s[k]` (geometric mean
   gradient per subaperture, global tilt removed, then through the quad cells with photon and
   read noise, then global tilt removed again). "Global tilt removed" means: subtract the plain
   mean of the x slopes over the 76 subapertures in use from every x slope, and likewise in y;
3. `c[k+1] = (1 − leak) c[k] + gain × R s[k − latency]`, clipped to 0…45000 counts. With the loop
   open the gain term is absent and the commands bleed away at the leak rate. After an emergency
   stop the commands are zero and stay zero until the loop is closed again;
4. every 4th step, sample the science PSF from the residual of this step; every 140th step, close
   a short exposure. Sampled 300 times a second, a loop that rings at 200 Hz reads sharper than
   it is: 7 to 8 % in Strehl at the gain limit, rising to about 20 % from gain 1.3 on (5 % just
   under the limit, at gain 0.98), against an exposure of every step (from a one-off build with
   `PSF_EVERY` set to 1; no command prints it). The residual is the same to 0.04 %, and at the
   default settings so is the registered stack (the plain sum to 0.3 %).

So `latency = 0` already costs one frame, which is the integrator; the instrument-like default is
`latency = 1`.

## Components

- **Atmosphere.** Two frozen layers with a von Kármán spectrum
  `0.023 r0^(−5/3) (f² + 1/L0²)^(−11/6)` (f in cycles per metre), 65 % and 35 % of the turbulence,
  moving at 0.65 and 1.5 times the wind knob in different directions.
- **Mirror.** Influence function `0.15^((r/pitch)²)`, separable, divided by one constant (the
  sum of the function over an infinite actuator lattice at an actuator, 1.693) so that a uniform
  command of 1 nm moves the wavefront by 1 nm at the actuators; between them it is 0.957 nm at
  the lowest and 0.978 nm on average.
- **Sensor.** Slope = pupil-weighted mean over the subaperture of the central-difference
  gradient. Quad cell: a Gaussian spot of 2 arcsec FWHM split by `erf` into four pixels, each
  with Poisson and read noise; the two differences are divided by the subaperture's mean flux
  and read back with the small-signal gain, so large slopes are under-reported as on a real quad
  cell.
- **Reconstructor.** Truncated pseudo-inverse of the true interaction matrix (modes below 10 % of
  the largest singular value dropped: 18 of 120), piston and tip-tilt projected out of its output,
  plus one engineered row described in [DETAILS.md](DETAILS.md#waffle-is-engineered).
- **Science camera.** A short exposure is the mean of 35 instantaneous PSFs over 140 loop steps
  (8.57 Hz). The simple sum averages short exposures as they are. The registered stack first moves
  each one so that its peak (after smoothing by 1.5 pixels) sits on the axis, using the Fourier
  shift theorem. Both are exponential averages with a memory of 24 exposures in the interactive program
  (plain means until 24 have been taken) and plain means in headless calibration runs. The
  science frames carry no noise of their own. An exposure that a change of band cuts short is
  dropped.

## What the reported numbers mean

- `strehl_inst`: `|⟨exp(iφ)⟩|²` over the pupil for the science-path phase with tip-tilt removed.
- `strehl_frame`, `strehl_sum`, `strehl_reg`: the Robo-AO pipeline's definition. Peak pixel
  divided by the flux in a 3 arcsec box around it, divided by the same ratio for the
  diffraction-limited PSF on the same grid. Because the box holds less than all the light of a
  seeing-limited star, this reads higher than a total-flux Strehl would; it is the definition the
  instrument's 4 % in i′ was measured with, applied here to point samples of a monochromatic
  image.
- `fwhm_sum`, `fwhm_reg`: twice the radius at which the azimuthal average around the peak falls
  to half the peak, the peak's position and height taken from a parabola through the logarithms
  of its neighbours.
- `res_nm`: rms of the residual over the pupil, tip-tilt removed, lumped terms not included,
  averaged over about one second. `fit_nm` is what remains of the atmosphere after the best
  fit of the 120 influence functions: remove piston and tip-tilt, subtract the pupil-weighted
  least-squares fit (with a ridge of 10⁻⁹ of the mean diagonal), remove piston and tip-tilt
  again; `noise_nm` is the closed-form propagation of
  quad-cell noise through the loop: zero with the loop open, zero at and above the stability
  limit, and below it a small-signal estimate, capped at what the residual leaves. (Uncapped,
  the formula over-reads the noise of a flat sky by 2 % at a laser return of 20, 17 % at 10 and
  50 % at 5, where the quad cells clip.) `waffle_nm` is the wavefront rms of the checkerboard on the mirror,
  net of the part the other modes cancel; `band_nm` is the rest:
  `sqrt(res² − fit² − noise² − waffle²)`, which is servo lag, aliasing, and the part of the best
  fit the truncated reconstructor cannot reach. All are averages over about one second, or over
  the whole run with `waffle run --mean` and in `waffle calibrate`.
- `tilt_mas`: one-axis rms, inside a short exposure, of the tilt of the least-squares plane
  through the residual wavefront; an exponential average with a weight of 1/8 per exposure, or
  a plain mean over the whole run with `--mean`.
- `fa_nm`, `other_nm`: the two lumped terms, zero when they are switched off; `fa_nm` is also
  zero while the loop is open, which uses no beacon. The total high-order error on the screen
  and in `waffle calibrate` is `sqrt(res_nm² + fa_nm² + other_nm²)`; it is not in the JSON.
- `waffle`: mean over the live actuators of `(−1)^(m+n) × position`, in counts.

## Headless output

`waffle run` prints one JSON object per short exposure with the fields of `Telemetry` in
[`src/sim.rs`](../src/sim.rs). Same arguments, same bytes, from one build. Between builds the
maths library differs: after 30 s the macOS build and three of the Linux ones (arm64 with glibc
and with musl, x86_64 with glibc) agree to 13 digits, not to the last. The knobs are not in
the JSON: they are whatever the command line set.
