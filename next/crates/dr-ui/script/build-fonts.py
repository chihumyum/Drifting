#!/usr/bin/env python3
"""Builds the fonts dr-ui loads (docs/rust-rewrite/foundations/f5-ui.md, 「字体」).

The fonts are a build product, never committed. This script downloads the
pinned upstream files listed in ../assets/fonts/provenance.json, checks their
SHA-256, cuts the static weights, merges Latin and Chinese into one face per
weight and writes them to next/.cache/fonts/ (ignored by git). The output is
deterministic: the same inputs and fontTools version give the same bytes,
and the result is checked against the hashes in provenance.json.

GPUI on macOS cannot fall back to a font it loaded itself (CoreText's cascade
list only sees registered fonts), and it picks weights among static faces
only: a variable font always draws its default instance. So every face
carries both its Latin and its Chinese glyphs and nothing relies on fallback.

    Drifting Sans   Inter 14pt (Latin) + Noto Sans SC         400 500 600
    Drifting Serif  Newsreader 16pt (Latin) + Noto Serif SC   400 700, and
                    both slanted, as the family's italic
    Sarasa Mono SC  unchanged                                400

Drifting Sans' Latin was Source Sans 3 until 2026-12-06; the author chose a
face close to the system's own interface font that ships on every platform.
Its line box (`line_box` in provenance.json) stays the one Source Sans 3 and
Noto Sans SC made, so no text in the interface moves up or down.

GPUI on macOS, iOS and Android slants nothing itself: words an author made
italic were drawn upright (the author, 2026-12-27: 「好像Italic现在渲染没有
实际效果，并没有斜体」). Chinese has no italic of its own, so the italic is the
upright face leaning over, Latin and Chinese alike, as a browser draws it.

The merged families are Modified Versions under the SIL OFL 1.1: a new name
(no Reserved Font Name), every upstream copyright notice kept, still OFL.

    python3 -m pip install fonttools==4.60.1
    python3 crates/dr-ui/script/build-fonts.py            # in next/
    python3 crates/dr-ui/script/build-fonts.py --update   # after changing a pin

Downloads are cached in <out>/.sources and reused when their hash matches.
Sarasa ships as a 7z archive; it is opened with `tar` (bsdtar reads 7z) or,
failing that, `7z`.
"""

import argparse
import hashlib
import json
import math
import pathlib
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.request

import fontTools
from fontTools.merge import Merger
from fontTools.ttLib import TTFont
from fontTools.ttLib.scaleUpem import scale_upem
from fontTools.ttLib.tables import otTables
from fontTools.varLib import instancer

HERE = pathlib.Path(__file__).resolve().parent
ASSETS = HERE.parent / "assets" / "fonts"
PROVENANCE = ASSETS / "provenance.json"
DEFAULT_OUT = HERE.parent.parent.parent / ".cache" / "fonts"
FONTTOOLS = "4.60.1"
# Every built face carries this as its created and modified time (head
# table), so a rebuild gives the same bytes. 2026-11-07 00:00 UTC, as
# seconds since 1904-01-01.
EPOCH_1904 = 2082844800
STAMP = EPOCH_1904 + 1794009600

WEIGHT_NAMES = {400: "Regular", 500: "Medium", 600: "SemiBold", 700: "Bold"}


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def fetch(name, source, cache):
    """The pinned source `name`, downloaded once and checked."""
    url = source["url"]
    target = cache / source["file"]
    if target.exists() and sha256(target) == source["sha256"]:
        return target
    print(f"downloading {name}: {url}", flush=True)
    tmp = target.with_suffix(target.suffix + ".part")
    # curl first (it carries the system's certificates everywhere); Python's
    # own TLS as the fallback. The hash below is what is trusted.
    try:
        subprocess.run(["curl", "-sSfL", "--retry", "3", "-o", str(tmp), url], check=True)
    except (OSError, subprocess.CalledProcessError):
        with urllib.request.urlopen(url, timeout=120) as response, open(tmp, "wb") as out:
            shutil.copyfileobj(response, out)
    got = sha256(tmp)
    if got != source["sha256"]:
        tmp.unlink()
        sys.exit(f"{name}: SHA-256 {got} does not match the pinned {source['sha256']} ({url})")
    tmp.replace(target)
    return target


