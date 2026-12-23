"""Famous places. The shapes are our own, modelled after how the places look."""

import math

import numpy as np
from numba import njit

from light import *

# ------------------------------------------------------------------ Giza
@njit
def giza_ground(x, z):
    far = step(18.0, 60.0, z)
    big = fbm(x * 0.045 + 3, z * 0.06, 3) * 5.0
    crest = abs(noise(x * 0.07 + z * 0.05, z * 0.09 + 4) * 2 - 1)
    return (big - 2.6 - crest * 1.6) * (1 - far * 0.85) - 0.4

@njit
def pyramid(x, y, z, half, high, turn):
    c, s = math.cos(turn), math.sin(turn)
    x, z = x * c + z * s, -x * s + z * c
    slope = high / half
    course = (y / 0.42) % 1.0
    return (max(abs(x), abs(z)) * slope + y - high + (0.5 - course) * 0.16) / math.sqrt(1 + slope * slope)

@njit
def giza_world(x, y, z):
    d, kind = (y - giza_ground(x, z)) * 0.6, 2
    for cx, cz, half, high in ((27.0, 78.0, 23.0, 27.0), (-20.0, 108.0, 21.0, 26.0), (-52.0, 128.0, 12.0, 15.5)):
        p = pyramid(x - cx, y + 1.0, z - cz, half, high, 0.62)
        if p < d:
            d, kind = p, 3
    return d, kind

@njit
def giza_paint(kind, x, y, z, nx, ny, nz, t, night):
    if kind == 2:
        ripples = 0.5 + 0.5 * math.sin((x * 0.9 + z * 1.6 + fbm(x * 0.4, z * 0.4, 2) * 5) * 3.2)
        return 0.92 + ripples * 0.09 * step(40.0, 6.0, t), 0.0, 0.0
    return 0.66 + noise(math.floor(y / 0.42) * 7.3, (x + z) * 0.9) * 0.2 + noise(x * 0.4, y * 0.4 + z) * 0.12, 0.0, 0.0

@njit
def plain_sky(dx, dy, dz, sun, night):
    h = clamp(dy * 2.0)
    if night:
        v = mix(0.40, 0.09, h ** 0.55)
        return v, 0.0
    return mix(0.99, 0.70, h ** 0.8), 0.0

@njit
def giza_sky(dx, dy, dz, sun, night):
    return plain_sky(dx, dy, dz, sun, night)

def giza(night):
    sun = unit(-0.8, 0.5, 0.1) if night else unit(-0.75, 0.40, -0.25)
    opt = (260.0, 0.9, 14.0, 0.0040, 0.17 if night else 0.36, 0.62 if night else 0.98, 3.0)
    p = render(giza_world, giza_paint, giza_sky, still, clear, (0.0, 3.2, 0.0), (2.0, 12.5, 60.0), 1.12, (0.0, 0.0), sun, opt, night, 2)
    return stars(moon(p, 92, 112, 24)) if night else moon(p, 118, 150, 30, 0.72, 1.0)

# ------------------------------------------------------------------ Miyajima
@njit
def hills(x, z, seed, base, high):
    return base + high * ridged(x * 0.012 + seed, z * 0.012 + seed * 0.7, 4)

@njit
def gate(x, y, z):
    """The gate in the sea: two trunks, four small posts and a roof that bends up at its ends."""
    ax = abs(x)
    lean = 3.55 - y * 0.055
    wob = 0.05 * math.sin(y * 1.7 + (1.0 if x > 0 else 0.0) * 2)
    d = post(ax - lean - wob, y - 3.6, z, 0.50 - y * 0.018, 3.9)
    az = abs(z)
    d = min(d, post(ax - 3.6, y - 1.9, az - 2.3, 0.24, 2.4))
    d = min(d, box(ax - 3.6, y - 3.2, z, 0.12, 0.17, 2.7, 0.02))
    d = min(d, box(ax - 3.6, y - 1.3, z, 0.12, 0.15, 2.7, 0.02))
    d = min(d, box(ax - 3.6, y - 4.45, az - 2.3, 0.5, 0.10, 0.5, 0.02))
    d = min(d, box(x, y - 5.55, z, 4.75, 0.27, 0.20, 0.02))
    d = min(d, box(x, y - 6.45, z, 0.34, 0.66, 0.13, 0.02))
    bend = 0.017 * x * x
    d = min(d, box(x, y - 7.25 - bend, z, 5.5, 0.23, 0.34, 0.02) * 0.9)
    d = min(d, box(x, y - 7.68 - bend, z, 6.0, 0.20, 0.50, 0.02) * 0.9)
    roof = (y - 8.02 - bend) + az * 0.32
    d = min(d, max(roof, box(x, y - 7.95 - bend, z, 6.5, 0.24, 0.92, 0.0)) * 0.85)
    return d

