"""Fish, and the waters they live in. The middle stays calm, because the address goes there."""

import numpy

from pixels import *


def light_from_above(s, colour, seed, amount, slant=0.35, bottom=190):
    """Wide beams that get weaker further down."""
    along = X + Y * slant
    random = numpy.random.default_rng(seed)
    beams = numpy.zeros((HEIGHT, WIDTH))
    for _ in range(9):
        at, wide = random.uniform(-20, WIDTH + 60), random.uniform(8, 26)
        beams = numpy.maximum(beams, (1 - numpy.abs(along - at) / wide).clip(0, 1) * random.uniform(0.5, 1))
    s.sprinkle(everything(), colour, beams * (1 - Y / bottom).clip(0, 1) * amount)


def bubbles(s, places, light, dark):
    for x, y, size in places:
        if size < 1:
            s.fill(box(x, y, 1, 1), light)
        elif size < 2:
            s.fill(box(x, y, 2, 2), light)
        else:
            ring = ellipse(x, y, size) & ~ellipse(x, y, size - 1)
            s.fill(ring, dark)
            s.fill(ring & (X + Y < x + y), light)
            s.fill(box(x - size * 0.5, y - size * 0.5, 1, 1), "#FFFFFF")


def clownfish(s, x, y, size, flip=False, turn=0.0):
    at = placed(x, y, size, flip, turn)
    orange = ["#FFC05A", "#FA8B2E", "#E8601F", "#A93A25"]
    line = "#2B1B33"
    down = (Y - y) / (size * 22)

    def fin(points, shade):
        shape = blob(*at(*points))
        s.fill(grown(shape), line)
        s.fill(shape, orange, shade, COARSE_DOTS)

    fin([(-27, -2), (-35, -10), (-42, -10), (-44, 0), (-42, 10), (-35, 10), (-27, 3)], 0.4 + down * 0.6)
    fin([(12, -14), (6, -21), (-3, -20), (-8, -16), (-14, -19), (-21, -15), (-24, -7), (0, -8)], 0.4 + down * 0.4)
    fin([(-6, 13), (-10, 21), (-18, 20), (-22, 10), (-10, 8)], 0.55 + down * 0.2)
    fin([(9, 12), (5, 22), (-1, 24), (-2, 13)], 0.6)
    body = blob(*at((29, 0), (26, -8), (16, -14), (2, -16), (-14, -11), (-28, -4), (-29, 4), (-14, 11), (2, 15), (16, 14), (26, 8)))
    s.fill(grown(body), line)
    s.fill(body, orange, 0.42 + down * 0.75, COARSE_DOTS)
    white = ["#FFFFFF", "#E3EDF2", "#A9BFD6"]
    for points in (
        [(17, -17), (12, -17), (10, -6), (11, 6), (12, 17), (17, 17), (15, 6), (15, -5)],
        [(0, -18), (-9, -18), (-8, -7), (-3, 0), (-8, 8), (-9, 18), (0, 18), (2, 8), (5, 0), (2, -8)],
        [(-23, -12), (-28, -12), (-27, 0), (-28, 12), (-23, 12), (-22, 0)],
    ):
        band = polygon(*at(*curve(points, closed=True)))
        s.fill(grown(band) & body, line)
        s.fill(band & body, white, 0.35 + down * 0.8, COARSE_DOTS)
    fin([(7, 3), (0, 1), (-6, 6), (-5, 12), (2, 13), (8, 9)], 0.25 + down * 0.6)
    (ex, ey), (mx, my), (nx, ny) = at((21, -4), (29, 3), (25, 5))
    s.fill(ellipse(ex, ey, 2.7 * size), "#FFE3A3")
    s.fill(ellipse(ex, ey, 1.9 * size), line)
    s.fill(box(round(ex), round(ey - 1), 1, 1), "#FFFFFF")
    s.fill(stroke([(mx, my), (nx, ny)], 0.8, smooth=False), "#7A2A28")


