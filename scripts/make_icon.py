"""Erzeugt das Launcher-Icon (1024x1024 PNG) für `tauri icon`.
Aufruf: python scripts/make_icon.py src-tauri/icons/icon-source.png
"""
import sys
from PIL import Image, ImageDraw, ImageFilter, ImageFont

SIZE = 1024
OUT = sys.argv[1] if len(sys.argv) > 1 else "icon-source.png"
MARGIN = 48
RADIUS = 220

# Form: abgerundetes Quadrat als Maske
mask = Image.new("L", (SIZE, SIZE), 0)
ImageDraw.Draw(mask).rounded_rectangle((MARGIN, MARGIN, SIZE - MARGIN, SIZE - MARGIN), radius=RADIUS, fill=255)

# Diagonaler Farbverlauf (Violett oben links -> tiefes Lila unten rechts)
gradient = Image.new("RGBA", (SIZE, SIZE))
top, bottom = (149, 106, 255), (76, 29, 149)
px = gradient.load()
for y in range(SIZE):
    for x in range(SIZE):
        t = (x + y) / (2 * (SIZE - 1))
        px[x, y] = tuple(int(top[i] + (bottom[i] - top[i]) * t) for i in range(3)) + (255,)
base = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
base.paste(gradient, (0, 0), mask)

# Dezente, konzentrische "Runen"-Bögen, auf die Icon-Form beschnitten
runes = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
rune_draw = ImageDraw.Draw(runes)
cx, cy = SIZE / 2, SIZE / 2 + 60
for i in range(5):
    r = 250 + i * 62
    rune_draw.arc((cx - r, cy - r, cx + r, cy + r), start=215, end=325, fill=(255, 255, 255, 34), width=8)
runes.putalpha(Image.composite(runes.getchannel("A"), Image.new("L", (SIZE, SIZE), 0), mask))
base.alpha_composite(runes)

# Buchstabe G mit weichem Schatten, optisch zentriert
font = ImageFont.truetype(r"C:\Windows\Fonts\segoeuib.ttf", 600)
text = "G"
bbox = ImageDraw.Draw(base).textbbox((0, 0), text, font=font)
x = (SIZE - (bbox[2] - bbox[0])) / 2 - bbox[0]
y = (SIZE - (bbox[3] - bbox[1])) / 2 - bbox[1] + 6

shadow = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
ImageDraw.Draw(shadow).text((x, y + 20), text, font=font, fill=(20, 8, 50, 140))
shadow = shadow.filter(ImageFilter.GaussianBlur(16))
base.alpha_composite(shadow)
ImageDraw.Draw(base).text((x, y), text, font=font, fill=(255, 255, 255, 255))

base.save(OUT)
print("saved", OUT)
