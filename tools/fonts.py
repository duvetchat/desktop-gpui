#!/usr/bin/env python3
"""Makes assets/fonts' Inter, Roboto, Fira Mono and Fraunces from the source's own files (desktop-electrobun's
src/mainview/src/lib/fonts), with fontTools and Google's woff2_decompress (fontTools 4.29 can't read some of Roboto's):

    python3 -I tools/fonts.py <desktop-electrobun checkout> <the pinned commit>

- Each weight's subsets become one TTF, the latin first: latin, latin-ext, cyrillic, cyrillic-ext, greek, greek-ext,
  vietnamese and symbols, as many as the source ships. A browser picks a family's file by each face's unicode-range;
  GPUI's text systems take a face whole, so a face holds every script the source draws in it (#288).
- Roboto's slanted cuts are the browser's synthetic oblique, which the source draws its italic Roboto with: each glyph
  sheared by a quarter of its height around its own origin, a composite's parts with it (#296). Its layout tables,
  advances and side bearings stay the upright's.
- Fraunces is one variable font, split by script as the others are. Each place the source draws it in gets a static
  cut, a family of its own at that place's axes, made of every subset cut there (#297); GPUI sets no axes, and has no
  letter-spacing, so the wordmark's tracking is set into its advances. A title's family has a medium face beside its
  regular one, for the titles the source sets at weight 500 (#359).
- A face that isn't its family's regular or bold one is named into the family of its 400 face, with its weight as its
  style: the source's files name it as a family of its own («Inter Medium»), which GPUI never asks for (#363).

It checks what it makes: each subset's glyphs drawn as the subset draws them in the merged face, and each slanted glyph
the upright's sheared.
"""

import io
import os
import subprocess
import sys
import tempfile

from fontTools.merge import Merger, Options
from fontTools.misc.roundTools import otRound
from fontTools.pens.recordingPen import DecomposingRecordingPen
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

FONTS = "src/mainview/src/lib/fonts"
# Each face's family, the name its 400 file has and GPUI asks for (theme::faces), and its weights, as the source ships them.
FACES = {"inter": ("Inter", (400, 500, 600, 700)), "roboto": ("Roboto", (400, 500, 700)), "fira-mono": ("Fira Mono", (400, 500, 700))}
# Fraunces' cuts, each a family (theme::faces) at the optical size the source sets for a place: app.css's font-serif-sm,
# font-serif and font-serif-lg, and AuthScene's wordmark; each with SOFT 50 and WONK 0, as both set them, at font-normal's
# weight (400), and the titles' also at font-medium's (500), which the source sets some in (#359).
FRAUNCES = {"sm": ("Fraunces 24", 24, (400, 500)), "md": ("Fraunces 36", 36, (400, 500)), "lg": ("Fraunces 72", 72, (400, 500)), "wordmark": ("Fraunces Wordmark", 144, (400,))}
# Each weight's style, as a face's names say it.
STYLES = {400: "Regular", 500: "Medium", 600: "SemiBold"}
# The wordmark's tracking-[-0.03em].
TRACKING = -0.03
# The browser's synthetic oblique: x moves by a quarter of y.
SLANT = 0.25
HINTING = ("fpgm", "prep", "cvt ", "gasp")


def git(repo, *args):
    return subprocess.run(["git", "-C", repo, *args], check=True, capture_output=True).stdout


def saved(font):
    """The font's bytes, its dates as they are (fontTools would date the save)."""
    font.recalcTimestamp = False
    out = io.BytesIO()
    font.save(out)
    return out.getvalue()


def ttf(data):
    """A woff2 file as a TrueType font."""
    with tempfile.TemporaryDirectory() as tmp:
        with open(os.path.join(tmp, "font.woff2"), "wb") as f:
            f.write(data)
        subprocess.run(["woff2_decompress", os.path.join(tmp, "font.woff2")], check=True, capture_output=True)
        with open(os.path.join(tmp, "font.ttf"), "rb") as f:
            return TTFont(io.BytesIO(f.read()))