def anemone(s, x, y, wide, count, seed, high, colours, tip):
    """A bush of soft arms that move with the water."""
    random = numpy.random.default_rng(seed)
    arms = []
    for k in range(count):
        t = random.uniform(-1, 1)
        depth = random.uniform(0, 1)
        arms.append((depth, t))
    for depth, t in sorted(arms):
        x0 = x + t * wide * 0.72
        length = high * (1 - abs(t) ** 2 * 0.45) * (1.15 - depth * 0.55) * random.uniform(0.85, 1.1)
        lean = t * wide * 0.42 + random.uniform(-5, 5)
        bend = random.uniform(-7, 7)
        points = [(x0, y), (x0 + lean * 0.25 + bend, y - length * 0.4), (x0 + lean * 0.7 - bend * 0.5, y - length * 0.78), (x0 + lean + bend * 0.5, y - length)]
        arm = stroke(points, 6, 3.6)
        s.fill(moved(arm, 1, 1) & ~arm, colours[-1])
        s.fill(arm, colours, 0.12 + (1 - depth) * 0.45 + (Y - (y - length)) / length * 0.45, COARSE_DOTS)
        s.fill(arm & edge(arm, -1, 0), colours[0])
        ax, ay = points[-1]
        s.fill(ellipse(ax, ay, 2.9), tip, (Y - ay + 3) / 6, COARSE_DOTS)


def stones(s, line, colours, seed, small=5):
    shape = below(line)
    s.fill(shape, colours, (Y - line) / 46 + (clouds(seed, small * 2, small) - 0.5) * 0.9, COARSE_DOTS)
    s.fill(edge(shape, 0, -1), colours[0])


def anemone_garden():
    """Two clownfish at home in their anemone."""
    s = Scene()
    s.sky(["#218E9E", "#167387", "#115C77", "#104A68", "#123A59"], bottom=220)
    light_from_above(s, "#4FAFB3", 4, 0.45)
    line = ridge([(0, 176), (50, 200), (110, 226), (200, 234), (280, 226), (340, 206), (420, 188)])
    stones(s, line - 16 + rough(3, 21, 8), ["#1B6E86", "#155A76", "#124A68"], 5, 9)
    for x, y, high, lean in ((22, 196, 66, 8), (38, 204, 44, -8), (398, 196, 58, -9), (52, 208, 58, 10), (376, 206, 40, 6)):
        weed = stroke([(x, y + 10), (x + lean, y - high * 0.35), (x - lean * 0.4, y - high * 0.7), (x + lean, y - high)], 5, 1.5)
        s.fill(weed, ["#2C8C86", "#1B6E7A", "#155A70"], (Y - y + high) / high, COARSE_DOTS)
    stones(s, line + rough(6, 13, 4), ["#6D7FA6", "#4B5C8C", "#343F70", "#262C55"], 7)
    pink = ["#FFD3C4", "#F29C9B", "#CC6A86", "#8A4274", "#54305F"]
    anemone(s, 330, 244, 82, 74, 11, 92, pink, ["#FFF6DD", "#FFD3A8"])
    anemone(s, 36, 250, 46, 34, 12, 56, ["#F6EBC2", "#D9CB8E", "#9FA873", "#5F7B69", "#37546A"], ["#FFFFFF", "#D3F0D9"])
    clownfish(s, 288, 154, 1.0, flip=True, turn=10)
    clownfish(s, 104, 196, 0.62, turn=-8)
    # Some arms in front of the big one.
    anemone(s, 322, 256, 62, 26, 21, 66, pink, ["#FFF6DD", "#FFD3A8"])
    bubbles(s, [(78, 150, 4), (86, 132, 2.6), (74, 116, 1), (92, 104, 0), (240, 166, 2.6), (232, 150, 1), (236, 138, 0), (372, 92, 3), (380, 74, 1), (376, 58, 0)], "#BDF0E4", "#5FBFC4")
    return s


