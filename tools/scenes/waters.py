"""Fish."""

import math

import numpy as np
from numba import njit

from light import *

@njit
def ellipsoid(x, y, z, a, b, c):
    k0 = math.sqrt((x / a) ** 2 + (y / b) ** 2 + (z / c) ** 2)
    k1 = math.sqrt((x / (a * a)) ** 2 + (y / (b * b)) ** 2 + (z / (c * c)) ** 2) + 1e-9
    return k0 * (k0 - 1.0) / k1

# ------------------------------------------------------------------ Koi, seen from above
KOI = np.array([
    # x, z, turn, bend, size, pattern
    [-3.95, 2.55, 0.62, 0.62, 2.05, 1.0],
    [3.75, 1.05, -1.20, -0.55, 1.95, 3.0],
    [4.55, 4.55, -2.45, 0.60, 1.75, 5.0],
    [-1.15, -0.55, 1.62, 0.42, 1.45, 2.0],
    [-5.45, 6.05, 0.95, -0.50, 1.35, 6.0],
])

@njit
def koi_local(k, x, z):
    c, s = math.cos(KOI[k, 2]), math.sin(KOI[k, 2])
    x, z = (x - KOI[k, 0]) / KOI[k, 4], (z - KOI[k, 1]) / KOI[k, 4]
    x, z = x * c - z * s, x * s + z * c
    x -= KOI[k, 3] * (0.22 * z * z * (1.0 if z < 0 else 0.35) - 0.06) + 0.05 * math.sin(z * 3 + k)
    return x, z

@njit
def koi_fish(k, x, y, z):
    """Head towards +z, about 2.4 long."""
    px, pz = koi_local(k, x, z)
    y = (y + 0.75) / KOI[k, 4]
    ax = abs(px)
    u = clamp((pz + 1.15) / 2.2, 0.0, 1.0)
    fat = 0.29 * math.sin(math.pi * min(u ** 1.22, 1.0)) ** 0.62 + 0.045
    body = (math.sqrt((px / 1.0) ** 2 + (y / 1.05) ** 2) - fat) * 0.7
    body = max(body, abs(pz + 0.055) - 1.10)
    v = clamp((-pz - 0.95) / 0.75, 0.0, 1.0)
    split = 0.16 * step(0.5, 1.0, v)
    tail = max(abs(y - 0.05 + ax * 0.2) - 0.022, ax - 0.06 - 0.36 * v, abs(pz + 1.32) - 0.40 + split * 0 , pz + 0.9, -(ax - split * 0.8 + (1 - v)))
    fx, fz = ax - 0.26, pz - 0.38
    a, b = fx * 0.80 - fz * 0.60, fx * 0.60 + fz * 0.80
    a, b = fx * 0.78 - fz * -0.62, fz * 0.78 + fx * -0.62
    fin = max(abs(y + 0.06 + ax * 0.12) - 0.018, ellipsoid(fx * 0.72 - (fz) * 0.69 - 0.18, 0.0, fz * 0.72 + fx * 0.69 + 0.02, 0.30, 1.0, 0.13))
    f2x, f2z = ax - 0.18, pz + 0.38
    fin2 = max(abs(y + 0.08) - 0.015, ellipsoid(f2x * 0.72 - f2z * 0.69 - 0.10, 0.0, f2z * 0.72 + f2x * 0.69, 0.17, 1.0, 0.08))
    back = max(ax - 0.012, abs(pz - 0.06) - 0.36, y - fat - 0.05 + 0.10 * (pz - 0.3), -y)
    d = smin(body, tail * 0.6, 0.05)
    return min(d, fin * 0.6, fin2 * 0.6, back * 0.7) * KOI[k, 4]

PADS = np.array([
    # x, z, radius, turn
    [-6.05, 1.05, 1.15, 0.6], [-6.95, 3.35, 0.95, 2.9], [-4.95, -0.35, 0.70, 4.2], [6.75, 3.05, 1.10, 3.6], [6.95, 5.35, 0.90, 1.0],
    [2.75, 6.95, 0.70, 5.0], [6.25, -0.35, 0.90, 2.2], [-2.75, 7.05, 0.80, 5.5],
])

