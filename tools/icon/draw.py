"""Draws the icons of Hedgewren and Hedgewren Dev: a wren in a hedge, made of the same dots as the
start page. The small picture in the setup program is the same one.

    python3 draw.py

Needs numpy and Pillow. The bird is built from round shapes with light from the upper left, and
then turned into dots with the inks of the sets Moss and Rosehip (`crates/shell/src/inks.rs`). Every size of the
icon has whole dots, so none of them is a blurred copy of another one.
"""

from io import BytesIO
from pathlib import Path
import struct
import warnings

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
MOSS = (
    ["12271F", "214335", "35644F", "5B8B6E", "83AF8C", "ADCEA7", "CEE4C4", "EEF6E1"],
    ["7A2F1C", "BA5633", "E6885E", "F8C39A"],
)
ROSEHIP = (
    ["2A1338", "4F2350", "783664", "AC5268", "D47672", "EDA387", "F8C8AC", "FDEBD6"],
    ["17424F", "277177", "5AA5A1", "A5DCCB"],
)
BAYER = np.array([[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]])
# How many dots each size has. The dots of 256 are 8 pixels wide, and the ones of 16 are 1.
SIZES = {16: 16, 20: 20, 24: 24, 32: 32, 40: 20, 48: 24, 64: 32, 256: 32}


def rgb(ink):
    return np.array([int(ink[i : i + 2], 16) for i in (0, 2, 4)], np.uint8)


def blob(x, y, cx, cy, rx, ry, turn=0.0):
    """How far inside an ellipse a place is: 1 in the middle, 0 at the edge."""
    c, s = np.cos(turn), np.sin(turn)
    u, v = ((x - cx) * c + (y - cy) * s) / rx, (-(x - cx) * s + (y - cy) * c) / ry
    return 1 - np.hypot(u, v), u, v


def light(inside, u, v, turn=0.0):
    """How bright a round thing is there, with the light from the upper left."""
    c, s = np.cos(turn), np.sin(turn)
    up = np.sqrt(np.clip(1 - u * u - v * v, 0, 1))
    nx, ny = u * c - v * s, u * s + v * c
    return np.clip(0.30 + 0.55 * (-0.50 * nx - 0.62 * ny + 0.60 * up), 0, 1)


