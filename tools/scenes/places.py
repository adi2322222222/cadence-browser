"""Famous places. The middle stays calm, because the address goes there."""

import numpy

from pixels import *


def giza():
    """Three pyramids behind the dunes, the Sphinx, and a caravan."""
    s = Scene()
    s.sky(["#8FBFC0", "#B4CFBF", "#DCDDBB", "#F3DDB0", "#F6CF9A"], bottom=182)
    s.fill(ellipse(96, 146, 25), ["#E8785A", "#D9583C"], (Y - 122) / 48)
    haze = (Y > 150) & ellipse(96, 146, 25)
    s.sprinkle(haze, "#F6CF9A", (Y - 150) / 34, COARSE_DOTS)

    def pyramid(x, top, half, base, light, dark, corner):
        """The sun is on the left, so the left side is light. The corner is between the sides."""
        left, right, front = (x - half, base), (x + half, base), (x + corner, base)
        courses = (Y % 4 < 1) * 0.35
        lit = polygon((x, top), left, front)
        s.fill(lit, light, 0.25 + (Y - top) / (base - top) * 0.45 + courses, COARSE_DOTS)
        shaded = polygon((x, top), front, right)
        s.fill(shaded & ~lit, dark, 0.35 + (Y - top) / (base - top) * 0.4 - courses, COARSE_DOTS)

    pyramid(222, 143, 42, 190, ["#EDBE84", "#DDA468"], ["#A9714F", "#BE8459"], 14)
    pyramid(338, 88, 108, 194, ["#F2C78A", "#E3AC6C", "#CF9157"], ["#8C5745", "#A66C4C"], 26)
    # The smooth stones that are left at the top.
    s.fill(polygon((338, 88), (323, 103), (328, 107), (334, 103), (339, 109), (343, 105)), "#FBE3B4")
    s.fill(polygon((338, 88), (343, 105), (349, 109), (354, 104)), "#B98262")

    far = 188 + rough(3, 46, 4)
    s.fill(below(far), ["#EFC48A", "#E2AC6E"], (Y - far) / 26)
    s.sprinkle(below(far) & ~below(far + 1), "#FBE0AE", 0.9)

    # The Sphinx, seen from the side, looks towards the sun.
    x, y = 236, 178
    body = polygon(
        (x + 8, y + 32), (x + 10, y + 12), (x + 22, y + 9), (x + 60, y + 13), (x + 84, y + 11), (x + 94, y + 20), (x + 96, y + 32)
    )
    s.fill(body, ["#E2A868", "#C98A53", "#A26A47"], (X - x) / 150 + (Y - y - 8) / 50 + (Y % 5 < 1) * 0.2, COARSE_DOTS)
    paw = blob((x - 22, y + 32), (x - 23, y + 27), (x - 16, y + 25), (x + 14, y + 25), (x + 14, y + 33))
    s.fill(paw, ["#EDB878", "#C98A53"], (Y - y - 24) / 9, COARSE_DOTS)
    cloth = polygon((x + 1, y - 12), (x + 6, y - 17), (x + 16, y - 17), (x + 22, y - 10), (x + 27, y + 11), (x + 7, y + 14), (x + 6, y + 2))
    s.fill(cloth, ["#C98A53", "#A26A47", "#8C5745"], (X - x) / 34 + (Y % 3 < 1) * 0.35, COARSE_DOTS)
    face = polygon((x + 2, y - 12), (x + 10, y - 13), (x + 12, y + 3), (x + 7, y + 7), (x + 2, y + 5), (x + 1, y - 1), (x - 1, y - 3), (x + 1, y - 7))
    s.fill(face, "#F2C78A")
    s.fill(box(x + 3, y - 8, 3, 1) | box(x + 2, y + 2, 4, 1), "#8C5745")
    s.fill(box(x + 7, y - 6, 2, 5), "#E3AC6C")

    near = 206 + rough(8, 70, 9) + ridge([(0, -10), (120, 6), (300, 6), (420, -12)])
    s.fill(below(near), ["#EDB97C", "#DB9B5E", "#C27D4B"], (Y - near) / 60 + rough(21, 40, 0.1), COARSE_DOTS)
    s.fill(below(near) & ~below(near + 1), "#FBDCA6")
    front = 232 + ridge([(0, 8), (90, -8), (200, 10), (330, 14), (420, -2)]) + rough(5, 30, 2)
    s.fill(below(front), ["#C27D4B", "#A5633F", "#8C5038"], (Y - front) / 34 + (X - 90) / 900, COARSE_DOTS)
    s.fill(below(front) & ~below(front + 1), "#E3A768")

    camel = [
        "......................",
        ".........oo...........",
        ".........oo...........",
        "........rrrr......bb..",
        ".......rrrrrr....bbbb.",
        "......bbrrrrbb...bb...",
        ".....bbbbrrbbbb..bb...",
        "....bbbbbbbbbbbbbbb...",
        "....bbbbbbbbbbbbbb....",
        "...b.bbbbbbbbbbbb.....",
        "...b.bbb......bbb.....",
        ".....bb........bb.....",
        ".....b.b......b.b.....",
        ".....b.b......b.b.....",
        ".....b..b.....b..b....",
        ".....b..b.....b..b....",
    ]
    camel = [row[::-1] for row in camel]
    for at, seat in ((66, "#D9583C"), (94, "#2F7C80"), (121, "#D9583C")):
        ground = int(near[at + 10])
        art(camel, at, ground - 14, s, {"b": "#5E3833", "o": "#3F2730", "r": seat})
    return s


