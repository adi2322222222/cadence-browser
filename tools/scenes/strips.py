"""Makes `strips.png`: a wide, small view of every scene, for the top of the sidebar.

Needs numpy, numba and Pillow, and takes a second. Run it after `draw.py`:

    python3 strips.py

It takes a part of the finished pictures and gives it new dots, because a picture that is only made
smaller has dots of the wrong size.
"""

import numpy as np
from PIL import Image

from draw import FOLDER, SCENES, save
from light import H, W, dots

SIZE = (180, 48)
# How many dots become one, and the middle of the part. The sidebar shows at least the 120 dots in
# the middle, and all 180 if someone makes it as wide as it goes.
PARTS = {
    "clownfish": (2.2, 198, 262),
    "fuji": (2.9, 350, 205),
    "giza": (3.0, 270, 205),
    "golden-gate": (2.6, 406, 170),
    "great-wall": (2.4, 335, 185),
    "koi": (3.2, 350, 230),
    "manta-ray": (2.8, 388, 240),
    "miyajima": (2.6, 406, 195),
    "paris": (3.5, 320, 190),
    "stonehenge": (2.9, 350, 215),
    "taj-mahal": (3.0, 320, 215),
}


def strip(name, light):
    picture = np.asarray(Image.open(FOLDER / f"{name}-{light}.png")).astype(np.float32)
    scale, x, y = PARTS[name]
    wide, high = SIZE[0] * scale / 2, SIZE[1] * scale / 2
    box = (max(x - wide, 0), max(y - high, 0), min(x + wide, W), min(y + high, H))

    def shrink(part):
        image = Image.fromarray(part.astype(np.float32), "F")
        return np.asarray(image.resize(SIZE, Image.Resampling.BOX, box=box))

    # The first 8 inks are the main ramp, and the other 4 the accent.
    is_accent = picture >= 8
    accent = shrink(is_accent)
    main = shrink(np.where(is_accent, 0, picture / 7)) / np.maximum(1 - accent, 1e-3)
    other = shrink(np.where(is_accent, (picture - 8) / 3, 0)) / np.maximum(accent, 1e-3)
    return dots(np.where(accent > 0.5, other, main), accent, size=4)


if __name__ == "__main__":
    lights = ("day", "night")
    save(
        np.concatenate([strip(name, light) for name in SCENES for light in lights]),
        FOLDER / "strips.png",
    )