@njit
def miyajima_world(x, y, z):
    d, kind = y, WATER
    far = math.sqrt((x - 40) ** 2 + (z - 190) ** 2)
    if z > 70:
        rise = step(80.0, 150.0, z)
        h = -3 + rise * (6 + 34 * ridged(x * 0.011 + 5.2, z * 0.011 + 1.0, 4)) * (0.55 + 0.45 * math.sin(x * 0.016 + 2.6))
        m = (y - h) * 0.5
        if m < d:
            d, kind = m, 2
    c, s = math.cos(0.42), math.sin(0.42)
    gx, gz = x - 6.3, z - 25.0
    g = gate(gx * c + gz * s, y + 0.2, -gx * s + gz * c)
    if g < d:
        d, kind = g, 3
    return d, kind

@njit
def miyajima_paint(kind, x, y, z, nx, ny, nz, t, night):
    if kind == 3:
        wet = step(1.3, 0.4, y + noise(x * 3, z * 3) * 0.3)
        c, s = math.cos(0.42), math.sin(0.42)
        roof = y > 7.6 and ny > 0.3
        if roof:
            return 0.42, 0.0, 0.0
        return mix(0.66, 0.22, wet), 1.0, 0.05 if not night else 0.10
    trees = noise(x * 0.9, z * 0.9) * 0.25
    return (0.10 if night else 0.42) + trees, 0.0, 0.0

@njit
def miyajima_sky(dx, dy, dz, sun, night):
    h = clamp(dy * 1.9)
    if night:
        return mix(0.50, 0.10, h ** 0.55), 0.0
    v = mix(0.97, 0.66, h ** 0.7)
    streak = fbm(dx * 2.2, dy * 17 + 3, 4)
    v += (step(0.50, 0.68, streak) - 0.3) * 0.12 * step(0.02, 0.2, dy)
    return v, 0.0

@njit
def sea(x, z, t, night):
    fade = 1 / (1 + t * 0.02)
    a = noise(x * 0.35 + 9, z * 1.1) - 0.5
    b = noise(x * 1.1, z * 3.1 + 4) - 0.5
    return (a * 0.05 + b * 0.05) * fade, (a * 0.12 + b * 0.10) * fade, 0.16 if night else 0.52, 0.32

def miyajima(night):
    sun = unit(-0.62, 0.46, -0.55) if not night else unit(-0.6, 0.55, -0.4)
    opt = (420.0, 0.9, 16.0, 0.0030 if night else 0.0050, 0.16 if night else 0.40, 0.55 if night else 0.85, 1.6)
    p = render(miyajima_world, miyajima_paint, miyajima_sky, sea, clear, (0.0, 2.3, 0.0), (0.6, 4.6, 25.0), 1.25, (0.0, 32.0), sun, opt, night, 2)
    return stars(moon(p, 104, 120, 26)) if night else moon(p, 112, 192, 44)

# ------------------------------------------------------------------ Golden Gate
@njit
def cable_height(s):
    """Height of the main cable along the bridge. The towers stand at 0 and 128."""
    if s < 0:
        return 24.6 + s * 0.42
    if s > 128:
        return 24.6 - (s - 128) * 0.42
    u = (s - 64) / 64
    return 9.2 + 15.4 * u * u

@njit
def bridge(x, y, z):
    """Runs along z, 3 wide on each side."""
    ax = abs(x)
    d = box(ax - 2.9, y - 7.6, 0.0, 0.18, 0.62, 1.0)
    d = max(d, -1e9)
    deck = max(abs(y - 8.05) - 0.28, ax - 3.2)
    truss = max(abs(ax - 3.0) - 0.10, abs(y - 7.35) - 0.75)
    u = (z / 1.5) % 2.0 - 1.0
    holes = abs(abs(u) * 1.5 - (y - 6.6)) * 0.7 - 0.13
    rail = min(abs(y - 6.68) - 0.10, abs(y - 7.95) - 0.12)
    d = min(deck, max(truss, min(holes, rail)))
    for tz in (0.0, 128.0):
        w = z - tz
        thin = 0.72 - 0.10 * math.floor(clamp((y - 8) / 4.4, 0.0, 3.0))
        legs = box(ax - 3.1, y - 9.0, w, thin * 0.78, 16.0, thin * 1.15, 0.03)
        flute = box(ax - 3.1, y - 9.0, abs(w) - thin * 1.15, thin * 0.24, 15.4, 0.10)
        legs = max(legs, -flute)
        for by, bh in ((24.4, 0.75), (19.9, 0.62), (15.4, 0.62), (11.0, 0.62), (3.0, 0.5)):
            legs = min(legs, box(x, y - by, w, 3.0, bh, 0.45, 0.03))
        d = min(d, legs)
    lamp = (z + 9.0) % 16.0 - 8.0
    d = min(d, math.sqrt((ax - 2.7) ** 2 + (y - 9.9) ** 2 + lamp * lamp) - 0.16, post(ax - 2.7, y - 9.1, lamp, 0.045, 0.8))
    if -60 < z < 190:
        h = cable_height(z)
        slope = 0.55
        c = math.sqrt((ax - 3.05) ** 2 + ((y - h) / math.sqrt(1 + slope * slope)) ** 2) - 0.17
        d = min(d, c * 0.9)
        if 8 < y < h:
            r = (z + 0.95) % 1.9 - 0.95
            d = min(d, math.sqrt((ax - 3.05) ** 2 + r * r) - 0.035)
    return d

