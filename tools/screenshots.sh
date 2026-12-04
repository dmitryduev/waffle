#!/bin/sh
# Regenerate docs/img from a release build: sh tools/screenshots.sh
# The screen is exported as SVG and turned into PNG by a headless Chrome or Chromium (set CHROME to its binary).
set -e
W=target/release/waffle
CHROME="${CHROME:-/Applications/Google Chrome.app/Contents/MacOS/Google Chrome}"
screen() {
    name=$1
    shift
    "$W" shot --size 200x60 --svg "docs/img/$name.svg" "$@" 2>/dev/null
    rm -f "docs/img/$name.png"
    # headless Chrome's exit status is not reliable; the file is
    "$CHROME" --headless=new --hide-scrollbars --force-device-scale-factor=1 --window-size=1600,960 \
        --screenshot="$PWD/docs/img/$name.png" "file://$PWD/docs/img/$name.svg" >/dev/null 2>&1 || true
    test -s "docs/img/$name.png"
    rm "docs/img/$name.svg"
}
HERE="--cx -7.2 --cy 0.6"
# the untouched start: loop open, widest view, registered stack
screen open --open --seconds 8
screen closed --seconds 8 --zoom 1 $HERE
screen waffle --scenario 3 --seconds 10.3 --zoom 2 $HERE
screen j-band --band J --seconds 8 --zoom 2 $HERE
# the science pane alone, at four times the zoom of the widest view
"$W" shot --open --view sum --seconds 8 --zoom 2 $HERE --png docs/img/pane-open.png 2>/dev/null
"$W" shot --seconds 8 --zoom 2 $HERE --png docs/img/pane-closed.png 2>/dev/null
