"""Light, water and dots for the scenes.

Every scene is a small world of shapes with one lamp, the sun or the moon. A ray goes out for every
dot of the picture. `world` says how far away the nearest shape is, `paint` how bright it is and
whether it gets the accent colour, `sky` what is behind everything, `waves` how water moves and `air`
what mist lies in between. Numba turns all of that into fast code.
"""
import math
import numpy as np
from numba import njit, prange

W, H = 640, 400
SKY, WATER = 0, 1

@njit(inline="always")
def clamp(v, a=0.0, b=1.0):
    return a if v < a else (b if v > b else v)

@njit(inline="always")
def mix(a, b, t):
    return a + (b - a) * t

@njit(inline="always")
def step(a, b, v):
    t = clamp((v - a) / (b - a))
    return t * t * (3 - 2 * t)

@njit
def hash2(i, j):
    n = (i * 374761393 + j * 668265263) & 0xFFFFFFFF
    n = ((n ^ (n >> 13)) * 1274126177) & 0xFFFFFFFF
    return ((n ^ (n >> 16)) & 0xFFFFFF) / 0xFFFFFF

@njit
def noise(x, y):
    i, j = math.floor(x), math.floor(y)
    s, t = x - i, y - j
    s, t = s * s * s * (s * (s * 6 - 15) + 10), t * t * t * (t * (t * 6 - 15) + 10)
    i, j = int(i), int(j)
    a = mix(hash2(i, j), hash2(i + 1, j), s)
    b = mix(hash2(i, j + 1), hash2(i + 1, j + 1), s)
    return mix(a, b, t)

@njit
def fbm(x, y, octaves):
    total, size, strength = 0.0, 1.0, 0.5
    for _ in range(octaves):
        total += noise(x * size, y * size) * strength
        x, y = x * 0.8 - y * 0.6 + 13.1, x * 0.6 + y * 0.8 + 7.7
        size *= 2.03
        strength *= 0.5
    return total

@njit
def ridged(x, y, octaves):
    total, strength = 0.0, 0.5
    for _ in range(octaves):
        v = 1 - abs(noise(x, y) * 2 - 1)
        total += v * v * strength
        x, y = (x * 0.8 - y * 0.6) * 2.03 + 13.1, (x * 0.6 + y * 0.8) * 2.03 + 7.7
        strength *= 0.5
    return total

@njit
def box(x, y, z, a, b, c, r=0.0):
    x, y, z = abs(x) - a + r, abs(y) - b + r, abs(z) - c + r
    out = math.sqrt(max(x, 0.0) ** 2 + max(y, 0.0) ** 2 + max(z, 0.0) ** 2)
    return out + min(max(x, y, z), 0.0) - r

@njit
def post(x, y, z, r, half):
    """A round post that stands upright."""
    a, b = math.sqrt(x * x + z * z) - r, abs(y) - half
    return min(max(a, b), 0.0) + math.sqrt(max(a, 0.0) ** 2 + max(b, 0.0) ** 2)

@njit
def smin(a, b, k):
    h = clamp(0.5 + 0.5 * (b - a) / k)
    return mix(b, a, h) - k * h * (1 - h)

@njit
def march(world, ox, oy, oz, dx, dy, dz, near, far, care):
    t = near
    for _ in range(400):
        d, kind = world(ox + dx * t, oy + dy * t, oz + dz * t)
        if d < 0.0006 * t + 0.0008:
            return t, kind
        t += d * care
        if t > far:
            break
    return -1.0, 0

@njit
def shadow(world, x, y, z, sun, far, care, soft):
    light, t = 1.0, 0.06
    for _ in range(160):
        d, _k = world(x + sun[0] * t, y + sun[1] * t, z + sun[2] * t)
        light = min(light, 0.5 + 0.5 * d * soft / t)
        if light < 0.0:
            return 0.0
        t += max(d * care, 0.03 + t * 0.004)
        if t > far:
            break
    light = clamp(light)
    return light * light * (3 - 2 * light)

