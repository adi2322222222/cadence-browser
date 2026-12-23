"""What every scene is made of: shapes on a small grid, filled with a few colours and dots.

A shape is a mask, one true or false for each dot of the grid. A shade says how light each dot is,
from 0 to 1. Where a shade lies between two colours, a fixed pattern mixes them.
"""

import numpy
from PIL import Image, ImageDraw

WIDTH, HEIGHT = 420, 256
Y, X = numpy.mgrid[0:HEIGHT, 0:WIDTH].astype(float)
# Shapes are drawn larger first, so that slopes and curves have clean steps.
LARGER = 4


def _bayer(size):
    order = numpy.zeros((1, 1))
    while len(order) < size:
        order = numpy.block([[4 * order, 4 * order + 2], [4 * order + 3, 4 * order + 1]])
    return (order + 0.5) / order.size


DOTS = numpy.tile(_bayer(8), (HEIGHT // 8 + 1, WIDTH // 8 + 1))[:HEIGHT, :WIDTH]
COARSE_DOTS = numpy.tile(_bayer(4), (HEIGHT // 4 + 1, WIDTH // 4 + 1))[:HEIGHT, :WIDTH]


def colour(text):
    return tuple(int(text[i : i + 2], 16) for i in (1, 3, 5))


class Scene:
    def __init__(self):
        self.dots = numpy.zeros((HEIGHT, WIDTH, 3), dtype=numpy.uint8)

    def fill(self, mask, colours, shade=0.0, dots=DOTS):
        """Colours the mask. With several colours, the shade goes from the first to the last."""
        if isinstance(colours, str):
            colours = [colours]
        ramp = numpy.array([colour(c) for c in colours], dtype=numpy.uint8)
        level = numpy.clip(numpy.broadcast_to(shade, mask.shape), 0, 1) * (len(ramp) - 1)
        index = numpy.floor(level)
        index = (index + (level - index > dots)).astype(int)
        self.dots[mask] = ramp[index][mask]

    def sprinkle(self, mask, colours, amount, dots=DOTS):
        """Puts single dots of one colour over what is there, as many as the amount says."""
        self.fill(mask & (numpy.broadcast_to(amount, mask.shape) > dots), colours)

    def sky(self, colours, top=0, bottom=HEIGHT, curve=1.0):
        self.fill(everything(), colours, ((Y - top) / (bottom - top)).clip(0, 1) ** curve)

    def picture(self):
        colours, index = numpy.unique(self.dots.reshape(-1, 3), axis=0, return_inverse=True)
        assert len(colours) <= 256, len(colours)
        image = Image.fromarray(index.reshape(HEIGHT, WIDTH).astype(numpy.uint8), "P")
        image.putpalette(colours.tobytes())
        return image


def everything():
    return numpy.ones((HEIGHT, WIDTH), dtype=bool)


def _shape(draw):
    image = Image.new("L", (WIDTH * LARGER, HEIGHT * LARGER))
    draw(ImageDraw.Draw(image))
    image = image.resize((WIDTH, HEIGHT), Image.Resampling.BOX)
    return numpy.asarray(image) >= 128


def _larger(points):
    return [((x + 0.0) * LARGER, (y + 0.0) * LARGER) for x, y in points]


def polygon(*points):
    return _shape(lambda draw: draw.polygon(_larger(points), fill=255))


def box(left, top, width, height):
    return (X >= left) & (X < left + width) & (Y >= top) & (Y < top + height)


def ellipse(x, y, across, down=None):
    down = across if down is None else down
    return ((X + 0.5 - x) / across) ** 2 + ((Y + 0.5 - y) / down) ** 2 <= 1


def curve(points, closed=False, steps=12):
    """A smooth line through the points."""
    points = [numpy.array(p, dtype=float) for p in points]
    count = len(points)
    result = []
    for i in range(count if closed else count - 1):
        if closed:
            a, b, c, d = (points[(i + k) % count] for k in (-1, 0, 1, 2))
        else:
            a, b, c, d = (points[min(max(i + k, 0), count - 1)] for k in (-1, 0, 1, 2))
        for t in numpy.arange(steps) / steps:
            result.append(
                0.5
                * (2 * b + (c - a) * t + (2 * a - 5 * b + 4 * c - d) * t**2 + (3 * b - a - 3 * c + d) * t**3)
            )
    if not closed:
        result.append(points[-1])
    return [tuple(p) for p in result]


def blob(*points):
    return polygon(*curve(points, closed=True))


def stroke(points, width, end=None, smooth=True):
    """A line that can get thinner or wider towards its end."""
    points = curve(points) if smooth else points
    end = width if end is None else end

    def draw(canvas):
        count = max(len(points) - 1, 1)
        for i, (a, b) in enumerate(zip(points, points[1:])):
            steps = int(max(abs(b[0] - a[0]), abs(b[1] - a[1])) * 2) + 1
            for k in range(steps + 1):
                t = k / steps
                x, y = a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t
                r = (width + (end - width) * (i + t) / count) / 2
                box = [(x - r) * LARGER, (y - r) * LARGER, (x + r) * LARGER, (y + r) * LARGER]
                canvas.ellipse(box, fill=255)

    return _shape(draw)


def below(line):
    """Everything under a height for each column."""
    return Y >= line


def ridge(points):
    """A height for each column, straight between the points."""
    xs, ys = zip(*points)
    return numpy.interp(numpy.arange(WIDTH), xs, ys)


def rough(seed, size, strength=1.0):
    """Smooth random heights for each column, from minus to plus the strength."""
    random = numpy.random.default_rng(seed)
    knots = random.uniform(-1, 1, WIDTH // size + 3)
    at = numpy.arange(WIDTH) / size
    i, t = at.astype(int), at % 1
    t = t * t * (3 - 2 * t)
    return (knots[i] * (1 - t) + knots[i + 1] * t) * strength


def clouds(seed, across, down):
    """Smooth random shades over the whole grid, from 0 to 1."""
    random = numpy.random.default_rng(seed)
    knots = random.uniform(0, 1, (int(HEIGHT / down) + 3, int(WIDTH / across) + 3))
    x, y = X / across, Y / down
    i, j = x.astype(int), y.astype(int)
    s, t = x % 1, y % 1
    s, t = s * s * (3 - 2 * s), t * t * (3 - 2 * t)
    top = knots[j, i] * (1 - s) + knots[j, i + 1] * s
    bottom = knots[j + 1, i] * (1 - s) + knots[j + 1, i + 1] * s
    return top * (1 - t) + bottom * t


def moved(mask, right, down):
    result = numpy.zeros_like(mask)
    height, width = mask.shape
    source = mask[max(-down, 0) : height - max(down, 0), max(-right, 0) : width - max(right, 0)]
    result[max(down, 0) : height + min(down, 0), max(right, 0) : width + min(right, 0)] = source
    return result


def edge(mask, right, down):
    """The dots of the mask whose neighbour on that side is outside it."""
    return mask & ~moved(mask, -right, -down)


def grown(mask, by=1):
    for _ in range(by):
        mask = mask | moved(mask, 1, 0) | moved(mask, -1, 0) | moved(mask, 0, 1) | moved(mask, 0, -1)
    return mask


def placed(x, y, size=1.0, flip=False, turn=0.0):
    """Turns the points of a small drawing around its middle and puts them into the scene."""
    cos, sin = numpy.cos(numpy.radians(turn)), numpy.sin(numpy.radians(turn))

    def place(*points):
        result = []
        for a, b in points:
            a, b = a * size, b * size
            a, b = a * cos - b * sin, a * sin + b * cos
            result.append((x + (-a if flip else a), y + b))
        return result

    return place


def art(rows, x, y, scene, colours):
    """Draws a small picture made of letters. Each letter stands for a colour."""
    for down, row in enumerate(rows):
        for right, letter in enumerate(row):
            if letter in colours and 0 <= x + right < WIDTH and 0 <= y + down < HEIGHT:
                scene.dots[y + down, x + right] = colour(colours[letter])
