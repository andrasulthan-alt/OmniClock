"""Make the Doto font OmniClock uses: weight 800, round dots, Latin only, family "Doto".

Usage: python make-font.py <Doto[ROND,wght].ttf from google/fonts> <output.ttf>
Needs: pip install fonttools
"""
import sys

from fontTools.subset import Options, Subsetter
from fontTools.ttLib import TTFont
from fontTools.varLib.instancer import instantiateVariableFont

src, out = sys.argv[1], sys.argv[2]
font = instantiateVariableFont(TTFont(src), {"wght": 800, "ROND": 100})

opts = Options()
opts.layout_features = ["kern", "liga", "tnum"]
sub = Subsetter(opts)
sub.populate(unicodes=list(range(0x20, 0x7F)) + list(range(0xA0, 0x100)) + [0x2009, 0x202F, 0x2212])
sub.subset(font)

name = font["name"]
for rec in list(name.names):
    if rec.nameID in (1, 4, 16):
        rec.string = "Doto"
    elif rec.nameID in (2, 17):
        rec.string = "Regular"
    elif rec.nameID == 6:
        rec.string = "Doto-Regular"
font["OS/2"].usWeightClass = 400
font.save(out)
