# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy"]
# ///
"""Derive data/m13_stars.csv from the Robo-AO M13 image.

Input: 0_M13_VIC_Si_o_20170604_084940.042100_blind_decnv.fits from
https://github.com/dmitryduev/roboao-astrometry (Robo-AO on the KPNO 2.1 m, 2017-06-04 UTC,
SDSS i', 256 frames, blind-deconvolved). The 8 MB image is not bundled; this list of
positions and relative fluxes is.

    uv run tools/extract_m13.py path/to/that.fits > data/m13_stars.csv

A star is a pixel that is the maximum of its 7x7 neighbourhood in the 3x3-summed image and
whose 5x5 sum exceeds 0.2% of the brightest one. Offsets are in arcsec from the image
centre along the detector axes (x to the right, y up in the FITS array; no claim about
north), at the plate scale the Robo-AO archive used for this camera.
"""
import sys

import numpy as np

SCALE = 0.0351594  # arcsec per pixel: roboao-archive config.ini [Strehl] KittPeak 'scale'
N = 1022

raw = open(sys.argv[1], "rb").read()
hdr = raw.index(b"END" + b" " * 77) // 2880 * 2880 + 2880
img = np.frombuffer(raw[hdr : hdr + N * N * 8], dtype=">f8").reshape(N, N).astype(float)


def box(a, k):
    out = np.zeros_like(a)
    for dy in range(-k, k + 1):
        for dx in range(-k, k + 1):
            out += np.roll(np.roll(a, dy, 0), dx, 1)
    return out


s3, s5 = box(img, 1), box(img, 2)
peak = np.ones_like(img, bool)
for dy in range(-3, 4):
    for dx in range(-3, 4):
        if dy or dx:
            peak &= s3 >= np.roll(np.roll(s3, dy, 0), dx, 1)
peak[:4], peak[-4:], peak[:, :4], peak[:, -4:] = False, False, False, False
ys, xs = np.nonzero(peak & (s5 > 2e-3 * s5[peak].max()))
flux = s5[ys, xs]
order = np.argsort(-flux)
print("# M13 core: star positions and relative fluxes derived from a Robo-AO image")
print("# (KPNO 2.1 m, 2017-06-04 UTC, SDSS i'). Credit: Robo-AO; Jensen-Clem et al. 2018, AJ 155, 32.")
print("# Made by tools/extract_m13.py. x, y: arcsec from the image centre; flux: brightest = 1.")
print("x_arcsec,y_arcsec,flux")
for i in order:
    print(f"{(xs[i] - (N - 1) / 2) * SCALE:.3f},{(ys[i] - (N - 1) / 2) * SCALE:.3f},{flux[i] / flux[order[0]]:.5f}")