@njit
def gate_place(x, z):
    c, s = math.cos(-0.50), math.sin(-0.50)
    x, z = x - 15.0, z - 44.0
    return x * c + z * s, -x * s + z * c

@njit
def fog_top(x, z):
    return 1.4 + 4.6 * fbm(x * 0.035 + 7, z * 0.045 + 2, 5) + 1.2 * math.sin(x * 0.03 + z * 0.02)

@njit
def golden_world(x, y, z):
    d, kind = (y - fog_top(x, z)) * 0.62, 4
    if z > 90:
        h = -6 + 44 * ridged(x * 0.0065 + 2.9, z * 0.0065 + 0.4, 5) * step(120.0, 230.0, z) * (0.5 + 0.5 * step(-60.0, 90.0, x + z * 0.1)) 
        m = (y - h) * 0.5
        if m < d:
            d, kind = m, 2
    bx, bz = gate_place(x, z)
    b = bridge(bx, y, bz) * 0.9
    if b < d:
        d, kind = b, 3
    return d, kind

@njit
def golden_paint(kind, x, y, z, nx, ny, nz, t, night):
    if kind == 3:
        bx, bz = gate_place(x, z)
        lamp = (bz + 9.0) % 16.0 - 8.0
        if night and abs(abs(bx) - 2.7) < 0.3 and abs(y - 9.9) < 0.2 and abs(lamp) < 0.25:
            return 0.0, 0.0, 1.0
        if ny > 0.9 and abs(bx) < 2.45 and y < 9:
            line = abs(bx) < 0.07 and (bz / 2.6) % 1.0 < 0.55
            return 0.98 if line else 0.46, 0.0, 0.0
        return 0.62, 1.0, 0.10 if night else 0.04
    if kind == 2:
        return 0.44 + noise(x * 0.3, z * 0.3) * 0.12, 0.0, 0.0
    return 1.04, 0.0, 0.02 if night else 0.10

@njit
def golden_sky(dx, dy, dz, sun, night):
    v, a = plain_sky(dx, dy, dz, sun, night)
    if night:
        return v, a
    streak = fbm(dx * 1.8 + 4, dy * 13 + 1, 4)
    return v + (step(0.52, 0.72, streak)) * 0.14 * step(0.05, 0.25, dy), a

def golden_gate(night):
    sun = unit(-0.7, 0.42, -0.35) if not night else unit(-0.6, 0.6, -0.3)
    opt = (420.0, 0.85, 12.0, 0.0042, 0.16 if night else 0.42, 0.55 if night else 0.80, 3.0)
    p = render(golden_world, golden_paint, golden_sky, still, clear, (0.0, 13.0, 0.0), (2.0, 14.6, 44.0), 1.18, (-52.0, 26.0), sun, opt, night, 2)
    return stars(moon(p, 110, 96, 26)) if night else p

# ------------------------------------------------------------------ Stonehenge
@njit
def meadow(x, z):
    return fbm(x * 0.08, z * 0.08, 3) * 0.9 - 0.45 + 0.5 * step(18.0, 60.0, z) * fbm(x * 0.02 + 5, z * 0.02, 2) * 6

@njit
def stone(x, y, z, a, b, c, seed):
    """A rough block. It gets thinner towards the top."""
    bump = (noise(x * 1.5 + seed * 9, y * 1.1 + z) - 0.5) * 0.24 + (noise(y * 3.1 + seed * 5, x * 2.7 - z * 2.1) - 0.5) * 0.10
    thin = 1 - 0.07 * (y / b)
    return (box(x / thin, y, z / thin, a, b, c, 0.16) - bump * 0.6) * 0.75

@njit
def henge(x, y, z):
    best = 1e9
    r0, count = 9.6, 14
    turn = 2 * math.pi / count
    angle = math.atan2(z, x)
    k0 = math.floor(angle / turn)
    for i in range(-1, 3):
        k = int(k0 + i) % count
        if k in (2, 3, 9):
            continue
        a = k * turn
        c, s = math.cos(a), math.sin(a)
        px, pz = x * c + z * s, -x * s + z * c
        high = 2.05 + 0.10 * hash2(k, 3)
        fallen = k in (6,)
        if not fallen:
            best = min(best, stone(pz, y - high, px - r0, 0.98, high + 0.2, 0.50, k * 1.7))
        a = (k + 0.5) * turn
        c, s = math.cos(a), math.sin(a)
        px, pz = x * c + z * s, -x * s + z * c
        if k in (0, 4, 5, 7, 11, 12, 13) :
            best = min(best, stone(pz, y - 4.62, px - r0, 2.18, 0.40, 0.56, k * 3.1 + 20))
    for k in range(4):
        a = (-1.0, 0.35, 2.05, 3.6)[k]
        c, s = math.cos(a), math.sin(a)
        px, pz = x * c + z * s, -x * s + z * c
        apart = abs(pz) - 1.45
        best = min(best, stone(apart, y - 3.0, px - 5.2, 1.02, 3.2, 0.62, k * 2.3 + (1 if pz > 0 else 0) + 40))
        best = min(best, stone(pz, y - 6.62, px - 5.2, 2.65, 0.48, 0.70, k * 2.9 + 60))
    best = min(best, stone(x + 12.5, y - 0.2, z + 4.0, 1.9, 0.55, 0.9, 81.0))
    best = min(best, stone(x - 3.0, y - 0.15, z + 11.5, 1.6, 0.5, 0.8, 91.0))
    return best