def extract(archive, member, expected, cache):
    """`member` out of a 7z archive, checked."""
    target = cache / member
    if target.exists() and sha256(target) == expected:
        return target
    with tempfile.TemporaryDirectory(dir=cache) as tmp:
        attempts = [
            ["tar", "-xf", str(archive), "-C", tmp, member],
            ["7z", "e", f"-o{tmp}", str(archive), member, "-y"],
        ]
        for cmd in attempts:
            try:
                subprocess.run(cmd, check=True, capture_output=True)
                break
            except (OSError, subprocess.CalledProcessError):
                continue
        else:
            sys.exit(f"could not open {archive.name}: neither `tar` nor `7z` reads it here")
        got = sha256(pathlib.Path(tmp) / member)
        if got != expected:
            sys.exit(f"{member}: SHA-256 {got} does not match the pinned {expected}")
        shutil.move(str(pathlib.Path(tmp) / member), target)
    return target


def static(path, location, scratch):
    """The face of a variable font at `location`, as a static TrueType font."""
    font = TTFont(path)
    axes = {a.axisTag: a for a in font["fvar"].axes}
    full = {tag: location.get(tag, axis.defaultValue) for tag, axis in axes.items()}
    font = instancer.instantiateVariableFont(font, full, updateFontNames=False)
    # fontTools.merge cannot merge these; a static face does not need STAT,
    # GPUI never lays text out vertically, and BASE goes back on afterwards.
    for tag in ("STAT", "BASE", "vhea", "vmtx", "VORG"):
        if tag in font:
            del font[tag]
    # Newsreader is drawn on 2000 units per em and Inter on 2048, the Noto
    # faces on 1000.
    if font["head"].unitsPerEm != 1000:
        scale_upem(font, 1000)
    name = "-".join(f"{k}{int(v)}" for k, v in sorted(full.items()))
    out = scratch / f"{pathlib.Path(path).stem}-{name}.ttf"
    font.save(out)
    return out


def set_names(font, family, weight, notices, italic=False):
    style = WEIGHT_NAMES[weight]
    ribbi = style in ("Regular", "Bold")
    if italic:
        style = "Italic" if style == "Regular" else f"{style} Italic"
    legacy_family = family if ribbi else f"{family} {style}"
    legacy_style = style if ribbi else "Regular"
    ps = f"{family.replace(' ', '')}-{style.replace(' ', '')}"
    name = font["name"]
    keep = {0, 7, 8, 9, 11, 12, 13, 14}
    name.names = [n for n in name.names if n.nameID in keep]
    for platform in ((3, 1, 0x409), (1, 0, 0)):
        def put(name_id, value):
            name.setName(value, name_id, *platform)

        put(0, " | ".join(notices))
        put(1, legacy_family)
        put(2, legacy_style)
        put(3, f"{ps};dr-ui")
        put(4, f"{family} {style}")
        put(5, "Version 1.001; built by dr-ui build-fonts.py from the upstream fonts in provenance.json")
        put(6, ps)
        put(16, family)
        put(17, style)
    os2 = font["OS/2"]
    os2.usWeightClass = weight
    # fsSelection: REGULAR (bit 6), BOLD (bit 5), ITALIC (bit 0);
    # USE_TYPO_METRICS (bit 7) kept.
    sel = os2.fsSelection & ~0b1100001
    if weight == 700:
        sel |= 1 << 5
    elif weight == 400 and not italic:
        sel |= 1 << 6
    if italic:
        sel |= 1
    os2.fsSelection = sel
    font["head"].macStyle = (1 if weight == 700 else 0) | (2 if italic else 0)


# The scripts whose runs keep the Chinese face's own forms of what both
# faces draw (latin_stays_latin).
CJK_SCRIPTS = ("hani", "kana")


