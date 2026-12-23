"""Draws the scenes of the start page, each by day and by night, as files for the browser.

Needs numpy, numba and Pillow, and takes about a minute for each scene:

    python3 draw.py            # all scenes
    python3 draw.py fuji koi   # only these

A file holds no colours, only which of 12 inks every dot gets: 8 from dark to light, then 4 of the
accent. The browser has the colours, in `crates/shell/src/inks.rs`. `small.png` has all scenes one
below the other, for the choice between them. Run `strips.py` after a change, for the sidebar.
"""

import sys
from pathlib import Path

import numpy as np
from PIL import Image

import places
import waters
from light import H, W, dots

SCENES = {
    "clownfish": waters.clownfish,
    "fuji": places.fuji,
    "giza": places.giza,
    "golden-gate": places.golden_gate,
    "great-wall": places.great_wall,
    "koi": waters.koi,
    "manta-ray": waters.manta_ray,
    "miyajima": places.miyajima,
    "paris": places.paris,
    "stonehenge": places.stonehenge,
    "taj-mahal": places.taj_mahal,
}
SMALL = (84, 52)
FOLDER = Path(__file__).parents[2] / "crates" / "shell" / "pictures"
# Only for people who open a file by itself.
GREYS = [round(k * 255 / 7) for k in range(8)]
PALETTE = [v for grey in GREYS for v in (grey, grey, grey)]
PALETTE += [90, 40, 20, 160, 80, 40, 225, 125, 75, 250, 195, 155] + [0] * 12


def save(index, path):
    image = Image.fromarray(index, "P")
    image.putpalette(PALETTE)
    image.save(path, optimize=True, bits=4)


def small(tone, accent):
    """The same scene with fewer dots. The part that the start page always shows is in the middle."""
    height = H
    width = round(H * SMALL[0] / SMALL[1])
    left = (W - width) // 2
    box = (left, 0, left + width, height)

    def shrink(part):
        image = Image.fromarray(part.astype(np.float32), "F").crop(box)
        return np.asarray(image.resize(SMALL, Image.Resampling.BOX))

    return dots(shrink(tone), shrink(accent), size=4)


def main():
    names = sys.argv[1:] or SCENES
    FOLDER.mkdir(exist_ok=True)
    sheet = FOLDER / "small.png"
    everything = np.zeros((SMALL[1] * 2 * len(SCENES), SMALL[0]), np.uint8)
    if sheet.exists():
        old = np.asarray(Image.open(sheet))
        if old.shape == everything.shape:
            everything = old.copy()
    for name in names:
        for night in (0, 1):
            tone, accent, _ = SCENES[name](night)
            save(dots(tone, accent), FOLDER / f"{name}-{'night' if night else 'day'}.png")
            row = (list(SCENES).index(name) * 2 + night) * SMALL[1]
            everything[row : row + SMALL[1]] = small(tone, accent)
            print(name, "by night" if night else "by day")
        save(everything, sheet)


if __name__ == "__main__":
    main()
