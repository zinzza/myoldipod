"""프로그램 아이콘(assets/icon.ico, assets/icon.png)을 그린다. Pillow가 필요하다.

python scripts/make-icon.py
"""
import io
import struct
from pathlib import Path

from PIL import Image, ImageDraw

ASSETS = Path(__file__).resolve().parent.parent / "assets"
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
TOP, BOTTOM = (255, 149, 84), (222, 52, 122)
SCREEN = (38, 24, 48, 255)
WHITE = (255, 255, 255, 255)


def draw(size: int) -> Image.Image:
    n = size * 8 if size <= 128 else size * 4
    small = size <= 24

    def px(v):  # 0~100 좌표
        return v * n / 100

    # 위에서 아래로 주황 → 분홍
    column = Image.new("RGBA", (1, n))
    for y in range(n):
        t = y / (n - 1)
        column.putpixel((0, y), tuple(round(a + (b - a) * t) for a, b in zip(TOP, BOTTOM)) + (255,))
    mask = Image.new("L", (n, n), 0)
    edge = 0 if small else px(3)
    ImageDraw.Draw(mask).rounded_rectangle((edge, edge, n - 1 - edge, n - 1 - edge), n * 0.22, fill=255)
    image = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    image.paste(column.resize((n, n)), (0, 0), mask)

    # 화면이 네모난 작은 플레이어. 작은 크기에서는 음표만 크게 그린다.
    d = ImageDraw.Draw(image)
    grow = 1.0
    if small:
        grow = 1.45
    else:
        d.rounded_rectangle((px(19), px(19), px(81), px(81)), px(13), fill=WHITE)
        d.rounded_rectangle((px(25), px(25), px(75), px(75)), px(7), fill=SCREEN)

    def at(x, y):
        return px(50 + (x - 50) * grow), px(50 + (y - 50) * grow)

    # 음표
    for x, y in ((41.5, 62.5), (59, 59)):
        cx, cy = at(x, y)
        rx, ry = px(5.6 * grow), px(4.6 * grow)
        d.ellipse((cx - rx, cy - ry, cx + rx, cy + ry), fill=WHITE)
    for x, top, bottom in ((45.3, 38, 62.5), (62.8, 34.5, 59)):
        d.rectangle((*at(x - 1.8, top), *at(x + 1.8, bottom)), fill=WHITE)
    d.polygon([at(43.5, 38), at(64.6, 33.8), at(64.6, 41.3), at(43.5, 45.5)], fill=WHITE)
    return image.resize((size, size), Image.Resampling.LANCZOS)


def main():
    ASSETS.mkdir(exist_ok=True)
    images = [draw(size) for size in SIZES]
    blobs = []
    for image in images:
        out = io.BytesIO()
        image.save(out, "PNG", optimize=True)
        blobs.append(out.getvalue())
    # 크기마다 따로 그린 그림을 그대로 담는다.
    header, offset = struct.pack("<HHH", 0, 1, len(SIZES)), 6 + 16 * len(SIZES)
    for size, blob in zip(SIZES, blobs):
        header += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(blob), offset)
        offset += len(blob)
    (ASSETS / "icon.ico").write_bytes(header + b"".join(blobs))
    images[-1].save(ASSETS / "icon.png", optimize=True)


if __name__ == "__main__":
    main()
