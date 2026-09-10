"""Extract the six production sprites from the original JIMAO HUD sheet."""

from pathlib import Path

from PIL import Image, ImageChops, ImageDraw


ROOT = Path(__file__).resolve().parent
SPRITES = {
    "map": (45, 205, 484, 392, 25),
    "control": (548, 205, 990, 392, 25),
    "active": (1053, 205, 1495, 392, 25),
    "panel": (43, 680, 485, 863, 24),
    "queued": (549, 680, 990, 863, 24),
    "utility": (1053, 680, 1495, 863, 24),
}


def main():
    source = Image.open(ROOT / "source.png").convert("RGBA")
    for name, (left, top, right, bottom, cut) in SPRITES.items():
        sprite = source.crop((left, top, right, bottom))
        width, height = sprite.size
        mask = Image.new("L", (width, height))
        ImageDraw.Draw(mask).polygon(
            (
                (cut, 0), (width - 1 - cut, 0), (width - 1, cut),
                (width - 1, height - 1 - cut), (width - 1 - cut, height - 1),
                (cut, height - 1), (0, height - 1 - cut), (0, cut),
            ),
            fill=255,
        )
        sprite.putalpha(ImageChops.multiply(sprite.getchannel("A"), mask))
        sprite.resize((224, 96), Image.Resampling.LANCZOS).save(
            ROOT / f"{name}.png", optimize=True
        )


if __name__ == "__main__":
    main()
