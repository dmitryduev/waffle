# waffle

An adaptive-optics loop you can steer from a terminal. Turbulence blows across a 1.85 m pupil, a
laser wavefront sensor measures it 1200 times a second, a deformable mirror with 120 driven
actuators pushes back, and the core of the globular cluster M13 sharpens when you close the loop. It is built at the scale of
[Robo-AO](https://arxiv.org/abs/1703.08867v1), the robotic laser adaptive-optics system that ran
on the Kitt Peak 2.1 m telescope, and it starts at the gain and leak recorded in one of that
instrument's FITS headers.

![The screen with the loop closed on M13](docs/img/closed.png)

I wrote Robo-AO's control-room dashboard and its data archive. The dashboard showed the mirror,
the sensor and about 150 numbers of a loop whose only control, from a browser, was a stop
button. This is the loop with the rest of the knobs.

| loop open, exposures added as they are: the seeing, 1.3 arcsec at 500 nm and about 1.0 arcsec in i′ (0.9 in the eight seconds shown) | loop closed, exposures registered and then added |
|---|---|
| ![M13 with the loop open](docs/img/pane-open.png) | ![M13 with the loop closed](docs/img/pane-closed.png) |

## Install

    curl -LsSf https://dmitryduev.github.io/waffle/install.sh | sh

That puts one file, `waffle`, into `$XDG_BIN_HOME` if you have set that, or else into
`~/.local/bin`, and a receipt into `~/.config/waffle`. macOS on Apple silicon and Intel, Linux on
x86_64 and arm64, glibc or musl. No Rust needed, nothing else installed. The short address runs
the installer of the latest release; the installer itself lives with each release, which is the
address to use to pin a version or to read it first:

    curl -LsSf https://github.com/dmitryduev/waffle/releases/download/v0.1.0/waffle-installer.sh | sh

Or with Homebrew, by its full name, because Homebrew's own `waffle` is another program
(Homebrew will not install both: if you have its `waffle`, use the line above):

    brew install dmitryduev/tap/waffle

Later on:

    waffle update                         # the latest release over this one
    waffle update --check                 # only says whether there is one
    brew upgrade dmitryduev/tap/waffle    # if it came from Homebrew

`waffle update` replaces only a waffle that the installer put there. It asks GitHub one question
(which release is the latest), downloads that release's installer, and runs it into the same
folder, telling it to leave your PATH and your shell profiles alone. waffle never looks for
updates by itself, and nothing else in it talks to a network.

If `~/.local/bin` is not on your PATH, the installer puts it there the way uv's installer and
others of its kind do, and in the same files:

- two small scripts that add the folder, `~/.local/bin/env` and `~/.local/bin/env.fish`, left as
  they are if they exist;
- the line `. "$HOME/.local/bin/env"` at the end of `.profile` (made if you have none), of
  whichever of `.bashrc`, `.bash_profile` and `.bash_login` you have, and of `.zshrc`, or of
  `.zshenv` if that is the one you have (`.zshrc` is made if you have neither; zsh's files are
  looked for in `$ZDOTDIR` if that is set). A file that has the line already is not touched;
- for fish, a file `~/.config/fish/conf.d/waffle.env.fish`.

If the folder is on your PATH already, or you run the installer with `WAFFLE_NO_MODIFY_PATH=1`,
it writes the program and the receipt and nothing else.

To uninstall, delete `~/.local/bin/waffle`, `~/.config/waffle` and, if it is there,
`~/.config/fish/conf.d/waffle.env.fish` (with `XDG_BIN_HOME` or `XDG_CONFIG_HOME` set, read those
for `~/.local/bin` and `~/.config` here; the fish file is where it says either way). Leave
`~/.local/bin/env`, `env.fish` and the line `. "$HOME/.local/bin/env"` in your shell start-up
files: uv and every tool installed this way share them, and a start-up file that reads a deleted
`env` stops there. With Homebrew, `brew uninstall dmitryduev/tap/waffle`.

From source, with Rust 1.92 or later:
`cargo install --locked --git https://github.com/dmitryduev/waffle`.

`waffle update` needs `curl`. Developed on macOS and tested on Linux in CI; nobody has tried it
on Windows, where it would have to be built from source.

## Try it

    waffle

    waffle --tour

The first is the sandbox; the keys are listed along the bottom of the screen, and `waffle help`
has a key for everything. `space` closes the
loop, the arrows pick a knob and turn it, `z` zooms in until one pixel is 0.037 arcsec, `t` slows
time by 10 or 100, `q` quits. The second plays a two-minute scripted tour with captions, for when
you would rather watch, or point a screen recorder at it.

It wants a terminal with 24-bit colour and is happiest at 200 × 60. One core of an Apple M4 Max
runs the loop at four times real time, so there is no hurry. This is what it looks like before
you touch anything:

![The screen with the loop open](docs/img/open.png)

## Things to break

**Gain.** The loop is an integrator: each frame it adds `gain` times the measured error to the
mirror. More gain follows the sky faster, until it follows its own echo. With one frame of
latency the limit is exactly 1, and just past it the mirror rings every six frames. At 1200
frames a second that is a blur, so press `t` twice and count them.

**Leak.** The sensor's lenslets sit between the actuators, which makes it blind to one pattern:
every other actuator up, the rest down. A checkerboard, or in the trade, waffle. Noise writes a little of it onto the mirror every frame, the sensor does not see
it, and nothing takes it off again except the leak, a slow forgetting built into the
integrator. Set the leak to zero and watch:

![Waffle on the mirror, satellites around every star](docs/img/waffle.png)

The mirror pane (in the dashboard's original colours) turns into a checkerboard, every bright
star grows four satellites, actuators reach their stops, and the large red button does what it
says. The M13 header records a leak of 0.015; here that holds the pattern at a tenth of what the
atmosphere asks of the mirror. The waffle in this program is engineered, on purpose and by one
row of the reconstructor, and [the details](docs/DETAILS.md#waffle-is-engineered) say exactly
how. Whether the real instrument ever waffled is not something a simulator can tell you.

**The laser.** Turn the return down and the sensor frame goes grainy. Now less gain is better,
and there is a best value. Three scenarios (`1`, `2`, `3`) set up such questions and tell you
what an auto-tuner found; there are no medals.

## How true is it

The screen says PLANNING GRADE and means it. Three error terms are computed (one of them, the
sensor noise, with its photon scale set to match the instrument paper), two are taken from that
paper's own error budget because a laser focused at 10 km is not something I was going to
simulate in an evening, and the rest are ignored.

| | waffle, one run of 30 s at 1.31 arcsec seeing | Robo-AO |
|---|---|---|
| Strehl in J | 30.5 % | 29 %, the average in the abstract of the [2017 preprint](https://arxiv.org/abs/1703.08867v1) |
| Strehl in i′ | 8.3 % | 4 %, likewise |

The preprint's abstract gives both as the average Strehl ratio at a median seeing of 1.31 arcsec;
waffle's are one run at exactly that seeing. The abstract of the
journal version (AJ 155, 32) quotes a median of 1.44 arcsec with the same 4 % in i′ and no J
figure; at 1.44 arcsec waffle gives 6.7 % in i′.

So: J agrees, which proves less than it looks, because two of the terms behind it are the
preprint's own and a third is tuned to it. i′ is twice too good, and the
[calibration note](docs/CALIBRATION.md) says how little of that the missing nanometres explain.
Press `u` to drop the two borrowed terms and see what is left (21.9 % in i′, with the sensor
noise still the tuned one). In J, with the borrowed terms in, it looks like this:

![M13 in J band with the loop closed](docs/img/j-band.png)

What is checked, by `cargo test --release` (the figures in brackets are what one run measured;
the tests fail at looser tolerances, which [the details](docs/DETAILS.md#oracles) list):

- the phase screens against the von Kármán structure function (within 2.3 %), and their
  temporal structure function against the wind speed (within 7 %),
- the open-loop image width against 0.976 λ/r0 with the outer-scale correction (within 7 %),
- the diffraction-limited PSF against the analytic pattern of an annulus (within 0.01 % of the
  peak),
- the gain at which the loop goes unstable for 0, 1 and 2 frames of latency against the roots of
  its characteristic polynomial (2, 1 and 0.618; within 0.7 %),
- the waffle drift against a closed-form random walk (56 counts per frame; within 4 %),
- eight Strehl factors that Robo-AO's pipeline committed to a config file years ago, recomputed
  from nothing but the aperture, the wavelength and the pixel scale (within 5 %),
- that two runs with the same seed print the same bytes,
- and, when asked (`cargo test --release -- --ignored`, which needs [uv](https://docs.astral.sh/uv/)
  and fetches Python packages the first time), one differential run through
  [HCIPy](https://github.com/ehpor/hcipy), an independent optics library, on phase screens
  exported from the Rust side. CI asks.

The Strehl numbers in the table above are pinned by a test as well, to 0.6 of a percentage point
in i′ and 1.5 in J, so this page cannot drift far from the code, which is a different thing from
being right.

None of this makes it an instrument model. It makes it a toy whose parts each agree with a
textbook.

## Without a screen

    waffle run --seconds 10 --gain 0.5

prints one JSON line of telemetry per short exposure, deterministically. So "what Strehl at this
gain and this seeing" is one command:

    waffle run --gain 0.4 --seeing 1.5 --seconds 28 --mean --every 240

prints one line, and its `strehl_reg`, 0.061, is the Strehl of the registered stack over those
28 s: 6.1 % in i′, for seed 1 and everything else at its default. In the same way,
`waffle calibrate` prints the numbers of the calibration note's first two tables, `waffle shot` renders the screen to
SVG or the science pane to PNG, and `waffle help` lists the rest. The screen reads the simulator
only through the same `step(dt)` interface, so the telemetry on it is that JSON; the knobs, the
budget's total and the clock's speed are not in it.

## More

- [docs/DETAILS.md](docs/DETAILS.md): what is simulated and what is not, every oracle with its
  tolerance, how waffle is engineered, the scenarios, credits.
- [docs/CALIBRATION.md](docs/CALIBRATION.md): the simulator against the Strehl and the error
  budget of the Robo-AO preprint.
- [docs/CONVENTIONS.md](docs/CONVENTIONS.md): grids, units, signs.
- [src/constants.rs](src/constants.rs): every number, tagged measured, assumed or engineered,
  with its source.

The M13 field is a list of 273 peaks, positions and fluxes, derived from a Robo-AO image; the
instrument numbers come from that image's header, the archive's configuration and the
dashboard; the performance numbers and the error budget are from the preprint
([arXiv:1703.08867v1](https://arxiv.org/abs/1703.08867v1)) of Jensen-Clem et al. 2018, AJ 155, 32.
Credit for the instrument is theirs.

Built in an evening with Claude doing the typing. The oracles exist because neither of us was
going to take the other's word for it.

MIT licence.
