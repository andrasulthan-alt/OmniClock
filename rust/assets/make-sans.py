"""Make the text font OmniClock uses: Inter in Regular and SemiBold, Latin only.

The screens are drawn by Slint's own renderer, which only knows the fonts it is given,
so the app carries its text font instead of using the phone's.

Usage: python make-sans.py <Inter[opsz,wght].ttf from google/fonts> <output folder>
Needs: pip install fonttools
"""
import os
import sys

from fontTools.subset import Options, Subsetter
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

src, out_dir = sys.argv[1], sys.argv[2]

# Latin, Latin-1, general punctuation (dashes, quotes, ellipsis, thin spaces),
# minus and multiplication signs, and the arrows and bullets used in labels.
UNICODES = (
    list(range(0x20, 0x7F))
    + list(range(0xA0, 0x180))
    + list(range(0x2000, 0x2070))
    + [0x2190, 0x2192, 0x2212, 0x00D7, 0x20AC]
)

for weight, style in ((400, "Regular"), (600, "SemiBold")):
    font = instantiateVariableFont(TTFont(src), {"wght": weight, "opsz": 14})
    opts = Options()
    opts.layout_features = ["kern", "liga", "calt", "tnum"]
    sub = Subsetter(opts)
    sub.populate(unicodes=UNICODES)
    sub.subset(font)
    name = font["name"]
    for rec in list(name.names):
        if rec.nameID in (1, 16):
            rec.string = "Inter"
        elif rec.nameID in (2, 17):
            rec.string = style
        elif rec.nameID == 4:
            rec.string = "Inter " + style
        elif rec.nameID == 6:
            rec.string = "Inter-" + style
    font["OS/2"].usWeightClass = weight
    font.save(os.path.join(out_dir, "inter-%s.ttf" % style.lower()))
