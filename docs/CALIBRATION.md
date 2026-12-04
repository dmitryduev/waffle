# Calibration note: waffle against the Robo-AO that was reported

**PLANNING GRADE.** The simulator computes three error terms from first principles (one of them
with a tuned photon scale), takes two from the instrument paper, and ignores the rest. This page
says how far the result is from what the instrument delivered. `waffle calibrate` prints the
first two tables (seed 1, 30 s per row, about a minute). Strehl and width are measured on the
mean of the 257 short exposures those 30 s hold; the error terms are root mean squares over the
same 30 s.

## Which version of the paper

The reference is the **preprint** of Jensen-Clem et al. 2018,
[arXiv:1703.08867v1](https://arxiv.org/abs/1703.08867v1) of March 2017. Its abstract gives a
median seeing of 1.31 arcsec and an average Strehl ratio of **4 % in i′ and 29 % in J**; its
error budget (Table 2, zenith angle 20°) predicts 6 % and 35 % at that seeing. The 29 % in J
appears only in the abstract, and the preprint's Strehl figure covers the visible filters only,
so I cannot say how it was obtained.

The abstract of the journal version (AJ 155, 32) reads differently: a median seeing of
1.44 arcsec, 4 % in i′, and no J figure. I have not compared the rest of the two versions.
Everything below is against the preprint, plus one row at 1.44 arcsec.

## Strehl and width

Defaults: gain 0.36, leak 0.015, wind 10 m/s, laser return 95.6. Strehl is measured on the
registered stack by the Robo-AO pipeline's definition (peak over the flux in a 3 arcsec box,
relative to the same ratio for a diffraction-limited image), though not on its kind of image:
these are noiseless, at one wavelength, and sampled at points 0.037 arcsec apart, where the
pipeline had a bandpass and drizzled camera pixels.

| band | seeing | loop | lumped terms | Strehl of the stack | FWHM of the stack | Robo-AO |
|---|---|---|---|---|---|---|
| i′ | 1.31″ | open | on | 1.8 % | 0.31″ | |
| i′ | 1.31″ | closed | on | **8.3 %** | 0.14″ | preprint: 4 % delivered on average; 6 % and a 0.12″ core predicted |
| J | 1.31″ | closed | on | **30.5 %** | 0.16″ | preprint: 29 % on average in the abstract, 35 % predicted |
| i′ | 1.31″ | closed | off | 21.9 % | 0.11″ | |
| J | 1.31″ | closed | off | 47.6 % | 0.15″ | |
| i′ | 1.44″ | closed | on | 6.7 % | 0.16″ | AJ abstract: 4 % |

The seeing column is along waffle's line of sight. The preprint's abstract gives its 4 % and
29 % as the average Strehl ratio at a median seeing of 1.31″; its predictions are for a zenith
angle of 20°, which is 1.36″ along the line of sight, where waffle gives 7.7 % in i′ and 29.2 %
in J
(`waffle run --mean --seconds 30 --seeing 1.36`, and the same with `--band J`).

Reading it:

- **i′ is twice too good** at the preprint's median seeing (8.3 % against an average of 4 %),
  and 1.7 times too good if the 4 % belongs with the journal's 1.44 arcsec.
- **J lands on the preprint's number** (30.5 % against 29 %), and that is not independent
  evidence. Of the 173 nm behind it, 124 and 68 nm are the preprint's own terms and 44 nm is
  tuned to the preprint: three quarters of the variance. And two differences cancel: by the
  usual formulas (Maréchal, and Gaussian jitter against λ/D), 173 nm with the preprint's 31 mas
  of tilt would give about 38 % in J, above its predicted 35 %; the larger image motion here
  brings that down to 30.5 %.
- **The cores are wider than the preprint's budget**: 0.14″ in i′ (0.15″ at 1.36″) where its
  Table 2 has 0.12″.
- The open-loop row is shift-and-add alone, which is why its stack is 0.31″ wide and not the
  1.0″ of the unregistered sum (the open-loop width oracle checks that one). Of the lumped
  terms it carries the fixed 68 nm and not the beacon's 124 nm: an open loop uses no beacon.
- "Lumped off" drops the two terms taken from the preprint's table. The sensor's photon scale
  is still the one set to its 44 nm; with the sensor noise off as well the row would read
  25.0 % (`waffle run --no-lumped --no-noise --mean --seconds 30`). It is not a prediction of
  anything; it shows how much of the reported performance is set by terms this program does
  not compute.

## Error budget at 1.31 arcsec

| term | waffle, 1.31″ along the line of sight | preprint, Table 2: 1.31″ at zenith, seen at a zenith angle of 20° (1.36″) |
|---|---|---|
| fitting | 68 nm | 82 nm |
| lag and aliasing | 58 nm, of which lag about 37 nm | bandwidth 67 nm |
| measurement noise | 44 nm | 44 nm |
| waffle | 7 nm | |
| focal anisoplanatism | (lumped) 124 nm | 124 nm |
| other high order | (lumped) 68 nm | 68 nm |
| total high order | 173 nm | 182 nm |
| tilt inside an exposure, one axis | 58 mas | 31 mas |

The total is the loop's measured residual and the two lumped terms in quadrature; the four rows
above the lumped ones are how the program splits that residual (the three computed terms, and
the waffle it was built to have). At 1.36″ the terms the sky drives are 3 % larger (fitting
70 nm, lag and aliasing 60 nm, tilt 59 mas) and the total is 177 nm, of
which 128 nm is the beacon term scaled up with the seeing; held at the preprint's 124 nm the
total would be 175 nm.