@njit
def pad(k, x, y, z):
    px, pz = x - PADS[k, 0], z - PADS[k, 1]
    r = PADS[k, 2]
    q = math.sqrt(px * px + pz * pz)
    flat = abs(y - 0.03) - 0.05
    if q > r * 1.15 + 0.2:
        return math.sqrt((q - r * 1.05) ** 2 + max(flat, 0.0) ** 2)
    a = math.atan2(pz, px) - PADS[k, 3]
    a = abs((a + math.pi) % (2 * math.pi) - math.pi)
    cut = 0.20 - a if q > 0.12 * r else -1.0
    rim = q - r * (1 + 0.025 * math.sin(a * 9 + k))
    return max(rim, flat - 0.05 * (q / r) ** 6, cut * q) * 0.55

@njit
def flower(x, y, z, size):
    x, y, z = x / size, y / size, z / size
    d = ellipsoid(x, y - 0.14, z, 0.12, 0.12, 0.12)
    for ring in range(3):
        count = 8 - ring
        turn = 2 * math.pi / count
        a = math.atan2(z, x) + ring * 0.4
        a = (a + turn / 2) % turn - turn / 2
        q = math.sqrt(x * x + z * z)
        px, pz = q * math.cos(a), q * math.sin(a)
        tilt = 0.35 + ring * 0.42
        c, s = math.cos(tilt), math.sin(tilt)
        lx, ly = px * c + (y - 0.05) * s, -px * s + (y - 0.05) * c
        d = min(d, ellipsoid(lx - 0.42 + ring * 0.07, ly - 0.05 - (lx - 0.3) ** 2 * 0.35, pz, 0.36 - ring * 0.05, 0.045, 0.15))
    return d * 0.6 * size

@njit
def koi_world(x, y, z):
    d, kind = (y + 2.9 - 0.25 * fbm(x * 0.8, z * 0.8, 3)) * 0.8, 2
    if y < 0.4:
        for k in range(5):
            q = math.sqrt((x - KOI[k, 0]) ** 2 + (z - KOI[k, 1]) ** 2)
            if q > 2.2 * KOI[k, 4]:
                f = math.sqrt((q - 1.9 * KOI[k, 4]) ** 2 + min(y + 0.55, 0.0) ** 2)
            else:
                f = koi_fish(k, x, y, z)
            if f < d:
                d, kind = f, 10 + k
        for k in range(8):
            f = pad(k, x, y, z)
            if f < d:
                d, kind = f, 5
    else:
        d = min(d, y - 0.25)
    for fx, fz, size in ((-6.35, 2.05, 1.15), (6.95, 4.25, 1.0)):
        f = flower(x - fx, y - 0.08, z - fz, size)
        if f < d:
            d, kind = f, 6
    return d, kind

@njit
def light_net(x, z, seed):
    """The bright net that waves throw on things below them."""
    a = abs(noise(x * 1.35 + seed, z * 1.35) - noise(x * 1.2 + 31, z * 1.5 + seed + 7))
    return step(0.16, 0.0, a) ** 2

@njit
def koi_paint(kind, x, y, z, nx, ny, nz, t, night):
    net = light_net(x + 0.3 * noise(x * 3, z * 3), z, 3.0)
    if kind == 2:
        return 0.20 + noise(x * 0.9, z * 0.9) * 0.16, 0.0, net * 0.05
    if kind == 5:
        best, near = 0, 1e9
        for k in range(8):
            q = math.sqrt((x - PADS[k, 0]) ** 2 + (z - PADS[k, 1]) ** 2) / PADS[k, 2]
            if q < near:
                near, best = q, k
        a = math.atan2(z - PADS[best, 1], x - PADS[best, 0])
        vein = step(0.90, 1.0, abs(math.cos(a * 6.5))) * step(0.1, 0.3, near)
        return 0.50 + 0.16 * hash2(best, 5) + vein * 0.16, 0.0, 0.0
    if kind == 6:
        return 0.98, 1.0, 0.16
    k = kind - 10
    px, pz = koi_local(k, x, z)
    fin = abs(px) > 0.325 or pz < -1.12
    p = KOI[k, 5]
    patch = noise(px * 1.9 + p * 13.7, pz * 1.75 + p * 5.1)
    ink = 1.0 if patch > (0.50, 0.46, 0.0, 0.52, 0.99)[k] else 0.0
    base = 0.98
    if k == 4:
        base = 0.98 if patch < 0.52 else 0.18
    if fin:
        ink = ink if k == 2 else 0.0
        base = 0.86
    if abs(abs(px) - 0.17) < 0.030 and abs(pz - 0.86) < 0.040:
        return 0.05, 0.0, 0.0
    scales = 0.94 + 0.06 * math.sin(px * 46) * math.sin(pz * 40)
    return base * scales, ink, (0.26 if night else 0.42) * base if ink < 0.5 else 0.14

