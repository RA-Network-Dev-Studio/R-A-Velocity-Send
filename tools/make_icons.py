#!/usr/bin/env python3
"""Regenerates the program icon and the tray icon from the dark R&A logo.

Needs Pillow. 64 px and up show the whole logo. Below that the wordmark turns
to noise, so those sizes show only "R&A", enlarged on the same dark tile.
"""

from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter

IMG = Path(__file__).resolve().parent.parent / "assets" / "img"
# "R&A" within the 1024 px artwork.
LETTERS = (136, 340, 888, 636)
SCALE = 16


def small(art: Image.Image, size: int) -> Image.Image:
    side = size * SCALE
    tile = Image.new("RGBA", (side, side))
    ImageDraw.Draw(tile).rounded_rectangle(
        (0, 0, side - 1, side - 1),
        radius=side // 5,
        fill=(14, 18, 24, 255),
        outline=(132, 166, 190, 255),
        width=max(SCALE, side // 28),
    )
    letters = art.crop(LETTERS)
    # The letters are light on near-black, so brightness is their coverage.
    mask = letters.convert("L").point(lambda v: max(0, min(255, (v - 55) * 255 // 90)))
    width = round(side * 0.86)
    height = round(width * letters.height / letters.width * 1.2)  # taller reads better
    mask = mask.resize((width, height), Image.LANCZOS)
    at = ((side - width) // 2, (side - height) // 2)
    tile.paste(Image.new("RGBA", (width, height), (240, 246, 252, 255)), at, mask)
    out = tile.resize((size, size), Image.LANCZOS)
    return out.filter(ImageFilter.UnsharpMask(radius=0.6, percent=70, threshold=0))


def main() -> None:
    art = Image.open(IMG / "R&A-Velocity-Send-dark.png").convert("RGBA")
    images = [small(art, s) for s in (16, 32, 48)]
    images += [art.resize((s, s), Image.LANCZOS) for s in (64, 256)]
    images[-1].save(
        IMG / "ra-velocity-send.ico",
        format="ICO",
        sizes=[i.size for i in images],
        append_images=images[:-1],
    )
    images[1].save(IMG / "ra-tray-32.png")


if __name__ == "__main__":
    main()