def koi(s, x, y, size, turn, pattern, seed, bend=1.0):
    """A koi from above. It swims to the right before it is turned."""
    at = placed(x, y, size, False, turn)
    spine = [(38, 0), (26, 0.8 * bend), (10, 0), (-8, -2.5 * bend), (-24, -1 * bend), (-38, 5 * bend)]
    wide = [3, 8.4, 10, 8.4, 5, 2]
    path = curve(spine)
    girth = numpy.interp(numpy.linspace(0, 1, len(path)), numpy.linspace(0, 1, len(wide)), wide)
    left, right = [], []
    for k, (a, b) in enumerate(path):
        (c, d), (e, f) = path[max(k - 1, 0)], path[min(k + 1, len(path) - 1)]
        length = ((e - c) ** 2 + (f - d) ** 2) ** 0.5
        nx, ny = -(f - d) / length, (e - c) / length
        left.append((a + nx * girth[k], b + ny * girth[k]))
        right.append((a - nx * girth[k], b - ny * girth[k]))
    body = polygon(*at(*(left + right[::-1])))
    body |= blob(*at((30, -7), (39, -4), (41, 0), (39, 4), (30, 7)))
    skin, spots, fin = pattern
    e, f = spine[-1]
    tail = blob(*at((e + 3, f - 1.5), (e - 8, f - 5 + bend * 2), (e - 19, f - 5 + bend * 6), (e - 14, f + 2 + bend * 3), (e - 17, f + 9 + bend * 4), (e - 7, f + 5 + bend * 2), (e + 3, f + 2)))
    fins = blob(*at((21, 8), (13, 18), (5, 20), (9, 9))) | blob(*at((21, -7), (13, -17), (5, -19), (9, -8)))
    fins |= blob(*at((-9, 5), (-15, 12), (-19, 11), (-16, 4))) | blob(*at((-9, -9), (-15, -15), (-19, -13), (-16, -7)))
    whole = body | tail | fins
    s.fill(moved(whole, 7, 9), "#1F6E70")
    s.fill(tail | fins, fin, ((X + Y).astype(int) % 4 < 1) * 0.6 + 0.2, COARSE_DOTS)
    cos, sin = numpy.cos(numpy.radians(turn)), numpy.sin(numpy.radians(turn))
    across = (-(X - x) * sin + (Y - y) * cos) / size
    along = ((X - x) * cos + (Y - y) * sin) / size
    shade = 0.2 + (numpy.abs(across) / 10) ** 2 * 0.7
    s.fill(body, skin, shade, COARSE_DOTS)
    marks = clouds(seed, 13 * size, 11 * size) > 0.52
    for colours, mask in zip(spots, (marks, clouds(seed + 40, 7 * size, 6 * size) > 0.72)):
        s.fill(body & mask & (along < 33) & (along > -34), colours, shade, COARSE_DOTS)
    back = polygon(*at(*curve([(14, 0.6), (4, 1.6), (-10, -1.4), (-14, -2.6), (-4, -2.6), (8, -0.8)], closed=True)))
    s.fill(back, fin[-1])
    s.fill(edge(body, 0, -1), skin[0])
    for side in (-1, 1):
        ((a, b),) = at((33, side * 5.4))
        s.fill(ellipse(a, b, 1.5), "#22303D")
        (c, d), (e, f) = at((39, side * 3), (45, side * 5.5))
        s.fill(stroke([(c, d), (e, f)], 0.7, smooth=False), fin[-1])


