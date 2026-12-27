"""Sand-brush icons for the chapter end, the dock and the user menu (white on
alpha, 96×96, shown at 13–20px). Same brush as glyphgen.py, plus a few filled
shapes (pressed dots, cut paper, carved holes). Each icon has a fixed seed, so
a rerun reproduces the committed pixels.

stones-triad.png            the chapter end: 三尊石, a dry garden's triad of stones
brush-laid / brush-lifted   mark finished (搁笔) / back to draft (提笔)
sprout.png                  new next chapter: a sprout with two leaves
shikigami.png               Agent review: a paper doll with an eye for a head
lock-open / lock-shut       dock lock: pills fold to dots / stay spread
plus.png                    dock new: two strokes, level then standing
enso / ink-disc / taiji     theme light / dark / system
wen.png                     language: the character 文
jizo.png                    Copilot: a small roadside stone figure, staff at its side
dharma-wheel.png            settings: a wheel with eight handles
movable-type.png            keyboard shortcuts: rows of type blocks
case-dew.png                import: a 垂露 stroke let down into an open case
case-rise.png               save as a file: the same drop turned over, rising out of the case
books.png                   bookshelf: three volumes, the last one leaning
gate-in / gate-out          sign in / sign out: a stroke through a door frame

Small glyphs, 9–16px, drawn a little heavier and finished with fine grain
(solid ink, a light dither only at the edges, no loose grains):

close.png                   two even diagonal strokes
arrow-back / arrow-forward  a 「く」 head and a shaft; forward is its mirror
chevron-down/right/up/left  one even stroke down and up, turned four ways
check.png                   a short press, then a long flick drying out
minus.png                   one level stroke
window-max.png              a box in one stroke round (a Windows window's maximize)
window-restore.png          that box with a second one standing behind it (restore)
loader.png                  an ensō a quarter short (spun in CSS)
trash.png                   a waste-paper basket (字纸篓) with a cross inside
edit.png                    a writing brush at a slant, a full head tapering to its tip
search.png                  an ensō and a short heavy handle
copy.png                    one sheet over another, a little offset
stop.png                    a square seal pressed solid
folder / folder-open / folder-plus   a cloth book case (书帙) shut, opened, and with a plus

Objects and states, also fine grain:

file-text.png               a sheet with its lower corner curling up
comment-plus.png            the comment icon, a plus at its corner
rotate.png                  a circle drawn backwards, arrowhead at its end
sort.png                    counting rods (算筹) laid long to short
status-done/-warning/-stopped  an inked round seal, a tick, 「！」 or a slash cut white
cloud.png                   祥云: a curl coiled at the left, two lobes, the tail run out beneath
checklist / checklist-plus  three rows, each after a small box; the first ticked
sticky-note.png             a slip tucked in at a slant, its top corner folded
mic.png                     a length of bamboo in a microphone holder
image / image-plus          a round moon window with hills in it
eraser.png                  a whisk (拂尘)
share.png                   a kite let out on the wind
layers.png                  three sheets laid one on another
branch.png                  a twig that forks, a bud on each end
view-grid / view-list       four square seals / three solid bars
open-book.png               two pages open, two lines on each
knots.png                   a cord with knots tied along it (结绳记事)

tea.png                     a cup just set down, still steaming (Project Home "recent")
incense.png                 一炷香: one stick in a squat burner, its ember lit, one wisp rising
                            (immersive writing: a sitting lasts a stick of incense).
                            ALTERNATES keeps the oil lamp and the closed eye drawn for it.
spread.png                  two heads turned outward, a dot left between them
locate.png                  a drop-shaped pin standing on its point, a white eye in it
new-storyline.png           a lane drawn as one level stroke, a plus above it
new-category.png            the element category's own sand corner, a plus beside it
folding-fan.png             開扇: a folding fan opened out, its leaf pressed solid with the
                            pleats cut white, the two guards one 「V」 gathering at the
                            rivet — every pleat opens or folds at once (expand or collapse
                            all groups). ALTERNATES keeps the other two drawn for it.
folding-fan-closed.png      閉扇: the same fan folded shut, the pleats gathered into one
                            narrow leaf with a pleat cut white down it, the guards a
                            narrow 「V」 on the rivet: fold every group (the open fan
                            unfolds them).

Where a character used to stand in for an icon (fine grain too):

arrow-down / -out / -in     the forward arrow turned down, up-right, down-left
both-ways.png               one shaft, a head at each end (a symmetric relation)
swap.png                    an arrow out above, one back below (swap a relation's ends)
stitched.png                线装册: a bound booklet (Agent conversation history)
task-todo / -doing / -done  an empty box, a dot in it, a tick flicked out of it
name-seal.png               名章: an upright seal, a head and shoulders cut white (account)
inkstone.png                砚: a slab, its well inked solid (models and API)
grip.png                    three short slants in a corner (a resize grip)
hook.png                    ↳: one stroke down and round, a head at its end (a deep link)
bridges.png                 筝柱: three strings, a bridge set on each at a different place
                            (manage the left column's Tabs; the author picked seed 9202)
lift.png                    上提: one heavy stroke pulled up, a 「人」 head on it (send to the Agent)
lift-bent.png               汇流上提: the same head, its shaft bent in from the lower left like a
                            stream running in to join the current (add to the Agent's running task)
pinwheel / pinwheel-solid   风车: four curled sails round a pin, hollow while the Agent works on a
                            comment and pressed solid once it finishes
thinking.png                风·林·火·山: 68 frames side by side (10 hold + 7 transition each),
                            a tornado breaking into leaves and jungle, catching into a flame,
                            spreading into mountain ranges and rolling back into the tornado,
                            stepped at 8 fps while the Agent thinks and resting on 山 (frame 57)
                            when finished. Replaces 星芒 (2026-11-15) in next/; 星芒 is still written as
                            thinking-star.png for 0.1 (its icons/thinking.png)

The selection bar's text formats, drawn as letters and marks (fine grain):

fmt-paragraph.png           正文: a pilcrow, an inked bowl hung on two upright stems
fmt-h1 / -h2 / -h3          标题: an H with its small numeral at the lower right
fmt-quote.png               引用: two pressed dots with their tails, a closing double quote
fmt-bold.png                粗体: a heavy B, the brush fully loaded
fmt-italic.png              斜体: one slanted I with short level strokes top and foot
fmt-underline.png           下划线: a U with one stroke drawn beneath it
fmt-strike.png              删除线: an S with one stroke drawn straight through it

Menu rows that had no icon of their own (2026-10-31, fine grain, one of three
candidates each):

brush-broken.png            已弃用: the writing brush snapped in two
fluff.png                   漂浮中: one dandelion seed carried off on its fluff
stone-sunk.png              休眠: a stone at the bottom, the water quiet above
ri / zi / zi-ri / wu        show the date / the word count / both / neither: 日, 字,
                            字日 side by side, 无
seal-fork.png               a chapter in every storyline: its seal, three lanes forking
seal-main.png               only in its main storyline: the main lane heavy, two faint
folder-none.png             no group: the closed case struck through
insert-row / insert-col     a new row inked solid below two drawn ones, a plus cut
                            white in it; the column is the row turned a quarter
list-bullet.png             a 「、」 leading each of three rows
list-ordered.png            1 2 3 brushed small, a row after each
table.png                   a table with its head row inked solid
code.png                    </>, words in a line
code-block.png              ‹› on a page of their own, a whole paragraph
highlight.png               a broad dry swash, a line of text over it
align-center / align-right  three rows of different lengths, centred / their right ends level
                            (the slash menu's 居中 / 右对齐, 2026-12-17)
brush-writing.png           sort by last edit: the brush still on the line it is writing
alpha-down.png              sort by title or name: the letter A and a falling arrow
lanes-stagger.png           sort by storyline order: three storyline dashes, each a step later

moon-left-hollow / moon-right-hollow  the sidebar toggles' crescents with the
                            inside cleared, the rim as thin, light and sandy as
                            the moon's faint outer ring: shown while that
                            sidebar is closed
moon-black-left / moon-black-right    the full moon of the same outline as
                            moon-left/right, filled solid with ink and finished
                            with fine grain: shown in front when a sidebar is
                            filled
moon-hollowfull-left / moon-hollowfull-right  that full moon's outline with its
                            inside cleared and sanded like moon-*-hollow: shown
                            behind the crescent while a sidebar is not filled
"""
import struct, sys, zlib
from pathlib import Path
import numpy as np

OUT = Path(sys.argv[1]); OUT.mkdir(parents=True, exist_ok=True)
S = 96

def write_png(path, alpha):
    a = (np.clip(alpha, 0, 1) * 255).astype(np.uint8)
    h, w = a.shape
    rgba = np.zeros((h, w, 4), np.uint8); rgba[..., :3] = 255; rgba[..., 3] = a
    raw = b"".join(b"\x00" + rgba[y].tobytes() for y in range(h))
    def chunk(t, d): return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0))
                     + chunk(b"IDAT", zlib.compress(raw, 9)) + chunk(b"IEND", b""))

def smooth(t): return t * t * (3 - 2 * t)

def noise1(n, k, rng):
    knots = rng.random(k + 1)
    x = np.linspace(0, k, n)
    i0 = np.minimum(x.astype(int), k - 1)
    t = smooth(x - i0)
    return knots[i0] * (1 - t) + knots[i0 + 1] * t

def resample(pts, step=0.6):
    """Evenly spaced points along a polyline (pixel units)."""
    pts = np.asarray(pts, float)
    seg = np.hypot(*np.diff(pts, axis=0).T)
    s = np.concatenate([[0], np.cumsum(seg)])
    n = max(2, int(s[-1] / step))
    u = np.linspace(0, s[-1], n)
    return np.stack([np.interp(u, s, pts[:, 0]), np.interp(u, s, pts[:, 1])], 1)

def catmull(points, per=24):
    p = np.asarray(points, float)
    p = np.vstack([p[0], p, p[-1]])
    out = []
    for i in range(1, len(p) - 2):
        p0, p1, p2, p3 = p[i - 1], p[i], p[i + 1], p[i + 2]
        for t in np.linspace(0, 1, per, endpoint=False):
            t2, t3 = t * t, t * t * t
            out.append(0.5 * ((2 * p1) + (-p0 + p2) * t + (2 * p0 - 5 * p1 + 4 * p2 - p3) * t2 + (-p0 + 3 * p1 - 3 * p2 + p3) * t3))
    out.append(p[-2])
    return np.array(out)