@njit
def koi_water(x, y, z, dx, dy, dz, t, night):
    """Water above the fish, with soft ripples on top."""
    if dy >= 0:
        return 0.0, 0.0
    top = -y / dy
    if t > 0 and t < top + 0.02:
        return 0.0, 0.0
    sx, sz = x + dx * top, z + dz * top
    deep = clamp(((t if t > 0 else top + 4) - top) / 2.4)
    ring = 0.0
    for cx, cz, size in ((-0.9, 5.3, 1.7), (1.9, 2.6, 1.1)):
        q = math.sqrt((sx - cx) ** 2 + (sz - cz) ** 2) / size
        ring += step(0.075, 0.03, abs((q * 3.0) % 1.0 - 0.5)) * step(1.0, 0.35, q)
    shine = step(0.56, 0.80, fbm(sx * 0.40 + 2, sz * 1.3, 3)) * step(1.0, 7.0, sz)
    tone = 0.17 if night else 0.40
    bright = 0.50 if night else 0.86
    light = mix(tone, bright, clamp(ring * 0.5 + shine * 0.45))
    return clamp(0.06 + 0.60 * deep + ring * 0.20 + shine * 0.25), light

@njit
def flat_sky(dx, dy, dz, sun, night):
    return 0.5, 0.0

def koi(night):
    sun = unit(-0.55, 0.78, 0.30)
    opt = (60.0, 0.85, 10.0, 0.0001, 0.22 if night else 0.44, 0.50 if night else 0.62, 0.6)
    return render(koi_world, koi_paint, flat_sky, still, koi_water, (0.0, 10.6, -0.6), (0.0, 0.0, 3.1), 1.12, (0.0, 0.0), sun, opt, night, 2)

# ------------------------------------------------------------------ The open sea: light from above
@njit
def deep_sky(dx, dy, dz, sun, night):
    up = clamp(dy * 0.5 + 0.5)
    a = math.atan2(dx + 0.25, dy + 0.55)
    beams = fbm(a * 7.0 + 3, 1.5, 3)
    v = mix(0.10, 0.76, up ** 2.1)
    v += (step(0.38, 0.70, beams) - 0.35) * 0.30 * step(0.35, 0.95, up)
    if night:
        v = v * 0.50 + 0.03
    return v, 0.0

@njit
def manta(x, y, z, flap, roll):
    """Swims towards +z. The wings reach 3.2 to each side."""
    c, s = math.cos(roll), math.sin(roll)
    x, y = x * c + y * s, -x * s + y * c
    ax = abs(x)
    u = clamp(ax / 3.2, 0.0, 1.0)
    y -= flap * u * u - 0.10 * math.sin(u * 3.0)
    front = 0.95 - 0.55 * u - 1.05 * u ** 2.6 + 0.16 * math.exp(-((ax - 0.62) / 0.22) ** 2)
    back = -0.95 + 0.75 * step(0.0, 0.55, u) * (1 - 0.35 * u) - 1.15 * u ** 3.0
    mid, half = (front + back) / 2, max((front - back) / 2, 0.0)
    w = clamp(1 - ((z - mid) / (half + 0.001)) ** 2)
    thick = (0.34 * (1 - u) ** 1.5 + 0.035) * math.sqrt(w)
    d = max(abs(y) - thick, abs(z - mid) - half, ax - 3.2) * 0.42
    horn = ellipsoid(ax - 0.50 + 0.22 * (z - 1.2), y + 0.10, z - 1.22, 0.075, 0.17, 0.42)
    d = min(d, horn * 0.8)
    v = clamp((-z - 0.8) / 3.0, 0.0, 1.0)
    tail = math.sqrt((x - 0.25 * math.sin(v * 3)) ** 2 + (y + 0.05 + 0.12 * v) ** 2) - 0.055 * (1 - v * 0.8)
    d = min(d, max(tail, -z - 3.6, z + 0.5) * 0.8)
    keel = max(ax - 0.03, abs(z + 0.85) - 0.18, abs(y - 0.12) - 0.2)
    return min(d, keel * 0.8)