def draw(dots, set_of_inks):
    """The icon with `dots` by `dots` dots, as red, green, blue and alpha."""
    row_inks, accent_inks = set_of_inks
    many = 8
    grid = (np.arange(dots * many) + 0.5) / (dots * many)
    x, y = np.meshgrid(grid, grid)
    fine = dots >= 32
    # -1 is nothing, 0 to 1 is the row, and 2 to 3 is the accent.
    tone = np.minimum(0.16 + 0.16 * (1 - y), 2 / 7)
    if fine:
        # A few leaves behind the bird.
        for cx, cy, turn in [(0.12, 0.84, 0.6), (0.30, 0.95, -0.4), (0.88, 0.90, 0.3),
                             (0.70, 0.97, -0.7), (0.05, 0.62, 1.2), (0.96, 0.70, -1.1)]:
            inside, u, v = blob(x, y, cx, cy, 0.13, 0.065, turn)
            tone = np.where(inside > 0, 0.36 - 0.12 * (np.abs(v) < 0.18) - 0.1 * v, tone)

    def put(shape, low, high, turn=0.0):
        nonlocal tone
        inside, u, v = shape
        tone = np.where(inside > 0, 2 + low + (high - low) * light(inside, u, v, turn), tone)

    # The tail stands up, which is how everyone knows a wren.
    turn = -1.12
    put(blob(x, y, 0.795, 0.335, 0.205, 0.075, turn), 0.0, 0.75, turn)
    # The body, the head, and the pale belly.
    put(blob(x, y, 0.55, 0.575, 0.275, 0.215, -0.12), 0.15, 1.0, -0.12)
    put(blob(x, y, 0.335, 0.395, 0.165, 0.155), 0.15, 1.05)
    inside, u, v = blob(x, y, 0.43, 0.655, 0.20, 0.135, 0.45)
    tone = np.where(inside > 0, 0.80 + 0.25 * light(inside, u, v, 0.45), tone)
    # The wing.
    turn = -0.30
    inside, u, v = blob(x, y, 0.635, 0.545, 0.175, 0.105, turn)
    wing = 2 + 0.06 + 0.34 * light(inside, u, v, turn)
    if fine:
        wing = np.where(np.sin(u * 15) > 0.35, 2 + 0.48, wing)
    tone = np.where(inside > 0, wing, tone)
    # The stripe over the eye, the eye, and the beak.
    if dots >= 24:
        inside, u, v = blob(x, y, 0.345, 0.335, 0.115, 0.030, -0.16)
        tone = np.where(inside > 0, 0.95, tone)
    size = 0.034 if fine else 0.6 / dots
    eye = np.maximum(np.abs(x - EYE[dots][0] / dots), np.abs(y - EYE[dots][1] / dots)) < size
    tone = np.where(eye, 0, tone)
    beak = (x > 0.045) & (x < 0.20) & (np.abs(y - 0.425 - (0.20 - x) * 0.10) < (x - 0.045) * 0.24)
    tone = np.where(beak, 0.93, tone)
    # The legs.
    for left in (0.475, 0.585):
        leg = (np.abs(x - left - (y - 0.8) * 0.25) < 0.55 / dots) & (y > 0.77) & (y < 0.93)
        tone = np.where(leg, 2.55, tone)

    # One dot takes the middle of what is under it, so that small things keep their edges.
    tone = tone.reshape(dots, many, dots, many).transpose(0, 2, 1, 3).reshape(dots, dots, -1)
    is_bird = (tone >= 2).mean(2) > 0.5
    row = np.where(tone < 2, tone, np.nan)
    accent = np.where(tone >= 2, tone - 2, np.nan)
    with warnings.catch_warnings():
        # Many dots have nothing of the bird in them, or nothing else.
        warnings.simplefilter("ignore", RuntimeWarning)
        value = np.where(is_bird, np.nanmean(accent, 2), np.nanmean(row, 2))
    order = (np.tile(BAYER, (dots // 4 + 1, dots // 4 + 1))[:dots, :dots] + 0.5) / 16
    soft = 0.75 if fine else 0.35
    order = 0.5 + (order - 0.5) * soft
    image = np.zeros((dots, dots, 4), np.uint8)
    for inks, where in ((row_inks, ~is_bird), (accent_inks, is_bird)):
        steps = np.clip(np.nan_to_num(value) * (len(inks) - 1), 0, len(inks) - 1)
        index = np.minimum((np.floor(steps) + (steps % 1 > order)).astype(int), len(inks) - 1)
        image[where, :3] = np.array([rgb(ink) for ink in inks])[index][where]
    # The corners have steps like everything in the window.
    corner = max(2, round(dots * 0.19))
    image[..., 3] = 255
    for line in range(corner):
        up = corner - line - 0.5
        gone = round(corner - (corner * corner - up * up) ** 0.5)
        for at in (line, dots - 1 - line):
            image[at, :gone, 3] = 0
            image[at, dots - gone :, 3] = 0
    return Image.fromarray(image)


# The dot, or the corner between two dots, in the middle of the eye.
EYE = {16: (4.5, 6.5), 20: (5.5, 7.5), 24: (7.0, 9.5), 32: (9.0, 13.0)}


def write(name, set_of_inks):
    pictures = []
    for size, dots in SIZES.items():
        data = BytesIO()
        draw(dots, set_of_inks).resize((size, size), Image.Resampling.NEAREST).save(data, "PNG", optimize=True)
        pictures.append((size, data.getvalue()))
    place = 6 + 16 * len(pictures)
    head = struct.pack("<HHH", 0, 1, len(pictures))
    for size, data in pictures:
        head += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(data), place)
        place += len(data)
    icon = head + b"".join(data for _, data in pictures)
    (ROOT / "installer" / f"{name}.ico").write_bytes(icon)
    # The setup program is white behind its picture, and can't show anything through it.
    picture = draw(32, set_of_inks)
    behind = Image.new("RGBA", picture.size, "white")
    small = Image.alpha_composite(behind, picture).convert("RGB")
    small.resize((128, 128), Image.Resampling.NEAREST).save(ROOT / "installer" / f"{name}.bmp")


if __name__ == "__main__":
    write("hedgewren", MOSS)
    write("hedgewren-dev", ROSEHIP)