- **Fitting** is lower than the preprint's. The preprint does not give its formula, but the
  textbook 0.28 (d/r0)^(5/3) at its effective seeing of 1.36 arcsec (zenith angle 20°) gives
  83 nm, so that is presumably it. Of the 14 nm between us, 2 are the line of sight (waffle's
  fit is 70 nm at 1.36 arcsec) and the rest is the coefficient: the least-squares fit here
  leaves 0.20 (d/r0)^(5/3), not 0.28 (see [DETAILS.md](DETAILS.md#oracles)).
- **Measurement noise** agrees because it was made to: the unit of the header's laser-return
  number is unknown, so the photons per count were set to give 44 nm. One free parameter, one
  number matched.
- **Lag and aliasing** is a remainder: the residual minus fitting, noise and waffle. With the
  wind at zero (`waffle run --mean --seconds 30 --wind 0`) it is still 45 nm (aliasing, what
  the truncated reconstructor cannot reach of the best fit, and the 4 % of a standing error
  that the leak leaves uncorrected), which leaves about 37 nm of servo
  lag at the assumed 10 m/s, a little over half the preprint's 67 nm. The wind was not tuned;
  5 m/s gives 48 nm for the whole term and 20 m/s gives 87 nm. The preprint's "other high
  order" row may well contain aliasing, in which case some of it is counted twice here.
- **Tilt** is not the same quantity in the two columns. The preprint's 31 mas is a budget term
  that assumes tilt is rejected up to the camera's frame rate. The 58 mas here is the motion of
  the least-squares plane through the residual wavefront inside each 0.117 s exposure, which
  registration cannot remove, for an assumed wind and a 25 m outer scale. It follows the wind:
  35 mas at 5 m/s, 95 mas at 20 m/s.
- **The lumped terms** are the preprint's own numbers, so their agreement is not evidence of
  anything.

## What the missing nanometres explain

Not much. The total is 173 nm where the preprint has 182 nm, so 56 nm are missing in
quadrature, most of it fitting. By Maréchal's formula, putting them back would cost i′ a factor
exp(−(2π × 56 / 763)²) = 0.81 and take 8.32 % to 6.73 %. The simulator itself loses less: with
the "other" term raised from 68 to 88.4 nm, so that the total is 182 nm, the same run gives
7.57 %. (No command prints that: it takes editing one constant, `PAPER_OTHER_HIGH_ORDER_NM`,
and building again.) Either way it is not the 4 % the instrument delivered. The missing
nanometres account for between a sixth and a little over a third of the gap (0.76 to 1.59 of
4.32 points). Like for like there is less to put back: at the preprint's line of sight, 1.36″,
waffle's total is 177 nm, 41 nm are missing, and Maréchal's formula takes 7.7 % to 6.9 %. The
rest is the distance between the preprint's budget and the preprint's measurement, and nothing
in this program speaks to it.

## How much the seed matters

One seed, 30 s, no error bars: that is what the tables above are. Five seeds
(`waffle run --mean --seconds 30 --seed N`, and the same with `--wind 0`) give:

| seed | Strehl in i′ | total high order | lag and aliasing | the same at zero wind | tilt |
|---|---|---|---|---|---|
| 1 | 8.3 % | 173 nm | 58 nm | 45 nm | 58 mas |
| 2 | 8.5 % | 173 nm | 58 nm | 46 nm | 65 mas |
| 3 | 8.9 % | 173 nm | 58 nm | 52 nm | 62 mas |
| 4 | 8.4 % | 173 nm | 58 nm | 45 nm | 62 mas |
| 5 | 8.3 % | 173 nm | 58 nm | 41 nm | 57 mas |

The moving sky averages well in 30 s. The zero-wind column does not, because with no wind each
seed is one frozen screen: "lag about 37 nm" is 27 to 41 nm over these five.

## What this supports

- The loop, the sensor and the mirror behave like a system of Robo-AO's size: the total
  high-order error comes out at 173 nm against the preprint's 182 nm (177 nm at its line of
  sight, 1.36″), though the split between
  its terms differs and two thirds of its variance is borrowed.
- The absolute Strehl in i′ is not to be trusted to better than a factor of two. It moves as
  much with the assumed wind as with anything else: 11.4 % at 5 m/s, 8.3 % at 10, 4.9 % at 20.
- Nothing here is evidence about the real instrument's reconstructor, its leak, or whether it
  ever waffled. The waffle mechanism is constructed
  ([DETAILS.md](DETAILS.md#waffle-is-engineered)).

## Unverified

- The unit of `AO_R_0`, `AO_RATE` and `LAZRETRN` in the header.
- The mirror's stroke (3.5 µm over the dashboard's 0–45000 counts is assumed), the actuator
  coupling (15 %), the spot size on the quad cells (2 arcsec), the read noise (4 e⁻), the outer
  scale (25 m), the wind and its split into layers.
- Whether the seeing in the paper, measured as the width of an uncorrected image, should be read
  as 0.98 λ/r0 (done here) or as the narrower outer-scale-corrected width. The second reading
  would mean worse turbulence and lower Strehl everywhere. With the 25 m outer scale assumed
  here, an uncorrected image 1.31 arcsec wide at 500 nm needs the knob at 1.53 arcsec, where
  waffle gives 5.9 % in i′ and 25 % in J.
- Which version of the paper to calibrate against, and how its 29 % in J was measured.
- How the 58 mas of tilt squares with the stack. With the lumped terms off, the registered
  stack keeps 0.43 of the mean tilt-removed Strehl (21.9 % of 50.9 %, the mean of the
  `strehl_inst` column of `waffle run --no-lumped --mean --seconds 30`). The usual
  Gaussian-jitter formula gives 0.31 for 58 mas, and 0.39 applied exposure by exposure, since a
  tenth of the exposures move by less than 27 mas, a tenth by more than 79 (the running
  `tilt_mas`, differenced), and the calm ones weigh more. The rest of the difference is
  unexplained.