@njit
def small_fish(x, y, z, size):
    x, y, z = x / size, y / size, z / size
    b = ellipsoid(x, y, z, 0.10, 0.20, 0.52)
    v = clamp((-z - 0.42) / 0.3, 0.0, 1.0)
    t = max(abs(x) - 0.02, abs(y) - 0.04 - 0.22 * v, abs(z + 0.56) - 0.16)
    return min(b, t) * size * 0.7

@njit
def turned(x, z, a):
    c, s = math.cos(a), math.sin(a)
    return x * c - z * s, x * s + z * c

def scattered(count, seed, rx, ry, rz, apart):
    """Places in a loose cloud, none of them too close to another."""
    r, out = np.random.default_rng(seed), []
    while len(out) < count:
        v = r.normal(size=3)
        v = v / np.linalg.norm(v) * r.random() ** 0.45 * (rx, ry, rz)
        if all(np.linalg.norm((v - w[:3]) * (1, 1.6, 1)) > apart for w in out):
            out.append((*v, r.uniform(-0.28, 0.28), r.uniform(0.75, 1.15)))
    return np.array(out)

SHOAL = scattered(46, 5, 2.5, 1.15, 1.7, 0.42)

@njit
def shoal(x, y, z):
    x, y, z = x + 4.4, y + 1.75, z - 8.8
    e = ellipsoid(x, y, z, 3.0, 1.6, 2.2)
    if e > 0.7:
        return e - 0.3
    best = 1e9
    for k in range(46):
        px, py, pz = x - SHOAL[k, 0], y - SHOAL[k, 1] - 0.10 * SHOAL[k, 0], z - SHOAL[k, 2]
        q = math.sqrt(px * px + py * py + pz * pz)
        if q > 0.6:
            best = min(best, q - 0.35)
            continue
        px, pz = turned(px, pz, 1.25 + SHOAL[k, 3])
        best = min(best, small_fish(px, py, pz, 0.40 * SHOAL[k, 4]))
    return best

RAYS = np.array([
    # x, y, z, turn, pitch, roll, flap, size
    [2.75, -0.95, 8.8, -0.95, -0.95, 0.10, 0.75, 1.0],
    [-6.6, 2.6, 21.0, 0.75, -0.80, -0.15, -0.60, 1.0],
    [12.5, 5.6, 33.0, -0.60, -0.70, 0.20, 0.80, 1.0],
])

@njit
def manta_local(k, x, y, z):
    x, y, z = x - RAYS[k, 0], y - RAYS[k, 1], z - RAYS[k, 2]
    c, s = math.cos(RAYS[k, 4]), math.sin(RAYS[k, 4])
    y, z = y * c + z * s, -y * s + z * c
    x, z = turned(x, z, RAYS[k, 3])
    return x, y, z

@njit
def manta_world(x, y, z):
    d, kind = shoal(x, y, z), 6
    for k in range(3):
        px, py, pz = manta_local(k, x, y, z)
        q = math.sqrt(px * px + py * py + pz * pz)
        m = manta(px, py, pz, RAYS[k, 6], RAYS[k, 5]) if q < 5.0 else q - 4.3
        if m < d:
            d, kind = m, 3 + k
    return d, kind

@njit
def manta_paint(kind, x, y, z, nx, ny, nz, t, night):
    if kind == 6:
        return 0.86, 1.0, 0.16
    px, py, pz = manta_local(kind - 3, x, y, z)
    # which side of the animal is this?
    c, s = math.cos(RAYS[kind - 3, 4]), math.sin(RAYS[kind - 3, 4])
    up = ny * c + nz * s
    if up < 0:
        ax = abs(px)
        gills = 0.22 < ax < 0.62 and abs(((pz - 0.05 - ax * 0.25) * 6.0) % 1.0 - 0.5) < 0.17 and -0.35 < pz < 0.55
        spots = noise(px * 3.6 + 3, pz * 3.6) > 0.74 and ax < 1.3 and pz < 0.1
        rim = step(1.3, 2.7, ax + max(-pz, 0.0) * 0.8)
        white = 0.0 if gills or spots else 1 - rim
        return 0.10 + 0.9 * white, 0.0, 0.40 * white * (0.45 if night else 1.0)
    ax = abs(px)
    front = 0.62 - 0.30 * (ax - 0.5)
    patch = step(0.34, 0.24, abs(pz - front + 0.22) + (noise(px * 3 + 1, pz * 3) - 0.5) * 0.22) * step(0.18, 0.34, ax) * step(1.75, 1.2, ax)
    return 0.12 + 0.5 * patch, 0.0, 0.34 * patch * (0.5 if night else 1.0)