def lily(s, x, y, size, gap, flower=False):
    pad = ellipse(x, y, size, size * 0.96)
    angle = numpy.degrees(numpy.arctan2(Y - y, X - x)) % 360
    away = ((X - x) ** 2 + (Y - y) ** 2) ** 0.5
    pad &= ~((numpy.abs((angle - gap + 180) % 360 - 180) < 13) & (away > size * 0.12))
    s.fill(moved(pad, 5, 7), "#1F6E70")
    veins = (numpy.abs((angle - gap) % 30 - 15) < 90 / (away + 4)) & (away > 3)
    s.fill(pad, ["#BFD878", "#8DBB5C", "#5C9750", "#3C7650"], 0.45 + (Y - y) / size * 0.28 + (X - x) / size * 0.2, COARSE_DOTS)
    s.fill(pad & veins, "#A9CB6B")
    s.fill(edge(pad, 1, 0) | edge(pad, 0, 1), "#2F6350")
    s.fill(edge(pad, -1, 0) | edge(pad, 0, -1), "#DDEB9E")
    if flower:
        for ring, count, colours in ((8.5, 8, ["#F7B4C4", "#E07F9F"]), (5.5, 7, ["#FFE3E6", "#F7B4C4"]), (3, 5, ["#FFFFFF", "#FFE3E6"])):
            for k in range(count):
                turn = numpy.radians(k * 360 / count + ring * 9)
                a, b = x + numpy.cos(turn) * ring * 0.62, y - 2 + numpy.sin(turn) * ring * 0.62
                petal = ellipse(a, b, ring * 0.42)
                s.fill(grown(petal), "#C2668A")
                s.fill(petal, colours, (Y - b) / ring + 0.4, COARSE_DOTS)
        s.fill(ellipse(x, y - 2, 2.2), "#FFD05E")


def koi_pond():
    """Koi between water lilies, seen from above."""
    s = Scene()
    middle = ((X - 210) / 250) ** 2 + ((Y - 96) / 190) ** 2
    s.fill(everything(), ["#8AD0B8", "#66BBAB", "#45A39D", "#338B8D", "#28777E"], middle * 0.95 + (clouds(3, 60, 34) - 0.5) * 0.5)
    pebbles = numpy.random.default_rng(4)
    for _ in range(150):
        x, y = pebbles.uniform(0, WIDTH), pebbles.uniform(0, HEIGHT)
        if middle[int(y), int(x)] > 0.5:
            stone = ellipse(x, y, pebbles.uniform(3, 7), pebbles.uniform(2, 4.5))
            s.fill(stone, ["#3E9493", "#2B7C82"], (Y - y + 3) / 7, COARSE_DOTS)
    for x, y, first in ((252, 176, 7), (118, 44, 6), (62, 126, 5)):
        for k in range(3):
            r = first + k * 9
            ring = ellipse(x, y, r, r * 0.8) & ~ellipse(x, y, r - 1.2, r * 0.8 - 1.2)
            s.fill(ring & ((X + Y * 2).astype(int) % (2 + k * 2) < 2), "#BFEBD3")
    red = ["#FF9A5C", "#EE5E33", "#B93A2E"]
    black = ["#5A6276", "#2F3447", "#1F2233"]
    white = ["#FFFFFF", "#F6EFE4", "#CFCFD6"]
    clear = ["#FFFFFF", "#D9E9E2"]
    koi(s, 336, 176, 1.25, -148, (white, (red, black), clear), 9, -1)
    koi(s, 98, 190, 1.2, -32, (["#FFC46B", "#F58A34", "#C4552B"], (["#FFF2DC", "#F9D9B4", "#D9A78A"],), ["#FFD9A0", "#F2A65C"]), 31, 1)
    koi(s, 366, 76, 0.86, 104, (["#FFE49A", "#F2BE4E", "#BF8636"], (), ["#FFEFC4", "#EBC777"]), 3, 1)
    koi(s, 212, 222, 0.92, 176, (white, (red,), clear), 16, 1)
    koi(s, 58, 74, 0.7, 62, (["#6F7A90", "#434B61", "#2A2F42"], (["#FF9A5C", "#EE5E33", "#B93A2E"],), ["#8C97A8", "#5A6276"]), 7, -1)
    lily(s, 32, 226, 27, 300)
    lily(s, 74, 246, 17, 200, True)
    lily(s, 16, 186, 15, 40)
    lily(s, 400, 132, 21, 160)
    lily(s, 398, 226, 30, 220, True)
    lily(s, 352, 246, 17, 280)
    lily(s, 402, 22, 25, 130)
    lily(s, 20, 20, 23, 30, True)
    lily(s, 60, 6, 14, 100)
    leaf = [(286, 232), (150, 132), (308, 30)]
    for x, y in leaf:
        shape = blob((x - 7, y + 2), (x - 1, y - 4), (x + 8, y - 5), (x + 3, y + 3))
        s.fill(moved(shape, 2, 3), "#338B8D")
        s.fill(shape, ["#F6A552", "#D96B3B"], (X - x + 7) / 15, COARSE_DOTS)
    return s


