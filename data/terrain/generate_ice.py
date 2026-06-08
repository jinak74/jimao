#!/usr/bin/env python3
"""Encode JIMAO's authored ice surface into the engine's indexed snow tiles."""

import argparse
from functools import cache
from math import sin, tau
from pathlib import Path
from random import Random
from struct import pack
from zlib import crc32

from PIL import Image


WIDTH, HEIGHT = 60, 30
CELL_HEADER_SIZE = 52
ARCHIVE = "jim_ice.mix"


def diamond():
    for y in range(HEIGHT - 1):
        half_width = 2 * min(y + 1, HEIGHT - 1 - y)
        for x in range(WIDTH // 2 - half_width, WIDTH // 2 + half_width):
            across = (x + 0.5) / WIDTH - 0.5
            down = (y + 1) / HEIGHT
            yield x, y, max(0, min(1, down + across)), max(0, min(1, down - across))


def mix_name(name):
    name = name.upper().encode("ascii")
    remainder = len(name) % 4
    if remainder:
        name += bytes([remainder]) + bytes([name[-remainder]]) * (3 - remainder)
    return crc32(name)


def lerp(a, b, amount):
    return tuple(left + (right - left) * amount for left, right in zip(a, b))


def palette_reader(path):
    raw = path.read_bytes()
    if len(raw) != 768 or max(raw) > 63:
        raise ValueError("Expected the installation's 768-byte VGA snow palette")
    colors = [tuple(channel << 2 for channel in raw[i:i + 3]) for i in range(0, len(raw), 3)]

    @cache
    def select(rgb):
        r, g, b = rgb
        return min(
            range(32, 240),
            key=lambda i: (colors[i][0] - r) ** 2 + 2 * (colors[i][1] - g) ** 2 + (colors[i][2] - b) ** 2,
        )

    def indexed(rgb):
        return select(tuple(3 * round(max(0, min(252, value)) / 3) for value in rgb))

    return colors, indexed


def material(image, number, phase, u, v, sites):
    size = image.width
    sample = image.getpixel((int(u * (size - 1)), int(v * (size - 1))))
    x = (u * 0.82 + number * 0.137) % 1
    y = (v * 0.82 + number * 0.091) % 1
    variation = image.getpixel((int(x * (size - 1)), int(y * (size - 1))))
    interior = min(1.0, 5 * min(u, v, 1 - u, 1 - v))
    sample = lerp(sample, variation, 0.75 * interior)
    ripple = 3.5 * sin(tau * (2 * u + v + 0.12 * sin(tau * v)))
    shaded = tuple(base + factor * (value - average) + ripple for base, factor, value, average in zip(
        (96, 132, 147), (0.75, 0.8, 0.9), sample, (45, 75, 86),
    ))
    if phase == 1:
        return shaded

    first, second, *_ = sorted((u - a) ** 2 + (v - b) ** 2 for a, b in sites)
    fracture = second - first
    strength = 0.016 if phase == 2 else 0.033
    if fracture < strength:
        return lerp(shaded, (159, 192, 203) if phase == 2 else (49, 78, 100), interior * 0.81)
    if phase == 3 and fracture < strength * 1.55:
        return lerp(shaded, (174, 201, 211), 0.55 * interior)
    return lerp(shaded, (83, 112, 133), 0.17 * interior) if phase == 3 else shaded


def shore(rgb, number, u, v):
    edges = (number - 1) % 16
    band = (number - 1) // 16
    distances = [distance for side, distance in enumerate((u, v, 1 - u, 1 - v)) if edges & (1 << side)]
    if not distances:
        return lerp(rgb, (184, 205, 217), 0.12 + band * 0.07)
    ripple = 0.030 * sin(tau * (3 * u + 2 * v))
    frost = max(0, min(1, (0.25 + 0.07 * band - min(distances) + ripple) / 0.19))
    return lerp(rgb, (208, 222, 230), frost * 0.91)


def tile(image, number, phase, colors, indexed):
    rng = Random(14063 + number)
    sites = [(rng.uniform(0.08, 0.92), rng.uniform(0.08, 0.92)) for _ in range(6)]
    pixels = bytearray()
    depth = bytearray()
    radar = [[], []]
    for x, y, u, v in diamond():
        rgb = material(image, number, phase or 1, u, v, sites)
        if phase == 0:
            rgb = shore(rgb, number, u, v)
        index = indexed(rgb)
        pixels.append(index)
        depth.append(HEIGHT - 1 - y)
        radar[int(x >= WIDTH // 2)].append(colors[index])
    radar_rgb = [round(sum(component) / len(samples)) for samples in radar for component in zip(*samples)]

    # The first seventeen slots are the clear-ground forms of the three ice states.
    terrain_kind = 10 if phase == 0 else (1 if number <= 17 else 9)
    template = pack("<IIIII", 1, 1, WIDTH, HEIGHT, 20)
    header = pack("<iiIIIiiIII", 0, 0, 0, CELL_HEADER_SIZE + len(pixels), 0, 0, 0, 0, 0, 2)
    header += bytes([0, terrain_kind, 0, *radar_rgb, 0, 0, 0])
    assert len(header) == CELL_HEADER_SIZE
    return template + header + bytes(pixels) + bytes(depth)


def make_archive(image, colors, indexed):
    entries = []
    for phase, prefix, count in [(1, "vric1", 64), (2, "vric2", 64), (3, "vric3", 64), (0, "vrish", 48)]:
        for number in range(1, count + 1):
            entries.append((mix_name(f"{prefix}{number:02d}.sno"), tile(image, number, phase, colors, indexed)))
    index = bytearray()
    body = bytearray()
    for ident, blob in sorted(entries):
        index.extend(pack("<III", ident, len(body), len(blob)))
        body.extend(blob)
    return pack("<HHHI", 0, 0, len(entries), len(body)) + index + body


def main():
    directory = Path(__file__).resolve().parent
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--palette", required=True, type=Path, help="ISOSNO.PAL from an installed retail data folder")
    parser.add_argument("--output", type=Path, default=directory / ARCHIVE)
    args = parser.parse_args()
    with Image.open(directory / "ice-surface.png") as source:
        image = source.convert("RGB").resize((160, 160), Image.Resampling.LANCZOS)
    colors, indexed = palette_reader(args.palette)
    args.output.write_bytes(make_archive(image, colors, indexed))


if __name__ == "__main__":
    main()
