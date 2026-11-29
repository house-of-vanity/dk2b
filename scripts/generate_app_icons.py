"""Regenerate checked-in raster icons matching packaging/assets/dk2b.svg.

Development tool only: python -m pip install Pillow; python scripts/generate_app_icons.py
Package builds use checked-in assets and do not need Pillow.
"""
from pathlib import Path
from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[1] / "packaging/assets"
SCALE = 4


def curve(a, b, c, d):
    return [tuple((1-t)**3*a[j] + 3*(1-t)**2*t*b[j] + 3*(1-t)*t*t*c[j] + t**3*d[j]
                  for j in (0, 1)) for t in (i / 48 for i in range(49))]


def render(size):
    image = Image.new("RGBA", (256*SCALE, 256*SCALE))
    draw = ImageDraw.Draw(image)
    def polygon(points, fill):
        draw.polygon([(round(x*SCALE), round(y*SCALE)) for x, y in points], fill=fill)
    draw.rounded_rectangle((16*SCALE, 16*SCALE, 240*SCALE, 240*SCALE), radius=52*SCALE, fill="#121821")
    outer = [(64, 58), (118, 58)] + curve((118,58),(164,58),(190,84),(190,128)) + curve((190,128),(190,172),(164,198),(118,198)) + [(64,198)]
    inner = [(100,92),(100,164),(118,164)] + curve((118,164),(141,164),(154,152),(154,128)) + curve((154,128),(154,104),(141,92),(118,92))
    polygon(outer, "#68ddaa")
    polygon(inner, "#121821")
    for radius, color in ((27,"#121821"),(18,"#ff706d")):
        draw.ellipse(tuple(v*SCALE for v in (190-radius,190-radius,190+radius,190+radius)), fill=color)
    return image.resize((size,size), Image.Resampling.LANCZOS)


if __name__ == "__main__":
    ROOT.mkdir(parents=True, exist_ok=True)
    for size in (16, 24, 32, 48, 64, 128, 256, 512):
        render(size).save(ROOT / ("dk2b.png" if size == 256 else f"dk2b-{size}.png"))
    render(256).save(ROOT / "dk2b.ico", sizes=[(n,n) for n in (16,24,32,48,64,128,256)])