def small_fish(s, x, y, size, colours, flip=False):
    at = placed(x, y, size, flip)
    shape = blob(*at((6, 0), (2, -2.6), (-3, -1.6), (-6, 0), (-3, 1.6), (2, 2.6))) | polygon(*at((-5, 0), (-9, -3), (-9, 3)))
    s.fill(shape, colours, (Y - y + 3 * size) / (6 * size), COARSE_DOTS)


def manta():
    """A manta ray glides through the deep with a school of fish."""
    s = Scene()
    s.sky(["#2F97C8", "#1C73AE", "#185A9B", "#174584", "#142F62", "#101F45"], bottom=250, curve=0.85)
    light_from_above(s, "#6DB9DB", 9, 0.65, 0.5, 220)
    surface = Y < 9 + rough(4, 14, 4)
    s.sprinkle(surface, "#C9F1F2", 0.8 - Y / 16, COARSE_DOTS)

    # A whale shark far away.
    x, y = 96, 158
    shark = blob((x - 66, y + 2), (x - 60, y - 7), (x - 30, y - 12), (x + 10, y - 9), (x + 50, y - 2), (x + 62, y), (x + 40, y + 5), (x, y + 9), (x - 40, y + 9))
    shark |= polygon((x - 6, y - 9), (x + 6, y - 21), (x + 10, y - 8)) | polygon((x - 26, y + 6), (x - 12, y + 24), (x - 8, y + 7))
    shark |= polygon((x + 54, y), (x + 76, y - 19), (x + 68, y), (x + 74, y + 13))
    s.fill(shark, ["#2A74B4", "#1E5B9C", "#1B4C8A"], (Y - y + 12) / 24)
    spots = shark & (X.astype(int) % 6 < 1) & (Y.astype(int) % 4 < 1) & (Y < y + 3) & (X > x - 48)
    s.fill(spots, "#5A9FD0")

    # The ray, seen from above. It swims up to the left, and its left wing is further away.
    x, y, turn = 300, 158, -52
    at = placed(x, y, 1.0, False, turn)
    front = [(0, -25), (12, -24), (26, -17), (48, -7), (70, 8), (84, 27)]
    back = [(84, 27), (66, 18), (44, 17), (24, 24), (9, 35), (0, 37)]
    right = curve(front) + curve(back)
    left = [(-a * 0.86, b * 1.02 - abs(a) * 0.1) for a, b in right]
    wing = polygon(*at(*right, *left[::-1]))
    tail = stroke(at((0, 34), (3, 56), (-3, 80), (4, 104)), 3, 0.8)
    horns = blob(*at((5, -22), (8, -33), (13, -40), (17, -36), (15, -26), (13, -19)))
    horns |= blob(*at((-5, -22), (-8, -33), (-12, -40), (-16, -36), (-14, -26), (-12, -19)))
    s.fill(grown(tail), "#122347")
    s.fill(tail, "#5A8ABD")
    s.fill(grown(wing | horns), "#122347")
    cos, sin = numpy.cos(numpy.radians(turn)), numpy.sin(numpy.radians(turn))
    across, along = (X - x) * cos + (Y - y) * sin, -(X - x) * sin + (Y - y) * cos
    deep = ["#6D9FCB", "#4478AE", "#2D5A92", "#1F4278", "#182E58"]
    s.fill(horns, deep, 0.25 + (along + 40) / 40, COARSE_DOTS)
    fold = numpy.exp(-((numpy.abs(across) - 25) / 13) ** 2) * 0.24
    light = 0.62 - across / 230 + fold - numpy.exp(-((across / 9) ** 2)) * 0.36 + (clouds(6, 14, 11) - 0.5) * 0.25
    s.fill(wing, deep, light, COARSE_DOTS)
    s.fill(edge(wing, 0, -1), "#A9DDEB")
    # The white patches on its shoulders, its eyes, and the dark mouth between the horns.
    for side in (-1, 1):
        patch = blob(*at(*((side * a * (1 if side > 0 else 0.88), b) for a, b in ((7, -13), (18, -14), (34, -5), (46, 5), (33, 5), (20, 0), (10, -4)))))
        s.fill(patch & wing, ["#F2FAF6", "#C3E2EC", "#8FBBDB"], 0.15 + (numpy.abs(across) - 8) / 44, COARSE_DOTS)
        ((ex, ey),) = at((side * 14.5, -20))
        s.fill(ellipse(ex, ey, 1.8), "#0D1833")
    s.fill(stroke(at((-6, -24), (0, -22), (6, -24)), 2), "#0D1833")
    s.fill(polygon(*at((-1.5, 24), (0, 14), (1.5, 24), (0, 30))), "#A9DDEB")

    random = numpy.random.default_rng(3)
    for k in range(46):
        t = random.uniform(0, 1)
        a = 20 + t * 170 + random.normal(0, 8)
        b = 224 - numpy.sin(t * 3) * 24 + random.normal(0, 8)
        small_fish(s, a, b, random.uniform(0.7, 1.25), ["#D3F0F2", "#7FB9D9", "#3C74AE"])
    for a, b in ((352, 40), (372, 52), (384, 36), (398, 58), (24, 60), (42, 72), (18, 84)):
        small_fish(s, a, b, 0.9, ["#A9DDEB", "#4E97C9"], True)
    floor = 246 + rough(8, 26, 5) + ridge([(0, -6), (100, 6), (300, 6), (420, -10)])
    stones(s, floor, ["#1B3563", "#14274F", "#0D1A38"], 9)
    bubbles(s, [(232, 196, 2.6), (226, 184, 1), (230, 172, 0), (396, 180, 3), (404, 164, 1)], "#C9F1F2", "#4E97C9")
    return s