@njit
def stone_world(x, y, z):
    g = (y - meadow(x, z)) * 0.8
    d, kind = g, 2
    dx, dz = x - 8.0, z - 27.0
    if dx * dx + dz * dz > 18.0 ** 2:
        s = math.sqrt(dx * dx + dz * dz) - 16.5
    else:
        s = henge(dx, y, dz)
    if s < d:
        d, kind = s, 3
    return d, kind

@njit
def stone_paint(kind, x, y, z, nx, ny, nz, t, night):
    if kind == 2:
        blades = (noise(x * 9, z * 9) - 0.5) * 0.22 * step(30.0, 6.0, t) + (fbm(x * 0.45, z * 0.45, 3) - 0.45) * 0.30
        return 0.74 + blades, 0.0, 0.0
    return 0.72 + noise(x * 2.1 + z, y * 2.4) * 0.26, 0.0, 0.0

@njit
def stone_sky(dx, dy, dz, sun, night):
    h = clamp(dy * 1.9)
    if night:
        return mix(0.40, 0.09, h ** 0.55), 0.0
    v = mix(0.98, 0.64, h ** 0.65)
    streak = fbm(dx * 1.7 + 8, dy * 15, 4)
    return v + (step(0.48, 0.70, streak) - 0.3) * 0.14 * step(0.03, 0.2, dy), 0.0

def stonehenge(night):
    sun = unit(-0.80, 0.36, -0.22) if not night else unit(-0.7, 0.5, 0.1)
    opt = (220.0, 0.8, 14.0, 0.0075, 0.15 if night else 0.36, 0.62 if night else 1.0, 2.4)
    p = render(stone_world, stone_paint, stone_sky, still, clear, (0.0, 2.1, 0.0), (3.0, 5.6, 27.0), 1.15, (0.0, 0.0), sun, opt, night, 2)
    return stars(moon(p, 104, 120, 26)) if night else moon(p, 108, 196, 40, 0.72, 1.0)

# ------------------------------------------------------------------ Fuji
@njit
def fuji_height(x, z):
    dx, dz = x + 30.0, z - 230.0
    r = math.sqrt(dx * dx + dz * dz)
    a = math.atan2(dz, dx)
    ribs = (ridged(a * 5.0 + 3, r * 0.018, 4) - 0.5) * 9.0 * step(6.0, 60.0, r)
    peak = 82.0 * math.exp(-r / 62.0) if r > 9 else 82.0 * math.exp(-9 / 62.0) - 1.5 + r * 0.16
    return peak + ribs * math.exp(-r / 120.0) - 9.0 - 30.0 * step(150.0, 90.0, z)

@njit
def pagoda(x, y, z):
    ax, az = abs(x), abs(z)
    d = box(x, y - 0.3, z, 3.0, 0.4, 3.0, 0.02)
    top = 0.7
    for k in range(5):
        half = 1.75 - k * 0.20
        tall = 1.62 - k * 0.07
        d = min(d, box(x, y - top - tall / 2, z, half, tall / 2, half, 0.02))
        d = min(d, box(x, y - top - 0.28, z, half + 0.42, 0.07, half + 0.42, 0.02))
        q = max(ax, az)
        out = half + 1.42
        lift = 0.10 * (min(ax, az) / out) ** 3 * out + 0.055 * q * q / out
        roof = y - (top + tall + 0.62 - q * 0.42 + lift)
        slab = max(abs(roof + 0.10) - 0.12, q - out)
        d = min(d, slab * 0.72)
        top += tall + 0.30
    d = min(d, post(x, y - top - 1.6, z, 0.07, 1.8))
    for k in range(6):
        d = min(d, post(x, y - top - 0.9 - k * 0.28, z, 0.26 - k * 0.025, 0.035))
    return d

@njit
def leaves(x, y, z, r, seed):
    """A round tree top made of small heaps."""
    bump = noise(x * 1.1 + seed, y * 1.1 + z * 0.9) * 0.50 + noise(x * 3.4 + z * 2.9, y * 3.9 + seed) * 0.16 + noise(x * 8.3 - z * 7.1, y * 9.1) * 0.10
    return (math.sqrt(x * x + y * y * 1.25 + z * z) - r - bump * r * 0.5) * 0.62