def manta_ray(night):
    sun = unit(-0.35, 0.92, 0.10)
    opt = (70.0, 0.8, 8.0, 0.034, 0.18 if night else 0.42, 0.55 if night else 0.80, 1.4)
    return render(manta_world, manta_paint, deep_sky, still, clear, (0.0, -1.6, 0.0), (0.4, 0.75, 9.0), 1.0, (0.0, 0.0), sun, opt, night, 2)

# ------------------------------------------------------------------ Clownfish
@njit
def clown(x, y, z):
    """Swims towards +x, about 2 long. z is its thin side."""
    u = clamp((x + 0.95) / 1.9, 0.0, 1.0)
    tall = 0.50 * math.sin(math.pi * u ** 0.86) ** 0.62 + 0.03
    wide = 0.24 * math.sin(math.pi * u ** 0.80) ** 0.70 + 0.02
    q = math.sqrt((y / tall) ** 2 + (z / wide) ** 2)
    d = max((q - 1) * wide * 0.72, abs(x) - 0.95)
    v = clamp((-x - 0.80) / 0.55, 0.0, 1.0)
    tail = max(abs(z) - 0.03, abs(y) - 0.12 - 0.27 * math.sin(v * 1.9), math.sqrt((x + 0.85) ** 2 + (y * 0.55) ** 2) - 0.56, x + 0.80)
    wave = 0.045 * math.sin(x * 11)
    top = max(abs(z) - 0.03, y - tall - 0.17 - wave - 0.10 * math.exp(-((x + 0.42) / 0.2) ** 2), 0.1 - y, abs(x + 0.10) - 0.60)
    low = max(abs(z) - 0.03, -y - tall - 0.15 - 0.4 * wave, y + 0.1, abs(x + 0.38) - 0.26)
    belly = max(abs(abs(z) - 0.05) - 0.025, ellipsoid(x - 0.10, y + 0.55, 0.0, 0.13, 0.26, 1.0))
    a = abs(z) - 0.22
    side = max(abs(a - (0.22 - x) * 0.30) - 0.022, ellipsoid(x - 0.02, y + 0.10, 0.0, 0.25, 0.22, 1.0))
    return min(d, tail * 0.7, top * 0.7, low * 0.7, belly * 0.7, side * 0.7)

@njit
def clown_ink(x, y, z):
    """(brightness, accent) for a place on the fish."""
    if math.sqrt((x - 0.64) ** 2 + (y - 0.13) ** 2) < 0.062 and abs(z) > 0.02:
        return 0.99 if (x - 0.655) ** 2 + (y - 0.15) ** 2 < 0.0005 else 0.0, 0.0
    bands = ((0.36 - 0.10 * abs(y) * 2 + 0.05, 0.095), (-0.18 + 0.10 * math.exp(-(y / 0.16) ** 2), 0.105), (-0.72, 0.055))
    for c, w in bands:
        a = abs(x - c)
        if a < w:
            return 1.0, 0.0
        if a < w + 0.035:
            return 0.04, 0.0
    if x < -1.30 + 0.12 * abs(y) or (abs(y) > 0.56 and x > -0.7):
        return 0.05, 0.0
    return 0.86, 1.0

@njit
def bed(x, z):
    """The rock that the anemone sits on: high at both sides, low in the middle."""
    side = step(1.2, 7.5, abs(x + 0.4))
    return -3.7 + 2.3 * side + 0.9 * fbm(x * 0.35 + 2, z * 0.35, 3)