def tang(s, x, y, size, flip=False, turn=0.0):
    """A yellow tang."""
    at = placed(x, y, size, flip, turn)
    yellow = ["#FFF59A", "#FFDF3D", "#F2B624", "#C07F2A"]
    down = (Y - y) / (size * 26)
    tail = blob(*at((-20, -3), (-31, -11), (-35, -11), (-31, 0), (-35, 11), (-31, 11), (-20, 3)))
    fins = blob(*at((16, -9), (8, -22), (-4, -27), (-18, -20), (-21, -6), (0, -5))) | blob(*at((8, 10), (0, 23), (-12, 24), (-20, 14), (-20, 4), (0, 5)))
    s.fill(grown(tail | fins), "#8A5A34")
    rays = ((X - x) * (1 if flip else -1) + (Y - y) * 0.4).astype(int) % 4 < 1
    s.fill(tail | fins, yellow, 0.5 + down * 0.3 + rays * 0.25, COARSE_DOTS)
    body = blob(*at((33, 6), (27, 0), (20, -9), (6, -16), (-10, -12), (-21, -3), (-21, 3), (-10, 11), (6, 14), (20, 11), (28, 8)))
    s.fill(body, yellow, 0.4 + down * 0.75, COARSE_DOTS)
    side = blob(*at((8, 1), (0, -2), (-6, 2), (-3, 8), (5, 7)))
    s.fill(side, yellow[2])
    s.fill(edge(side, 0, -1), yellow[0])
    (ex, ey), (tx, ty) = at((20, -2), (-22, 0))
    s.fill(ellipse(ex, ey, 2.4 * size), "#FFFFFF")
    s.fill(ellipse(ex, ey, 1.7 * size), "#2B2238")
    s.fill(stroke([(tx - 3, ty), (tx + 3, ty)], 1.6, smooth=False), "#FFFFFF")