@njit
def fuji_world(x, y, z):
    d, kind = (y - fuji_height(x, z)) * 0.55, 2
    low = (y - (-11.5 + 8.0 * fbm(x * 0.020 + 3, z * 0.034, 4) + 1.1 * noise(x * 0.5, z * 0.5) * step(26.0, 60.0, z))) * 0.5
    if low < d:
        d, kind = low, 6
    p = pagoda(x - 11.2, y + 5.2, z - 30.0)
    if p < d:
        d, kind = p, 3
    near = 1e9
    for tx, ty, tz, r in ((-15.5, -6.0, 24.0, 3.3), (-20.0, -4.8, 28.0, 3.6), (-10.6, -7.2, 24.0, 2.7), (4.2, -7.0, 27.0, 2.7), (8.0, -6.9, 25.5, 2.4),
                          (15.4, -5.9, 26.0, 3.1), (19.8, -3.9, 29.0, 3.8), (-5.4, -8.2, 26.0, 2.7), (-0.6, -8.0, 26.0, 2.5), (12.0, -7.5, 23.5, 2.6)):
        near = min(near, leaves(x - tx, y - ty, z - tz, r, tx))
    if near < d:
        d, kind = near, 5
    return d, kind

@njit
def fuji_paint(kind, x, y, z, nx, ny, nz, t, night):
    if kind == 3:
        if ny > 0.5:
            return 0.36, 0.0, 0.0
        white = ((y + 5.2 - 0.7) / 1.78) % 1.0
        return 0.66, 1.0, 0.10 if night else 0.03
    if kind == 5:
        gap = noise(x * 6 + z * 5, y * 6.5)
        return 0.72 + 0.5 * gap, 1.0, 0.0 if night else 0.10
    if kind == 6:
        return 0.50 + noise(x * 0.8, z * 0.5) * 0.4, 0.0, 0.0
    a = math.atan2(z - 230.0, x + 30.0)
    line = 27.0 + (noise(a * 16 + 3, 1.0) - 0.5) * 22 + (noise(a * 47, 2.0) - 0.5) * 9
    snow = step(line - 2, line + 2, y)
    return mix(0.40 + noise(x * 0.12, z * 0.12) * 0.1, 1.04, snow), 0.0, 0.0

@njit
def mist(x, y, z, dx, dy, dz, t, night):
    """A low bank of mist in front of the mountain."""
    far = t if t > 0 else 400.0
    if far < 34:
        return 0.0, 0.0
    at = y + dy / math.sqrt(dx * dx + dz * dz) * 120.0
    side = dx / dz * 120.0
    edge = 9.0 + (fbm(side * 0.03 + 2, at * 0.10, 4) - 0.5) * 16
    veil = step(edge + 4, edge - 9, at) * 0.93 * step(34.0, 120.0, far)
    return veil, 0.52 if night else 0.97

def fuji(night):
    sun = unit(-0.8, 0.42, -0.42) if not night else unit(-0.6, 0.55, -0.45)
    opt = (480.0, 0.8, 12.0, 0.0022, 0.16 if night else 0.40, 0.60 if night else 0.86, 2.2)
    p = render(fuji_world, fuji_paint, golden_sky, still, mist, (0.0, 2.2, 0.0), (0.6, 5.2, 30.0), 1.22, (0.0, 24.0), sun, opt, night, 2)
    return stars(moon(p, 500, 84, 22)) if night else p

# ------------------------------------------------------------------ Taj Mahal
@njit
def onion(x, y, z, r):
    """A dome that is widest above its foot and ends in a point."""
    q = math.sqrt(x * x + z * z)
    u = clamp(y / (r * 1.75), 0.0, 1.0)
    w = r * (0.90 + 0.55 * u - 0.30 * u * u) * math.sqrt(max(1 - u ** 2.6, 0.0)) if u < 1 else 0.0
    d = (q - w) * 0.62
    d = max(d, -y, y - r * 1.75)
    tip = post(x, y - r * 1.98, z, 0.035 * r + 0.02, r * 0.34)
    ball = math.sqrt(q * q + (y - r * 1.92) ** 2) - r * 0.07
    return min(d, tip, ball)

@njit
def arch(x, y, half, high):
    """Inside of a pointed arch, measured from its foot."""
    spring = high - half * 1.15
    if y < spring:
        return max(abs(x) - half, -y)
    r = half * 1.25
    return max(math.sqrt((abs(x) + r - half) ** 2 + (y - spring) ** 2 * 0.92) - r, -y)

@njit
def minaret(x, y, z):
    q = math.sqrt(x * x + z * z)
    d = max(q - (0.95 - y * 0.018), abs(y - 9.0) - 9.0) * 0.95
    for b in (6.2, 12.0, 17.6):
        d = min(d, post(x, y - b, z, 1.28 - b * 0.018, 0.16))
    d = min(d, max(q - 0.52, abs(y - 18.8) - 1.2))
    return min(d, onion(x, y - 19.9, z, 0.82))

