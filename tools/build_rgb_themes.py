"""Regenerate original RGB Face artwork and manifests; requires Pillow only."""
import colorsys
import hashlib
import json
import math
from io import BytesIO
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parents[1]
ARTWORK = ROOT / 'src/lumi/face_data/artwork'
ASSETS = {}


def card(x, y, width, height, hue=0, radius=24):
    """Bake neon edging into an opaque card: no runtime animation or blur."""
    scale = 3
    size = (width * scale, height * scale)
    outer = Image.new('L', size)
    inner = Image.new('L', size)
    ImageDraw.Draw(outer).rounded_rectangle((0, 0, size[0]-1, size[1]-1), radius=radius*scale, fill=255)
    ImageDraw.Draw(inner).rounded_rectangle((3*scale, 3*scale, size[0]-1-3*scale, size[1]-1-3*scale), radius=(radius-3)*scale, fill=255)
    outer = outer.resize((width, height), Image.Resampling.LANCZOS)
    inner = inner.resize((width, height), Image.Resampling.LANCZOS)
    image = Image.new('RGBA', (width, height))
    pixels = image.load()
    for py in range(height):
        for px in range(width):
            # Three RGB primaries and their intermediate hues across the rim.
            rgb = colorsys.hsv_to_rgb((hue + px / width * .80 + py / height * .20) % 1, .88, 1)
            edge = 1 - inner.getpixel((px, py)) / 255
            glow = .09 * math.exp(-min(px, py, width-1-px, height-1-py) / 13)
            base = (11 + 7*(1-py/height), 13 + 6*(1-py/height), 23 + 9*(1-py/height))
            pixels[px, py] = tuple(round(c*255*min(1, edge+glow) + b*(1-edge)) for c, b in zip(rgb, base)) + (outer.getpixel((px, py)),)
    stream = BytesIO()
    image.save(stream, format='PNG', optimize=True)
    data = stream.getvalue()
    digest = hashlib.sha256(data).hexdigest()
    name = 'rgb-' + digest[:12]
    ARTWORK.mkdir(exist_ok=True)
    (ARTWORK / (digest + '.png')).write_bytes(data)
    ASSETS[name] = {'path': 'assets/'+name+'.png', 'kind': 'image', 'sha256': digest, 'bytes': len(data),
                    'author': 'Lumi contributors', 'license': 'GPL-3.0-or-later',
                    'notice': 'Original procedural RGB card artwork by Lumi contributors. Generated with tools/build_rgb_themes.py. Licensed under GPL-3.0-or-later; see LICENSE.'}
    return {'type': 'image', 'asset': name, 'pos': [x, y], 'size': [width, height], 'anchor': 'nw'}


def text(value, x, y, size, color='#F4F6FF', static=False, fmt=None, backing=False):
    widget = {'type': 'text', 'text' if static else 'data': value, 'pos': [x, y], 'size': size, 'color': color}
    if fmt:
        widget['format'] = fmt
    if backing:
        widget['plate'] = {'color': '#121522', 'alpha': 255, 'pad': 8, 'radius': 16}
    return widget


def bar(role, x, y, width, color):
    return {'type': 'bar', 'data': role, 'rect': [x, y, width, 5], 'radius': 2, 'fg': color, 'bg': '#303044'}


def save(slug, name, description, font, accent, widgets):
    document = {'schema_version': 5, 'id': slug, 'name': name, 'description': description,
                'author': 'Lumi contributors', 'license': 'GPL-3.0-or-later', 'version': '1.0',
                'panel': {'width': 480, 'height': 480, 'shape': 'round'},
                'defaults': {'accent': accent, 'frequency_unit': 'GHz',
                             'font_family': 'builtin:'+font, 'font_style': 'Regular'},
                'assets': {w['asset']: ASSETS[w['asset']] for w in widgets if w['type']=='image'},
                'layout': {'interval': 2, 'widgets': widgets}}
    (ROOT / 'src/lumi/face_data' / (slug+'.json')).write_text(json.dumps(document, indent=2)+'\n')


def main():
    widgets = [text('clock.date', 240, 102, 21, '#C0C6DD', backing=True),
               card(76, 142, 328, 118, hue=.49), text('clock.time', 240, 201, 74),
               card(108, 291, 264, 82, hue=.83, radius=22),
               text('cpu.freq', 240, 316, 31, '$accent', fmt='{frequency}'),
               text('cpu.temp', 181, 349, 17, '#FF8CAC', fmt='CPU {value:.0f}{unit}'),
               text('gpu.temp', 300, 349, 17, '#65E5FF', fmt='GPU {value:.0f}{unit}'),
               text('S P E C T R U M', 240, 407, 11, '#C6CBE0', static=True, backing=True)]
    save('rgb-spectrum', 'RGB · Spectrum', 'A crisp Inter clock framed by a continuous rainbow rim, with fastest-core frequency and pink/cyan temperature accents. Static neon artwork keeps surrounding media visible.', 'inter', '#95FF92', widgets)

    widgets = [text('clock.time', 240, 102, 26, '#DCE6FF', backing=True),
               card(94, 151, 292, 208, hue=.92),
               text('FASTEST CORE', 240, 176, 12, '#B4BAD2', static=True),
               text('cpu.freq', 240, 216, 43, '$accent', fmt='{frequency}'),
               text('cpu.temp', 177, 261, 19, '#FF78AE', fmt='CPU {value:.0f}{unit}'),
               text('gpu.temp', 304, 261, 19, '#6AE3FF', fmt='GPU {value:.0f}{unit}'),
               text('cpu.load', 160, 297, 15, '#FF78AE', fmt='CPU {value:.0f}{unit}'),
               bar('cpu.load', 222, 295, 126, '#FF55A8'),
               text('mem.load', 160, 329, 15, '#6AE3FF', fmt='RAM {value:.0f}{unit}'),
               bar('mem.load', 222, 327, 126, '#42DFFF'),
               text('P U L S E', 240, 402, 12, '#BBC3D9', static=True, backing=True)]
    save('rgb-pulse', 'RGB · Pulse', 'A JetBrains Mono performance console in neon green, magenta and cyan. Fastest-core frequency, CPU/GPU temperatures and CPU/memory load share a rainbow-edged dark card. Static styling; no animated polling loop.', 'jetbrainsmono', '#8DFF5C', widgets)

    widgets = [text('clock.date', 240, 102, 18, '#C9BDDE', backing=True),
               card(88, 144, 304, 108, hue=.68, radius=18), text('clock.time', 240, 198, 62, '$accent'),
               card(108, 283, 264, 46, hue=.98, radius=17),
               text('cpu.load', 184, 306, 17, '#FF859D', fmt='CPU {value:.0f}{unit}'),
               bar('cpu.load', 261, 304, 82, '#FF4E74'),
               card(108, 344, 264, 46, hue=.34, radius=17),
               text('mem.load', 184, 367, 17, '#8FFFC6', fmt='RAM {value:.0f}{unit}'),
               bar('mem.load', 261, 365, 82, '#45F5AD'),
               text('A R C A D E', 240, 419, 10, '#BFB6DA', static=True, backing=True)]
    save('rgb-arcade', 'RGB · Arcade', 'An Orbitron clock with electric violet numerals and bright RGB edging. Separate red and green CPU/memory strips create a retro gaming HUD over your current media. Static artwork with editable text and meters.', 'orbitron', '#D09BFF', widgets)


if __name__ == '__main__':
    main()