def butterflyfish(s, x, y, size, flip=False, turn=0.0):
    """A copperband butterflyfish."""
    at = placed(x, y, size, flip, turn)
    sign = -1 if flip else 1
    down = (Y - y) / (size * 26)
    silver, copper = ["#FFFFFF", "#EDEFEA", "#BFC9D6"], ["#FFC24F", "#F0912E", "#B85F2C"]
    tail = blob(*at((-20, -4), (-29, -8), (-33, -7), (-32, 0), (-33, 7), (-29, 8), (-20, 4)))
    fins = blob(*at((12, -13), (2, -23), (-10, -28), (-22, -22), (-24, -8), (0, -6))) | blob(*at((10, 12), (0, 21), (-12, 26), (-22, 20), (-24, 7), (0, 5)))
    body = blob(*at((42, 5), (31, 2), (23, -5), (10, -14), (-8, -15), (-21, -6), (-21, 6), (-8, 14), (10, 13), (22, 9), (31, 6)))
    whole = body | tail | fins
    s.fill(grown(whole), "#4A3A5C")
    s.fill(whole, silver, 0.35 + down * 0.7, COARSE_DOTS)
    along = ((X - x) * sign + (Y - y) * 0.12) / size
    bend = ((Y - y) / (size * 26)) ** 2 * 5
    for left, right in ((17, 22), (3, 9), (-12, -6), (-22, -18)):
        band = whole & (along + bend > left) & (along + bend < right)
        s.fill(band, copper, 0.35 + down * 0.6, COARSE_DOTS)
        s.fill(whole & (numpy.abs(along + bend - left) < 0.6 / size) | whole & (numpy.abs(along + bend - right) < 0.6 / size), "#8A4A34")
    s.fill(tail & (along < -28) & (along > -31), copper[0])
    (ex, ey), (dx, dy) = at((19.5, -3), (-15, -17))
    s.fill(ellipse(ex, ey, 1.9 * size), "#2B2238")
    s.fill(box(round(ex), round(ey) - 1, 1, 1), "#FFFFFF")
    s.fill(ellipse(dx, dy, 3.3 * size), "#CFE6F2")
    s.fill(ellipse(dx, dy, 2.4 * size), "#2B2238")


def branches(s, x, y, size, turn, depth, colours, seed):
    """A coral that grows like a small tree."""
    random = numpy.random.default_rng(seed)
    lines = []

    def grow(x, y, length, turn, wide, depth):
        a = x + numpy.cos(numpy.radians(turn)) * length
        b = y + numpy.sin(numpy.radians(turn)) * length
        lines.append(((x, y), (a, b), wide))
        if depth:
            for way in (-1, 1):
                grow(a, b, length * random.uniform(0.68, 0.88), turn + way * random.uniform(16, 36), wide * 0.8, depth - 1)

    grow(x, y, size, turn, size * 0.42, depth)
    whole = numpy.zeros((HEIGHT, WIDTH), dtype=bool)
    for a, b, wide in lines:
        whole |= stroke([a, b], wide, wide * 0.9, smooth=False)
    s.fill(grown(whole), colours[-1])
    top = min(b for _, (_, b), _ in lines)
    s.fill(whole, colours[:-1], (Y - top) / (y - top) * 0.8 + edge(whole, 1, 0) * 0.3, COARSE_DOTS)
    s.fill(edge(whole, -1, 0), colours[0])