@njit
def normal(world, x, y, z, e):
    a = world(x + e, y - e, z - e)[0]
    b = world(x - e, y - e, z + e)[0]
    c = world(x - e, y + e, z - e)[0]
    d = world(x + e, y + e, z + e)[0]
    nx, ny, nz = a - b - c + d, -a - b + c + d, -a + b - c + d
    n = math.sqrt(nx * nx + ny * ny + nz * nz) + 1e-9
    return nx / n, ny / n, nz / n

@njit
def corners(world, x, y, z, n, size):
    """How open a place is. Corners get less light."""
    dark, k = 0.0, 1.0
    for i in range(5):
        h = size * (0.04 + i * 0.24)
        d = world(x + n[0] * h, y + n[1] * h, z + n[2] * h)[0]
        dark += (h - d) * k
        k *= 0.72
    return clamp(1 - 1.1 * dark / size)

@njit
def look(world, paint, sky, eye, d, sun, opt, night):
    """The light that comes along one ray, and how much of it is accent ink."""
    far, care, soft, fog, ambient, power, size = opt
    t, kind = march(world, eye[0], eye[1], eye[2], d[0], d[1], d[2], 0.02, far, care)
    back = sky(d[0], d[1], d[2], sun, night)
    if t < 0:
        return back[0], back[1], -1.0, 0
    x, y, z = eye[0] + d[0] * t, eye[1] + d[1] * t, eye[2] + d[2] * t
    n = normal(world, x, y, z, 0.0006 * t + 0.0006)
    albedo, accent, glow = paint(kind, x, y, z, n[0], n[1], n[2], t, night)
    facing = max(n[0] * sun[0] + n[1] * sun[1] + n[2] * sun[2], 0.0)
    direct = facing * shadow(world, x + n[0] * 0.02, y + n[1] * 0.02, z + n[2] * 0.02, sun, far, care, soft) if facing > 0 else 0.0
    open_ = corners(world, x, y, z, n, size)
    bounce = max(-n[1], 0.0) * 0.12 + max(-(n[0] * sun[0] + n[2] * sun[2]), 0.0) * 0.1
    tone = albedo * (direct * power + (ambient * (0.65 + 0.35 * n[1]) + bounce) * open_) + glow
    haze = 1 - math.exp(-((t * fog) ** 1.5))
    side = sky(d[0], max(d[1], 0.02), d[2], sun, night)[0]
    return mix(tone, side, haze), accent * (1 - haze * 0.6), t, kind