def latin_stays_latin(font, latin_glyphs):
    """Keeps the Latin face's glyphs in Latin text.

    A character both faces draw (Latin letters, digits, punctuation, the
    quotes) maps to the Latin glyph; fontTools.merge renames the Chinese
    face's one and adds a `locl` lookup swapping the first for the second
    under every script the Chinese face declares. Noto declares `latn`,
    `cyrl` and `grek` too, so every Latin run was drawn in Noto's Latin, not
    Newsreader's or Source Sans 3's (Inter's now), and its full-width ’ showed as
    「Darcy’ s」 (2026-12-06). The swap stays for Chinese and Japanese runs,
    where the quotes are full-width; elsewhere it is taken out of `locl`.
    """
    gsub = font["GSUB"].table
    lookups = gsub.LookupList.Lookup
    swaps = [
        index
        for index, lookup in enumerate(lookups)
        if lookup.LookupType == 1
        and len(lookup.SubTable) == 1
        and "A" in lookup.SubTable[0].mapping
        and set(lookup.SubTable[0].mapping) <= latin_glyphs
        and not set(lookup.SubTable[0].mapping.values()) & latin_glyphs
    ]
    if len(swaps) != 1:
        sys.exit(f"expected one lookup from fontTools.merge swapping Latin glyphs, found {swaps}")
    swap = swaps[0]
    features = gsub.FeatureList.FeatureRecord
    # A feature shared with a Chinese or Japanese language system is copied
    # without the swap rather than changed.
    without = {}
    for script in gsub.ScriptList.ScriptRecord:
        if script.ScriptTag in CJK_SCRIPTS:
            continue
        systems = [script.Script.DefaultLangSys] + [r.LangSys for r in script.Script.LangSysRecord]
        for system in filter(None, systems):
            kept = []
            for index in system.FeatureIndex:
                record = features[index]
                if swap not in record.Feature.LookupListIndex:
                    kept.append(index)
                    continue
                if index not in without:
                    rest = [i for i in record.Feature.LookupListIndex if i != swap]
                    without[index] = None
                    if rest:
                        copy = otTables.FeatureRecord()
                        copy.FeatureTag = record.FeatureTag
                        copy.Feature = otTables.Feature()
                        copy.Feature.FeatureParams = None
                        copy.Feature.LookupListIndex = rest
                        copy.Feature.LookupCount = len(rest)
                        features.append(copy)
                        without[index] = len(features) - 1
                if without[index] is not None:
                    kept.append(without[index])
            system.FeatureIndex = kept
            system.FeatureCount = len(kept)
    # The feature list stays in tag order, every index moved with it.
    order = sorted(range(len(features)), key=lambda i: (features[i].FeatureTag, i))
    moved = {old: new for new, old in enumerate(order)}
    gsub.FeatureList.FeatureRecord = [features[i] for i in order]
    gsub.FeatureList.FeatureCount = len(order)
    for script in gsub.ScriptList.ScriptRecord:
        systems = [script.Script.DefaultLangSys] + [r.LangSys for r in script.Script.LangSysRecord]
        for system in filter(None, systems):
            system.FeatureIndex = sorted(moved[i] for i in system.FeatureIndex)
            if system.ReqFeatureIndex != 0xFFFF:
                system.ReqFeatureIndex = moved[system.ReqFeatureIndex]


def keep_line_box(font, box):
    """Sets the ascent, descent and line gap a line of the face is laid out on.

    fontTools.merge takes the larger ascent and the deeper descent of the two
    faces. GPUI centres that box on the line height (CoreText reads `hhea`,
    DirectWrite `OS/2`'s typo metrics: USE_TYPO_METRICS is set), so a new
    Latin face with another descent would move every line of the interface
    up or down. `box` holds the values the face keeps: `hhea` and `typo`,
    each [ascender, descender, line gap]. The Windows clipping box (usWin*)
    stays the merged one, which covers both faces' glyphs.
    """
    hhea = font["hhea"]
    hhea.ascent, hhea.descent, hhea.lineGap = box["hhea"]
    os2 = font["OS/2"]
    os2.sTypoAscender, os2.sTypoDescender, os2.sTypoLineGap = box["typo"]


def notice(path):
    return TTFont(path, lazy=True)["name"].getDebugName(0)


def merged(spec, sources, out_dir, scratch):
    weight = spec["weight"]
    latin = sources[spec["latin"]]
    cjk = sources[spec["cjk"]]
    location = {"wght": weight, **spec.get("latin_location", {})}
    parts = [static(latin, location, scratch), static(cjk, {"wght": weight}, scratch)]
    font = Merger().merge([str(p) for p in parts])
    latin_stays_latin(font, set(TTFont(parts[0]).getGlyphOrder()))
    if "line_box" in spec:
        keep_line_box(font, spec["line_box"])
    # The Chinese face's baselines (BASE) align its ideographs with the
    # Latin; same units per em, so they carry over as they are.
    cjk_face = TTFont(cjk)
    if "BASE" in cjk_face:
        base = cjk_face["BASE"]
        base.table.Version = 0x00010000
        if hasattr(base.table, "VarStore"):
            del base.table.VarStore
        font["BASE"] = base
    notices = []
    for path in (latin, cjk):
        text = notice(path)
        if text and text not in notices:
            notices.append(text)
    set_names(font, spec["family"], weight, notices)
    font.recalcTimestamp = False
    font["head"].created = STAMP
    font["head"].modified = STAMP
    target = out_dir / spec["file"]
    font.save(target)
    return target