def fuji():
    """Mount Fuji over the lake at dawn, with a pagoda and a cherry tree."""
    s = Scene()
    s.sky(["#A9C9DE", "#C5D4DF", "#E4DAD9", "#F6D9CC", "#F9CDBB"], bottom=186)
    for y, x, wide, seed in ((132, 90, 60, 4), (146, 330, 74, 5), (120, 380, 40, 6)):
        cloud = numpy.abs(Y - y) < 3.2 * (1 - ((X - x) / wide) ** 2) + rough(seed, 7, 1.2)
        s.fill(cloud & (numpy.abs(X - x) < wide), ["#FFF1E6", "#FBE0D3"], (Y - y + 3) / 6)

    # The mountain. Its sides get flatter further down.
    top, foot, middle = 111, 190, 226
    away = numpy.abs(X - middle)
    slope = top + 79 * ((away - 12).clip(0) / 150) ** 0.72
    slope = numpy.where(away < 12, top + numpy.array([1, 0, 1, 2, 1, 0, 1, 1])[(X.astype(int) // 3) % 8], slope)
    mountain = (Y >= slope) & (Y < foot)
    light = 0.62 - (X - middle) / 210 + (clouds(12, 5, 26) - 0.5) * 0.5
    s.fill(mountain, ["#4B5C86", "#5F719B", "#7C8BB0", "#9AA5C2"], light + (Y - 160) / 160, COARSE_DOTS)
    drips = 134 + rough(31, 5, 11) + rough(32, 11, 5)
    snow = mountain & (Y < drips)
    s.fill(snow, ["#B9C6DF", "#DDE4EF", "#FFFFFF"], 0.75 - (X - middle) / 60 + (clouds(13, 4, 18) - 0.5) * 0.7, COARSE_DOTS)
    s.sprinkle(mountain & (Y > 168), "#E9D5D6", (Y - 166) / 40)

    hills = 183 + rough(40, 24, 4) + ridge([(0, -8), (120, 2), (300, 2), (420, -9)])
    s.fill(below(hills), ["#5E7894", "#506886"], (Y - hills) / 10)
    shore = 191 + rough(41, 12, 1.5)
    s.fill(below(shore), ["#35506A", "#2D445E"], 0.4)
    trees = below(shore - 3 + rough(42, 3, 2.4)) & ~below(shore + 3)
    s.fill(trees, "#35506A")

    # The lake, with the mountain upside down in it.
    water = Y >= 196
    s.fill(water, ["#EFC9BE", "#D9C6CC", "#AFBFD2", "#8FABC6"], (Y - 196) / 60)
    mirror = 392 - Y
    wobble = numpy.round(numpy.sin(Y * 1.3) * (Y - 194) / 16)
    away = numpy.abs(X + wobble - middle)
    slope = top + 79 * ((away - 12).clip(0) / 150) ** 0.72
    image = water & (mirror >= slope)
    s.fill(image, ["#7487AB", "#8D9DBD"], 0.5 + (Y - 210) / 90, COARSE_DOTS)
    s.fill(image & (mirror < 139), ["#DDE4EF", "#C3CFE2"], (Y - 240) / 20, COARSE_DOTS)
    streaks = water & ((Y.astype(int) * 7 + (X // 23).astype(int) * 5) % 11 == 0) & (clouds(17, 18, 2) > 0.56)
    s.fill(streaks, "#F8DCCF")
    s.fill(water & (Y < 198), "#F8DCCF")

    # The pagoda.
    x, base = 62, 222
    s.fill(below(ridge([(0, 214), (60, 216), (104, 226), (136, 246), (150, 256), (420, 300)]) + rough(50, 6, 1.5)), ["#3E5B57", "#2F4A4B"], (Y - 214) / 34, COARSE_DOTS)
    wide = 23
    for floor in range(5):
        y = base - 6 - floor * 17
        half = wide - floor * 2.4
        s.fill(box(x - half + 8, y - 9, half * 2 - 16, 13), ["#D5493A", "#A93434"], (X - x + half) / (half * 2))
        for post in numpy.arange(x - half + 9, x + half - 9, 5):
            s.fill(box(round(post), y - 7, 2, 7), "#F7D9B8")
        s.fill(box(x - half + 4, y + 1, half * 2 - 8, 2), "#F0A35C")
        roof = polygon((x - half - 3, y - 8), (x - half + 7, y - 13), (x - half + 11, y - 16), (x + half - 11, y - 16), (x + half - 7, y - 13), (x + half + 3, y - 8), (x + half - 1, y - 6), (x - half + 1, y - 6))
        s.fill(roof, ["#4D5F78", "#33425E"], (X - x + half) / (half * 2), COARSE_DOTS)
        s.fill(edge(roof, 0, 1), "#263350")
        s.fill(edge(roof, 0, -1), "#7E8FA6")
    s.fill(box(x - 1, base - 118, 2, 28), "#33425E")
    for ring in range(5):
        s.fill(box(x - 3, base - 111 + ring * 4, 6, 1), "#33425E")

    # The cherry tree comes in from the right.
    wood = stroke([(424, 60), (396, 52), (372, 58), (348, 50), (330, 54)], 6, 1.5)
    wood |= stroke([(396, 52), (384, 36), (366, 28), (352, 30)], 3.5, 1.2)
    wood |= stroke([(410, 56), (398, 74), (380, 84), (366, 98)], 4, 1.2)
    wood |= stroke([(424, 20), (404, 14), (388, 4)], 4, 1.5)
    s.fill(wood, ["#6B4650", "#4A3140"], (Y % 6) / 6, COARSE_DOTS)
    random = numpy.random.default_rng(6)
    spots = [(x, y) for x, y in ((330, 54), (340, 50), (350, 54), (360, 50), (372, 60), (384, 52), (398, 50), (352, 30), (362, 26), (374, 32), (384, 38), (366, 98), (374, 88), (384, 82), (396, 74), (410, 64), (416, 50), (390, 6), (402, 14), (414, 18), (408, 34), (418, 84))]
    for shadow in (True, False):
        for x, y in spots:
            for _ in range(5):
                a, b = x + random.normal(0, 6), y + random.normal(0, 4.5)
                size = random.uniform(2.6, 5)
                if shadow:
                    s.fill(ellipse(a + 1, b + 2, size + 0.6), "#D98AA4")
                else:
                    flower = ellipse(a, b, size)
                    s.fill(flower, ["#FFF3F2", "#F9CFD8", "#EFA9BD"], (Y - b + size) / (size * 2.2) + (X - a) / 30, COARSE_DOTS)
    for _ in range(26):
        a, b = random.uniform(240, 400), random.uniform(70, 215)
        s.fill(box(int(a), int(b), 2, 1), ["#F9CFD8", "#EFA9BD"][random.integers(2)])
    return s


def paris():
    """The Eiffel Tower over the roofs at dusk."""
    s = Scene()
    s.sky(["#2E2A55", "#443A6E", "#6A4C84", "#9C6390", "#D08491", "#F1AE8D"], bottom=214, curve=1.25)
    random = numpy.random.default_rng(2)
    for _ in range(60):
        x, y = int(random.uniform(0, WIDTH)), int(random.triangular(0, 0, 100))
        s.fill(box(x, y, 1, 1), ["#8C84B8", "#C9BFE0"][random.integers(2)])
    moon = ellipse(74, 46, 15)
    s.fill(moon & ~ellipse(67, 42, 14), ["#FBE7C2", "#F1CFA6"], (Y - 32) / 30, COARSE_DOTS)
    for y, x, wide, seed in ((150, 110, 90, 4), (166, 300, 110, 5), (138, 390, 60, 6), (178, 60, 80, 7)):
        cloud = (numpy.abs(Y - y) < 3.4 * (1 - ((X - x) / wide) ** 2) + rough(seed, 8, 1.4)) & (numpy.abs(X - x) < wide)
        s.fill(cloud, ["#B4708F", "#E59C92"], (Y - y + 3) / 6, COARSE_DOTS)
    far = 206 - (rough(12, 9, 1) > 0) * 4 + numpy.round(rough(13, 6, 4))
    s.fill(below(far), ["#9A6390", "#85568A"], (Y - far) / 20)

    # The tower. Its legs bend in towards the top.
    middle, foot, top = 330, 222, 40
    height = ((foot - Y) / (foot - top)).clip(0, 1)
    half = 1.2 + 34 * (1 - height) ** 2.6 + 5.5 * (1 - height)
    away = numpy.abs(X + 0.5 - middle)
    body = (away <= half) & (Y >= top) & (Y < foot)
    leg = 0.36 * half + 1.6
    hollow = (away < half - leg) & (Y > 122)
    arch = (Y > 187) & ((away / 23) ** 2 + ((Y - 222) / 30) ** 2 < 1)
    tower = body & ~hollow & ~arch
    lattice = ((X + Y) % 6 < 1.5) | ((X - Y) % 6 < 1.5)
    s.fill(tower, ["#F5B56B", "#C9786A", "#7B4570"], (X - middle + half) / (half * 2 + 0.1) * 0.8 + 0.1, COARSE_DOTS)
    s.fill(tower & ~lattice & (away < half - 1) & (away > half - leg + 1) & (Y > 122), "#4D2F5C")
    s.fill(tower & ~lattice & (Y <= 122) & (Y > 74) & (away < half - 1), "#4D2F5C")
    s.fill((away <= half) & (away >= half - 1.1) & (Y >= top) & (Y < foot) & (X < middle), "#FFD694")
    for y, more, high in ((183, 4, 6), (143, 3, 5), (68, 2.4, 4)):
        deck = (numpy.abs(Y - y) < high / 2) & (away <= half + more)
        s.fill(deck, ["#FFD694", "#D98A62", "#7B4570"], (X - middle + half) / (half * 2), COARSE_DOTS)
        s.fill(deck & (Y > y + high / 2 - 1.5), "#4D2F5C")
        s.fill(deck & (Y.astype(int) == y - 1) & (X % 3 < 1), "#FFF1C4")
    rim = (Y > 184) & ~arch & ((away / 26) ** 2 + ((Y - 222) / 33.5) ** 2 < 1) & (away < half - leg + 3)
    s.fill(rim, "#D98A62")
    s.fill(box(middle - 1, 28, 2, 13), "#F5B56B")
    s.fill(box(middle - 2, 38, 4, 3), "#FFF1C4")

    # Trees, then the roofs of zinc in front.
    trees = below(212 + rough(20, 7, 3) + rough(21, 3, 1.4))
    s.fill(trees, ["#4B3A63", "#3A2D55"], (Y - 210) / 16, COARSE_DOTS)

    def house(x, y, wide, tint):
        wall, shade, roof = tint
        s.fill(box(x, y, wide, 60), [wall, shade], (X - x) / wide * 0.9, COARSE_DOTS)
        slope = polygon((x - 1, y), (x + 4, y - 13), (x + wide - 4, y - 13), (x + wide + 1, y))
        s.fill(slope, roof, (X - x) / wide + (X % 5 < 1) * 0.3, COARSE_DOTS)
        s.fill(box(x + 3, y - 14, wide - 6, 1), "#B9A6C6")
        s.fill(box(x - 1, y, wide + 2, 1), "#C9A9B8")
        for column in range(x + 5, x + wide - 6, 9):
            s.fill(box(column, y - 9, 5, 8), "#2C2348")
            lit = random.random() < 0.45
            s.fill(box(column + 1, y - 8, 3, 6), "#FFD27D" if lit else "#6A5686")
            for floor in range(3):
                lit = random.random() < 0.4
                s.fill(box(column, y + 5 + floor * 13, 5, 8), "#2C2348")
                s.fill(box(column + 1, y + 6 + floor * 13, 3, 6), "#FFD27D" if lit else "#574777")
                s.fill(box(column - 1, y + 13 + floor * 13, 7, 1), "#2C2348")
        for stack in (x + 6, x + wide - 13):
            s.fill(box(stack, y - 21, 8, 9), ["#A5597A", "#74406B"], (X - stack) / 8, COARSE_DOTS)
            for pot in range(3):
                s.fill(box(stack + 1 + pot * 3, y - 24, 1, 3), "#E08D74")

    slate = ["#7D75A6", "#5B5289", "#443A6E"]
    houses = [(-6, 220, 46), (40, 230, 40), (80, 222, 52), (132, 234, 44), (176, 226, 48), (224, 236, 42), (266, 229, 40), (306, 238, 46), (352, 231, 38), (390, 222, 44)]
    walls = [("#B98BA8", "#7F5C8C"), ("#A67CA0", "#6E5084"), ("#C79AAB", "#8A6591")]
    for i, (x, y, wide) in enumerate(houses):
        house(x, y, wide, (*walls[i % 3], slate))
    return s


def golden_gate():
    """The Golden Gate Bridge comes out of the morning fog."""
    s = Scene()
    s.sky(["#7FB7BE", "#A3CBC8", "#CBDDD0", "#EBE6D0", "#F6E3C2"], bottom=190)
    s.fill(ellipse(118, 150, 17), ["#FFF6DC", "#FCE7B8"], (Y - 134) / 30, COARSE_DOTS)
    far = 172 + rough(3, 38, 9) + ridge([(0, -10), (150, 8), (420, 10)])
    s.fill(below(far), ["#8FB6B8", "#B5CEC7", "#DDE2D0"], (Y - far) / 28)
    hill = ridge([(0, 146), (30, 150), (62, 166), (96, 184), (124, 196), (420, 260)]) + rough(4, 8, 2.4)
    s.fill(below(hill), ["#4F8A83", "#3F7674", "#5E9A8E"], (Y - hill) / 50 + (clouds(5, 9, 6) - 0.4) * 0.9, COARSE_DOTS)
    s.fill(below(hill) & ~below(hill + 1), "#8DBBA5")
    sea = Y >= 196
    s.fill(sea, ["#9CC8C4", "#6FAAAD", "#4C8A95", "#3D7484"], (Y - 196) / 56)
    glitter = sea & (clouds(7, 9, 1.4) > 0.7) & (numpy.abs(X - 118) < 16 + (Y - 196) * 0.7)
    s.fill(glitter, "#FCEFCB")
    s.fill(sea & (clouds(8, 14, 1.6) > 0.79), "#8CC0BF")

    # The road goes from the hill on the left to beyond the right edge, and comes nearer.
    red, bright, dark = "#D5503A", "#F07A52", "#93303A"

    def road(x):
        return 176 + (x - 60) * 0.034

    def tower(x, top, wide, foot):
        leg = max(3, round(wide * 0.3))
        for at in (x, x + wide - leg):
            s.fill(box(at, top, leg, foot - top), [bright, red, dark], (X - at) / leg * 0.95 + 0.05)
            s.fill(box(at - 1, 150, leg + 2, foot - 150), [bright, red, dark], (X - at + 1) / (leg + 2))
        count = 5
        for k in range(count):
            y = round(top + 3 + (road(x) - top) * k / count)
            high = max(4, round(wide * 0.3)) - k // 2
            s.fill(box(x + leg, y, wide - 2 * leg, high), [red, dark], (Y - y) / high, COARSE_DOTS)
            s.fill(box(x + leg, y, wide - 2 * leg, 1), bright)
        s.fill(box(x - 1, top - 2, leg + 2, 2) | box(x + wide - leg - 1, top - 2, leg + 2, 2), bright)

    def cable(x0, y0, x1, y1, low, wide=1.5):
        t = numpy.linspace(0, 1, 60)
        y = y0 * (1 - t) + y1 * t + 4 * (low - (y0 + y1) / 2) * t * (1 - t)
        x = x0 + (x1 - x0) * t
        line = numpy.interp(numpy.arange(WIDTH), x, y)
        inside = (X >= x0) & (X <= x1)
        for step in (0,):
            hangers = inside & (Y > line) & (Y < road(X)) & (X.astype(int) % 6 == 2)
            s.fill(hangers, "#C9705C")
        s.fill(inside & (numpy.abs(Y - line) < wide), red)
        s.fill(inside & (Y - line < -wide + 1) & (Y - line >= -wide), bright)

    cable(-40, 150, 146, 122, 158, 1.0)
    cable(152, 122, 338, 62, 176, 1.3)
    cable(352, 62, 560, 150, 190, 1.6)
    tower(143, 122, 13, 200)
    deck = (Y >= road(X) - 2) & (Y < road(X) + 5)
    s.fill(deck, [bright, red, dark], (Y - road(X) + 2) / 6)
    truss = (Y >= road(X) + 5) & (Y < road(X) + 11)
    s.fill(truss & (((X + Y).astype(int) % 6 == 0) | ((X - Y).astype(int) % 6 == 0) | (Y >= road(X) + 10)), dark)
    tower(332, 60, 27, 214)
    s.fill(box(326, 210, 40, 8), ["#D9D2BC", "#8FA8A4"], (X - 326) / 40, COARSE_DOTS)
    s.fill(box(140, 198, 19, 4), ["#D9D2BC", "#8FA8A4"], (X - 140) / 19, COARSE_DOTS)

    # Fog, in soft heaps.
    random = numpy.random.default_rng(14)
    for x0, x1, y, size in ((-20, 200, 204, 10), (220, 330, 208, 8), (372, 440, 206, 12)):
        for shadow in (1, 0):
            for x in numpy.arange(x0, x1, size * 0.9):
                r = size * random.uniform(0.7, 1.25)
                puff = ellipse(x, y + shadow * 3, r * 1.5, r * 0.75)
                s.fill(puff, ["#C6DAD2"] if shadow else ["#FFFDF2", "#EFEFE0", "#D6E2D8"], (Y - y + r * 0.7) / (r * 1.5), COARSE_DOTS)
    gulls = ["w..w", ".ww."]
    for x, y in ((214, 146), (226, 140), (203, 152)):
        art(gulls, x, y, s, {"w": "#3D7484"})
    return s


def miyajima():
    """The gate of Miyajima stands in the sea under a full moon."""
    s = Scene()
    s.sky(["#0E2A3F", "#14425A", "#1F6273", "#3F8A8B", "#7DB3A0"], bottom=184, curve=1.3)
    random = numpy.random.default_rng(8)
    for _ in range(70):
        x, y = int(random.uniform(0, WIDTH)), int(random.triangular(0, 0, 120))
        s.fill(box(x, y, 1, 1), ["#5E98A4", "#D5EBD9"][random.integers(2)])
    s.fill(ellipse(79, 74, 34), "#1A4F65")
    s.fill(ellipse(79, 74, 28), "#236475")
    moon = ellipse(79, 74, 21)
    s.fill(moon, ["#FFF8DC", "#F3E3B5"], (clouds(5, 9, 7) - 0.35) * 1.3, COARSE_DOTS)
    for y, x, wide, seed in ((90, 58, 56, 4), (100, 106, 42, 5), (138, 372, 80, 6)):
        cloud = (numpy.abs(Y - y) < 3.4 * (1 - ((X - x) / wide) ** 2) + rough(seed, 8, 1.4)) & (numpy.abs(X - x) < wide)
        s.fill(cloud, ["#4F9594", "#2C7280"], (Y - y + 3) / 6, COARSE_DOTS)
    for heights, seed, colours in (
        ([(0, 140), (60, 152), (130, 170), (210, 160), (290, 172), (420, 150)], 3, ["#2F7480", "#4F9594"]),
        ([(0, 164), (50, 160), (140, 178), (260, 184), (340, 172), (420, 162)], 4, ["#1B5263", "#2C7280"]),
    ):
        line = ridge(heights) + rough(seed, 17, 4) + rough(seed + 9, 5, 1.2)
        s.fill(below(line), colours, (Y - line) / 28)
    sea = Y >= 184
    s.fill(sea, ["#6FAE9F", "#33808A", "#1B5669", "#123F56", "#0E2F45"], ((Y - 184) / 72).clip(0, 1) ** 0.7)
    path = sea & (numpy.abs(X - 79) < 9 + (Y - 184) * 0.42 + (clouds(3, 7, 1.3) - 0.5) * 20) & (clouds(4, 12, 1.5) > 0.47)
    s.fill(path, ["#F3E3B5", "#BFD3AE"], (Y - 184) / 70, COARSE_DOTS)
    s.fill(sea & (clouds(9, 15, 1.5) > 0.77), "#3F8A8B")

    # The gate. Two big posts, four small ones, two beams and a roof that bends up at its ends.
    red, light, dark = "#D8452F", "#F47B4F", "#8E2636"
    x, foot = 304, 218

    def post(at, top, width, bottom, lean=0):
        shape = polygon((at - width / 2 + lean, top), (at + width / 2 + lean, top), (at + width / 2 + 1, bottom), (at - width / 2 - 1, bottom))
        s.fill(shape, [light, red, red, dark], (X - at + width / 2) / width, COARSE_DOTS)
        s.fill(shape & (Y > bottom - 13), ["#5E2A3A", "#33202F"], (X - at + width / 2) / width, COARSE_DOTS)

    for side in (-1, 1):
        for more in (-19, 17):
            at = x + side * 33 + more
            post(at, 160, 5, foot + (3 if more > 0 else -2))
            s.fill(box(at - 5, 156, 10, 2), "#2B2B3F")
            s.fill(box(at - 4, 154, 8, 2), "#4C5568")
        for y in (170, 192):
            s.fill(box(x + side * 33 - 21, y, 42, 4), [light, red, dark], (Y - y) / 4)
    for side in (-1, 1):
        post(x + side * 33, 128, 10, foot + 2, -side * 3)
    s.fill(box(x - 52, 144, 104, 7), [light, red, dark], (Y - 144) / 6)
    s.fill(box(x - 54, 145, 3, 5) | box(x + 51, 145, 3, 5), "#F6D9A0")
    s.fill(box(x - 6, 131, 12, 15), ["#2B2B3F"])
    s.fill(box(x - 4, 133, 8, 11), "#E9C77B")
    s.fill(box(x - 1, 135, 2, 7), "#2B2B3F")
    bend = 119 - ((X - x) / 66) ** 2 * 9
    wide = numpy.abs(X - x + 0.5) < 66
    s.fill(wide & (Y >= bend + 4) & (Y < bend + 12), [light, red, dark], (Y - bend - 4) / 8, COARSE_DOTS)
    wide = numpy.abs(X - x + 0.5) < 72 - (Y - bend) * 0.4
    s.fill(wide & (Y >= bend - 3) & (Y < bend + 4), ["#6F7C8C", "#3D4659", "#232638"], (Y - bend + 3) / 7, COARSE_DOTS)
    s.fill(wide & (Y >= bend - 3) & (Y < bend - 2), "#A9C2B8")

    # It lies in the water once more, broken by the waves.
    gate = numpy.zeros((HEIGHT, WIDTH), dtype=bool)
    for side in (-1, 1):
        gate |= box(x + side * 33 - 6, foot, 12, 38) | box(x + side * 33 - 21, foot, 5, 30) | box(x + side * 33 + 15, foot + 3, 5, 30)
    shift = numpy.round(numpy.sin(Y * 1.1) * (Y - foot) / 9).astype(int)
    waves = numpy.take_along_axis(gate, (X.astype(int) + shift).clip(0, WIDTH - 1), axis=1)
    s.fill(waves & (Y > foot + 2) & (clouds(12, 9, 1.6) > 0.36), ["#A63A3C", "#5E2F48"], (Y - foot) / 34, COARSE_DOTS)
    for side in (-1, 1):
        s.fill((numpy.abs(Y - foot - 3) < 1) & (numpy.abs(X - x - side * 33) < 13), "#7DB3A0")

    # Pines on the shore in front.
    ground = 246 + ridge([(0, -14), (60, -8), (130, 6), (180, 14), (420, 30)]) + rough(30, 9, 2)
    s.fill(below(ground), ["#143A48", "#0C2433"], (Y - ground) / 14, COARSE_DOTS)
    trunk = stroke([(26, 240), (30, 214), (22, 192), (34, 170), (50, 158)], 6, 2) | stroke([(27, 200), (12, 186), (0, 182)], 3, 2)
    trunk |= stroke([(30, 214), (52, 204), (72, 202)], 3, 1.5)
    s.fill(trunk, ["#3A4150", "#1C2434"], (X % 5) / 5, COARSE_DOTS)
    for a, b, r in ((50, 154, 19), (28, 166, 15), (6, 178, 17), (74, 198, 17), (54, 204, 11), (66, 164, 12)):
        for k in range(3):
            layer = (((X - a - (k - 1) * r * 0.45) / (r * 0.8)) ** 2 + ((Y - b - (k % 2) * 2) / (r * 0.34)) ** 2 < 1) & (Y < b + r * 0.24)
            s.fill(layer, ["#4F9594", "#1F5B62", "#113744"], (Y - b + r * 0.4) / (r * 0.75) + (clouds(20 + k, 3, 2) - 0.5) * 0.6, COARSE_DOTS)
    return s


def taj_mahal():
    """The Taj Mahal at sunrise, with its long pool."""
    s = Scene()
    s.sky(["#C9B6D6", "#E3BFCF", "#F5CDC1", "#FBDDB9", "#FDE9C4"], bottom=186)
    s.fill(ellipse(288, 160, 21), ["#FFFBE6", "#FFF1C9"], (Y - 140) / 40, COARSE_DOTS)
    for y, x, wide, seed in ((56, 60, 70, 4), (74, 352, 74, 5), (128, 70, 64, 6), (134, 372, 52, 7)):
        cloud = (numpy.abs(Y - y) < 3.4 * (1 - ((X - x) / wide) ** 2) + rough(seed, 8, 1.4)) & (numpy.abs(X - x) < wide)
        s.fill(cloud, ["#FFF0DC", "#F3C6C6"], (Y - y + 3) / 6, COARSE_DOTS)
    haze = 176 + rough(3, 30, 4) + rough(4, 6, 1.6)
    s.fill(below(haze), ["#D9A9B4", "#C795A8"], (Y - haze) / 16)

    before = s.dots.copy()
    marble = ["#FFF6E4", "#F2DDD2", "#D9B7BE", "#B08BA4"]
    middle, floor = 210, 200

    def shaded(mask, x, wide, more=0.0):
        """The sun is on the right."""
        s.fill(mask, marble, 0.42 - (X - x) / wide * 0.62 + more, COARSE_DOTS)

    def dome(x, base, radius, high, tip):
        bulge = blob((x - radius * 0.86, base), (x - radius, base - high * 0.32), (x - radius * 0.62, base - high * 0.74), (x, base - high), (x + radius * 0.62, base - high * 0.74), (x + radius, base - high * 0.32), (x + radius * 0.86, base), (x, base + 1))
        shaded(bulge & (Y < base), x, radius * 1.7)
        s.fill(box(x - radius * 0.86, base - 1, radius * 1.72, 2), "#C9A2B0")
        s.fill(box(x - 0.5, base - high - tip, 1, tip + 1), "#C98A4E")
        s.fill(ellipse(x, base - high - tip * 0.45, 1.3), "#E3AE62")

    def niche(x, base, wide, high, colours=("#8A6A8E", "#B892A8")):
        shape = box(x - wide / 2, base - high * 0.62, wide, high * 0.62) | polygon((x - wide / 2, base - high * 0.6), (x - wide * 0.32, base - high * 0.86), (x, base - high), (x + wide * 0.32, base - high * 0.86), (x + wide / 2, base - high * 0.6))
        s.fill(shape, list(colours), (Y - base + high) / high, COARSE_DOTS)

    # The towers at the back, the red buildings at the sides, the towers in front.
    for x, top, wide in ((112, 124, 7), (308, 124, 7), (88, 116, 8), (332, 116, 8)):
        shaded(polygon((x - wide / 2 + 1, top), (x + wide / 2 - 1, top), (x + wide / 2, floor), (x - wide / 2, floor)), x, wide)
        for y in (top, top + 26, top + 52):
            s.fill(box(x - wide / 2 - 1, y, wide + 2, 2), "#D9B7BE")
            s.fill(box(x - wide / 2 - 1, y + 2, wide + 2, 1), "#A98AA0")
        s.fill(box(x - 2, top - 6, 4, 6), "#B08BA4")
        dome(x, top - 5, 4, 6, 3)

    s.fill(box(66, 193, 288, 9), ["#F7E3D3", "#D9B7BE"], (Y - 193) / 9, COARSE_DOTS)
    for x in range(72, 350, 10):
        niche(x, 202, 5, 6, ("#C49AAE", "#D9B7BE"))

    dome(middle, 142, 29, 42, 8)
    s.fill(box(middle - 23, 140, 46, 9), ["#F2DDD2", "#C9A2B0"], 0.5 - (X - middle) / 60, COARSE_DOTS)
    for side in (-1, 1):
        dome(middle + side * 34, 146, 11, 15, 5)
        s.fill(box(middle + side * 34 - 9, 146, 18, 4), "#D9B7BE")
        for k in (-6, 0, 6):
            s.fill(box(middle + side * 34 + k - 1, 141, 2, 5), "#A98AA0")
    walls = polygon((middle - 62, 154), (middle - 54, 148), (middle + 54, 148), (middle + 62, 154), (middle + 62, 194), (middle - 62, 194))
    shaded(walls, middle, 150)
    s.fill(polygon((middle - 62, 154), (middle - 54, 148), (middle - 48, 148), (middle - 48, 194), (middle - 62, 194)), marble, 0.75, COARSE_DOTS)
    for side in (-1, 1):
        for y in (170, 192):
            niche(middle + side * 34, y, 11, 16)
            niche(middle + side * 55, y, 6, 14)
        s.fill(box(middle + side * 45 - 0.5, 146, 1, 48), "#C9A2B0")
        s.fill(box(middle + side * 23 - 1, 138, 2, 56), "#C9A2B0")
    shaded(box(middle - 21, 140, 42, 54), middle, 110)
    s.fill(box(middle - 21, 140, 42, 1), "#FFFFFF")
    s.fill(box(middle - 16, 145, 32, 49) & ~box(middle - 14, 147, 28, 47), "#D9A98F")
    niche(middle, 194, 24, 42, ("#6E5480", "#A9829E"))
    niche(middle, 194, 9, 17, ("#4E3C68", "#6E5480"))

    # The garden: grass, the pool, and cypresses that get smaller further away.
    grass = Y >= 202
    s.fill(grass, ["#A9B87C", "#7E9F6B", "#5B835F", "#46694F"], (Y - 202) / 54, COARSE_DOTS)
    s.fill(grass & (Y < 204), "#C98F7B")
    near = (Y - 202) / 54
    away = numpy.abs(X + 0.5 - middle)
    s.fill(grass & (away < 22 + near * 92) & (Y >= 204), ["#F2D3BC", "#DDB2A2"], near, COARSE_DOTS)
    pool = grass & (away < 13 + near * 66) & (Y >= 206)
    s.fill(pool, ["#F9DDC0", "#E8C1C4", "#B9A9C6", "#8E93B8"], near)
    s.fill(pool & (away > 12 + near * 66 - 1.4), "#A98AA0")
    # The palace stands on its head in the water.
    palace = (s.dots != before).any(axis=2) & (Y < 194)
    row = (194 - (Y - 206) * 1.9 + numpy.sin(Y * 1.4)).clip(0, 193).astype(int)
    column = (X + numpy.round(numpy.sin(Y * 0.9) * (Y - 204) / 26)).clip(0, WIDTH - 1).astype(int)
    image = pool & palace[row, column] & (away < 11 + near * 66)
    s.fill(image, ["#FFF6E4", "#F2DDD2", "#DCC3CE"], (Y - 206) / 50 + 0.2 - (X - middle) / 260, COARSE_DOTS)
    s.fill(image & (away < 11) & (Y < 226), ["#A9829E", "#C9A9BC"], (Y - 206) / 20, COARSE_DOTS)
    s.fill(pool & (Y % 6 < 1) & (clouds(6, 12, 3) > 0.55), "#FFF1DE")
    for k, near in enumerate((0.02, 0.09, 0.19, 0.34, 0.56, 0.88)):
        y = 203 + near * 54
        high = 13 + near * 74
        for side in (-1, 1):
            x = middle + side * (30 + near * 128)
            s.fill(ellipse(x - high * 0.1, y, high * 0.24, high * 0.05 + 1), "#46694F")
            tree = blob((x, y - high), (x + high * 0.1, y - high * 0.6), (x + high * 0.13, y - high * 0.25), (x + high * 0.06, y), (x - high * 0.06, y), (x - high * 0.13, y - high * 0.25), (x - high * 0.1, y - high * 0.6))
            s.fill(tree, ["#8DB07A", "#4D7F5F", "#2F5B50", "#264A48"], 0.5 - (X - x) / (high * 0.26) * 0.55 + (clouds(30 + k, 3, 3) - 0.5) * 0.5, COARSE_DOTS)
    return s


def great_wall():
    """The Great Wall runs over the hills in autumn."""
    s = Scene()
    s.sky(["#9CC3CF", "#BDD6D2", "#DEE4CF", "#F5E6C4", "#FAD9A6"], bottom=178)
    s.fill(ellipse(300, 112, 15), ["#FFF9E2", "#FFEDBE"], (Y - 98) / 28, COARSE_DOTS)

    lines = []
    for heights, seed, small, colours in (
        ([(0, 118), (50, 132), (110, 148), (200, 160), (300, 152), (360, 136), (420, 126)], 2, 1, ["#A9C6C4", "#C9D8C6"]),
        ([(0, 142), (70, 138), (130, 160), (210, 172), (290, 166), (350, 150), (420, 154)], 3, 1.4, ["#7FA9A6", "#A9C2AC"]),
    ):
        line = ridge(heights) + rough(seed, 26, 5) + rough(seed + 20, 6, small)
        s.fill(below(line), colours, (Y - line) / 34)
        lines.append(line)

    stone = ["#F6E2B8", "#DDBF93", "#B08E74", "#7C6463"]

    def forest(line, seed, colours, bottom, spread=1.0):
        """Many round trees, the ones in front over the ones behind."""
        random = numpy.random.default_rng(seed)
        s.fill(below(line), colours[-1])
        spots = []
        for _ in range(int(900 * spread)):
            x = random.uniform(-6, WIDTH + 6)
            y = line[int(numpy.clip(x, 0, WIDTH - 1))] + random.uniform(0, 1) ** 1.2 * bottom
            spots.append((y, x))
        for y, x in sorted(spots):
            r = random.uniform(3, 5.6) * (0.75 + (y - 150) / 160)
            tone = clouds_at[int(numpy.clip(y, 0, HEIGHT - 1)), int(numpy.clip(x, 0, WIDTH - 1))] + random.uniform(-0.18, 0.18)
            family = trees[int(numpy.clip(tone * len(trees), 0, len(trees) - 1))]
            crown = ellipse(x, y, r, r * 0.86) & (Y >= 0)
            s.fill(crown, family, 0.5 + (Y - y) / r * 0.42 - (X - x) / r * 0.3, COARSE_DOTS)

    trees = [
        ["#A8B867", "#6F9358", "#456F50"],
        ["#C9BF5E", "#93984E", "#5B7848"],
        ["#F0B653", "#D08B3F", "#93603A"],
        ["#EE8A4A", "#C65B38", "#863D38"],
        ["#DF6640", "#AE4236", "#722F38"],
    ]
    clouds_at = (clouds(50, 44, 26) - 0.12) * 1.3

    def wall(points, high, wide, seed):
        """A wall along the points. High is its height at both ends, wide is the way on its top."""
        path = curve(points, steps=30)
        count = len(path)
        for k in range(count - 1):
            (x0, y0), (x1, y1) = path[k], path[k + 1]
            t = k / count
            h, w = high[0] + (high[1] - high[0]) * t, wide[0] + (wide[1] - wide[0]) * t
            side = polygon((x0 - 0.6, y0), (x1 + 0.6, y1), (x1 + 0.6, y1 + h), (x0 - 0.6, y0 + h))
            courses = (((Y - y0) % 4 < 1) | ((X + ((Y - y0) // 4 % 2) * 4) % 8 < 1)) * 0.3 * (h > 12)
            s.fill(side, stone, 0.38 + (Y - y0) / h * 0.4 + courses, COARSE_DOTS)
            top = polygon((x0 - 0.6, y0 - w), (x1 + 0.6, y1 - w), (x1 + 0.6, y1), (x0 - 0.6, y0))
            s.fill(top, ["#FBEBC8", "#EBD0A2"], (Y - y0 + w) / (w + 1), COARSE_DOTS)
        # Battlements, first on the far side and then on the near one.
        for offset, colours in ((1, "#C9A881"), (0, "#F6E2B8")):
            walked = 0.0
            for k in range(count - 1):
                (x0, y0), (x1, y1) = path[k], path[k + 1]
                t = k / count
                w = wide[0] + (wide[1] - wide[0]) * t
                size = max(1.6, (high[0] + (high[1] - high[0]) * t) * 0.24)
                walked += ((x1 - x0) ** 2 + (y1 - y0) ** 2) ** 0.5
                if walked % (size * 2) < size:
                    y = y0 - w * offset
                    s.fill(polygon((x0 - 0.6, y - size), (x1 + 0.6, y1 - w * offset - size), (x1 + 0.6, y1 - w * offset + 1), (x0 - 0.6, y + 1)), colours)
                    s.fill(box(round(x0), round(y - size), max(1, round(x1 - x0)), 1), "#FFF6DC")

    def watchtower(x, base, wide, high):
        front = box(x - wide / 2, base - high, wide, high)
        courses = ((Y % 4 < 1) | ((X + (Y // 4 % 2) * 3) % 6 < 1)) * 0.22 * (wide > 20)
        s.fill(front, stone, 0.2 + (X - x + wide / 2) / wide * 0.15 + courses, COARSE_DOTS)
        s.fill(front & (X < x - wide * 0.2), stone, 0.72 + courses, COARSE_DOTS)
        s.fill(box(x - wide / 2 - 1, base - high, wide + 2, max(1, high * 0.06)), "#FFF6DC")
        step = max(3, round(wide / 6))
        for at in range(round(x - wide / 2) - 1, round(x + wide / 2) + 1, step):
            s.fill(box(at, base - high - step * 0.7, max(2, step * 0.6), step * 0.7), "#F6E2B8")
        for k in range(3):
            at = x - wide * 0.08 + (k - 0.2) * wide * 0.22
            window = box(at, base - high * 0.66, max(1.6, wide * 0.1), high * 0.26) | ellipse(at + wide * 0.05, base - high * 0.66, wide * 0.05 + 0.4)
            s.fill(window, "#5B4650")

    way = [(-4, 164), (30, 156), (64, 146), (96, 152), (132, 170), (176, 186), (232, 192), (282, 180), (322, 162), (352, 148), (392, 152), (424, 160)]
    middle = ridge(curve(way)) + 6
    forest(middle, 11, ["#456F50"], 62, 0.9)
    wall(way, (6, 8), (1.6, 2), 1)
    watchtower(64, 153, 13, 16)
    watchtower(352, 156, 17, 21)
    watchtower(180, 192, 10, 11)
    front = ridge([(0, 214), (90, 224), (170, 240), (250, 236), (330, 214), (420, 196)]) + rough(10, 24, 3)
    wall([(424, 176), (392, 190), (356, 206), (318, 214), (286, 212), (256, 222), (222, 242), (176, 272)][::-1], (34, 15), (15, 5), 2)
    forest(front + 14, 12, ["#456F50"], 50, 0.55)
    watchtower(394, 206, 42, 50)
    return s


def stonehenge():
    """Stonehenge under the stars of a summer night."""
    s = Scene()
    s.sky(["#0F1738", "#1A2450", "#2B3A6B", "#44598A", "#7A86A8", "#D9A48C"], bottom=192, curve=1.7)
    random = numpy.random.default_rng(5)
    # The Milky Way goes over the sky from the left.
    along = (X * 0.42 + Y - 128) / 1.08
    band = numpy.exp(-((along / 27) ** 2)) * (0.45 + clouds(6, 30, 16) * 0.9) * (1 - Y / 200).clip(0, 1)
    s.sprinkle(everything(), "#33437A", band * 0.9)
    s.sprinkle(everything(), "#5A6BA3", (band - 0.42) * 1.0)
    for _ in range(420):
        x, y = random.uniform(0, WIDTH), random.triangular(0, 0, 165)
        if random.random() < 0.35 + band[int(y), int(x)]:
            s.fill(box(int(x), int(y), 1, 1), ["#7F8EC2", "#B9C4E6", "#FFF6E0"][random.choice(3, p=[0.5, 0.33, 0.17])])
    for x, y in ((44, 34), (128, 22), (362, 48), (300, 20), (392, 112), (24, 104)):
        s.fill(box(x - 1, y, 3, 1) | box(x, y - 1, 1, 3), "#B9C4E6")
        s.fill(box(x, y, 1, 1), "#FFFFFF")
    trail = stroke([(352, 66), (392, 50)], 0.5, 1.4, smooth=False)
    s.fill(trail, ["#7F8EC2", "#FFFFFF"], (X - 352) / 40, COARSE_DOTS)

    far = 186 + rough(3, 40, 4) + rough(4, 5, 1)
    s.fill(below(far), ["#3A4668", "#2E3A5C"], (Y - far) / 14)
    field = 196 + rough(7, 60, 3)
    s.fill(below(field), ["#54785F", "#3A5F58", "#294A50", "#1C3543"], (Y - field) / 60 + (clouds(8, 16, 5) - 0.5) * 0.4, COARSE_DOTS)
    s.fill(below(field) & ~below(field + 1), "#B9A184")

    stone = ["#E3BFA2", "#A99AA0", "#6F7391", "#464E74", "#2C3459"]

    def rock(seed, *points):
        """The last light comes from low on the right."""
        shape = blob(*points)
        xs = X[shape]
        left, right = xs.min(), xs.max()
        light = 0.92 - (X - left) / max(right - left, 1) * 0.72
        s.fill(shape, stone, light + (clouds(seed, 4, 12) - 0.5) * 0.3, COARSE_DOTS)
        s.fill(edge(shape, 0, -1), "#8C8CA6")
        s.fill(edge(shape, 1, 0) & (Y > points[0][1] + 3), "#F3CDA6")
        s.fill(shape & edge(shape, -1, 0), "#232B4E")
        return shape

    def upright(seed, x, top, base, wide, lean=0):
        w = wide / 2
        shadow = polygon((x - w, base - 1), (x + w, base - 1), (x - w * 3.2, base + wide * 0.8), (x - w * 5.4, base + wide * 0.8))
        s.fill(shadow & (DOTS < 0.75), "#1C3543")
        rock(seed, (x - w * 0.8 + lean, top + 2), (x + lean, top), (x + w * 0.8 + lean, top + 2), (x + w, top + (base - top) * 0.45), (x + w * 1.05, base - 2), (x + w * 0.7, base + 1), (x - w * 0.7, base + 1), (x - w * 1.05, base - 2), (x - w * 0.9, top + (base - top) * 0.4))

    def lintel(seed, x0, x1, y, thick, tilt=0):
        rock(seed, (x0, y + 2), (x0 + 3, y), ((x0 + x1) / 2, y - 1 + tilt / 2), (x1 - 3, y + tilt), (x1, y + 3 + tilt), (x1 - 2, y + thick + tilt), ((x0 + x1) / 2, y + thick + tilt / 2), (x0 + 2, y + thick))

    # The ring behind, then the big ones in front.
    for k, (x, top, wide) in enumerate(((150, 170, 9), (170, 168, 10), (192, 171, 9), (232, 169, 10), (252, 170, 9), (274, 168, 9))):
        upright(60 + k, x, top, 203, wide)
    lintel(70, 144, 177, 163, 7)
    lintel(71, 226, 258, 163, 7)
    upright(72, 118, 142, 214, 17)
    upright(73, 90, 140, 217, 19, 1)
    lintel(74, 78, 130, 129, 13)
    upright(75, 58, 158, 212, 14, -2)
    upright(76, 296, 136, 214, 18)
    upright(77, 330, 134, 219, 21, -1)
    lintel(78, 284, 345, 122, 14, 1)
    upright(79, 370, 112, 222, 21, 2)
    upright(80, 400, 150, 214, 15)
    rock(81, (196, 226), (206, 218), (228, 216), (246, 221), (250, 229), (226, 233), (204, 232))
    rock(82, (268, 218), (276, 212), (288, 213), (292, 219), (278, 222))
    # Grass and flowers.
    for _ in range(420):
        x, y = random.uniform(0, WIDTH), random.triangular(204, 256, 256)
        s.fill(box(int(x), int(y) - 2, 1, random.integers(1, 4)), ["#6F9468", "#294A50", "#1C3543"][random.integers(3)])
    for _ in range(38):
        x, y = random.uniform(0, WIDTH), random.triangular(222, 256, 256)
        s.fill(box(int(x), int(y) - 2, 2, 1), ["#E3BFA2", "#D98A8A"][random.integers(2)])
    return s


SCENES = {
    "giza": giza,
    "fuji": fuji,
    "paris": paris,
    "golden-gate": golden_gate,
    "miyajima": miyajima,
    "taj-mahal": taj_mahal,
    "great-wall": great_wall,
    "stonehenge": stonehenge,
}