@njit(parallel=True)
def render(world, paint, sky, waves, air, eye, target, zoom, shift, sun, opt, night, samples):
    tone, accent, depth = np.zeros((H, W)), np.zeros((H, W)), np.zeros((H, W))
    fx, fy, fz = target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]
    n = math.sqrt(fx * fx + fy * fy + fz * fz)
    fx, fy, fz = fx / n, fy / n, fz / n
    n = math.sqrt(fx * fx + fz * fz)
    rx, rz = fz / n, -fx / n
    ux, uy, uz = fy * rz, fz * rx - fx * rz, -fy * rx
    for j in prange(H):
        for i in range(W):
            s, a, open_sky = 0.0, 0.0, 0.0
            for k in range(samples * samples):
                px = (i + (k % samples + 0.5) / samples - W / 2 + shift[0]) / H / zoom
                py = (H / 2 - (j + (k // samples + 0.5) / samples) + shift[1]) / H / zoom
                dx, dy, dz = fx + rx * px + ux * py, fy + uy * py, fz + rz * px + uz * py
                n = math.sqrt(dx * dx + dy * dy + dz * dz)
                d = (dx / n, dy / n, dz / n)
                value, ink, t, kind = look(world, paint, sky, eye, d, sun, opt, night)
                open_sky += t < 0
                if kind == WATER:
                    x, z = eye[0] + d[0] * t, eye[2] + d[2] * t
                    wx, wz, deep, much = waves(x, z, t, night)
                    n = math.sqrt(wx * wx + 1 + wz * wz)
                    nx, ny, nz = -wx / n, 1 / n, -wz / n
                    dot = d[0] * nx + d[1] * ny + d[2] * nz
                    qx, qy, qz = d[0] - 2 * dot * nx, abs(d[1] - 2 * dot * ny) + 0.002, d[2] - 2 * dot * nz
                    up, ink2, _t, k2 = look(world, paint, sky, (x, 0.01, z), (qx, qy, qz), sun, opt, night)
                    if k2 == WATER:
                        up, ink2 = sky(qx, qy, qz, sun, night)
                    mirror = clamp(0.04 + 0.96 * (1 + dot) ** 5 + much)
                    glint = max(qx * sun[0] + qy * sun[1] + qz * sun[2], 0.0) ** 260
                    value = mix(deep, up, mirror) + glint * 0.7
                    ink = ink2 * mirror * 1.1
                    haze = 1 - math.exp(-((t * opt[3]) ** 1.5))
                    value = mix(value, sky(d[0], 0.02, d[2], sun, night)[0], haze)
                veil, light = air(eye[0], eye[1], eye[2], d[0], d[1], d[2], t, night)
                s += mix(value, light, veil)
                a += ink * (1 - veil)
            tone[j, i] = s / samples ** 2
            accent[j, i] = a / samples ** 2
            depth[j, i] = open_sky / samples ** 2
    return tone, accent, depth

@njit
def clear(x, y, z, dx, dy, dz, t, night):
    return 0.0, 0.0

@njit
def still(x, z, t, night):
    return 0.0, 0.0, 0.0, 0.0

def unit(x, y, z):
    n = math.sqrt(x * x + y * y + z * z)
    return x / n, y / n, z / n

def moon(picture, x, y, size, tone=0.99, ink=0.0):
    """A round sun or moon behind everything. The place is in dots."""
    t, a, free = picture
    v, u = np.mgrid[0:H, 0:W]
    part = np.clip(size - np.hypot(u + 0.5 - x, v + 0.5 - y) + 0.5, 0, 1) * free
    return t * (1 - part) + tone * part, a * (1 - part) + ink * part, free * (1 - part)

def stars(picture, count=90, low=0.55, seed=4):
    """Single dots, fewer near the ground, some of them a little bigger."""
    t, a, free = picture
    t = t.copy()
    r = np.random.default_rng(seed)
    for k in range(count):
        x, y = int(r.integers(2, W - 2)), int(H * low * r.random() ** 1.3) + 2
        if free[y, x] < 1 or free[y + 1, x + 1] < 1:
            continue
        t[y, x] = 0.99 if k % 3 else 0.72
        if k % 11 == 0:
            for dx, dy in ((1, 0), (-1, 0), (0, 1), (0, -1)):
                t[y + dy, x + dx] = 0.62
    return t, a, free

def bayer(size):
    order = np.zeros((1, 1))
    while len(order) < size:
        order = np.block([[4 * order, 4 * order + 2], [4 * order + 3, 4 * order + 1]])
    return (order + 0.5) / order.size

def dots(tone, accent, tones=8, inks=4, size=8, calm=1.5):
    """The number of an ink for each dot: first the main ramp from dark to light, then the accent.
    Between two inks the dots mix only in the middle part, so that wide areas stay quiet."""
    high, wide = tone.shape
    grid = np.tile(bayer(size), (high // size + 1, wide // size + 1))[:high, :wide]
    def pick(count):
        level = np.clip(tone, 0, 0.9999) * (count - 1)
        part = np.clip((level % 1 - 0.5) * calm + 0.5, 0, 1)
        return np.clip(np.floor(level) + (part > grid), 0, count - 1)
    return np.where(accent > 0.5, tones + pick(inks), pick(tones)).astype(np.uint8)