def outline(font, glyph):
    """The glyph as drawn, its components' contours in their places (a merge renames the glyphs two subsets share)."""
    glyphs = font.getGlyphSet()
    pen = DecomposingRecordingPen(glyphs)
    glyphs[glyph].draw(pen)
    return pen.value


def points(font, name):
    """A glyph's points as its `glyf` entry holds them, a composite's components in their places."""
    glyph = font["glyf"][name]
    return list(glyph.getCoordinates(font["glyf"])[0]) if glyph.numberOfContours != 0 else []


def instance(font, location):
    """A variable subset's static cut at the location's axes, without the STAT table it keeps: DirectWrite names a face
    by it ("Fraunces 36 Soft NonWonky"), and no face was found by the family the app asks for (#57)."""
    font = instancer.instantiateVariableFont(font, location)
    del font["STAT"]
    # Saved and read again, as the merge reads it: its points rounded as a file holds them.
    return TTFont(io.BytesIO(saved(font)))


def merged(repo, commit, name, location=None):
    """A face's subsets (`name`, as inter-400 or fraunces) in one font, a variable face's each cut at the location's axes
    first, checked: each subset's characters drawn and advanced as the subset has them."""
    label = f"{name} {location}" if location else name
    prefix = f"{FONTS}/{name}-"
    listed = git(repo, "ls-tree", "--name-only", commit, f"{FONTS}/").decode().split("\n")
    files = sorted((f for f in listed if f.startswith(prefix) and f.endswith(".woff2")), key=lambda f: (f != f"{prefix}latin.woff2", f))
    assert files and files[0] == f"{prefix}latin.woff2", f"{label}: no latin subset"
    fonts = [ttf(git(repo, "show", f"{commit}:{f}")) for f in files]
    if location:
        fonts = [instance(f, location) for f in fonts]
    # One hinting program for all of them, so a glyph's instructions mean the same in the merged face.
    for tag in HINTING:
        assert len({f[tag].compile(f) if tag in f else None for f in fonts}) == 1, f"{label}: {tag} differs"
    font = Merger(options=Options(drop_tables=[])).merge([io.BytesIO(saved(f)) for f in fonts])
    # The merge dates the face now: it keeps the latin's dates instead, so a run makes the same files as the last.
    font["head"].created, font["head"].modified = fonts[0]["head"].created, fonts[0]["head"].modified
    font = TTFont(io.BytesIO(saved(font)))
    cmap = font.getBestCmap()
    for sub in fonts:
        for code, glyph in sub.getBestCmap().items():
            assert outline(font, cmap[code]) == outline(sub, glyph), f"{label}: U+{code:04X} drawn differently"
            assert font["hmtx"][cmap[code]][0] == sub["hmtx"][glyph][0], f"{label}: U+{code:04X} advances differently"
    return font


def named(font, family, style):
    """The face named into `family` as its `style` face. A family's faces share its name and are told apart by their OS/2
    weight, which the face keeps: GPUI groups a family's faces by that name on every system (fontdb reads ID 16, else
    ID 1), then takes the one nearest the weight asked for. Its full and PostScript names are its own, as GPUI's macOS
    text system keeps a face by its PostScript name (#359, #363)."""
    names = font["name"]
    for record in names.names:
        record.string = {1: family, 2: style, 4: f"{family} {style}", 6: f"{family.replace(' ', '')}-{style}"}.get(record.nameID, record.toUnicode())
    if style != "Regular":
        # Its typographic family and style too, which the text systems read before IDs 1 and 2.
        names.setName(family, 16, 3, 1, 0x409)
        names.setName(style, 17, 3, 1, 0x409)
        # The family's other faces aren't its regular one (OS/2's REGULAR bit).
        font["OS/2"].fsSelection &= ~0x40
    return font


