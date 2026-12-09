#!/usr/bin/env python3
"""Make the fonts text boxes are drawn in (src-tauri/assets/fonts).

They come from Liberation 2 (SIL Open Font License 1.1), whose letters are
the same widths as the PDF standard fonts Helvetica, Times and Courier. A
text box therefore wraps and measures the same in Folio as in the saved PDF,
where it's written in those standard fonts.

The fonts are cut down to the characters the standard fonts have (Latin,
plus common punctuation), which makes them a fraction of the size. A
modified font may not keep the reserved name "Liberation", so they are
renamed "Folio Text Sans", "Folio Text Serif" and "Folio Text Mono".

    scripts/make-text-fonts.py [/usr/share/fonts/truetype/liberation2]

Needs fontTools (pip install fonttools).
"""
import pathlib
import sys

from fontTools import subset
from fontTools.ttLib import TTFont

SRC = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else "/usr/share/fonts/truetype/liberation2")
OUT = pathlib.Path(__file__).resolve().parent.parent / "src-tauri" / "assets" / "fonts"
FAMILIES = {"Sans": "sans", "Serif": "serif", "Mono": "mono"}
STYLES = {"Regular": "", "Bold": "-bold", "Italic": "-italic", "BoldItalic": "-bolditalic"}
STYLE_NAMES = {"Regular": "Regular", "Bold": "Bold", "Italic": "Italic", "BoldItalic": "Bold Italic"}
# Basic Latin, Latin-1, Latin Extended-A and B, general punctuation, euro,
# trade mark.
UNICODES = "U+0020-007E,U+00A0-024F,U+2010-2027,U+2030-203A,U+20AC,U+2122"


def rename(font: TTFont, family: str, style: str) -> None:
    full = f"{family} {STYLE_NAMES[style]}" if style != "Regular" else family
    ps = (family + "-" + style).replace(" ", "")
    names = {1: family, 2: STYLE_NAMES[style], 3: f"Folio: {full}", 4: full, 6: ps, 16: family, 17: STYLE_NAMES[style]}
    table = font["name"]
    for rec in list(table.names):
        if rec.nameID in names:
            table.setName(names[rec.nameID], rec.nameID, rec.platformID, rec.platEncID, rec.langID)
        elif rec.nameID in (18, 21, 22):
            table.removeNames(nameID=rec.nameID)


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    opts = subset.Options()
    # No kerning: the PDF standard fonts measure text without it, and the
    # lines have to break in the same places.
    opts.layout_features = []
    opts.drop_tables += ["kern", "GPOS"]
    opts.name_IDs = ["*"]
    opts.notdef_outline = True
    opts.hinting = False
    for fam, slug in FAMILIES.items():
        for style, suffix in STYLES.items():
            src = SRC / f"Liberation{fam}-{style}.ttf"
            font = subset.load_font(str(src), opts)
            sub = subset.Subsetter(opts)
            sub.populate(unicodes=subset.parse_unicodes(UNICODES))
            sub.subset(font)
            rename(font, f"Folio Text {fam}", style)
            dest = OUT / f"text-{slug}{suffix}.ttf"
            subset.save_font(font, str(dest), opts)
            print(dest.name, dest.stat().st_size)


if __name__ == "__main__":
    main()