def slanted(spec, out_dir):
    """An upright face built above, every glyph leaning `slant` degrees.

    The lean is about the baseline: advances, the line box and the shaping
    stay the upright face's, so making words italic moves nothing on the line.
    """
    font = TTFont(out_dir / spec["slant_of"])
    lean = math.tan(math.radians(spec["slant"]))
    glyf = font["glyf"]
    hmtx = font["hmtx"]
    for name in font.getGlyphOrder():
        glyph = glyf[name]
        glyph.removeHinting()
        if glyph.isComposite():
            # Its parts lean already; each moves over by how high it stands.
            for part in glyph.components:
                if hasattr(part, "transform") or not hasattr(part, "y"):
                    sys.exit(f"{spec['file']}: {name} is made of turned or pinned parts")
                part.x = round(part.x + part.y * lean)
        elif glyph.numberOfContours > 0:
            glyph.coordinates.transform(((1, 0), (lean, 1)))
            glyph.coordinates.toInt()
    for name in font.getGlyphOrder():
        glyph = glyf[name]
        glyph.recalcBounds(glyf)
        hmtx[name] = (hmtx[name][0], getattr(glyph, "xMin", 0))
    for tag in ("fpgm", "prep", "cvt ", "gasp"):
        if tag in font:
            del font[tag]
    font["post"].italicAngle = -spec["slant"]
    font["hhea"].caretSlopeRise = 1000
    font["hhea"].caretSlopeRun = round(1000 * lean)
    set_names(font, spec["family"], spec["weight"], [font["name"].getDebugName(0)], italic=True)
    font.recalcTimestamp = False
    target = out_dir / spec["file"]
    font.save(target)
    return target


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--out", type=pathlib.Path, default=DEFAULT_OUT)
    ap.add_argument("--update", action="store_true", help="record the built hashes in provenance.json")
    args = ap.parse_args()
    if fontTools.version != FONTTOOLS:
        sys.exit(f"fontTools {FONTTOOLS} is pinned (found {fontTools.version}): python3 -m pip install fonttools=={FONTTOOLS}")

    provenance = json.loads(PROVENANCE.read_text())
    out = args.out.resolve()
    cache = out / ".sources"
    cache.mkdir(parents=True, exist_ok=True)

    sources = {}
    for name, source in provenance["sources"].items():
        path = fetch(name, source, cache)
        if "member" in source:
            path = extract(path, source["member"], source["member_sha256"], cache)
        sources[name] = path

    mismatched = []
    with tempfile.TemporaryDirectory(dir=cache) as tmp:
        scratch = pathlib.Path(tmp)
        for spec in provenance["outputs"]:
            started = time.time()
            if "copy" in spec:
                target = out / spec["file"]
                shutil.copyfile(sources[spec["copy"]], target)
            elif "slant_of" in spec:
                target = slanted(spec, out)
            else:
                target = merged(spec, sources, out, scratch)
            got = sha256(target)
            print(f"{spec['file']}  {time.time() - started:.1f}s  {got[:12]}", flush=True)
            if args.update:
                spec["sha256"] = got
            elif spec.get("sha256") != got:
                mismatched.append((spec["file"], spec.get("sha256"), got))
    shutil.copyfile(ASSETS / "OFL-1.1.txt", out / "OFL-1.1.txt")

    if args.update:
        PROVENANCE.write_text(json.dumps(provenance, indent=2, ensure_ascii=False) + "\n")
        print(f"recorded the hashes in {PROVENANCE}")
    elif mismatched:
        for file, want, got in mismatched:
            print(f"{file}: built {got}, provenance.json pins {want}", file=sys.stderr)
        sys.exit("the build is not the pinned one; check the sources and fontTools, or rerun with --update")
    # What the loader and CI read to know the cache is this build.
    (out / "stamp.json").write_text(
        json.dumps({"provenance_sha256": sha256(PROVENANCE)}, indent=2) + "\n"
    )
    print(f"fonts in {out}")


if __name__ == "__main__":
    main()
