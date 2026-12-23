#!/usr/bin/env python3
"""Draws the scenes of the start page. Usage: tools/scenes/draw.py [name]... Needs Pillow and numpy."""

import sys
from pathlib import Path

import places
import waters

OUTPUT = Path(__file__).parent.parent.parent / "crates/shell/pictures"
SCENES = places.SCENES | waters.SCENES

for name in sys.argv[1:] or SCENES:
    file = OUTPUT / f"{name}.png"
    SCENES[name]().picture().save(file, optimize=True)
    print(name, file.stat().st_size)