def reef():
    """A sunny reef with yellow tangs and butterflyfish."""
    s = Scene()
    s.sky(["#CDF1E4", "#A3E2DC", "#70CBD2", "#48AFC6", "#3090B4"], bottom=226, curve=0.8)
    light_from_above(s, "#EFFCEB", 12, 0.8, 0.4, 210)
    back = 188 + rough(3, 30, 13) + ridge([(0, -34), (90, 6), (210, 22), (320, 8), (420, -40)])
    s.fill(below(back), ["#5DB6C6", "#469FB9"], (Y - back) / 40 + (clouds(4, 14, 7) - 0.5) * 0.7)
    second = 210 + rough(5, 22, 9) + ridge([(0, -34), (80, 0), (210, 14), (340, 2), (420, -40)])
    stones(s, second, ["#6C93BC", "#4F73A6", "#3F5A8E"], 6, 7)

    pink = ["#FFC3BD", "#F58C93", "#CF5E7E", "#7E3A67"]
    violet = ["#D9BDF0", "#A888D3", "#7860AE", "#443A78"]
    orange = ["#FFDC9C", "#FBAF5C", "#DE7A3F", "#8A4340"]
    branches(s, 30, 206, 19, -84, 4, violet, 5)
    branches(s, 392, 200, 21, -98, 4, pink, 8)
    branches(s, 92, 236, 13, -92, 3, orange, 3)
    branches(s, 326, 236, 13, -80, 3, violet, 12)

    front = 232 + rough(9, 16, 5) + ridge([(0, -26), (70, 0), (210, 10), (350, 0), (420, -24)])
    stones(s, front, ["#B39AAE", "#8A708F", "#654F78", "#43365C"], 11, 5)

    def brain(x, y, wide, high, colours, seed):
        shape = ellipse(x, y, wide, high) & (Y < y + 4)
        waves = numpy.sin((X + numpy.sin(Y * 0.7 + seed) * 2.4) * 1.5) > 0.1
        s.fill(shape, colours, 0.45 + (Y - y + high) / high * 0.4 - (X - x) / wide * -0.15 - waves * 0.3, COARSE_DOTS)
        s.fill(edge(shape, 0, -1), colours[0])

    def tubes(x, y, colours, sizes):
        for at, high, wide in sizes:
            s.fill(box(x + at, y - high, wide, high), colours, (X - x - at) / wide, COARSE_DOTS)
            s.fill(ellipse(x + at + wide / 2, y - high, wide / 2 + 0.6, 2.4), colours[0])
            s.fill(ellipse(x + at + wide / 2, y - high, wide / 2 - 1, 1.4), colours[-1])

    brain(142, 244, 25, 17, ["#D8EFA5", "#9CCB7B", "#5C9C70", "#33685F"], 1)
    brain(282, 246, 21, 13, orange, 3)
    tubes(44, 238, ["#FFE58A", "#F2BC4C", "#C08039", "#6E4538"], ((0, 25, 8), (9, 35, 9), (19, 19, 8)))
    tubes(362, 240, ["#A5E8DB", "#5CC2BC", "#2F8C99", "#205A70"], ((0, 21, 8), (9, 32, 9), (19, 25, 8), (28, 13, 7)))
    for x, y, r in ((212, 254, 12), (230, 256, 9), (182, 256, 9)):
        for turn in range(200, 345, 18):
            a, b = x + numpy.cos(numpy.radians(turn)) * r * 1.3, y + numpy.sin(numpy.radians(turn)) * r * 1.3
            s.fill(stroke([(x, y), (a, b)], 2.4, 1.4, smooth=False), pink[1])
            s.fill(box(round(a) - 1, round(b) - 1, 2, 2), pink[0])

    tang(s, 318, 160, 1.12, True, 4)
    tang(s, 354, 124, 0.72, True, -4)
    tang(s, 276, 196, 0.62, True, 8)
    butterflyfish(s, 92, 166, 1.02, False, -4)
    butterflyfish(s, 144, 200, 0.62, False, 6)
    random = numpy.random.default_rng(7)
    for _ in range(20):
        small_fish(s, random.normal(66, 18), random.normal(78, 13), random.uniform(0.6, 0.95), ["#FFB36B", "#E8683F"])
    bubbles(s, [(222, 206, 2.6), (228, 192, 1), (222, 180, 0), (384, 84, 2.6), (378, 70, 1)], "#FFFFFF", "#8FD9DE")
    return s


SCENES = {"clownfish": anemone_garden, "koi": koi_pond, "manta-ray": manta, "reef": reef}