@njit
def tomb(x, y, z):
    ax, az = abs(x), abs(z)
    # body with cut corners
    body = max(ax - 9.0, az - 9.0, (ax + az) * 0.7071 - 10.6, y - 9.6, -y)
    front = min(ax, az) if max(ax, az) == az else min(ax, az)
    side, face = (x, az - 9.0) if az > ax else (z, ax - 9.0)
    raised = max(abs(side) - 3.7, abs(face) - 0.45, y - 11.4, -y)
    body = min(body, raised)
    big = max(arch(side, y - 0.2, 2.35, 8.6), abs(face + 0.5) - 1.7)
    body = max(body, -big)
    for lo, hi in ((0.3, 3.7), (4.9, 8.4)):
        small = max(arch(abs(side) - 5.6, y - lo, 0.95, hi - lo), abs(face) - 0.9)
        body = max(body, -small)
        cs = (ax + az) * 0.7071 - 10.6
        across = (ax - az) * 0.7071
        body = max(body, -max(arch(across, y - lo, 0.85, hi - lo), abs(cs) - 0.8))
    d = body
    d = min(d, max(ax - 9.15, az - 9.15, (ax + az) * 0.7071 - 10.75, abs(y - 9.7) - 0.18))
    d = min(d, post(x, y - 11.5, z, 4.35, 2.4))
    d = min(d, post(x, y - 13.8, z, 4.6, 0.14))
    d = min(d, onion(x, y - 13.9, z, 5.0))
    cx, cz = ax - 5.9, az - 5.9
    ring = post(cx, y - 10.9, cz, 1.35, 1.2)
    ang = math.atan2(cz, cx)
    ring = max(ring, -max(arch(math.sin(ang * 4) * 0.36, y - 9.9, 0.27, 1.75), 0.75 - math.sqrt(cx * cx + cz * cz)))
    d = min(d, ring, post(cx, y - 12.15, cz, 1.62, 0.10))
    d = min(d, onion(cx, y - 12.2, cz, 1.42))
    for px in (3.7,):
        d = min(d, post(abs(side) - px, y - 6.2, face, 0.22, 6.2))
    return d

@njit
def taj_world(x, y, z):
    d, kind = y, 2
    pool = max(abs(x) - 3.6, z - 74.0)
    if pool < 0:
        d, kind = y + 0.0, WATER
    rim = max(abs(abs(x) - 3.95) - 0.35, z - 74.4, abs(y) - 0.32)
    if rim < d:
        d, kind = rim, 6
    bz = z - 108.0
    base = box(x, y - 1.4, bz, 23.0, 1.5, 21.0, 0.05)
    if base < d:
        d, kind = base, 3
    t = tomb(x, y - 2.9, bz)
    t = min(t, minaret(abs(x) - 20.5, y - 2.9, abs(bz) - 18.5))
    if t < d:
        d, kind = t, 3
    # cypress trees along the water
    zz = (z - 18.0) / 7.5
    k = min(max(math.floor(zz + 0.5), 0.0), 7.0)
    tz = z - 18.0 - k * 7.5
    for off, high in ((7.4, 3.6),):
        q = math.sqrt((abs(x) - off) ** 2 + tz * tz)
        u = clamp(y / high, 0.0, 1.0)
        tree = (q - 0.62 * math.sin(math.pi * min(u * 0.72 + 0.26, 1.0)) - (noise(x * 9, y * 7 + z * 8) - 0.5) * 0.10) * 0.6
        tree = max(tree, y - high * 1.02)
        if tree < d:
            d, kind = tree, 5
    # hedges and trees far behind
    if abs(x) > 24:
        w = leaves((abs(x) - 24) % 8 - 4, y - 1.2, z - 96.0, 3.6, math.floor((abs(x) - 24) / 8) * 3.1 + (5 if x > 0 else 0)) * 0.7
        if w < d:
            d, kind = w, 5
    return d, kind

@njit
def taj_paint(kind, x, y, z, nx, ny, nz, t, night):
    if kind == 3:
        return 0.96 + (noise(x * 2, y * 5) - 0.5) * 0.06, 0.0, 0.0
    if kind == 6:
        return 0.86, 0.0, 0.0
    if kind == 5:
        return 0.62, 1.0, 0.06
    path = step(8.9, 9.2, abs(x)) * step(12.4, 12.1, abs(x))
    return mix(0.60 + (noise(x * 3, z * 1.5) - 0.5) * 0.14, 0.92, path), 0.0, 0.0

@njit
def pond(x, z, t, night):
    a = (noise(x * 0.8, z * 1.6) - 0.5) * 0.035
    return a * 0.4, a, 0.14 if night else 0.42, 0.62

@njit
def soft_sky(dx, dy, dz, sun, night):
    h = clamp(dy * 1.8)
    if night:
        return mix(0.42, 0.09, h ** 0.6), 0.0
    streak = fbm(dx * 1.6 + 1, dy * 12 + 5, 4)
    return mix(0.90, 0.60, h ** 0.7) + (step(0.50, 0.72, streak) - 0.2) * 0.12 * step(0.06, 0.2, dy), 0.0

def taj_mahal(night):
    sun = unit(-0.62, 0.42, -0.72) if not night else unit(-0.6, 0.5, -0.7)
    opt = (420.0, 0.8, 14.0, 0.0010, 0.20 if night else 0.44, 0.72 if night else 0.98, 2.0)
    p = render(taj_world, taj_paint, soft_sky, pond, clear, (0.0, 2.7, 0.0), (0.0, 13.5, 100.0), 1.95, (0.0, 40.0), sun, opt, night, 2)
    return stars(moon(p, 96, 92, 24)) if night else moon(p, 548, 128, 30)