@njit
def tentacles(x, y, z):
    ground = bed(x, z)
    d, kind = (y - ground) * 0.6, 2
    if y > ground + 2.6:
        return (y - ground - 2.3) * 0.6, 2
    cell = 0.46
    i0, k0 = math.floor(x / cell), math.floor(z / cell)
    for i in range(-1, 2):
        for k in range(-1, 2):
            a, b = int(i0 + i), int(k0 + k)
            h1, h2, h3 = hash2(a, b), hash2(a + 91, b), hash2(a, b + 57)
            cx, cz = (a + 0.5 + (h1 - 0.5) * 0.7) * cell, (b + 0.5 + (h2 - 0.5) * 0.7) * cell
            if cz < 2.0:
                continue
            tall = 0.95 + 0.85 * h3
            foot = bed(cx, cz) - 0.1
            v = clamp((y - foot) / tall, 0.0, 1.0)
            sway = 0.30 * v * v
            px = x - cx - sway * (0.7 + math.sin(cx * 0.9 + cz * 0.6)) - 0.05 * math.sin(v * 7 + h1 * 6)
            pz = z - cz - sway * (h2 - 0.5)
            thick = 0.085 - 0.02 * v + 0.055 * step(0.80, 0.93, v)
            py = max(y - foot - tall, 0.0)
            t = (math.sqrt(px * px + pz * pz + py * py) - thick) * 0.62
            if t < d:
                d, kind = t, 3
    return d, kind

FISH = np.array([
    # x, y, z, turn, tilt, size
    [3.05, -0.55, 7.0, 2.75, 0.10, 1.25],
    [-3.55, -0.95, 7.6, 0.30, 0.16, 1.00],
    [-1.55, -2.05, 9.6, -0.35, -0.10, 0.70],
    [6.4, 1.25, 12.5, 2.9, 0.0, 0.85],
])

@njit
def fish_local(k, x, y, z):
    x, y, z = (x - FISH[k, 0]) / FISH[k, 5], (y - FISH[k, 1]) / FISH[k, 5], (z - FISH[k, 2]) / FISH[k, 5]
    x, z = turned(x, z, FISH[k, 3])
    c, s = math.cos(FISH[k, 4]), math.sin(FISH[k, 4])
    x, y = x * c + y * s, -x * s + y * c
    z -= 0.10 * (x - 0.2) ** 2 * (1 if x < 0.2 else 0)
    return x, y, z

@njit
def clown_world(x, y, z):
    d, kind = tentacles(x, y, z)
    for k in range(4):
        px, py, pz = fish_local(k, x, y, z)
        q = math.sqrt(px * px + py * py + pz * pz)
        f = (clown(px, py, pz) if q < 1.8 else q - 1.5) * FISH[k, 5]
        if f < d:
            d, kind = f, 10 + k
    return d, kind

@njit
def clown_paint(kind, x, y, z, nx, ny, nz, t, night):
    if kind >= 10:
        px, py, pz = fish_local(kind - 10, x, y, z)
        tone, ink = clown_ink(px, py, pz)
        return tone, ink, 0.07 if ink > 0.5 else 0.30 * tone * (0.6 if night else 1.0)
    v = clamp((y - bed(x, z)) / 1.5, 0.0, 1.0)
    if kind == 3:
        return mix(0.16, 0.80, v * v) , 0.0, 0.10 * v ** 4
    return 0.12, 0.0, 0.0

@njit
def reef_sky(dx, dy, dz, sun, night):
    h = clamp(dy * 1.1 + 0.40)
    a = math.atan2(dx + 0.5, dy + 1.1)
    beams = fbm(a * 9.0 + 1, 2.5, 3)
    v = mix(0.26, 0.92, h ** 1.4) + (step(0.36, 0.70, beams) - 0.35) * 0.26 * step(0.2, 0.7, h)
    if night:
        v = v * 0.46 + 0.02
    return v, 0.0

def clownfish(night):
    sun = unit(-0.40, 0.85, -0.38)
    opt = (45.0, 0.8, 10.0, 0.042, 0.20 if night else 0.46, 0.60 if night else 0.92, 0.8)
    return render(clown_world, clown_paint, reef_sky, still, clear, (0.0, 0.0, 0.0), (0.0, 0.25, 7.0), 1.05, (0.0, 0.0), sun, opt, night, 2)