def fraunces(repo, commit, family, opsz, weight):
    """A cut of Fraunces under its own family, the name GPUI asks for (theme::faces), named by its weight's style."""
    return named(merged(repo, commit, "fraunces", {"wght": weight, "opsz": opsz, "SOFT": 50, "WONK": 0}), family, STYLES[weight])


def tracked(font, em):
    """The face with `em` of letter-spacing set into each glyph's advance."""
    step = otRound(em * font["head"].unitsPerEm)
    hmtx = font["hmtx"]
    for name in font.getGlyphOrder():
        advance, lsb = hmtx[name]
        hmtx[name] = (advance + step, lsb)
    return font


def slanted(upright):
    """Roboto's slanted cut of an upright face: every outline sheared, its names, flags and angle an italic's."""
    font = TTFont(io.BytesIO(saved(upright)))
    glyf = font["glyf"]
    for name in font.getGlyphOrder():
        glyph = glyf[name]
        if glyph.isComposite():
            # The browser skews a glyph as it's drawn, its components put together: each one's place moves too (#296).
            for component in glyph.components:
                # Placed by its points or transformed, a component would take more than its offset's shear.
                assert hasattr(component, "x") and not hasattr(component, "transform"), f"{name}: {component.glyphName}"
                component.x = otRound(component.x + component.y * SLANT)
        elif glyph.numberOfContours > 0:
            coordinates = glyph.coordinates
            for i, (x, y) in enumerate(coordinates):
                coordinates[i] = (otRound(x + y * SLANT), y)
    for name in font.getGlyphOrder():
        glyf[name].recalcBounds(glyf)
    names = font["name"]
    family, style = str(names.getName(6, 3, 1, 0x409)).split("-")
    italic = "Italic" if style == "Regular" else f"{style} Italic"
    full = f"{names.getName(4, 3, 1, 0x409)} Italic"
    postscript = f"{family}-{'' if style == 'Regular' else style}Italic"
    for record in names.names:
        record.string = {2: italic, 4: full, 6: postscript, 17: italic}.get(record.nameID, record.toUnicode())
    font["OS/2"].fsSelection = (font["OS/2"].fsSelection & ~0x40) | 0x01
    font["head"].macStyle |= 0x02
    # The side bearings stay the upright's, which no longer start every glyph at x = 0.
    font["head"].flags &= ~0x02
    font["post"].italicAngle = -14.04
    font["hhea"].caretSlopeRise, font["hhea"].caretSlopeRun = 4, 1
    font = TTFont(io.BytesIO(saved(font)))
    for name in upright.getGlyphOrder():
        assert font["hmtx"][name] == upright["hmtx"][name], f"{name}'s metrics changed"
        before, after = points(upright, name), points(font, name)
        # Within the rounding: a point's own and its component's place, half a unit each.
        sheared = len(before) == len(after) and all(y1 == y0 and abs(x1 - (x0 + y0 * SLANT)) <= 1 for (x0, y0), (x1, y1) in zip(before, after))
        assert sheared, f"{name} isn't the upright's sheared"
    return font


def write(font, name):
    with open(f"assets/fonts/{name}", "wb") as f:
        f.write(saved(font))
    print(name)


def main(repo, commit):
    for face, (family, weights) in FACES.items():
        for weight in weights:
            font = merged(repo, commit, f"{face}-{weight}")
            if weight not in (400, 700):
                font = named(font, family, STYLES[weight])
            write(font, f"{face}-{weight}.ttf")
            if face == "roboto":
                write(slanted(font), f"{face}-{weight}-italic.ttf")
    for cut, (family, opsz, weights) in FRAUNCES.items():
        for weight in weights:
            font = fraunces(repo, commit, family, opsz, weight)
            write(tracked(font, TRACKING) if cut == "wordmark" else font, f"fraunces-{cut}.ttf" if weight == 400 else f"fraunces-{cut}-{weight}.ttf")


if __name__ == "__main__":
    main(*sys.argv[1:3])
