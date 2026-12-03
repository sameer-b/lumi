"""Portable first-install preferences; existing configuration remains authoritative."""
from copy import deepcopy

FACE_ID = "builtin:default-performance"
BRIGHTNESS = 100  # Captured from the maintainer setup; saved user brightness remains authoritative.
LEGACY_STATS = {'cpu.freq': {'background_color': '#613583',
              'background_opacity': 90,
              'color': '#FFFFFF',
              'enabled': True,
              'size': 70,
              'source': 'cpu.freq',
              'unit': 'GHz',
              'x': 240,
              'y': 146},
 'cpu.temp': {'background_color': '#613583',
              'background_opacity': 90,
              'color': '#FFFFFF',
              'enabled': True,
              'size': 38,
              'source': 'cpu.temp',
              'x': 160,
              'y': 385},
 'gpu.temp': {'background_color': '#613583',
              'background_opacity': 90,
              'color': '#FFFFFF',
              'enabled': True,
              'size': 38,
              'source': 'gpu.temp',
              'x': 330,
              'y': 385}}


def initial_overlay():
    from lumi import faces
    definition = faces.with_options(faces.get(FACE_ID))
    return {"enabled": True, "layout": "face", "stats": deepcopy(LEGACY_STATS),
            "face": {"id": FACE_ID, "definition": definition,
                     "options": deepcopy(definition["defaults"])}}