# ------------------------------------------------------------------ Great Wall
@njit
def wall_line(z):
    return 13.0 * math.sin(z * 0.030 + 0.55) + 5.0 * math.sin(z * 0.071 + 1.0) - 6.6, 13.0 * 0.030 * math.cos(z * 0.030 + 0.55) + 5.0 * 0.071 * math.cos(z * 0.071 + 1.0)

@njit
def wall_crest(z):
    return -3.0 + 7.0 * math.sin(z * 0.032 - 1.2) + 2.6 * math.sin(z * 0.083 + 0.4) + z * 0.075

@njit
def mountains(x, z):
    c, _s = wall_line(z)
    off = abs(x - c)
    away = step(2.5, 16.0, off)
    ridge = wall_crest(z) - off * (0.42 + 0.30 * noise(z * 0.05, 3.0 if x > c else 9.0)) - 5.5 * away * ridged(x * 0.045 + 2, z * 0.045, 5) + 1.0 + 1.6 * away
    behind = -34 + 72 * ridged(x * 0.0085 + 4.0, z * 0.0085 + 1.3, 5) * step(90.0, 260.0, z)
    return max(ridge, behind) if z > 90 else ridge

@njit
def wall(x, y, z):
    c, slope = wall_line(z)
    side = (x - c) / math.sqrt(1 + slope * slope)
    top = wall_crest(z) + 2.6
    a = abs(side)
    body = max(a - 1.75 - (top - y) * 0.03, y - top, top - 6.5 - y)
    teeth = max(abs(a - 1.62) - 0.17, y - top - 0.95, top - 0.5 - y)
    gap = max(abs((z * 0.62) % 1.0 - 0.5) / 0.62 - 0.27, top + 0.45 - y)
    d = min(body, max(teeth, -gap))
    k = math.floor(z / 34.0 + 0.5)
    tz = k * 34.0
    if k >= 0:
        cx, sl = wall_line(tz)
        yy = y - wall_crest(tz) - 2.6
        ang = math.atan(sl)
        co, si = math.cos(ang), math.sin(ang)
        px, pz = (x - cx) * co - (z - tz) * si, (x - cx) * si + (z - tz) * co
        ax, az = abs(px), abs(pz)
        q = max(ax, az)
        tower = max(q - 2.7 - max(-yy, 0.0) * 0.05, yy - 4.4, -yy - 8.0)
        rim = max(abs(q - 2.72) - 0.2, yy - 5.35, 4.2 - yy)
        notch = max(min(abs((px * 0.8) % 1.0 - 0.5), abs((pz * 0.8) % 1.0 - 0.5) if ax > az else abs((px * 0.8) % 1.0 - 0.5)) / 0.8 - 0.3, 4.85 - yy)
        rim = max(rim, -notch)
        win = max(min(abs(ax - 1.25), abs(az - 1.25)) - 0.38, abs(yy - 2.3) - 0.72, 2.3 - q)
        door = max(ax - 0.62, yy - 1.9, 2.0 - az)
        hut = max(ax - 1.5, az - 1.2, abs(yy - 5.6) - 1.2)
        roof = max(yy - 7.7 + ax * 0.55, 6.6 - yy + ax * 0.2, az - 1.6)
        d = min(d, max(max(tower, -win), -door), rim, hut, roof)
    return d * 0.72

@njit
def great_world(x, y, z):
    d, kind = (y - mountains(x, z)) * 0.55, 2
    if z < 300:
        w = wall(x, y, z)
        if w < d:
            d, kind = w, 3
    return d, kind

@njit
def great_paint(kind, x, y, z, nx, ny, nz, t, night):
    if kind == 3:
        rows = (y * 2.6) % 1.0
        brick = 0.90 if rows > 0.16 else 0.66
        return mix(brick, 0.84, step(10.0, 40.0, t)), 1.0, 0.05
    trees = noise(x * 1.7, z * 1.7) * 0.34 + noise(x * 0.35, z * 0.35) * 0.2
    return 0.40 + trees * step(200.0, 20.0, t), 0.0, 0.0

@njit
def valley(x, y, z, dx, dy, dz, t, night):
    far = t if t > 0 else 500.0
    if far < 80:
        return 0.0, 0.0
    at = y + dy / math.sqrt(dx * dx + dz * dz) * 150.0
    edge = 4.0 + (fbm(dx / dz * 4.0 + 1, at * 0.06, 4) - 0.5) * 30
    return step(edge + 8, edge - 16, at) * 0.85 * step(80.0, 130.0, far), 0.46 if night else 0.95

def great_wall(night):
    sun = unit(-0.80, 0.40, -0.10) if not night else unit(-0.7, 0.55, -0.2)
    opt = (520.0, 0.75, 12.0, 0.0036, 0.17 if night else 0.38, 0.62 if night else 0.95, 2.2)
    p = render(great_world, great_paint, golden_sky, still, valley, (3.0, 11.5, -17.0), (1.8, 8.3, 20.0), 1.05, (-26.0, 18.0), sun, opt, night, 2)
    return stars(moon(p, 520, 70, 22)) if night else p

