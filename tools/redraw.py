#!/usr/bin/env python3
"""Redraws photos as pixel art with 16 colours, for the start page.

Usage: tools/redraw.py <folder for the photos> [name]

The photos come from the Open Images data set. All are under CC BY 2.0, so every one needs its
credit in crates/shell/pictures/README.md and in crates/shell/src/picture.rs. Needs Pillow and numpy.
"""

import sys
import urllib.request
from pathlib import Path

import numpy
from PIL import Image, ImageEnhance, ImageFilter, ImageOps

WIDTH, HEIGHT = 384, 208
COLOURS = 16
OUTPUT = Path(__file__).parent.parent / "crates/shell/pictures"

# Name: photo, the part of it to use (left, top and width from 0 to 1), how strong the colours are,
# and how much of the red to keep.
PICTURES = {
    "giza": ("test/680a720ca9a5dd06", (0.0, 0.0, 1.0), 1.25, 1.0),
    "fuji": ("test/309b7de8692da3c7", (0.0, 0.06, 1.0), 1.3, 1.0),
    "stonehenge": ("test/682bc24bc261aa6c", (0.0, 0.0, 1.0), 1.2, 1.0),
    "chichen-itza": ("validation/9a817afeb27be118", (0.0, 0.08, 1.0), 1.25, 1.0),
    "great-wall": ("test/6f1c7ada5df5ffc0", (0.0, 0.0, 1.0), 1.25, 1.0),
    "venice": ("validation/8dd708be6f8fa3d9", (0.0, 0.0, 1.0), 1.25, 1.0),
    "machu-picchu": ("validation/f9ac9e5f653b43c7", (0.0, 0.0, 1.0), 1.3, 1.0),
    "miyajima": ("test/0802078afb746200", (0.0, 0.1, 1.0), 1.4, 1.0),
    "golden-gate": ("validation/3a8eaa610a4db778", (0.1, 0.0, 0.9), 1.4, 1.0),
    "colosseum": ("test/59ca8d7a7a84e385", (0.0, 0.05, 1.0), 1.25, 1.0),
    "matterhorn": ("test/a4ae3be75545da18", (0.0, 0.05, 1.0), 1.25, 1.0),
    "clownfish": ("validation/f78130616b27cf5a", (0.0, 0.2, 1.0), 1.2, 1.0),
    "yellow-tang": ("test/a084298879acc529", (0.0, 0.15, 1.0), 1.0, 1.25),
    "butterflyfish": ("validation/fa7c84d7249bfcdb", (0.0, 0.05, 1.0), 0.75, 1.0),
    "manta-ray": ("test/85b1858c37007764", (0.0, 0.05, 1.0), 1.3, 1.0),
    "koi": ("test/64a4c54e1a130479", (0.0, 0.2, 1.0), 1.3, 1.0),
    "striped-fish": ("validation/f54a81df46ae0d9a", (0.0, 0.05, 1.0), 1.2, 1.0),
}


def photo(folder, source):
    path = folder / (source.split("/")[1] + ".jpg")
    if not path.exists():
        address = f"https://open-images-dataset.s3.amazonaws.com/{source}.jpg"
        path.write_bytes(urllib.request.urlopen(address, timeout=60).read())
    return ImageOps.exif_transpose(Image.open(path)).convert("RGB")


def bayer(size):
    """The order in which the pixels of a square change, from 0 to 1."""
    order = numpy.zeros((1, 1))
    while len(order) < size:
        order = numpy.block([[4 * order, 4 * order + 2], [4 * order + 3, 4 * order + 1]])
    return (order + 0.5) / order.size


def palette(pixels):
    """The colours that fit the picture best (k-means). Rare bright colours count more."""
    points = pixels.reshape(-1, 3)
    vivid = (points.max(axis=1) - points.min(axis=1)) / 255
    weights = 0.25 + vivid
    colours = [points[numpy.argmin(points.sum(axis=1))]]
    # Begin with colours that are far from each other.
    distance = ((points - colours[0]) ** 2).sum(axis=1)
    while len(colours) < COLOURS:
        colours.append(points[numpy.argmax(distance * weights)])
        distance = numpy.minimum(distance, ((points - colours[-1]) ** 2).sum(axis=1))
    colours = numpy.array(colours, dtype=float)
    for _ in range(40):
        nearest = ((points[:, None] - colours[None]) ** 2).sum(axis=2).argmin(axis=1)
        for index in range(COLOURS):
            mine = nearest == index
            if mine.any():
                colours[index] = numpy.average(points[mine], axis=0, weights=weights[mine])
    return colours


def redraw(image, part, saturation, red):
    left, top, width = part
    width *= image.width
    height = width * HEIGHT / WIDTH
    left, top = left * image.width, min(top * image.height, image.height - height)
    image = image.crop((round(left), round(top), round(left + width), round(top + height)))
    # Without the small details, the shapes stay clear when they are only a few pixels wide.
    image = image.filter(ImageFilter.MedianFilter(3))
    image = image.resize((WIDTH, HEIGHT), Image.Resampling.LANCZOS)
    image = ImageOps.autocontrast(image, cutoff=0.5, preserve_tone=True)
    image = ImageEnhance.Color(image).enhance(saturation)
    image = image.filter(ImageFilter.UnsharpMask(1.2, 90, 2))

    pixels = (numpy.asarray(image, dtype=float) * (red, 1, 1)).clip(0, 255)
    colours = palette(pixels)
    # Every pixel is a mix of the two colours around its own, and the pattern picks one of them.
    order = numpy.tile(bayer(4), (HEIGHT // 4 + 1, WIDTH // 4 + 1))[:HEIGHT, :WIDTH]
    first = ((pixels[:, :, None] - colours) ** 2).sum(axis=3).argmin(axis=2)
    base = colours[first]
    best = numpy.full((HEIGHT, WIDTH), numpy.inf)
    second, share = first.copy(), numpy.zeros((HEIGHT, WIDTH))
    for index, colour in enumerate(colours):
        way = colour - base
        length = (way**2).sum(axis=2)
        along = ((pixels - base) * way).sum(axis=2) / numpy.maximum(length, 1e-9)
        along = along.clip(0, 0.5)
        error = ((base + way * along[..., None] - pixels) ** 2).sum(axis=2)
        # Two colours that are far apart make a rough pattern.
        error += length * along * (1 - along) * 0.12
        better = error < best
        best[better], second[better], share[better] = error[better], index, along[better]
    chosen = numpy.where(share > order, second, first).astype(numpy.uint8)

    result = Image.fromarray(chosen, "P")
    result.putpalette(colours.round().clip(0, 255).astype(numpy.uint8).tobytes())
    return result


def main():
    folder = Path(sys.argv[1])
    names = sys.argv[2:] or PICTURES
    for name in names:
        source, *options = PICTURES[name]
        picture = redraw(photo(folder, source), *options)
        picture.save(OUTPUT / f"{name}.png", bits=4, optimize=True)
        print(name, (OUTPUT / f"{name}.png").stat().st_size)


main()