def brush(alpha, pts, thick, rng, load0=1.0, dry=0.5, taper=(0.08, 0.18)):
    """One dry stroke: heavy where it lands, drier and thinner as it goes."""
    h, w = alpha.shape
    pts = resample(pts)
    n = len(pts)
    wid = noise1(n, max(3, n // 40), rng)
    wob = noise1(n, max(3, n // 30), rng) - 0.5
    yy, xx = np.mgrid[0:h, 0:w].astype(float)
    tan = np.gradient(pts, axis=0); tan /= np.maximum(1e-6, np.hypot(*tan.T))[:, None]
    for k, (px, py) in enumerate(pts):
        s = k / (n - 1)
        load = load0 * (1.0 - dry * s)
        a_in = smooth(min(1.0, s / taper[0])) if taper[0] > 0 else 1.0
        a_out = smooth(min(1.0, (1 - s) / taper[1])) if taper[1] > 0 else 1.0
        r = thick * (0.65 + 0.5 * wid[k]) * (0.55 + 0.45 * min(a_in, a_out)) * (0.8 + 0.3 * load)
        px += -tan[k, 1] * wob[k] * 1.2; py += tan[k, 0] * wob[k] * 1.2
        x_lo, x_hi = int(max(0, px - r - 2)), int(min(w, px + r + 3))
        y_lo, y_hi = int(max(0, py - r - 2)), int(min(h, py + r + 3))
        if x_lo >= x_hi or y_lo >= y_hi: continue
        d = np.hypot(xx[y_lo:y_hi, x_lo:x_hi] - px, yy[y_lo:y_hi, x_lo:x_hi] - py)
        dab = np.clip((r - d) / 1.1, 0, 1) * load
        alpha[y_lo:y_hi, x_lo:x_hi] = np.maximum(alpha[y_lo:y_hi, x_lo:x_hi], dab)

def grain(alpha, rng, loose=0.006):
    h, w = alpha.shape
    g = rng.random((h, w))
    dither = (g < alpha * 1.12).astype(float) * (0.6 + 0.4 * rng.random((h, w)))
    out = alpha * 0.38 + dither * 0.62
    # A few loose grains thrown just past the stroke.
    near = np.zeros_like(alpha, bool)
    from_edge = (alpha > 0.02)
    for dy in (-2, -1, 0, 1, 2):
        for dx in (-2, -1, 0, 1, 2):
            near |= np.roll(np.roll(from_edge, dy, 0), dx, 1)
    toss = (rng.random((h, w)) < loose) & near & (alpha < 0.02)
    return np.where(toss, 0.35 + 0.3 * rng.random((h, w)), out)

def grain_fine(alpha, rng):
    """Finer sand for small glyphs: most of the stroke stays solid."""
    h, w = alpha.shape
    g = rng.random((h, w))
    dither = (g < alpha * 1.2).astype(float) * (0.75 + 0.25 * rng.random((h, w)))
    return np.clip(alpha * 0.7 + dither * 0.3, 0, 1)

def read_png_alpha(path):
    """The alpha of a committed mask (8-bit RGBA or grey+alpha, any filter)."""
    data = Path(path).read_bytes()
    pos, idat = 8, b""
    while pos < len(data):
        n, = struct.unpack(">I", data[pos:pos + 4]); kind = data[pos + 4:pos + 8]; body = data[pos + 8:pos + 8 + n]; pos += 12 + n
        if kind == b"IHDR": w, h, _, ct = struct.unpack(">IIBB", body[:10])
        elif kind == b"IDAT": idat += body
    ch = {6: 4, 4: 2}[ct]
    raw = zlib.decompress(idat); stride = w * ch
    out = np.zeros((h, stride), np.int32); prev = np.zeros(stride, np.int32); p = 0
    for y in range(h):
        f = raw[p]; cur = np.frombuffer(raw[p + 1:p + 1 + stride], np.uint8).astype(np.int32).copy(); p += 1 + stride
        if f == 2: cur = (cur + prev) & 255
        elif f in (1, 3, 4):
            for i in range(stride):
                a_ = cur[i - ch] if i >= ch else 0; b_ = prev[i]; c_ = prev[i - ch] if i >= ch else 0
                if f == 1: pr = a_
                elif f == 3: pr = (a_ + b_) // 2
                else:
                    pa, pb, pc = abs(b_ - c_), abs(a_ - c_), abs(a_ + b_ - 2 * c_)
                    pr = a_ if pa <= pb and pa <= pc else (b_ if pb <= pc else c_)
                cur[i] = (cur[i] + pr) & 255
        out[y] = cur; prev = cur
    return out.reshape(h, w, ch)[..., ch - 1] / 255.0

ICON_DIR = Path(__file__).resolve().parents[2] / "src/assets/design/icons"
SAND_DIR = ICON_DIR.parent / "sand"

# ── Paths ──

def line(p0, p1, n=28):
    return [(p0[0] + (p1[0] - p0[0]) * t, p0[1] + (p1[1] - p0[1]) * t) for t in np.linspace(0, 1, n)]

def arc(cx, cy, rx, ry, a0, a1, n=80):
    """Angles in degrees, 0 = right, 90 = down (screen space)."""
    t = np.deg2rad(np.linspace(a0, a1, n))
    return [(cx + rx * np.cos(u), cy + ry * np.sin(u)) for u in t]

def curve(points, per=24):
    return [tuple(p) for p in catmull(points, per)]

def poly(*corners, n=20):
    out = []
    for i in range(len(corners) - 1):
        out += line(corners[i], corners[i + 1], n)[:-1]
    out.append(corners[-1])
    return out

# ── Fills ──

YY, XX = np.mgrid[0:S, 0:S].astype(float) + 0.5

def new(): return np.zeros((S, S))

def disc(a, cx, cy, r, rng, wob=0.08, squash=1.0, load=1.0):
    """A pressed ink dot: round, edges a little uneven."""
    ang = np.arctan2(YY - cy, XX - cx)
    w = 1 + wob * np.sin(3 * ang + rng.uniform(0, 6)) + wob * 0.5 * np.sin(5 * ang + rng.uniform(0, 6))
    d = np.hypot(XX - cx, (YY - cy) / squash) / (r * w)
    body = np.clip((1 - d) * r / 1.3, 0, 1) * load * (0.9 + 0.1 * rng.random((S, S)))
    np.maximum(a, body, out=a)

def fill_poly(a, pts, rng, load=1.0, soft=1.1, rough=0.6):
    """Fill a closed polygon with ink; the edge is a little ragged."""
    pts = np.asarray(pts, float)
    x0, y0 = pts[:, 0], pts[:, 1]
    x1, y1 = np.roll(x0, -1), np.roll(y0, -1)
    inside = np.zeros((S, S), bool)
    dmin = np.full((S, S), 1e9)
    for i in range(len(pts)):
        ax, ay, bx, by = x0[i], y0[i], x1[i], y1[i]
        cond = ((ay > YY) != (by > YY))
        xint = ax + (YY - ay) * (bx - ax) / np.where(by - ay == 0, 1e-9, by - ay)
        inside ^= cond & (XX < xint)
        vx, vy = bx - ax, by - ay
        L = max(1e-9, vx * vx + vy * vy)
        t = np.clip(((XX - ax) * vx + (YY - ay) * vy) / L, 0, 1)
        dmin = np.minimum(dmin, np.hypot(XX - (ax + t * vx), YY - (ay + t * vy)))
    jitter = (rng.random((S, S)) - 0.5) * rough * 2
    sd = np.where(inside, dmin, -dmin) + jitter
    body = np.clip(sd / soft + 0.5, 0, 1) * load * (0.9 + 0.1 * rng.random((S, S)))
    np.maximum(a, body, out=a)

def erase(a, mask_alpha):
    """Carve (阴刻) a shape out of an inked area."""
    a *= (1 - np.clip(mask_alpha, 0, 1))

def block(a, rng, x0, y0, x1, y1, tilt=0.0):
    """A filled block turned a little off true."""
    cx, cy = (x0 + x1) / 2, (y0 + y1) / 2
    c, s = np.cos(tilt), np.sin(tilt)
    R = lambda x, y: (cx + (x - cx) * c - (y - cy) * s, cy + (x - cx) * s + (y - cy) * c)
    fill_poly(a, [R(x0, y0), R(x1, y0), R(x1, y1), R(x0, y1)], rng, rough=0.8)

def dot_stroke(a, cx, cy, rng, s=1.0):
    """A calligraphic 点: lands thin, presses down into a round belly."""
    brush(a, line((cx - 7 * s, cy - 9 * s), (cx + 1 * s, cy + 1 * s), 16), 6.2 * s, rng, load0=1.0, dry=0.0, taper=(0.85, 0.0))
    disc(a, cx + 1.5 * s, cy + 2.5 * s, 7.2 * s, rng, wob=0.06)

# ── Chapter end ──

def stones_triad(rng):
    """三尊石: one big stone at the back, two smaller in front."""
    a = new()
    disc(a, 48, 32, 15.5, rng, wob=0.1, squash=0.88)
    disc(a, 24, 66, 12, rng, wob=0.1, squash=0.85)
    disc(a, 72, 67, 10, rng, wob=0.1, squash=0.85)
    return a

def brush_rest(a, rng):
    brush(a, poly((26, 82), (36, 70), (44, 76), (52, 64), (60, 76), (68, 70), (78, 82), n=12) + line((78, 82), (26, 82), 20), 2.8, rng, load0=1.0, dry=0.15, taper=(0.04, 0.06))

def brush_laid(rng):
    """搁笔: the brush laid across its rest — writing done."""
    a = new()
    brush_rest(a, rng)
    brush(a, line((26, 54), (90, 52)), 3.1, rng, load0=1.0, dry=0.25, taper=(0.02, 0.06))
    brush(a, line((28, 55), (6, 59), 20), 6.4, rng, load0=1.0, dry=0.1, taper=(0.0, 0.9))
    return a

def brush_lifted(rng):
    """提笔: the brush lifted off its rest again."""
    a = new()
    brush_rest(a, rng)
    brush(a, line((44, 40), (84, 8)), 3.1, rng, load0=1.0, dry=0.25, taper=(0.02, 0.06))
    brush(a, line((45, 39), (30, 56), 20), 6.4, rng, load0=1.0, dry=0.1, taper=(0.0, 0.9))
    return a

def sprout(rng):
    """新芽: a sprout with two leaves out of a line of soil."""
    a = new()
    brush(a, line((16, 82), (80, 81)), 3.0, rng, load0=0.9, dry=0.3, taper=(0.06, 0.12))
    brush(a, curve([(48, 81), (47, 62), (49, 44)]), 3.0, rng, load0=1.0, dry=0.2, taper=(0.0, 0.1))
    brush(a, curve([(46, 46), (34, 30), (14, 28)]), 7.2, rng, load0=1.0, dry=0.1, taper=(0.45, 0.45))
    brush(a, curve([(50, 42), (64, 22), (84, 16)]), 7.6, rng, load0=1.0, dry=0.1, taper=(0.45, 0.45))
    return a

def shikigami(rng):
    """式神: a paper doll cut flat, an eye where its head would be — the eye
    inked solid, its pupil left white."""
    a = new()
    pts = [(36, 35), (12, 37), (12, 48), (36, 47), (38, 65), (31, 90), (44, 90), (48, 73),
           (52, 90), (65, 90), (58, 65), (60, 47), (84, 48), (84, 37), (60, 35)]
    fill_poly(a, pts, rng, rough=0.9)
    upper = curve([(20, 18), (32, 5), (64, 4), (76, 17)], 12)
    lower = curve([(76, 17), (62, 30), (34, 30), (20, 18)], 12)
    fill_poly(a, upper + lower, rng, rough=0.7)
    pupil = new()
    disc(pupil, 48, 17, 6.6, np.random.default_rng(17), wob=0.05)
    erase(a, np.clip(pupil * 1.3, 0, 1))
    return a

# ── Dock ──

def lock_body(a, rng):
    fill_poly(a, curve([(20, 44), (76, 44), (80, 64), (76, 86), (20, 86), (16, 64), (20, 44)], 6), rng, rough=0.7)
    hole = new()
    disc(hole, 48, 60, 5.2, np.random.default_rng(3), wob=0.02)
    fill_poly(hole, [(45, 62), (51, 62), (52.5, 76), (43.5, 76)], np.random.default_rng(4), rough=0.0)
    erase(a, hole)

def lock_open(rng):
    """The shackle swung up off one leg: the pills fold back to dots."""
    a = new()
    lock_body(a, rng)
    brush(a, curve([(66, 46), (66, 24), (77, 11), (89, 17), (91, 30)]), 4.0, rng, load0=1.0, dry=0.2, taper=(0.02, 0.04))
    return a

def lock_shut(rng):
    """The shackle home: the pills stay spread."""
    a = new()
    lock_body(a, rng)
    brush(a, curve([(30, 46), (30, 26), (48, 12), (66, 26), (66, 46)]), 4.0, rng, load0=1.0, dry=0.2, taper=(0.02, 0.04))
    return a

def plus(rng):
    """A level stroke, then a standing one."""
    a = new()
    brush(a, line((14, 49), (82, 47)), 4.0, rng, load0=1.0, dry=0.3, taper=(0.08, 0.15))
    brush(a, line((48, 14), (49, 83)), 3.8, rng, load0=1.0, dry=0.3, taper=(0.08, 0.15))
    return a

# ── User menu ──

def jizo(rng):
    """地藏: a small roadside stone figure, a bib carved on its chest, a staff
    at its side."""
    a = new()
    disc(a, 40, 22, 12.5, rng, wob=0.05)
    body = curve([(30, 37), (24, 52), (18, 72), (16, 84), (64, 84), (62, 72), (56, 52), (50, 37), (30, 37)], 8)
    fill_poly(a, body, rng, rough=0.8)
    bib = new()
    brush(bib, line((26, 45), (40, 56), 12) + line((40, 56), (54, 45), 12), 2.4, np.random.default_rng(5), dry=0.0, taper=(0, 0))
    erase(a, bib)
    fill_poly(a, [(10, 86), (70, 86), (70, 92), (10, 92)], rng, rough=0.6)
    brush(a, line((80, 18), (80, 92)), 2.6, rng, load0=1.0, dry=0.25, taper=(0.02, 0.05))
    brush(a, arc(80, 13, 6, 7, 0, 360, 40), 2.2, rng, load0=0.95, dry=0.2, taper=(0.05, 0.05))
    return a

def enso(rng):
    """Light theme: an empty circle."""
    a = new(); brush(a, arc(48, 48, 30, 30, -110, 270, 150), 3.6, rng, load0=1.0, dry=0.3, taper=(0.04, 0.12)); return a

def ink_disc(rng):
    """Dark theme: the circle inked solid."""
    a = new(); disc(a, 48, 48, 32, rng, wob=0.04); return a

def taiji(rng):
    """Follow the system: the circle half dark, an S through the centre."""
    a = new()
    brush(a, arc(48, 48, 30, 30, -110, 270, 150), 3.6, rng, load0=1.0, dry=0.3, taper=(0.04, 0.12))
    s = arc(48, 33, 15, 15, -90, 90, 30) + arc(48, 63, 15, 15, -90, -270, 30)
    rim = arc(48, 48, 30, 30, 90, 270, 50)
    fill_poly(a, s + rim, rng, rough=0.5)
    disc(a, 48, 63, 4.5, rng)
    erase(a, np.clip((5 - np.hypot(XX - 48, YY - 33)) / 1.2, 0, 1))
    return a

def wen(rng):
    """文: 点, 横, 撇, 捺 — the character for writing and language."""
    a = new()
    dot_stroke(a, 46, 14, rng, s=0.75)
    brush(a, line((14, 32), (82, 30)), 3.6, rng, load0=1.0, dry=0.2, taper=(0.08, 0.06))
    brush(a, curve([(66, 36), (54, 60), (34, 78), (12, 88)]), 4.0, rng, load0=1.0, dry=0.3, taper=(0.04, 0.6))
    brush(a, curve([(30, 40), (44, 60), (64, 78), (86, 86)]), 4.2, rng, load0=0.95, dry=0.0, taper=(0.4, 0.04))
    return a

def dharma_wheel(rng):
    """法轮: a wheel with eight handles round its rim."""
    a = new()
    brush(a, arc(48, 48, 22, 22, -100, 270, 120), 3.6, rng, load0=1.0, dry=0.25, taper=(0.03, 0.08))
    for k in range(8):
        ang = np.deg2rad(k * 45 + 22.5)
        brush(a, [(48 + np.cos(ang) * r, 48 + np.sin(ang) * r) for r in np.linspace(25, 39, 10)], 3.8, rng,
              load0=1.0, dry=0.1, taper=(0.0, 0.2))
    disc(a, 48, 48, 7, rng)
    return a

def movable_type(rng):
    """活字: type blocks set in two rows, a long one beneath."""
    a = new()
    for y in (20, 42):
        for x in (12, 38, 64):
            j = rng.uniform(-1.5, 1.5)
            block(a, rng, x + j, y, x + 20 + j, y + 16, tilt=rng.uniform(-0.06, 0.06))
    block(a, rng, 22, 66, 74, 80, tilt=rng.uniform(-0.03, 0.03))
    return a

def case_dew(rng):
    """垂露: a stroke let down into an open case, a hair at the top, landing heavy."""
    a = new()
    brush(a, poly((18, 44), (18, 84), (78, 84), (78, 44), n=24), 3.4, rng, load0=1.0, dry=0.25, taper=(0.04, 0.06))
    side_l = curve([(48, 4), (45.5, 22), (41.5, 42), (38.5, 56)], 10)
    side_r = curve([(57.5, 56), (54.5, 42), (50.5, 22), (48, 4)], 10)
    fill_poly(a, side_l + arc(48, 57, 9.5, 9, 190, -10, 24) + side_r, rng, rough=0.6)
    return a

def case_rise(rng):
    """The import's drop turned over: full at the top, a hair where it leaves the case."""
    a = new()
    brush(a, poly((18, 44), (18, 84), (78, 84), (78, 44), n=24), 3.4, rng, load0=1.0, dry=0.25, taper=(0.04, 0.06))
    flip = lambda pts: [(x, 70 - y) for x, y in pts]
    side_l = curve([(48, 4), (45.5, 22), (41.5, 42), (38.5, 56)], 10)
    side_r = curve([(57.5, 56), (54.5, 42), (50.5, 22), (48, 4)], 10)
    fill_poly(a, flip(side_l + arc(48, 57, 9.5, 9, 190, -10, 24) + side_r), rng, rough=0.6)
    return a

def books(rng):
    """Three volumes standing on a shelf, the last one leaning."""
    a = new()
    brush(a, line((6, 86), (90, 86)), 2.8, rng, load0=0.95, dry=0.25, taper=(0.03, 0.05))
    block(a, rng, 14, 28, 25, 82)
    block(a, rng, 32, 16, 43, 82)
    fill_poly(a, [(52, 82), (63, 82), (82, 32), (72, 28)], rng, rough=0.7)
    return a

def door_frame(a, rng, x0, x1):
    """Left post, lintel and right post in one stroke."""
    brush(a, poly((x0, 90), (x0, 12), (x1, 12), (x1, 90), n=36), 3.6, rng, load0=1.0, dry=0.3, taper=(0.04, 0.08))

def arrow(a, rng, x0, x1, y=56):
    brush(a, line((x0, y), (x1, y)), 3.6, rng, load0=1.0, dry=0.1, taper=(0.1, 0.0))
    brush(a, line((x1, y), (x1 - 14, y - 12), 10), 3.2, rng, load0=1.0, dry=0.2, taper=(0.0, 0.3))
    brush(a, line((x1, y), (x1 - 14, y + 12), 10), 3.2, rng, load0=1.0, dry=0.2, taper=(0.0, 0.3))

def gate_in(rng):
    """Sign in: a stroke led in through the door frame."""
    a = new(); door_frame(a, rng, 36, 86); arrow(a, rng, 4, 64); return a

def gate_out(rng):
    """Sign out: the stroke led back out."""
    a = new(); door_frame(a, rng, 10, 60); arrow(a, rng, 32, 92); return a

# ── Small glyphs ──

G = 4.0   # glyph stroke radius

def close(rng):
    a = new()
    brush(a, line((20, 20), (76, 76)), G, rng, load0=1.0, dry=0.25, taper=(0.08, 0.12))
    brush(a, line((76, 20), (20, 76)), G, rng, load0=1.0, dry=0.25, taper=(0.08, 0.12))
    return a

def arrow_back(rng):
    a = new()
    brush(a, poly((44, 22), (16, 48), (44, 74), n=24), G, rng, load0=1.0, dry=0.25, taper=(0.1, 0.1))
    brush(a, line((18, 48), (84, 48)), G, rng, load0=1.0, dry=0.35, taper=(0.04, 0.15))
    return a

def chevron_down(rng):
    a = new()
    brush(a, poly((20, 34), (48, 64), (76, 34), n=24), G * 1.1, rng, load0=1.0, dry=0.2, taper=(0.08, 0.08))
    return a

def check(rng):
    a = new()
    brush(a, line((16, 50), (38, 74), 16), G * 1.1, rng, load0=1.0, dry=0.0, taper=(0.3, 0.0))
    brush(a, curve([(38, 74), (58, 48), (84, 18)]), G * 1.15, rng, load0=1.0, dry=0.4, taper=(0.0, 0.6))
    return a

def minus(rng):
    a = new(); brush(a, line((18, 49), (78, 47)), G * 1.05, rng, load0=1.0, dry=0.3, taper=(0.08, 0.15)); return a

def window_max(rng):
    a = new()
    brush(a, poly((22, 24), (74, 23), (75, 73), (21, 74), (22, 24), n=26), G * 0.9, rng,
          load0=1.0, dry=0.2, taper=(0.03, 0.05))
    return a

def window_restore(rng):
    a = new()
    brush(a, poly((36, 16), (80, 15), (81, 60), n=26), G * 0.85, rng, load0=0.9, dry=0.3, taper=(0.04, 0.12))
    brush(a, poly((16, 34), (62, 33), (63, 80), (15, 81), (16, 34), n=26), G * 0.9, rng,
          load0=1.0, dry=0.2, taper=(0.03, 0.05))
    return a

def loader(rng):
    a = new(); brush(a, arc(48, 48, 30, 30, -90, 190, 120), G * 1.05, rng, load0=1.0, dry=0.6, taper=(0.04, 0.35)); return a

def trash(rng):
    # Centred in the square like the other small glyphs (it once sat 12px low).
    a = new()
    brush(a, poly((14, 22), (24, 74), (72, 74), (82, 22), n=24), G * 0.9, rng, load0=1.0, dry=0.2, taper=(0.03, 0.05))
    brush(a, line((10, 22), (86, 22)), G, rng, load0=1.0, dry=0.15, taper=(0.04, 0.05))
    brush(a, line((34, 34), (62, 64), 20), G * 0.7, rng, load0=1.0, dry=0.2, taper=(0.08, 0.12))
    brush(a, line((62, 34), (34, 64), 20), G * 0.7, rng, load0=1.0, dry=0.2, taper=(0.08, 0.12))
    return a

def edit(rng):
    a = new()
    brush(a, line((40, 58), (86, 12)), G * 0.75, rng, load0=1.0, dry=0.2, taper=(0.02, 0.05))
    head = curve([(44, 50), (36, 54), (24, 68), (10, 88), (28, 74), (42, 64), (48, 56), (44, 50)], 8)
    fill_poly(a, head, rng, rough=0.6)
    return a

def search(rng):
    a = new()
    brush(a, arc(40, 40, 24, 24, -120, 250, 120), G, rng, load0=1.0, dry=0.3, taper=(0.04, 0.12))
    brush(a, line((58, 58), (84, 84)), G * 1.45, rng, load0=1.0, dry=0.15, taper=(0.05, 0.15))
    return a

def copy(rng):
    a = new()
    brush(a, poly((14, 64), (14, 12), (62, 12), n=22), G * 0.8, rng, load0=0.9, dry=0.2, taper=(0.03, 0.08))
    brush(a, poly((32, 30), (82, 30), (82, 84), (32, 84), (32, 30), n=22), G * 0.8, rng, load0=1.0, dry=0.15, taper=(0.02, 0.02))
    return a

def stop(rng):
    a = new()
    c, s = np.cos(0.05), np.sin(0.05)
    R = lambda x, y: (48 + (x - 48) * c - (y - 48) * s, 48 + (x - 48) * s + (y - 48) * c)
    fill_poly(a, [R(22, 22), R(74, 22), R(74, 74), R(22, 74)], rng, rough=0.9)
    return a

def folder(rng):
    """书帙: the case closed round its sheets, a bone clasp holding it."""
    a = new()
    brush(a, poly((12, 30), (84, 30), (84, 82), (12, 82), (12, 30), n=26), G * 0.85, rng, load0=1.0, dry=0.2, taper=(0.02, 0.02))
    brush(a, line((12, 44), (84, 44), 24), G * 0.55, rng, load0=0.85, dry=0.2, taper=(0.03, 0.03))
    brush(a, line((76, 56), (94, 56), 10), G * 0.8, rng, load0=1.0, dry=0.1, taper=(0.02, 0.02))
    disc(a, 92, 56, 3.8, rng)
    return a

def folder_open(rng):
    """The case's flap folded back, the sheets showing."""
    a = new()
    brush(a, poly((12, 44), (12, 82), (84, 82), (84, 44), n=24), G * 0.85, rng, load0=1.0, dry=0.2, taper=(0.02, 0.02))
    brush(a, poly((12, 44), (26, 14), (94, 14), (84, 44), n=22), G * 0.75, rng, load0=0.95, dry=0.25, taper=(0.03, 0.05))
    for y in (56, 68):
        brush(a, line((24, y), (70, y), 16), G * 0.5, rng, load0=0.85, dry=0.3, taper=(0.05, 0.1))
    return a

def folder_plus(rng):
    """The closed case, a plus at its lower right."""
    a = new()
    brush(a, poly((12, 30), (66, 30), n=24), G * 0.85, rng, load0=1.0, dry=0.2, taper=(0.02, 0.02))
    brush(a, poly((84, 46), (84, 30), (66, 30), n=12), G * 0.85, rng, load0=1.0, dry=0.2, taper=(0.02, 0.02))
    brush(a, poly((12, 30), (12, 82), (56, 82), n=24), G * 0.85, rng, load0=1.0, dry=0.2, taper=(0.02, 0.02))
    brush(a, line((12, 44), (60, 44), 18), G * 0.55, rng, load0=0.85, dry=0.2, taper=(0.03, 0.03))
    brush(a, line((62, 64), (88, 64), 14), G * 0.85, rng, load0=1.0, dry=0.1, taper=(0.05, 0.05))
    brush(a, line((75, 51), (75, 77), 14), G * 0.85, rng, load0=1.0, dry=0.1, taper=(0.05, 0.05))
    return a

# ── Objects and states ──

T = G

def plus_at(a, rng, cx, cy, r=12, th=None):
    th = th or T * 0.85
    brush(a, line((cx - r, cy), (cx + r, cy), 14), th, rng, load0=1.0, dry=0.1, taper=(0.05, 0.05))
    brush(a, line((cx, cy - r), (cx, cy + r), 14), th, rng, load0=1.0, dry=0.1, taper=(0.05, 0.05))

def clear_disc(a, cx, cy, r):
    erase(a, np.clip((r - np.hypot(XX - cx, YY - cy)) / 1.5, 0, 1))

def arrowhead(a, rng, tip, direction, length=15, spread=38, th=None):
    th = th or T
    dx, dy = direction
    n = np.hypot(dx, dy); dx, dy = dx / n, dy / n
    for sgn in (1, -1):
        ang = np.deg2rad(180 + sgn * spread)
        bx = dx * np.cos(ang) - dy * np.sin(ang); by = dx * np.sin(ang) + dy * np.cos(ang)
        brush(a, line(tip, (tip[0] + bx * length, tip[1] + by * length), 10), th, rng, load0=1.0, dry=0.2, taper=(0.0, 0.3))

def _comment(scale=1.0, dx=0, dy=0):
    m = read_png_alpha(ICON_DIR / 'comment.png')
    if scale == 1.0 and dx == 0 and dy == 0: return m.copy()
    out = np.zeros_like(m)
    ys, xs = np.mgrid[0:S, 0:S].astype(float)
    sx = ((xs - dx) - 48) / scale + 48; sy = ((ys - dy) - 48) / scale + 48
    ok = (sx >= 0) & (sx < S - 1) & (sy >= 0) & (sy < S - 1)
    x0 = np.clip(sx.astype(int), 0, S - 2); y0 = np.clip(sy.astype(int), 0, S - 2)
    fx = sx - x0; fy = sy - y0
    v = (m[y0, x0] * (1 - fx) * (1 - fy) + m[y0, x0 + 1] * fx * (1 - fy) + m[y0 + 1, x0] * (1 - fx) * fy + m[y0 + 1, x0 + 1] * fx * fy)
    out[ok] = v[ok]
    return out

def _arc_dir(a0, a1):
    t = np.deg2rad(a1); s = 1 if a1 > a0 else -1
    return (-np.sin(t) * s, np.cos(t) * s)

def _seal(a, rng):
    disc(a, 48, 48, 37, rng, wob=0.04)

def _carve(a, fn, th):
    k = new(); fn(k, np.random.default_rng(21), th); erase(a, np.clip(k * 1.3, 0, 1))

def _tick(a, rng, th, k=1.0):
    brush(a, line((32, 50), (44, 62), 12), th, rng, load0=1.0, dry=0.0, taper=(0.3, 0.0))
    brush(a, curve([(44, 62), (54, 48), (66, 32)], 12), th, rng, load0=1.0, dry=0.3, taper=(0.0, 0.5))

def _bang(a, rng, th):
    brush(a, line((48, 24), (48, 56), 14), th * 1.1, rng, load0=1.0, dry=0.2, taper=(0.05, 0.4))
    disc(a, 48, 68, th * 1.2, rng)

def _slash(a, rng, th):
    brush(a, line((26, 26), (70, 70)), th, rng, load0=1.0, dry=0.25, taper=(0.06, 0.12))

def _box_row(a, rng, y, ticked=False, x1=86):
    brush(a, poly((10, y - 8), (26, y - 8), (26, y + 8), (10, y + 8), (10, y - 8), n=8), T * 0.6, rng, load0=1.0, dry=0.1, taper=(0.02, 0.02))
    if ticked:
        brush(a, line((12, y - 1), (18, y + 6), 8), T * 0.6, rng, load0=1.0, dry=0.0, taper=(0.2, 0))
        brush(a, line((18, y + 6), (30, y - 12), 10), T * 0.6, rng, load0=1.0, dry=0.3, taper=(0, 0.4))
    brush(a, line((38, y), (x1, y)), T * 0.85, rng, load0=1.0, dry=0.3, taper=(0.05, 0.15))

def _rot(pts, deg, c=(48, 48)):
    t = np.deg2rad(deg); cs, sn = np.cos(t), np.sin(t)
    return [(c[0] + (x - c[0]) * cs - (y - c[1]) * sn, c[1] + (x - c[0]) * sn + (y - c[1]) * cs) for x, y in pts]

def file_text(rng):
    """A sheet with its lower corner curling up, three lines written on it."""
    a = new()
    brush(a, poly((60, 86), (22, 86), (22, 10), (74, 10), (74, 66), n=20), T * 0.85, rng, load0=1.0, dry=0.15, taper=(0.02, 0.02))
    brush(a, curve([(74, 66), (70, 78), (60, 86)], 10), T * 0.8, rng, load0=1.0, dry=0.2, taper=(0.02, 0.05))
    brush(a, curve([(74, 66), (64, 70), (60, 86)], 10), T * 0.6, rng, load0=0.9, dry=0.2, taper=(0.05, 0.05))
    for y, x1 in ((30, 62), (44, 62), (58, 52)):
        brush(a, line((32, y), (x1, y), 16), T * 0.65, rng, load0=1.0, dry=0.35, taper=(0.06, 0.2))
    return a

def comment_plus(rng):
    a = _comment(0.82, -7, -7)
    clear_disc(a, 76, 76, 17)
    p = new(); plus_at(p, rng, 76, 76, 12)
    return a, p

def rotate(rng):
    """一笔回旋: a circle drawn backwards, its head at the end."""
    a = new()
    a0, a1 = 70, -200
    brush(a, arc(48, 50, 29, 29, a0, a1, 140), T, rng, load0=1.0, dry=0.3, taper=(0.04, 0.0))
    tip = (48 + 29 * np.cos(np.deg2rad(a1)), 50 + 29 * np.sin(np.deg2rad(a1)))
    arrowhead(a, rng, tip, _arc_dir(a0, a1), length=19, spread=42, th=T * 0.8)
    return a

def sort_rods(rng):
    """算筹: counting rods laid long to short."""
    a = new()
    for y, x1 in ((24, 84), (48, 64), (72, 42)):
        brush(a, line((12, y), (x1, y)), T * 1.05, rng, load0=1.0, dry=0.3, taper=(0.06, 0.12))
    return a

def status_done(rng): a = new(); _seal(a, rng); _carve(a, _tick, T * 0.95); return a

def status_warning(rng): a = new(); _seal(a, rng); _carve(a, _bang, T * 0.95); return a

def status_stopped(rng): a = new(); _seal(a, rng); _carve(a, _slash, T * 0.95); return a

def cloud(rng):
    """祥云: one stroke coils out from the curl's eye, runs round under it and
    trails off to the right as the tail; a second rises from the curl over
    two lobes. Neither crosses the other."""
    a = new()
    cx, cy = 30, 50
    th = np.deg2rad(np.linspace(630, 90, 140))          # inner eye → outer ring, ending at the bottom
    r = 4 + (16 - 4) * (630 - np.rad2deg(th)) / 540
    coil = [(cx + rr * np.cos(t), cy + rr * np.sin(t)) for rr, t in zip(r, th)]
    tail = curve([(cx, cy + 16), (48, 68), (66, 64), (80, 68), (92, 66)], 14)
    brush(a, coil + tail[1:], T * 0.95, rng, load0=1.0, dry=0.5, taper=(0.05, 0.4))
    lobes = [(cx + 2, cy - 12)] + arc(52, 40, 15, 15, 205, 335, 30) + arc(74, 54, 11, 11, 255, 395, 26)
    brush(a, lobes, T * 0.95, rng, load0=1.0, dry=0.3, taper=(0.15, 0.2))
    return a

def checklist(rng):
    a = new()
    _box_row(a, rng, 22, True); _box_row(a, rng, 48); _box_row(a, rng, 74, x1=70)
    return a

def checklist_plus(rng):
    a = new()
    _box_row(a, rng, 22, True); _box_row(a, rng, 48)
    brush(a, line((38, 74), (58, 74), 12), T * 0.85, rng, load0=1.0, dry=0.3, taper=(0.05, 0.15))
    plus_at(a, rng, 78, 74, 12)
    return a

def sticky_note(rng):
    """浮签: a slip tucked in at a slant, its top corner folded down."""
    a = new()
    brush(a, _rot(poly((50, 10), (32, 10), (32, 88), (64, 88), (64, 24), (50, 10), n=20), 14), T * 0.85, rng, load0=1.0, dry=0.15, taper=(0.02, 0.02))
    brush(a, _rot(poly((50, 11), (50, 24), (63, 24), n=10), 14), T * 0.6, rng, load0=0.9, dry=0.2, taper=(0.05, 0.05))
    brush(a, _rot(line((40, 40), (56, 40), 10), 14), T * 0.6, rng, load0=0.9, dry=0.3, taper=(0.05, 0.2))
    return a

def mic(rng):
    """竹筒: a length of bamboo, two nodes across it, in its holder."""
    a = new()
    brush(a, poly((36, 50), (36, 10), (60, 10), (60, 50), n=18) + arc(48, 50, 12, 12, 0, 180, 20)[::-1], T * 0.85, rng, load0=1.0, dry=0.15, taper=(0.02, 0.02))
    for y in (24, 38):
        brush(a, line((34, y), (62, y), 10), T * 0.6, rng, load0=0.9, dry=0.1, taper=(0.05, 0.05))
    brush(a, arc(48, 48, 22, 22, 0, 180, 40), T * 0.8, rng, load0=1.0, dry=0.25, taper=(0.04, 0.04))
    brush(a, line((48, 70), (48, 84), 8), T * 0.8, rng, load0=1.0, dry=0.1, taper=(0, 0))
    brush(a, line((34, 86), (62, 86), 12), T * 0.85, rng, load0=1.0, dry=0.2, taper=(0.05, 0.08))
    return a

def image(rng, plus=False):
    """月洞窗: a round moon window with hills in it."""
    a = new()
    cx, cy, r = (42, 42, 32) if plus else (48, 48, 36)
    brush(a, arc(cx, cy, r, r, -100, 265, 150), T * 0.9, rng, load0=1.0, dry=0.25, taper=(0.04, 0.1))
    clip = np.clip((r - 3 - np.hypot(XX - cx, YY - cy)) / 1.2, 0, 1)
    m = new()
    fill_poly(m, [(cx - r, cy + r), (cx - r, cy + 22), (cx - 12, cy + 8), (cx + 2, cy + 18), (cx + 14, cy + 2), (cx + r, cy + 24), (cx + r, cy + r)], rng, rough=0.7)
    np.maximum(a, m * clip, out=a)
    if plus:
        clear_disc(a, 78, 78, 18); plus_at(a, rng, 78, 78, 12)
    return a

def image_plus(rng): return image(rng, plus=True)

def eraser(rng):
    """拂尘: a whisk to sweep the grid clean — a short handle and long hair."""
    a = new()
    brush(a, line((84, 12), (58, 40)), T * 1.05, rng, load0=1.0, dry=0.1, taper=(0.03, 0.03))
    disc(a, 57, 41, 5, rng)
    for k, (ex, ey) in enumerate(((10, 70), (16, 84), (28, 90), (40, 92), (22, 60))):
        brush(a, curve([(56, 43), ((56 + ex) / 2 + 6, (43 + ey) / 2 - 4), (ex, ey)], 12), T * 0.72, rng,
              load0=0.95, dry=0.5, taper=(0.0, 0.6))
    return a

def share(rng):
    """风筝: a kite let out on the wind, its tail streaming behind."""
    a = new()
    pts = [(58, 6), (86, 32), (58, 62), (30, 32)]
    brush(a, pts + [pts[0]], T * 0.85, rng, load0=1.0, dry=0.15, taper=(0.02, 0.02))
    brush(a, line((58, 8), (58, 60), 16), T * 0.55, rng, load0=0.9, dry=0.2, taper=(0.03, 0.03))
    brush(a, line((32, 32), (84, 32), 16), T * 0.55, rng, load0=0.9, dry=0.2, taper=(0.03, 0.03))
    brush(a, curve([(58, 62), (48, 70), (40, 66), (30, 76), (20, 74), (10, 88)], 12), T * 0.7, rng, load0=1.0, dry=0.5, taper=(0.02, 0.5))
    return a

def layers(rng):
    """叠纸: three sheets laid one on another, seen at a slant."""
    a = new()
    for k, y in enumerate((22, 42, 62)):
        pts = [(48, y - 14), (86, y), (48, y + 14), (10, y)]
        if k == 0:
            brush(a, pts + [pts[0]], T * 0.8, rng, load0=1.0, dry=0.15, taper=(0.02, 0.02))
        else:
            brush(a, [(10, y - 2), (48, y + 14), (86, y - 2)], T * 0.8, rng, load0=1.0, dry=0.2, taper=(0.04, 0.04))
    return a

def branch(rng):
    """枝: a twig that forks, a bud on each end."""
    a = new()
    brush(a, curve([(28, 90), (32, 62), (30, 36), (26, 14)]), T, rng, load0=1.0, dry=0.3, taper=(0.04, 0.2))
    brush(a, curve([(31, 62), (48, 48), (64, 36), (72, 20)]), T * 0.9, rng, load0=1.0, dry=0.35, taper=(0.0, 0.25))
    disc(a, 26, 12, 6.5, rng); disc(a, 74, 17, 6.5, rng)
    return a

def view_grid(rng):
    """四印: four small square seals pressed in a grid."""
    a = new()
    for x in (14, 52):
        for y in (14, 52):
            fill_poly(a, _rot([(x, y), (x + 30, y), (x + 30, y + 30), (x, y + 30)], rng.uniform(-4, 4), (x + 15, y + 15)), rng, rough=0.7)
    return a

def view_list(rng):
    """三条: three solid bars."""
    a = new()
    for y in (16, 40, 64):
        fill_poly(a, _rot([(12, y), (84, y), (84, y + 16), (12, y + 16)], rng.uniform(-1.5, 1.5), (48, y + 8)), rng, rough=0.7)
    return a

def open_book(rng):
    """摊开的书: two pages open, a line on each."""
    a = new()
    brush(a, curve([(48, 26), (30, 18), (10, 22)], 14) + [(10, 76)] + curve([(10, 76), (30, 72), (48, 80)], 14), T * 0.85, rng, load0=1.0, dry=0.15, taper=(0.02, 0.02))
    brush(a, curve([(48, 26), (66, 18), (86, 22)], 14) + [(86, 76)] + curve([(86, 76), (66, 72), (48, 80)], 14), T * 0.85, rng, load0=1.0, dry=0.15, taper=(0.02, 0.02))
    brush(a, line((48, 27), (48, 79)), T * 0.6, rng, load0=0.9, dry=0.2, taper=(0.05, 0.05))
    for x0 in (20, 58):
        brush(a, line((x0, 42), (x0 + 18, 41), 10), T * 0.55, rng, load0=0.9, dry=0.3, taper=(0.05, 0.2))
        brush(a, line((x0, 56), (x0 + 14, 55), 10), T * 0.55, rng, load0=0.9, dry=0.3, taper=(0.05, 0.2))
    return a

def knots(rng):
    """结绳: a cord with knots tied along it — the oldest way to remember."""
    a = new()
    brush(a, curve([(48, 6), (52, 30), (46, 56), (50, 82)], 20), T * 0.75, rng, load0=1.0, dry=0.2, taper=(0.04, 0.05))
    for y, r in ((22, 7.5), (44, 8.5), (66, 7.0)):
        disc(a, 49 + (2 if y == 22 else -2 if y == 44 else 1), y, r, rng, wob=0.12)
    for dx in (-7, 0, 7):
        brush(a, line((50, 82), (50 + dx, 94), 6), T * 0.5, rng, load0=0.9, dry=0.5, taper=(0, 0.5))
    return a

def tea(rng):
    """茶尚温: a cup just set down, still steaming."""
    a = new()
    fill_poly(a, curve([(20, 52), (24, 76), (36, 86), (60, 86), (72, 76), (76, 52), (20, 52)], 10), rng, rough=0.7)
    brush(a, line((30, 90), (66, 90), 12), T * 0.7, rng, load0=1.0, dry=0.2, taper=(0.05, 0.05))
    for x0 in (38, 56):
        brush(a, curve([(x0, 44), (x0 - 5, 34), (x0 + 3, 24), (x0 - 2, 10)], 12), T * 0.6, rng, load0=0.85, dry=0.6, taper=(0.1, 0.6))
    return a

def oil_lamp(rng):
    """Alternate: 灯盏, a flame over a shallow dish on its stand."""
    a = new()
    fill_poly(a, curve([(48, 8), (56, 24), (57, 34), (48, 42), (39, 34), (40, 24), (48, 8)], 10), rng, rough=0.6)
    brush(a, curve([(20, 48), (32, 57), (64, 57), (76, 48)], 12), T * 0.95, rng, load0=1.0, dry=0.15, taper=(0.06, 0.06))
    brush(a, line((48, 58), (48, 82), 12), T * 0.75, rng, load0=1.0, dry=0.1, taper=(0.0, 0.0))
    brush(a, curve([(30, 88), (40, 83), (56, 83), (66, 88)], 12), T * 0.95, rng, load0=1.0, dry=0.2, taper=(0.06, 0.06))
    return a

def eyes_shut(rng):
    """Alternate: 闭目, one lid drawn down in an arc, three short lashes under it."""
    a = new()
    brush(a, curve([(8, 40), (28, 58), (48, 64), (68, 58), (88, 40)], 20), T * 1.05, rng, load0=1.0, dry=0.3, taper=(0.08, 0.12))
    for (x0, y0), (x1, y1) in (((28, 60), (20, 76)), ((48, 66), (48, 84)), ((68, 60), (76, 76))):
        brush(a, line((x0, y0), (x1, y1), 10), T * 0.7, rng, load0=1.0, dry=0.4, taper=(0.0, 0.5))
    return a

def incense(rng):
    """一炷香: one stick in a squat burner, its ember lit, one wisp rising."""
    a = new()
    fill_poly(a, curve([(24, 64), (28, 79), (40, 85), (56, 85), (68, 79), (72, 64), (24, 64)], 10), rng, rough=0.7)
    brush(a, line((18, 63), (78, 63), 16), T * 0.8, rng, load0=1.0, dry=0.1, taper=(0.04, 0.04))
    brush(a, line((33, 84), (29, 92), 6), T * 0.7, rng, load0=1.0, dry=0.2, taper=(0.0, 0.3))
    brush(a, line((63, 84), (67, 92), 6), T * 0.7, rng, load0=1.0, dry=0.2, taper=(0.0, 0.3))
    brush(a, line((48, 61), (48, 32), 16), T * 0.42, rng, load0=1.0, dry=0.0, taper=(0.0, 0.02))
    disc(a, 48, 30, 3.6, rng, wob=0.05)
    brush(a, curve([(48, 25), (44, 18), (51, 11), (46, 3)], 12), T * 0.42, rng, load0=0.75, dry=0.7, taper=(0.1, 0.7))
    return a

def spread(rng):
    """推开: two heads turned outward, a dot left between them."""
    a = new()
    brush(a, poly((30, 26), (8, 48), (30, 70), n=20), T, rng, load0=1.0, dry=0.25, taper=(0.1, 0.1))
    brush(a, poly((66, 26), (88, 48), (66, 70), n=20), T, rng, load0=1.0, dry=0.25, taper=(0.1, 0.1))
    disc(a, 48, 48, 6.5, rng)
    return a

def locate(rng):
    """墨钉: a drop-shaped pin standing on its point, a white eye in it."""
    a = new()
    fill_poly(a, arc(48, 36, 24, 24, 150, 390, 50) + [(48, 90)], rng, rough=0.6)
    hole = new(); disc(hole, 48, 36, 8.5, np.random.default_rng(41), wob=0.03)
    erase(a, np.clip(hole * 1.3, 0, 1))
    return a

def new_storyline(rng):
    """A lane drawn as one level stroke, a plus above it."""
    a = new()
    brush(a, line((8, 72), (88, 70)), T * 1.05, rng, load0=1.0, dry=0.35, taper=(0.06, 0.15))
    plus_at(a, rng, 48, 32, 15, th=T * 0.95)
    return a

def place(mark, x0, y0, w):
    """A committed sand mark pasted into the 96 canvas at (x0, y0), scaled to width w."""
    m = read_png_alpha(SAND_DIR / mark)
    h0, w0 = m.shape
    sc = w / w0; h = int(round(h0 * sc))
    out = new()
    ys, xs = np.mgrid[0:h, 0:int(w)].astype(float)
    sx = np.clip(xs / sc, 0, w0 - 1.001); sy = np.clip(ys / sc, 0, h0 - 1.001)
    ix = sx.astype(int); iy = sy.astype(int); fx = sx - ix; fy = sy - iy
    v = (m[iy, ix] * (1 - fx) * (1 - fy) + m[iy, ix + 1] * fx * (1 - fy) + m[iy + 1, ix] * (1 - fx) * fy + m[iy + 1, ix + 1] * fx * fy)
    out[y0:y0 + h, x0:x0 + int(w)] = v[:S - y0, :S - x0]
    return out

def new_category(rng):
    """折角＋十: the element category's sand corner, a plus beside it."""
    a = place("mark-corner.png", 4, 26, 64)
    p = new(); plus_at(p, rng, 74, 26, 14, th=T * 0.95)
    return a, p

# A folding fan opened halfway: the rivet at the foot, the leaf's edge an arc.
FAN_P, FAN_R, FAN_LEAF_R, FAN_A0, FAN_A1 = (48, 84), 56, 33, -145, -35

def _fan_at(r, deg):
    t = np.deg2rad(deg)
    return (FAN_P[0] + r * np.cos(t), FAN_P[1] + r * np.sin(t))

def folding_fan(rng):
    """開扇: the leaf pressed solid with its pleats cut white, the two guards one
    「V」 gathering at the rivet."""
    a = new()
    fill_poly(a, arc(*FAN_P, FAN_R, FAN_R, FAN_A0, FAN_A1, 60) + arc(*FAN_P, FAN_LEAF_R, FAN_LEAF_R, FAN_A1, FAN_A0, 40), rng, rough=0.7)
    cut = new()
    for deg in np.linspace(FAN_A0, FAN_A1, 6)[1:-1]:
        brush(cut, line(_fan_at(FAN_LEAF_R - 3, deg), _fan_at(FAN_R + 3, deg), 14), 1.7, np.random.default_rng(31), dry=0.0, taper=(0, 0))
    erase(a, np.clip(cut * 1.25, 0, 1))
    brush(a, line(_fan_at(FAN_LEAF_R + 2, FAN_A0), FAN_P, 18)[:-1] + line(FAN_P, _fan_at(FAN_LEAF_R + 2, FAN_A1), 18),
          T * 0.8, rng, load0=1.0, dry=0.15, taper=(0.04, 0.04))
    disc(a, FAN_P[0], FAN_P[1] - 1, 5.2, rng)
    return a

def folding_fan_closed(rng):
    """閉扇: the same fan folded shut, every pleat gathered into one narrow leaf
    pressed solid with a single pleat cut white down it, the guards one narrow
    「V」 closing on the rivet."""
    a0, a1 = -107, -73
    a = new()
    fill_poly(a, arc(*FAN_P, FAN_R, FAN_R, a0, a1, 24) + arc(*FAN_P, FAN_LEAF_R, FAN_LEAF_R, a1, a0, 16), rng, rough=0.7)
    cut = new()
    brush(cut, line(_fan_at(FAN_LEAF_R - 3, -90), _fan_at(FAN_R + 3, -90), 14), 1.7, np.random.default_rng(31), dry=0.0, taper=(0, 0))
    erase(a, np.clip(cut * 1.25, 0, 1))
    brush(a, line(_fan_at(FAN_LEAF_R + 2, a0), FAN_P, 18)[:-1] + line(FAN_P, _fan_at(FAN_LEAF_R + 2, a1), 18),
          T * 0.8, rng, load0=1.0, dry=0.15, taper=(0.04, 0.04))
    disc(a, FAN_P[0], FAN_P[1] - 1, 5.2, rng)
    return a

def folding_fan_line(rng):
    """Alternate: the same fan in line — the leaf's edge one stroke, the guards
    one 「V」, two ribs between, the rivet."""
    a = new()
    brush(a, arc(*FAN_P, FAN_R, FAN_R, FAN_A0, FAN_A1, 70), T * 0.9, rng, load0=1.0, dry=0.25, taper=(0.03, 0.06))
    brush(a, line(_fan_at(FAN_R, FAN_A0), FAN_P, 22)[:-1] + line(FAN_P, _fan_at(FAN_R, FAN_A1), 22), T * 0.9, rng,
          load0=1.0, dry=0.2, taper=(0.03, 0.05))
    for deg in np.linspace(FAN_A0, FAN_A1, 4)[1:-1]:
        brush(a, line(_fan_at(8, deg), _fan_at(FAN_R - 2, deg), 18), T * 0.6, rng, load0=0.95, dry=0.35, taper=(0.05, 0.1))
    disc(a, FAN_P[0], FAN_P[1] - 1, 5.5, rng)
    return a

def lantern(rng):
    """Alternate: 折灯, a paper lantern that folds flat and opens out — its body
    one round stroke, two folds across it, a cap above and a tassel below."""
    a = new()
    brush(a, arc(48, 50, 30, 30, -80, 262, 120), T * 0.9, rng, load0=1.0, dry=0.25, taper=(0.03, 0.08))
    for y in (40, 60):
        brush(a, line((21, y), (75, y), 16), T * 0.6, rng, load0=0.95, dry=0.3, taper=(0.05, 0.1))
    fill_poly(a, [(38, 14), (58, 14), (58, 22), (38, 22)], rng, rough=0.6)
    fill_poly(a, [(38, 78), (58, 78), (58, 86), (38, 86)], rng, rough=0.6)
    brush(a, line((48, 86), (48, 95), 6), T * 0.55, rng, load0=0.9, dry=0.5, taper=(0, 0.5))
    return a

# ── Characters that stood in for icons ──

def arrow_at(a, rng, deg, cx=48, cy=48, half=34, head=26):
    """The forward arrow's 「く」 head and shaft, turned to deg (0 = right, 90 = down)."""
    hx = cx + half
    headpts = poly((hx - head, cy - head), (hx, cy), (hx - head, cy + head), n=24)
    brush(a, _rot(headpts, deg, (cx, cy)), G, rng, load0=1.0, dry=0.25, taper=(0.1, 0.1))
    brush(a, _rot(line((hx - 2, cy), (cx - half, cy)), deg, (cx, cy)), G, rng, load0=1.0, dry=0.35, taper=(0.04, 0.15))

def arrow_down(rng):
    a = new(); arrow_at(a, rng, 90); return a

def arrow_out(rng):
    a = new(); arrow_at(a, rng, -45, half=32, head=22); return a

def arrow_in(rng):
    a = new(); arrow_at(a, rng, 135, half=32, head=22); return a

def both_ways(rng):
    """One shaft, a 「く」 head at each end."""
    a = new()
    brush(a, line((14, 48), (82, 48)), G, rng, load0=1.0, dry=0.3, taper=(0.04, 0.04))
    brush(a, poly((36, 26), (12, 48), (36, 70), n=20), G, rng, load0=1.0, dry=0.25, taper=(0.1, 0.1))
    brush(a, poly((60, 26), (84, 48), (60, 70), n=20), G, rng, load0=1.0, dry=0.25, taper=(0.1, 0.1))
    return a

def swap(rng):
    """An arrow out above, one back below."""
    a = new()
    brush(a, line((14, 32), (80, 32)), G * 0.95, rng, load0=1.0, dry=0.3, taper=(0.04, 0.04))
    brush(a, poly((62, 16), (82, 32), (62, 48), n=16), G * 0.95, rng, load0=1.0, dry=0.25, taper=(0.1, 0.1))
    brush(a, line((82, 64), (16, 64)), G * 0.95, rng, load0=1.0, dry=0.3, taper=(0.04, 0.04))
    brush(a, poly((34, 48), (14, 64), (34, 80), n=16), G * 0.95, rng, load0=1.0, dry=0.25, taper=(0.1, 0.1))
    return a

def stitched(rng):
    """线装册: a bound booklet, three stitches through its spine."""
    a = new()
    brush(a, poly((20, 10), (78, 10), (78, 86), (20, 86), (20, 10), n=22), G * 0.85, rng, load0=1.0, dry=0.15, taper=(0.02, 0.02))
    for y in (26, 48, 70):
        brush(a, line((20, y), (34, y), 8), G * 0.75, rng, load0=1.0, dry=0.1, taper=(0.0, 0.1))
    brush(a, line((48, 24), (48, 64), 16), G * 0.6, rng, load0=0.9, dry=0.3, taper=(0.06, 0.2))
    brush(a, line((62, 24), (62, 50), 14), G * 0.6, rng, load0=0.9, dry=0.3, taper=(0.06, 0.2))
    return a

def _task_box(a, rng):
    brush(a, poly((18, 18), (78, 18), (78, 78), (18, 78), (18, 18), n=22), G * 0.9, rng, load0=1.0, dry=0.15, taper=(0.02, 0.02))

def task_todo(rng):
    a = new(); _task_box(a, rng); return a

def task_doing(rng):
    a = new(); _task_box(a, rng); disc(a, 48, 48, 11, rng); return a

def task_done(rng):
    a = new(); _task_box(a, rng)
    brush(a, line((30, 46), (44, 62), 12), G * 1.05, rng, load0=1.0, dry=0.0, taper=(0.3, 0.0))
    brush(a, curve([(44, 62), (62, 38), (88, 8)]), G * 1.1, rng, load0=1.0, dry=0.4, taper=(0.0, 0.6))
    return a

def name_seal(rng):
    """名章: an upright seal, a head and shoulders cut white out of it."""
    a = new()
    c, s = np.cos(0.04), np.sin(0.04)
    R = lambda x, y: (48 + (x - 48) * c - (y - 48) * s, 48 + (x - 48) * s + (y - 48) * c)
    fill_poly(a, [R(22, 8), R(74, 8), R(74, 88), R(22, 88)], rng, rough=0.9)
    cut = new()
    disc(cut, 48, 36, 11, np.random.default_rng(23), wob=0.04)
    fill_poly(cut, arc(48, 82, 20, 22, 180, 360, 30), np.random.default_rng(24), rough=0.3)
    erase(a, np.clip(cut * 1.3, 0, 1))
    return a

def inkstone(rng):
    """砚: a rounded slab seen from above, its well inked solid at the top."""
    a = new()
    rim = arc(48, 30, 30, 22, 180, 360, 30) + line((78, 30), (78, 70), 14)[1:] + arc(48, 70, 30, 18, 0, 180, 30)[1:] + line((18, 70), (18, 30), 14)[1:]
    brush(a, rim, G * 0.85, rng, load0=1.0, dry=0.15, taper=(0.02, 0.02))
    fill_poly(a, arc(48, 34, 20, 13, 180, 360, 24) + arc(48, 34, 20, 6, 0, 180, 24), rng, rough=0.6)
    return a

def grip(rng):
    """Three short slants in the corner, shorter towards it."""
    a = new()
    for L in (62, 40, 18):
        o = 86 - L
        brush(a, line((86, o), (o, 86)), G * 0.85, rng, load0=1.0, dry=0.3, taper=(0.08, 0.15))
    return a

def hook(rng):
    """One stroke down and round to the right, a head where it ends."""
    a = new()
    path = line((24, 10), (24, 50), 20) + arc(44, 50, 20, 20, 180, 90, 20)[1:] + line((44, 70), (82, 70), 20)[1:]
    brush(a, path, G, rng, load0=1.0, dry=0.3, taper=(0.06, 0.0))
    brush(a, poly((62, 48), (84, 70), (62, 92), n=16), G, rng, load0=1.0, dry=0.2, taper=(0.1, 0.1))
    return a

# Heavier than the small glyphs: these stand alone in a round glass button.
H = G * 1.35

def lift(rng):
    """上提: one stroke pulled up from the foot, a 「人」 head at the top."""
    a = new()
    brush(a, curve([(49, 88), (48, 60), (48, 30), (48, 14)]), H, rng, load0=1.0, dry=0.35, taper=(0.04, 0.0))
    _lift_head(a, rng)
    return a

def lift_bent(rng):
    """汇流上提: the same head, its shaft bent in from the lower left."""
    a = new()
    brush(a, curve([(25, 80), (36, 71), (45, 55), (48, 36), (48, 14)]), H, rng, load0=1.0, dry=0.35, taper=(0.04, 0.0))
    _lift_head(a, rng)
    return a

def _lift_head(a, rng):
    brush(a, curve([(48, 12), (36, 24), (20, 40)], 10), H * 0.95, rng, load0=1.0, dry=0.3, taper=(0.0, 0.35))
    brush(a, curve([(48, 12), (60, 24), (76, 40)], 10), H * 0.95, rng, load0=1.0, dry=0.3, taper=(0.0, 0.35))

def thinking_star(rng):
    """星芒: a pressed dot that throws out rays, four, six, eight, then the
    eight swell blunt and heavy at their tips (· ✢ ✳ ✶ ✻ ✽). Six frames,
    laid side by side and played back and forth."""
    frames = []
    spec = [  # rays, reach, stroke radius, turn (deg), centre dot, blunt tips
        (0, 0, 0, 0, 9.5, False),
        (4, 22, 5.6, 0, 7.5, False),
        (6, 30, 5.0, 12, 6.5, False),
        (8, 36, 4.4, 22.5, 6.0, False),
        (8, 39, 5.8, 22.5, 6.5, True),
        (8, 41, 6.6, 30, 7.0, True),
    ]
    for rays, reach, thick, turn, dot, blunt in spec:
        a = new()
        for k in range(rays):
            ang = np.deg2rad(turn - 90) + k * 2 * np.pi / rays + rng.uniform(-0.05, 0.05)
            r1 = reach * rng.uniform(0.93, 1.04)
            pts = [(48 + np.cos(ang) * r, 48 + np.sin(ang) * r) for r in np.linspace(3.0, r1, 24)]
            brush(a, pts, thick, rng, load0=rng.uniform(0.9, 1.0), dry=0.3,
                  taper=(0.02, 0.07) if blunt else (0.03, 0.5))
            if blunt:
                disc(a, 48 + np.cos(ang) * (r1 - 3), 48 + np.sin(ang) * (r1 - 3), thick * 1.05, rng, wob=0.12)
        disc(a, 48, 48, dot, rng, wob=0.08)
        frames.append(a)
    return frames


def _rot_pts(pts, deg, c=(48.0, 48.0)):
    t = np.deg2rad(deg); cs, sn = np.cos(t), np.sin(t)
    return [(c[0] + (x - c[0]) * cs - (y - c[1]) * sn, c[1] + (x - c[0]) * sn + (y - c[1]) * cs) for x, y in pts]


_PW_LEAD = [(48, 48), (37, 35), (21, 22), (5, 12)]
_PW_TRAIL = [(5, 12), (7, 28), (14, 41), (26, 51), (39, 56), (46, 53), (48, 48)]
_PW_FOLD = [(48, 48), (35, 41), (18, 29), (5, 12)]


def _sail_parts(q, c=(48, 48)):
    return tuple(_rot_pts(curve(p, 12), 90 * q, c) for p in (_PW_LEAD, _PW_TRAIL, _PW_FOLD))


def pinwheel(rng):
    """风车, hollow: each sail drawn round, a lighter fold down its middle, a ring for the pin."""
    a = new()
    for q in range(4):
        lead, trail, fold = _sail_parts(q)
        brush(a, lead + trail[1:], T * 0.68, rng, load0=1.0, dry=0.2, taper=(0.03, 0.05))
        brush(a, fold, T * 0.42, rng, load0=0.75, dry=0.5, taper=(0.3, 0.5))
    hole = new(); disc(hole, 48, 48, 6.5, rng, wob=0.04); erase(a, hole)
    brush(a, arc(48, 48, 4.6, 4.6, 0, 360, 40), T * 0.55, rng, load0=1.0, dry=0.0, taper=(0, 0))
    return a


def pinwheel_solid(rng):
    """风车, solid: each sail pressed full on its front, the scoop behind the fold lighter, the pin cut white."""
    a = new()
    for q in range(4):
        lead, trail, fold = _sail_parts(q)
        fill_poly(a, fold + trail[::-1][1:], rng, load=0.72, rough=0.6)
        fill_poly(a, lead + fold[::-1][1:], rng, load=rng.uniform(0.95, 1.0), rough=0.7)
    hole = new(); disc(hole, 48, 48, 6.0, rng, wob=0.04); erase(a, hole)
    disc(a, 48, 48, 2.6, rng, wob=0.04)
    return a


def thinking(_rng):
    """风·林·火·山: 68 frames side by side (10 hold + 7 transition each),
    stepped forward at 8 fps while the Agent thinks; frame 56 (57th, 山) is still."""
    w_glyph = G
    layers = [(16, 36), (30, 28), (44, 20), (57, 13), (69, 7)]

    def sm01(t):
        t = min(1.0, max(0.0, t)); return t * t * (3 - 2 * t)

    def tornado_paths(phase, shrink=1.0):
        out, tail = [], None
        for i, (y, w) in enumerate(layers):
            w *= shrink
            cx = 48 + 7 * np.sin(1.2 * i + phase)
            s = 0.8 * np.sin(1.7 * phase + 0.9 * i)
            th = np.linspace(np.pi + 0.45 + s, -0.35 + s, 26)
            out.append(([(cx + w * np.cos(t), y + w * 0.3 * np.sin(t)) for t in th], w_glyph * (1.5 - 0.12 * i)))
            tail = (cx, y + 3)
        tip = (48 + 5 * np.sin(phase + 6.0), 90)
        out.append((curve([tail, ((tail[0] + tip[0]) / 2 + 3 * np.sin(phase), 80), tip], 10), w_glyph * 1.0))
        return out

    def stroke(a, r_gen, pts, r, i, load=1.0):
        brush(a, pts, r, r_gen, load0=load, dry=0.45 if i < 5 else 0.5, taper=(0.12, 0.35) if i < 5 else (0.05, 0.7))

    def tornado(r_gen, phase, skip=(), load=1.0):
        a = new()
        for i, (pts, r) in enumerate(tornado_paths(phase)):
            if i not in skip:
                stroke(a, r_gen, pts, r, i, load)
        return a

    def leaf(a, r_gen, x, y, ang, k=1.0):
        d = np.deg2rad(ang)
        p0 = (x - 5 * k * np.cos(d), y - 5 * k * np.sin(d))
        p1 = (x + 5 * k * np.cos(d), y + 5 * k * np.sin(d))
        brush(a, curve([p0, ((p0[0] + p1[0]) / 2 + 1.5 * np.sin(d), (p0[1] + p1[1]) / 2 - 1.5 * np.cos(d)), p1], 8),
              w_glyph * 0.95 * k, r_gen, load0=1.0, dry=0.1, taper=(0.5, 0.5))

    rt = np.random.default_rng(4242)
    jungle = [dict(x=(-1 if i % 2 else 1) * rt.uniform(0.45, 2.1), h=rt.uniform(0.7, 1.4),
                   w=rt.uniform(0.22, 0.42), ph=rt.random()) for i in range(18)]
    hor, z0, z1 = 34.0, 0.75, 4.8

    def jungle_at(t):
        out = []
        for tr in jungle:
            z = z0 + ((tr["ph"] + t / 40) % 1) * (z1 - z0)
            h_tr = 66 * tr["h"] / z
            ld = sm01((z - z0) / 0.45) * sm01((z1 - z) / 0.6) * min(1.0, max(0.42, 1.2 - 0.17 * z))
            out.append(dict(z=z, x=48 + tr["x"] * 40 / z, base=hor + 48 / z, H=h_tr, w=tr["w"], load=ld))
        return [o for o in sorted(out, key=lambda o: -o["z"]) if o["load"] > 0.02 and -30 < o["x"] < 126]

    def fir(a, r_gen, o, load=None):
        x, base, h_tr, half = o["x"], o["base"], o["H"], o["w"] * o["H"]
        ld = o["load"] if load is None else load
        fill_poly(a, [(x, base - h_tr), (x - half, base - 0.2 * h_tr), (x + half, base - 0.2 * h_tr)], r_gen, load=ld, rough=0.9)
        brush(a, line((x, base - 0.22 * h_tr), (x, base), 8), max(1.6, w_glyph * 1.2 * h_tr / 60), r_gen, load0=ld, dry=0.2, taper=(0.02, 0.1))

    def forest(r_gen, t):
        a = new()
        for o in jungle_at(t):
            fir(a, r_gen, o)
        return a

    def crown(o):
        return o["x"], o["base"] - 0.55 * o["H"]

    def flame_parts(f):
        sway = 5 * np.sin(f * 1.9) + 2 * np.sin(f * 3.7)
        lick = 4 * np.sin(f * 2.6 + 1)
        outer = [(48, 90), (24, 80), (17, 58), (27, 36), (34 + lick * 0.4, 46 - lick), (42 + sway * 0.3, 24),
                 (52 + sway, 5 + abs(lick) * 0.5), (58 + sway * 0.5, 28), (68, 20 - lick * 0.5), (79, 46), (75, 76), (48, 90)]
        heart = [(48, 82), (36, 74), (36, 60), (45 + sway * 0.2, 44 - lick * 0.4), (52, 56), (60, 52), (62, 70), (48, 82)]
        return outer, heart

    def flame_at(r_gen, f, cx=48.0, cy=48.0, s=1.0, sx=1.0, sy=1.0, load=1.0):
        a = new()
        outer, heart = flame_parts(f)
        tf = lambda p: (cx + (p[0] - 48) * s * sx, cy + (p[1] - 48) * s * sy)
        fill_poly(a, curve([tf(p) for p in outer], 8), r_gen, rough=0.9, load=load)
        if s > 0.3:
            h_m = new(); fill_poly(h_m, curve([tf(p) for p in heart], 8), r_gen, rough=0.5); erase(a, h_m * 0.95)
        return a

    range_spec = [(32, 0.6, 0.35, 9), (52, 0.85, 0.6, 12), (74, 1.15, 0.92, 15)]

    def range_lines(f, spread=1.0):
        out = []
        for idx, (y0, k, load, band) in enumerate(range_spec):
            ph = f * 0.42 * k + idx * 1.7
            xs = np.linspace(-6, 102, 44)
            amp = 20 * k * (1.7 + (1 - 1.7) * spread)
            hs = np.array([amp * (0.62 * (1 - abs(np.sin(0.045 * x / k + ph))) ** 1.5
                                  + 0.38 * (1 - abs(np.sin(0.12 * x / k + 2.1 * ph + idx))) ** 1.8) for x in xs])
            y = 42 + (y0 - 42) * spread
            sq = 0.42 + 0.58 * spread
            sky = [(48 + (x - 48) * sq, y - h_v) for x, h_v in zip(xs, hs)]
            under = [(x, yy + band * (0.55 + 0.45 * (h_v / (amp + 1e-6)))) for (x, yy), h_v in zip(sky, hs)]
            out.append(dict(sky=sky, under=under, k=k, load=load))
        return out

    def ranges(r_gen, f, spread=1.0, fill=1.0, lines=None):
        a = new()
        for r in (lines or range_lines(f, spread)):
            if fill > 0.02:
                fill_poly(a, r["sky"] + r["under"][::-1], r_gen, load=r["load"] * fill, rough=0.8)
            brush(a, r["sky"], w_glyph * (0.55 + 0.4 * r["k"]), r_gen, load0=min(1.0, r["load"] + 0.15), dry=0.3, taper=(0.05, 0.05))
        return a

    def blend(*pairs):
        out = new()
        for m, w in pairs:
            if w > 0:
                np.maximum(out, m * w, out=out)
        return out

    def resample_n(pts, n):
        p = np.asarray(pts, float)
        d = np.concatenate([[0], np.cumsum(np.hypot(*np.diff(p, axis=0).T))])
        u = np.linspace(0, d[-1], n)
        return np.stack([np.interp(u, d, p[:, 0]), np.interp(u, d, p[:, 1])], 1)

    hold, step, ph_spin = 10, 7, 0.62
    frames = []
    seed = [9500]

    def add(m):
        seed[0] += 1
        frames.append(np.clip(m, 0, 1))

    def R():
        return np.random.default_rng(seed[0] * 7 + 3)

    for k in range(hold):
        add(tornado(R(), k * ph_spin))

    rl = np.random.default_rng(77)
    paths = tornado_paths(hold * ph_spin)
    starts = np.array([pts[j] for pts, _ in paths[:5] for j in np.linspace(2, 23, 6).astype(int)])
    first = jungle_at(0)
    cr = [crown(o) + (o["H"],) for o in first if o["H"] > 12]
    targets = np.array([(cx + rl.uniform(-0.25, 0.25) * h_v, cy + rl.uniform(-0.3, 0.3) * h_v)
                        for cx, cy, h_v in (cr[i % len(cr)] for i in range(len(starts)))])
    out_dir = starts - np.array([48, 50])
    out_dir /= np.maximum(1e-6, np.hypot(*out_dir.T))[:, None]
    burst = starts + out_dir * rl.uniform(10, 22, (len(starts), 1)) + np.array([0, -8])
    spin = rl.uniform(0, 180, len(starts))
    for k in range(step):
        s = (k + 1) / step
        lv = new()
        for i in range(len(starts)):
            if s < 0.45:
                p = starts[i] + (burst[i] - starts[i]) * sm01(s / 0.45)
            else:
                u = sm01((s - 0.45) / 0.55)
                p = burst[i] + (targets[i] - burst[i]) * u + np.array([4 * np.sin(9 * s + i), 0]) * np.sin(np.pi * u)
            leaf(lv, R(), p[0], p[1], spin[i] + 220 * s, k=0.85)
        add(blend((tornado(R(), (hold + k) * ph_spin), 1 - sm01(s / 0.4)),
                  (lv, 1 - 0.75 * sm01((s - 0.72) / 0.28)),
                  (forest(R(), 0), sm01((s - 0.55) / 0.45))))

    for k in range(hold):
        add(forest(R(), k + 1))

    for k in range(step):
        s = (k + 1) / step
        t = hold + 1 + k
        a = new()
        if s <= 4 / 7:
            q = sm01(s / (4 / 7))
            trees = new()
            for o in jungle_at(t):
                fir(trees, R(), o)
                cx, cy = crown(o)
                np.maximum(a, flame_at(R(), k, cx, cy, s=o["H"] / 85 * 0.95, load=o["load"]), out=a)
            add(blend((trees, 1 - q), (a, q)))
        else:
            q = sm01((s - 4 / 7) / (3 / 7))
            for o in jungle_at(t):
                cx, cy = crown(o)
                sc = o["H"] / 85 * 0.95
                np.maximum(a, flame_at(R(), k, cx + (48 - cx) * q, cy + (48 - cy) * q,
                                       s=sc + (1 - sc) * q, load=o["load"] + (1 - o["load"]) * q), out=a)
            _, heart = flame_parts(k)
            hs = 0.35 + 0.65 * q
            h_m = new()
            fill_poly(h_m, curve([(48 + (x - 48) * hs, 48 + (y - 48) * hs + 30 * (1 - hs)) for x, y in heart], 8), R(), rough=0.5)
            erase(a, h_m * 0.95 * sm01((q - 0.2) / 0.8))
            add(a)

    for k in range(hold):
        add(flame_at(R(), 7 + k))

    for k in range(step):
        s = (k + 1) / step
        add(blend((flame_at(R(), 17 + k, sx=1 + 0.4 * s, sy=1 - 0.3 * s), 1 - sm01(s / 0.55)),
                  (ranges(R(), k - (step - 1), spread=sm01(s), fill=sm01((s - 0.35) / 0.65)), sm01(s / 0.3))))

    for k in range(hold):
        add(ranges(R(), k + 1))

    mp = {0: 0, 1: 2, 2: 4}
    for k in range(step):
        s = (k + 1) / step
        e = sm01(s)
        ph = (k - step) * ph_spin
        tp = tornado_paths(ph)
        lines = range_lines(hold + 1 + k)
        a = new()
        for idx, r in enumerate(lines):
            src = resample_n(r["sky"], 26)
            dst = np.asarray(tp[mp[idx]][0])
            u = np.linspace(-1, 1, 26)[:, None]
            lift_pts = np.concatenate([np.zeros((26, 1)), -14 * u ** 2], 1) * np.sin(np.pi * e)
            pts = src + (dst - src) * e + lift_pts
            rad = w_glyph * (0.55 + 0.4 * r["k"]) * (1 - e) + tp[mp[idx]][1] * e
            stroke(a, R(), [tuple(p) for p in pts], rad, mp[idx])
        fills = new()
        for r in lines:
            fill_poly(fills, r["sky"] + r["under"][::-1], R(), load=r["load"], rough=0.8)
        rest = new()
        for i, (pts, rad) in enumerate(tp):
            if i not in mp.values():
                stroke(rest, R(), pts, rad, i)
        add(blend((a, 1), (fills, 1 - sm01(s / 0.6)), (rest, sm01((s - 0.3) / 0.7))))

    return frames

# ── Text formats ──

def _fmt_stem(a, rng, x0, y0, x1, y1, k=1.0, dry=0.2):
    brush(a, line((x0, y0), (x1, y1)), G * k, rng, load0=1.0, dry=dry, taper=(0.04, 0.08))

def _numeral(a, rng, n, x, y):
    """A small brushed 1, 2 or 3 whose top-left is (x, y)."""
    k = 0.85
    if n == 1:
        brush(a, line((x + 4, y + 6), (x + 11, y)), G * k * 0.8, rng, load0=1.0, dry=0.0, taper=(0.3, 0.0))
        brush(a, line((x + 11, y), (x + 11, y + 30)), G * k, rng, load0=1.0, dry=0.25, taper=(0.0, 0.1))
    elif n == 2:
        brush(a, curve([(x + 1, y + 7), (x + 9, y), (x + 18, y + 6), (x + 14, y + 16), (x + 2, y + 29)]), G * k, rng, load0=1.0, dry=0.1, taper=(0.15, 0.0))
        brush(a, line((x + 2, y + 29), (x + 21, y + 28)), G * k, rng, load0=1.0, dry=0.3, taper=(0.0, 0.2))
    else:
        brush(a, curve([(x + 1, y + 4), (x + 10, y), (x + 17, y + 6), (x + 9, y + 13)]), G * k, rng, load0=1.0, dry=0.1, taper=(0.15, 0.05))
        brush(a, curve([(x + 9, y + 13), (x + 19, y + 19), (x + 13, y + 29), (x + 0, y + 27)]), G * k, rng, load0=1.0, dry=0.3, taper=(0.0, 0.3))

def _heading(n):
    def draw(rng):
        a = new()
        # Two upright strokes and a bar, set left to leave the numeral room.
        _fmt_stem(a, rng, 14, 18, 14, 76, 1.05)
        _fmt_stem(a, rng, 50, 18, 50, 76, 1.05)
        brush(a, line((14, 47), (50, 46)), G * 0.95, rng, load0=1.0, dry=0.3, taper=(0.02, 0.08))
        _numeral(a, rng, n, 62, 46)
        return a
    return draw

def fmt_paragraph(rng):
    a = new()
    fill_poly(a, arc(44, 34, 20, 18, 90, 270, 40) + [(44, 16), (44, 52)], rng, rough=0.7)
    _fmt_stem(a, rng, 46, 14, 46, 84, 0.95)
    _fmt_stem(a, rng, 66, 14, 66, 84, 0.95, dry=0.35)
    brush(a, line((40, 15), (76, 14)), G * 0.9, rng, load0=1.0, dry=0.3, taper=(0.02, 0.1))
    return a

def fmt_quote(rng):
    a = new()
    for cx in (30, 64):
        disc(a, cx, 34, 11.5, rng, wob=0.08)
        brush(a, curve([(cx + 9, 36), (cx + 6, 52), (cx - 8, 66)]), G * 1.25, rng, load0=1.0, dry=0.2, taper=(0.0, 0.8))
    return a

def fmt_bold(rng):
    a = new()
    k = 1.75
    brush(a, line((28, 14), (28, 82)), G * k, rng, load0=1.0, dry=0.05, taper=(0.02, 0.04))
    brush(a, curve([(26, 15), (56, 14), (66, 28), (54, 45), (30, 46)]), G * k * 0.9, rng, load0=1.0, dry=0.05, taper=(0.02, 0.02))
    brush(a, curve([(32, 46), (64, 47), (74, 63), (60, 81), (26, 81)]), G * k * 0.95, rng, load0=1.0, dry=0.1, taper=(0.02, 0.06))
    return a

def fmt_italic(rng):
    a = new()
    brush(a, line((60, 16), (36, 80)), G * 1.15, rng, load0=1.0, dry=0.3, taper=(0.04, 0.1))
    brush(a, line((46, 16), (76, 16)), G * 0.85, rng, load0=1.0, dry=0.3, taper=(0.05, 0.15))
    brush(a, line((20, 80), (50, 80)), G * 0.85, rng, load0=1.0, dry=0.3, taper=(0.05, 0.15))
    return a

def fmt_underline(rng):
    a = new()
    brush(a, curve([(24, 12), (24, 48), (32, 64), (48, 68), (64, 64), (72, 48), (72, 12)]), G * 1.1, rng, load0=1.0, dry=0.25, taper=(0.04, 0.06))
    brush(a, line((14, 86), (84, 85)), G * 0.95, rng, load0=1.0, dry=0.4, taper=(0.03, 0.2))
    return a

def fmt_strike(rng):
    a = new()
    brush(a, curve([(70, 22), (56, 13), (36, 14), (26, 28), (36, 42), (60, 52), (70, 66), (60, 82), (38, 83), (24, 74)]), G * 1.1, rng, load0=1.0, dry=0.25, taper=(0.06, 0.12))
    brush(a, line((12, 48), (86, 47)), G * 0.9, rng, load0=1.0, dry=0.35, taper=(0.03, 0.2))
    return a

# ── Menu rows (2026-10-31): the rows that had no icon of their own ──
# Picked from three candidates each; seeds are the candidates' own.

def _scaled(m, scale, dx=0.0, dy=0.0):
    """An alpha array shrunk about the centre, then moved."""
    out = np.zeros_like(m)
    ys, xs = np.mgrid[0:S, 0:S].astype(float)
    sx = ((xs - dx) - 48) / scale + 48; sy = ((ys - dy) - 48) / scale + 48
    ok = (sx >= 0) & (sx < S - 1) & (sy >= 0) & (sy < S - 1)
    x0 = np.clip(sx.astype(int), 0, S - 2); y0 = np.clip(sy.astype(int), 0, S - 2)
    fx = sx - x0; fy = sy - y0
    v = (m[y0, x0] * (1 - fx) * (1 - fy) + m[y0, x0 + 1] * fx * (1 - fy) + m[y0 + 1, x0] * (1 - fx) * fy + m[y0 + 1, x0 + 1] * fx * fy)
    out[ok] = v[ok]
    return out

def _rect(a, rng, x0, y0, x1, y1, th=None, load=1.0):
    brush(a, poly((x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0), n=18), th or T * 0.8, rng, load0=load, dry=0.15, taper=(0.02, 0.02))

def _hline(a, rng, x0, x1, y, th=None, load=1.0, dry=0.3):
    brush(a, line((x0, y), (x1, y - 1), 20), th or T * 0.85, rng, load0=load, dry=dry, taper=(0.05, 0.15))

def _vline(a, rng, x, y0, y1, th=None, load=1.0, dry=0.3):
    brush(a, line((x, y0), (x + 0.5, y1), 20), th or T * 0.85, rng, load0=load, dry=dry, taper=(0.05, 0.12))

def _wave(a, rng, y, x0=6, x1=90, amp=4, th=None, load=1.0):
    xs = np.linspace(x0, x1, 7)
    pts = [(x, y + (amp if i % 2 else -amp)) for i, x in enumerate(xs)]
    brush(a, curve(pts, 10), th or T * 0.75, rng, load0=load, dry=0.35, taper=(0.06, 0.2))

def _rows(a, rng, x0=34):
    for y in (20, 48, 76): _hline(a, rng, x0, 88, y, T * 0.8)

def brush_broken(rng):
    """折笔 (abandoned): the writing brush snapped in two, its head fallen apart from the shaft."""
    a = new()
    brush(a, line((34, 66), (46, 52)), G * 0.8, rng, load0=1.0, dry=0.1, taper=(0.02, 0.0))
    head = curve([(38, 58), (30, 62), (20, 74), (8, 90), (24, 80), (36, 70), (42, 62), (38, 58)], 8)
    fill_poly(a, head, rng, rough=0.6)
    brush(a, line((60, 52), (90, 34)), G * 0.8, rng, load0=1.0, dry=0.2, taper=(0.0, 0.05))
    for p0, p1 in (((46, 52), (49, 43)), ((46, 52), (52, 50)), ((60, 52), (56, 58)), ((60, 52), (58, 44))):
        brush(a, line(p0, p1, 6), G * 0.4, rng, load0=0.9, dry=0.3, taper=(0.0, 0.6))
    return a

def fluff(rng):
    """飞絮 (drifting): one dandelion seed carried off, its fluff spread above it."""
    a = new()
    disc(a, 34, 82, 4.5, rng, squash=1.5)
    brush(a, curve([(35, 77), (40, 60), (50, 42)], 12), T * 0.55, rng, load0=1.0, dry=0.2, taper=(0.02, 0.1))
    for deg in (-170, -140, -110, -80, -50, -20, 8):
        t = np.deg2rad(deg)
        tip = (50 + 30 * np.cos(t), 42 + 30 * np.sin(t))
        brush(a, line((50, 42), tip, 10), T * 0.42, rng, load0=0.9, dry=0.5, taper=(0.1, 0.5))
    return a

def stone_sunk(rng):
    """沉石 (resting): a stone gone to the bottom, the water quiet above it."""
    a = new()
    _wave(a, rng, 18, 10, 86, amp=3)
    _wave(a, rng, 34, 18, 78, amp=3, th=T * 0.6, load=0.85)
    disc(a, 48, 68, 19, rng, wob=0.08, squash=0.62)
    brush(a, line((8, 84), (88, 83)), T * 0.8, rng, load0=1.0, dry=0.3, taper=(0.05, 0.15))
    return a

def char_ri(rng):
    """日 (show the date): the character for the day."""
    a = new()
    th = T * 0.9
    _rect(a, rng, 26, 10, 70, 86, th)
    _hline(a, rng, 26, 70, 48, th * 0.9)
    return a

def char_zi(rng):
    """字 (show the word count): the character for a written word."""
    a = new()
    th = T * 0.8
    dot_stroke(a, 48, 10, rng, s=0.55)
    brush(a, poly((16, 30), (16, 20), (80, 20), (78, 30), n=14), th, rng, load0=1.0, dry=0.2, taper=(0.02, 0.2))
    brush(a, poly((30, 38), (64, 36), (50, 48), n=12), th, rng, load0=1.0, dry=0.2, taper=(0.03, 0.1))
    brush(a, curve([(50, 46), (50, 72), (50, 86), (42, 82)], 10), th, rng, load0=1.0, dry=0.2, taper=(0.03, 0.3))
    _hline(a, rng, 12, 84, 62, th)
    return a

def char_zi_ri(rng):
    """字日 (show both): the two characters side by side, each at a little over half size."""
    r1 = np.random.default_rng(int(rng.integers(1 << 30))); r2 = np.random.default_rng(int(rng.integers(1 << 30)))
    return np.maximum(_scaled(char_zi(r1), 0.56, -22, 0), _scaled(char_ri(r2), 0.56, 22, 0))

def char_wu(rng):
    """无 (show neither): the character for none."""
    a = new()
    th = T * 0.85
    _hline(a, rng, 22, 74, 20, th)
    _hline(a, rng, 10, 86, 46, th)
    brush(a, curve([(46, 22), (40, 56), (28, 76), (12, 88)]), th, rng, load0=1.0, dry=0.3, taper=(0.03, 0.5))
    brush(a, curve([(56, 46), (56, 78), (62, 86), (82, 86), (86, 76)], 10), th, rng, load0=1.0, dry=0.2, taper=(0.03, 0.2))
    return a

def seal_fork(rng):
    """一印分三道 (a chapter in every storyline it belongs to): the chapter's seal, three lanes forking from it."""
    base = place("blob-0.png", 2, 34, 28)
    p = new()
    for y in (16, 48, 80):
        brush(p, curve([(30, 48), (46, (48 + y) / 2), (60, y), (90, y)], 10), T * 0.7, rng, load0=1.0, dry=0.3, taper=(0.0, 0.15))
    return base, p

def seal_main(rng):
    """一道重两道轻 (only in its main storyline): the same fork, the main lane heavy, the other two faint."""
    base = place("blob-0.png", 2, 34, 28)
    p = new()
    brush(p, line((30, 48), (90, 48), 14), T * 1.05, rng, load0=1.0, dry=0.2, taper=(0.0, 0.15))
    for y in (16, 80):
        brush(p, curve([(30, 48), (46, (48 + y) / 2), (60, y), (90, y)], 10), T * 0.45, rng, load0=0.5, dry=0.5, taper=(0.0, 0.15))
    return base, p

def folder_none(rng):
    """书帙一划 (no group): the closed case struck through."""
    a = new()
    brush(a, poly((12, 26), (80, 26), (80, 80), (12, 80), (12, 26), n=24), T * 0.85, rng, load0=1.0, dry=0.2, taper=(0.02, 0.02))
    brush(a, line((12, 38), (80, 38), 20), T * 0.55, rng, load0=0.85, dry=0.2, taper=(0.03, 0.03))
    brush(a, line((74, 55), (88, 55), 8), T * 0.75, rng, load0=1.0, dry=0.1, taper=(0.02, 0.02))
    disc(a, 88, 55, 3.4, rng)
    brush(a, line((8, 88), (88, 14)), T * 0.9, rng, load0=1.0, dry=0.2, taper=(0.06, 0.1))
    return a

def insert_row(rng):
    """新行实墨刻十 (insert a row): two rows drawn, the new one below inked solid with a plus cut white;
    insert-col is the same turned a quarter."""
    a = new()
    _rect(a, rng, 12, 8, 84, 30, T * 0.65)
    _rect(a, rng, 12, 34, 84, 56, T * 0.65)
    block(a, rng, 12, 62, 84, 88)
    cut = new(); plus_at(cut, np.random.default_rng(4), 48, 75, 8, th=2.2); erase(a, np.clip(cut * 1.3, 0, 1))
    return a

def list_bullet(rng):
    """顿号 (bulleted list): a 「、」 leading each row."""
    a = new(); _rows(a, rng)
    for y in (20, 48, 76):
        brush(a, line((10, y - 7), (20, y + 4), 10), 4.6, rng, load0=1.0, dry=0.0, taper=(0.7, 0.0))
        disc(a, 20, y + 4, 4.6, rng, wob=0.06)
    return a

def list_ordered(rng):
    """123 (numbered list): the digits brushed small, a row after each."""
    a = new(); _rows(a, rng, 40)
    brush(a, line((18, 11), (18, 29), 8), T * 0.75, rng, load0=1.0, dry=0.1, taper=(0.1, 0.1))
    brush(a, curve([(9, 42), (16, 38), (24, 42), (20, 50), (9, 57), (26, 57)], 8), T * 0.6, rng, load0=1.0, dry=0.1, taper=(0.05, 0.1))
    brush(a, curve([(9, 68), (18, 66), (22, 71), (14, 75), (23, 79), (18, 85), (8, 84)], 8), T * 0.6, rng, load0=1.0, dry=0.1, taper=(0.05, 0.1))
    return a

def table(rng):
    """表头实墨 (table): a table with its head row inked solid."""
    a = new()
    _rect(a, rng, 8, 14, 88, 82, T * 0.75)
    block(a, rng, 8, 14, 88, 34)
    _vline(a, rng, 48, 34, 82, T * 0.6); _hline(a, rng, 8, 88, 58, T * 0.6)
    return a

def code(rng):
    """</> (code block): two angle brackets and a slash between them."""
    a = new()
    brush(a, poly((30, 24), (10, 48), (30, 72), n=12), T * 0.85, rng, load0=1.0, dry=0.15, taper=(0.05, 0.1))
    brush(a, poly((66, 24), (86, 48), (66, 72), n=12), T * 0.85, rng, load0=1.0, dry=0.15, taper=(0.05, 0.1))
    brush(a, line((56, 14), (40, 82)), T * 0.75, rng, load0=1.0, dry=0.25, taper=(0.05, 0.1))
    return a

def code_block(rng):
    """‹› 入框 (code block): the two angle brackets on a page of their own; `code` is for words in a line."""
    a = new()
    _rect(a, rng, 8, 14, 88, 82, T * 0.75)
    brush(a, poly((40, 33), (27, 48), (40, 63), n=12), T * 0.8, rng, load0=1.0, dry=0.12, taper=(0.05, 0.08))
    brush(a, poly((56, 33), (69, 48), (56, 63), n=12), T * 0.8, rng, load0=1.0, dry=0.12, taper=(0.05, 0.08))
    return a

def highlight(rng):
    """干笔荧光 (highlight): one broad dry swash, a line of text over it."""
    a = new()
    brush(a, line((8, 56), (88, 52)), 13, rng, load0=0.5, dry=0.55, taper=(0.04, 0.25))
    _hline(a, rng, 18, 78, 50, T * 0.75)
    return a

def align_center(rng):
    """居中 (centre the paragraph): three rows of different lengths, each centred."""
    a = new()
    for x0, x1, y in ((22, 74, 20), (8, 88, 48), (30, 66, 76)):
        _hline(a, rng, x0, x1, y, T * 0.8)
    return a

def align_right(rng):
    """右对齐 (align the paragraph right): three rows of different lengths, their right ends level."""
    a = new()
    for x0, y in ((30, 20), (8, 48), (44, 76)):
        _hline(a, rng, x0, 88, y, T * 0.8)
    return a

def brush_writing(rng):
    """续笔 (sort by last edit): the brush still on the line it is writing."""
    a = new()
    brush(a, line((8, 80), (52, 79)), T * 0.9, rng, load0=1.0, dry=0.45, taper=(0.05, 0.0))
    brush(a, line((58, 66), (88, 30)), G * 0.7, rng, load0=1.0, dry=0.2, taper=(0.02, 0.05))
    head = curve([(60, 62), (54, 64), (50, 72), (50, 80), (58, 74), (62, 68), (63, 64), (60, 62)], 8)
    fill_poly(a, head, rng, rough=0.6)
    return a

def alpha_down(rng):
    """A↓ (sort by title or name): the letter A and a falling arrow."""
    a = new()
    brush(a, poly((12, 84), (32, 14), (52, 84), n=20), T * 0.9, rng, load0=1.0, dry=0.2, taper=(0.05, 0.12))
    brush(a, line((20, 60), (44, 60), 10), T * 0.7, rng, load0=1.0, dry=0.2, taper=(0.05, 0.1))
    brush(a, line((74, 12), (74, 78), 18), T * 0.8, rng, load0=1.0, dry=0.2, taper=(0.04, 0.0))
    arrowhead(a, rng, (74, 82), (0, 1), length=13, spread=40, th=T * 0.7)
    return a

def _dashes(xs, ys, w=46):
    out = new()
    for x, y in zip(xs, ys):
        out = np.maximum(out, place("mark-dash.png", x, y, w))
    return out

def lanes_stagger(rng):
    """错落三短横 (sort by storyline order): three storyline dashes, each starting a step later."""
    return _dashes((4, 24, 44), (12, 38, 64)), new()

def bridges(rng):
    """筝柱 (manage the Tabs): three strings, a bridge set on each at a different place."""
    a = new()
    for y, x in ((26, 32), (48, 64), (70, 42)):
        brush(a, line((12, y), (84, y + 0.5)), G * 0.75, rng, load0=0.95, dry=0.3, taper=(0.04, 0.12))
        fill_poly(a, [(x - 9, y + 7), (x, y - 9), (x + 9, y + 7)], rng, rough=0.6)
    return a

# name → (draw, seed). The seeds are the ones the author picked from.
ICONS = {
    "stones-triad": (stones_triad, 602), "brush-laid": (brush_laid, 606), "brush-lifted": (brush_lifted, 607),
    "sprout": (sprout, 610), "shikigami": (shikigami, 901),
    "lock-open": (lock_open, 616), "lock-shut": (lock_shut, 617), "plus": (plus, 622),
    "jizo": (jizo, 906), "enso": (enso, 628), "ink-disc": (ink_disc, 629), "taiji": (taiji, 630), "wen": (wen, 634),
    "dharma-wheel": (dharma_wheel, 639), "movable-type": (movable_type, 640), "case-dew": (case_dew, 902), "case-rise": (case_rise, 910),
    "books": (books, 646), "gate-in": (gate_in, 904), "gate-out": (gate_out, 905),
}
GLYPHS = {
    "close": (close, 1002), "arrow-back": (arrow_back, 1004), "chevron-down": (chevron_down, 1010),
    "check": (check, 1016), "minus": (minus, 1019), "window-max": (window_max, 7101), "window-restore": (window_restore, 7103), "loader": (loader, 1021), "trash": (trash, 1099), "edit": (edit, 1201),
    "search": (search, 1032), "copy": (copy, 1033), "stop": (stop, 1036),
    "folder": (folder, 1038), "folder-open": (folder_open, 1039), "folder-plus": (folder_plus, 1040),
    "fmt-paragraph": (fmt_paragraph, 7001), "fmt-h1": (_heading(1), 7011), "fmt-h2": (_heading(2), 7012),
    "fmt-h3": (_heading(3), 7013), "fmt-quote": (fmt_quote, 7021), "fmt-bold": (fmt_bold, 7031),
    "fmt-italic": (fmt_italic, 7032), "fmt-underline": (fmt_underline, 7033), "fmt-strike": (fmt_strike, 7034),
}
OBJECTS = {
    "file-text": (file_text, 2003), "comment-plus": (comment_plus, 2004), "rotate": (rotate, 2006), "sort": (sort_rods, 2009),
    "status-done": (status_done, 2013), "status-warning": (status_warning, 2014), "status-stopped": (status_stopped, 2015),
    "cloud": (cloud, 2016), "checklist": (checklist, 2018), "checklist-plus": (checklist_plus, 2019),
    "sticky-note": (sticky_note, 2022), "mic": (mic, 2025), "image": (image, 2027), "image-plus": (image_plus, 2028),
    "eraser": (eraser, 2033), "share": (share, 2035), "layers": (layers, 2039), "branch": (branch, 2041),
    "view-grid": (view_grid, 2045), "view-list": (view_list, 2046), "open-book": (open_book, 2049), "knots": (knots, 2050), "tea": (tea, 2104), "incense": (incense, 9101),
    "spread": (spread, 3001), "locate": (locate, 3004), "new-storyline": (new_storyline, 3007),
    "new-category": (new_category, 3008), "folding-fan": (folding_fan, 3011), "folding-fan-closed": (folding_fan_closed, 3014),
    "arrow-down": (arrow_down, 4001), "arrow-out": (arrow_out, 4002), "arrow-in": (arrow_in, 4003),
    "both-ways": (both_ways, 4005), "swap": (swap, 4007), "stitched": (stitched, 4012),
    "task-todo": (task_todo, 4013), "task-doing": (task_doing, 4014), "task-done": (task_done, 4015),
    "name-seal": (name_seal, 4019), "inkstone": (inkstone, 4020), "grip": (grip, 4025), "hook": (hook, 4026),
    "lift": (lift, 5101), "lift-bent": (lift_bent, 5205),
    "brush-broken": (brush_broken, 8001), "fluff": (fluff, 8012), "stone-sunk": (stone_sunk, 8021),
    "ri": (char_ri, 8111), "zi": (char_zi, 8121), "zi-ri": (char_zi_ri, 8131), "wu": (char_wu, 8141),
    "seal-fork": (seal_fork, 8152), "seal-main": (seal_main, 8162), "folder-none": (folder_none, 8180),
    "insert-row": (insert_row, 8192), "list-bullet": (list_bullet, 8201), "list-ordered": (list_ordered, 8211),
    "table": (table, 8222), "code": (code, 8230), "code-block": (code_block, 8234), "highlight": (highlight, 8240),
    "align-center": (align_center, 8251), "align-right": (align_right, 8261),
    "brush-writing": (brush_writing, 8081), "alpha-down": (alpha_down, 8091), "lanes-stagger": (lanes_stagger, 8102),
    "pinwheel": (pinwheel, 9201), "pinwheel-solid": (pinwheel_solid, 9202),
    "bridges": (bridges, 9202),
}
# Drawn beside the shipped folding fan and incense and not written out: to
# ship one instead, put it in OBJECTS under the shipped icon's name.
ALTERNATES = {"folding-fan-line": (folding_fan_line, 3012), "lantern": (lantern, 3013),
              "oil-lamp": (oil_lamp, 9111), "eyes-shut": (eyes_shut, 9121)}
# Frames drawn with one rng, each finished with fine grain, then laid side by side.
# `thinking` is next/'s (dr-ui); 0.1 ships `thinking-star` as its
# `src/assets/design/icons/thinking.png` (six frames, `steps(6)` in materials.css).
STRIPS = {"thinking": (thinking, 9500), "thinking-star": (thinking_star, 6101)}
masks = {}
for name, (draw, seed) in ICONS.items():
    rng = np.random.default_rng(seed)
    masks[name] = grain(draw(rng), rng)
for name, (draw, seed) in GLYPHS.items():
    rng = np.random.default_rng(seed)
    masks[name] = grain_fine(draw(rng), rng)
for name, (draw, seed) in OBJECTS.items():
    rng = np.random.default_rng(seed)
    out = draw(rng)
    if isinstance(out, tuple):          # a committed icon plus fresh strokes
        base, extra = out
        masks[name] = np.maximum(base, grain_fine(extra, rng))
    else:
        masks[name] = grain_fine(out, rng)
for name, (draw, seed) in STRIPS.items():
    rng = np.random.default_rng(seed)
    masks[name] = np.hstack([grain_fine(f, rng) for f in draw(rng)])
# A closed sidebar's crescent: the committed solid moon, its inside cleared.
def _blur(a, r):
    pad = np.pad(a, r, mode="edge"); h, w = a.shape; out = np.zeros_like(a)
    for dy in range(-r, r + 1):
        for dx in range(-r, r + 1):
            out += pad[r + dy:r + dy + h, r + dx:r + dx + w]
    return out / (2 * r + 1) ** 2

def _erode(a, r):
    h, w = a.shape; pad = np.pad(a, r); out = a.copy()
    for dy in range(-r, r + 1):
        for dx in range(-r, r + 1):
            if dx * dx + dy * dy <= r * r: out = np.minimum(out, pad[r + dy:r + dy + h, r + dx:r + dx + w])
    return out

def _dilate(a, r):
    h, w = a.shape; pad = np.pad(a, r); out = a.copy()
    for dy in range(-r, r + 1):
        for dx in range(-r, r + 1):
            if dx * dx + dy * dy <= r * r: out = np.maximum(out, pad[r + dy:r + dy + h, r + dx:r + dx + w])
    return out

for seed, side in ((31, "left"), (32, "right")):
    solid = read_png_alpha(ICON_DIR / f"moon-{side}.png")
    # Keep a rim as thin and as light as the faint ring already drawn round
    # the moon's dark side: about 3px wide, at half the crescent's ink.
    inside = _blur(_erode((_blur(solid, 2) > 0.3).astype(float), 3), 1)
    rim = solid * (1 - inside)
    crescent = _blur(_dilate((_blur(solid, 2) > 0.55).astype(float), 1), 1)
    rim = np.where(crescent > 0.5, rim * 0.5, rim)
    # Then sand it the way that faint ring is sanded: loose grains of varied
    # weight on a light trace, not a smooth half-tone line.
    rng = np.random.default_rng(seed)
    body = solid > 0.55
    band = np.clip(rim / 0.45, 0, 1) * body
    grains = (rng.random(band.shape) < band * 0.42) * (0.55 + 0.4 * rng.random(band.shape))
    trace = band * (0.08 + 0.12 * rng.random(band.shape))
    masks[f"moon-{side}-hollow"] = np.where(body, np.maximum(grains, trace), rim)
# The fill toggle's full moons: solid black (F=1 of ovalmoon.py) and hollow
# (hollowfull.py), derived from the committed sidebar moons.
for seed_solid, seed_hollow, side in ((6200, 41, "left"), (6201, 42, "right")):
    moon = read_png_alpha(ICON_DIR / f"moon-{side}.png")
    ys, xs = np.nonzero(moon > 0.08)
    cy = (ys.min() + ys.max()) / 2; ry = (ys.max() - ys.min()) / 2
    cx = (xs.min() + xs.max()) / 2; rx = (xs.max() - xs.min()) / 2
    d = 1 - np.hypot((XX - cx) / rx, (YY - cy) / ry)
    rng = np.random.default_rng(seed_solid)
    edge = (rng.random((S, S)) - 0.5) * 0.012
    body_solid = np.clip((d + edge) * min(rx, ry) / 1.1 + 0.5, 0, 1) * (0.93 + 0.07 * rng.random((S, S)))
    solid_full = grain_fine(body_solid, rng)
    masks[f"moon-black-{side}"] = solid_full
    solid_q = (np.clip(solid_full, 0, 1) * 255).astype(np.uint8) / 255.0
    inside = _blur(_erode((_blur(solid_q, 2) > 0.3).astype(float), 3), 1)
    rim = solid_q * (1 - inside) * 0.5
    rng_h = np.random.default_rng(seed_hollow)
    body_h = solid_q > 0.55
    band = np.clip(rim / 0.45, 0, 1) * body_h
    grains = (rng_h.random(band.shape) < band * 0.42) * (0.55 + 0.4 * rng_h.random(band.shape))
    trace = band * (0.08 + 0.12 * rng_h.random(band.shape))
    masks[f"moon-hollowfull-{side}"] = np.where(body_h, np.maximum(grains, trace), rim)
# One stroke turned or mirrored, so every direction carries the same grain.
masks["arrow-forward"] = masks["arrow-back"][:, ::-1]
for k, name in ((1, "chevron-right"), (2, "chevron-up"), (3, "chevron-left")):
    masks[name] = np.rot90(masks["chevron-down"], k)
# A new column is the new row turned a quarter: the solid band moves from below to the right.
masks["insert-col"] = np.rot90(masks["insert-row"], 1)
for name, a in masks.items():
    write_png(OUT / f"{name}.png", np.ascontiguousarray(a))
print(sorted(masks))