# ------------------------------------------------------------------ Paris
@njit
def leg_line(y):
    """Middle and half width of a leg, seen from the front."""
    out = 6.35 * math.exp(-y * 0.128) + 0.42 * step(30.0, 6.0, y) + 0.16
    thick = 1.30 - y * 0.068 if y < 11.5 else out * 0.5
    return out, max(thick, 0.10)

@njit
def lattice(u, y, wide, high):
    """Crossed bars that fill a strip of the given half width."""
    v = (y / high) % 1.0
    a = abs(u / wide)
    cross = abs(a - abs(v * 2 - 1)) * wide * 0.72 - 0.055
    edge = abs(abs(u) - wide) - 0.09
    band = min(v, 1 - v) * high - 0.05
    return min(cross, edge, band)

@njit
def eiffel(x, y, z):
    ax, az = abs(x), abs(z)
    d = 1e9
    if y < 28.5:
        out, thick = leg_line(clamp(y, 0.0, 28.5))
        c = out - thick
        px, pz = ax - c, az - c
        shell = max(max(abs(px), abs(pz)) - thick, -y)
        if y > 11.5:
            shell = max(max(ax, az) - out, 0.0 - y)
            px, pz, thick = ax, az, out
        if shell > 0.6:
            d = shell
        else:
            cell = 1.7 - y * 0.035
            fx = max(abs(abs(px) - thick + 0.05) - 0.06, lattice(pz, y, thick, cell))
            fz = max(abs(abs(pz) - thick + 0.05) - 0.06, lattice(px, y, thick, cell))
            d = max(min(fx, fz), shell)
    # platforms
    for py, half, tall in ((5.75, 3.95, 0.42), (11.4, 2.35, 0.34), (27.7, 0.62, 0.30)):
        d = min(d, box(x, y - py, z, half, tall, half, 0.03))
        d = min(d, box(x, y - py - tall, z, half + 0.18, 0.08, half + 0.18, 0.02))
    # arches between the feet
    for u, w in ((ax, az), (az, ax)):
        out, _t = leg_line(max(y, 0.0))
        r = math.sqrt(u * u + (y - 0.6) ** 2)
        ring = max(abs(r - 4.35) - 0.16, abs(w - out + 0.25) - 0.16, 0.6 - y)
        d = min(d, ring)
    d = min(d, post(x, y - 28.7, z, 0.36, 0.7), post(x, y - 31.0, z, 0.07, 2.2))
    for sx in (5.45,):
        d = min(d, box(ax - sx, y + 0.1, az - sx, 1.75, 0.45, 1.75, 0.03))
    return d * 0.66

@njit
def paris_world(x, y, z):
    d, kind = y + 0.2, 2
    e = eiffel(x - 9.5, y, z - 40.0) if y < 34.5 else math.sqrt((x - 9.5) ** 2 + (y - 33.0) ** 2 + (z - 40.0) ** 2)
    if e < d:
        d, kind = e, 3
    # trees along the lawn, cut into straight walls, and a line of others far away
    for middle, near in ((-17.5, 15.0), (30.5, 25.0)):
        long = z - near - 34.0
        rough = noise(x * 2.3 + z * 1.9, y * 2.6) * 0.45 + noise(x * 6.1 - z * 5.3, y * 6.7) * 0.30
        wall = (box(x - middle, y - 5.1, long, 4.4, 2.7, 34.0, 1.1) - rough) * 0.6
        side = abs(x - middle) - 3.0
        k = min(max(math.floor(long / 3.4 + 0.5), -9.0), 9.0)
        trunk = post(side, y - 1.4, long - k * 3.4, 0.20, 1.7) * 0.9
        if min(wall, trunk) < d:
            d, kind = min(wall, trunk), 5
    if z > 78:
        w = (y - 2.2 - 3.0 * noise(x * 0.35, 3.0) - 1.2 * noise(x * 1.4, 7.0)) * 0.5
        w = max(w, 84 - z)
        if w < d:
            d, kind = w, 5
    return d, kind

@njit
def paris_paint(kind, x, y, z, nx, ny, nz, t, night):
    if kind == 3:
        lit = 0.12 if night else 0.03
        return 0.62, 1.0, lit
    if kind == 5:
        return 0.34 + noise(x * 5 + z * 4, y * 5) * 0.42, 0.0, 0.0
    # Every second strip of the grass was cut the other way.
    lawn = step(-9.5, -9.2, x) * step(22.5, 22.2, x)
    strip = 0.07 if (x + 9.5) % 6.4 < 3.2 else 0.0
    return mix(0.92, 0.58 + strip + (noise(x * 6, z * 6) - 0.5) * 0.10 * step(40.0, 8.0, t), lawn), 0.0, 0.0

def paris(night):
    sun = unit(-0.72, 0.46, -0.52) if not night else unit(-0.6, 0.6, -0.5)
    opt = (420.0, 0.8, 14.0, 0.0050, 0.15 if night else 0.40, 0.50 if night else 0.84, 2.0)
    p = render(paris_world, paris_paint, soft_sky, still, clear, (0.0, 1.9, -8.0), (0.6, 13.8, 40.0), 1.13, (-72.0, 0.0), sun, opt, night, 2)
    return stars(moon(p, 116, 104, 24)) if night else moon(p, 128, 176, 36, 0.99)
