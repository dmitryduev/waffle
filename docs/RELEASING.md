# Releasing waffle

A release is a tag `vX.Y.Z` on a commit of `main` that CI has passed; CI builds and publishes the
rest, but for one step by hand when the release is up:
`gh workflow run sync -R dmitryduev/homebrew-tap`, which copies the new formula into the tap. How
that works, how to rehearse it, and what never to do to it is written down once for all the
tools that are released this way: <https://github.com/dmitryduev/homebrew-tap#releasing>. Five
files here are the same, byte for byte, as in the others, and that page says how one of them is
changed: `dist-workspace.toml`, `.github/workflows/release.yml`, `src/update.rs`,
`tests/update.rs` and `tests/release.rs`.

What is waffle's own:

- **Before the tag.** A section for the version in [CHANGELOG.md](../CHANGELOG.md): dist puts it
  at the top of the release page, which is where `waffle update` sends people to see what
  changed. `cargo test --release` (it also brings `Cargo.lock` up to the new version), and once
  with `-- --include-ignored` for the HCIPy run, as CI does. The version is also written out in
  prose, which nothing checks: the address of the pinned installer in the README's Install
  section.
- **If the release changes what the documents quote**, quote again, each by the command its
  page names: `waffle calibrate` for the two tables of [CALIBRATION.md](CALIBRATION.md) and the
  README's, the `waffle run --mean ...` lines beside the other figures there, `waffle par` for
  the answers and the pars of the scenario table in [DETAILS.md](DETAILS.md#scenarios),
  `sh tools/screenshots.sh` for the six pictures (it needs a headless Chrome), and
  `WAFFLE_WRITE_FIXTURES=1 cargo test --release --test screen` for the three screens under
  `tests/snapshots`.
- **Some figures no command prints.** `cargo test --release -- --include-ignored --nocapture`
  prints these: the "measured" column of [DETAILS.md](DETAILS.md#oracles) and, in the remarks
  under it, how low the Strehl factors come back, the fitting error (0.20, and 68.2 against
  69.1 nm), the HCIPy figures and the 14 ms of a screen frame; the last column of its scenario
  table; these figures of its waffle section: the checkerboard's 7 %, 3 %, 1 and 2 %, the 52,
  56, 324 against 336 and 3700 counts, and the sky's under a fifth; and in
  [CONVENTIONS.md](CONVENTIONS.md) how far the noise formula over-reads (2 %, 17 %, 50 %). The
  13 digits in CONVENTIONS.md take the same `waffle run` on each build. Five figures take a
  one-off edit of the code or a run through the library, and say so where they stand: the
  7.57 % in the calibration note, the over-reading of a ringing loop in CONVENTIONS.md, and in
  DETAILS.md the 12 % of the bilinear first version, the 1.46 of the edge actuators and the
  scores of the knob stops nearest the tuner's answers.
- **What is shipped** is built with the `dist` profile of `Cargo.toml`, which is the release
  profile: the binary the documents time.
- **The short address.** <https://dmitryduev.github.io/waffle/install.sh> is
  [install.sh](install.sh) in this folder, served by GitHub Pages from `main`; it fetches the
  installer of the latest release and runs it. It does not change from one release to the next,
  and no release deploys anything. Everything else in this folder is served too.
- **`waffle update`** is the shared `src/update.rs` behind one arm of `src/main.rs`. It is the
  only thing in the program that talks to a network, and only when it is typed.
- **Homebrew.** The formula is `dmitryduev/tap/waffle`, always by its full name: Homebrew's own
  `waffle` is another program.
