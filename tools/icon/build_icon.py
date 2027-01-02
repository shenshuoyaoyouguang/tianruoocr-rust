"""Build the Tianruo OCR application icon and Windows icon set.

The design follows the supplied reference picture: a white rounded tile with a
sky-blue rounded slab, a chamfered open corner with a thick bevelled edge, and
a layered blue lip casting a soft neutral shadow.  Geometry is authored in a
271 x 269 reference space and rendered with supersampling, so every PNG/ICO
size in the repository comes from the same deterministic master.

Usage (from the repository root):
    python tools/icon/build_icon.py

Requires Pillow and NumPy (already used by the repository's Python tooling).
"""

from __future__ import annotations

from pathlib import Path

import numpy as np
from PIL import Image, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parents[2]
ICON_DIR = ROOT / "apps" / "desktop" / "assets" / "icon"
TRAY_DIR = ROOT / "apps" / "desktop" / "assets" / "tray"

REF_W, REF_H = 271.0, 269.0
WORK = 2048  # supersampled working canvas; the delivered master is 1024
SX = WORK / REF_W
SY = WORK / REF_H
SS = (SX + SY) / 2.0  # working pixels per reference unit


def hex_rgb(value: str) -> np.ndarray:
    value = value.lstrip("#")
    return np.array([int(value[i : i + 2], 16) / 255.0 for i in (0, 2, 4)], dtype=np.float32)


def rrect_mask(box, radius: float) -> np.ndarray:
    """Antialiased rounded-rectangle coverage mask in reference coordinates."""
    x0, y0, x1, y1 = box
    scale = 2
    big = Image.new("L", (WORK * scale, WORK * scale), 0)
    draw = ImageDraw.Draw(big)
    draw.rounded_rectangle(
        [x0 * SX * scale, y0 * SY * scale, x1 * SX * scale, y1 * SY * scale],
        radius=radius * SS * scale,
        fill=255,
    )
    big = big.resize((WORK, WORK), Image.LANCZOS)
    return np.asarray(big, dtype=np.float32) / 255.0


def poly_mask(points) -> np.ndarray:
    scale = 2
    big = Image.new("L", (WORK * scale, WORK * scale), 0)
    draw = ImageDraw.Draw(big)
    pts = [(x * SX * scale, y * SY * scale) for x, y in points]
    draw.polygon(pts, fill=255)
    big = big.resize((WORK, WORK), Image.LANCZOS)
    return np.asarray(big, dtype=np.float32) / 255.0


def blur_mask(mask: np.ndarray, radius_ref: float) -> np.ndarray:
    if radius_ref <= 0:
        return mask
    img = Image.fromarray(np.clip(mask * 255.0, 0, 255).astype(np.uint8), "L")
    img = img.filter(ImageFilter.GaussianBlur(radius_ref * SS))
    return np.asarray(img, dtype=np.float32) / 255.0


def shift_mask(mask: np.ndarray, dx_ref: float, dy_ref: float) -> np.ndarray:
    dx = int(round(dx_ref * SX))
    dy = int(round(dy_ref * SY))
    out = np.zeros_like(mask)
    h, w = mask.shape
    src_x0, src_x1 = max(0, -dx), min(w, w - dx)
    src_y0, src_y1 = max(0, -dy), min(h, h - dy)
    dst_x0, dst_x1 = max(0, dx), min(w, w + dx)
    dst_y0, dst_y1 = max(0, dy), min(h, h + dy)
    if src_x1 > src_x0 and src_y1 > src_y0:
        out[dst_y0:dst_y1, dst_x0:dst_x1] = mask[src_y0:src_y1, src_x0:src_x1]
    return out


_yy, _xx = np.mgrid[0:WORK, 0:WORK].astype(np.float32)
XX = _xx * (REF_W / WORK)
YY = _yy * (REF_H / WORK)
del _xx, _yy


def vgradient(stops):
    ys = np.array([s[0] for s in stops], dtype=np.float32)
    cols = np.stack([hex_rgb(s[1]) for s in stops])
    out = np.empty((WORK, WORK, 3), dtype=np.float32)
    for c in range(3):
        out[:, :, c] = np.interp(YY[:, 0], ys, cols[:, c], left=cols[0, c], right=cols[-1, c])[:, None]
    return out


def radial_gradient(cx, cy, rx, ry, stops):
    d = np.sqrt(((XX - cx) / rx) ** 2 + ((YY - cy) / ry) ** 2)
    t = np.array([s[0] for s in stops], dtype=np.float32)
    cols = np.stack([hex_rgb(s[1]) for s in stops])
    out = np.empty((WORK, WORK, 3), dtype=np.float32)
    for c in range(3):
        out[:, :, c] = np.interp(d, t, cols[:, c], left=cols[0, c], right=cols[-1, c])
    return out


def curve_line(points, width_ref: float) -> np.ndarray:
    scale = 2
    img = Image.new("L", (WORK * scale, WORK * scale), 0)
    draw = ImageDraw.Draw(img)
    pts = [(x * SX * scale, y * SY * scale) for x, y in points]
    draw.line(pts, fill=255, width=max(1, int(width_ref * SS * scale)), joint="curve")
    img = img.resize((WORK, WORK), Image.LANCZOS)
    return np.asarray(img, dtype=np.float32) / 255.0


class Canvas:
    """Premultiplied-alpha canvas with straight-alpha output."""

    def __init__(self):
        self.rgb = np.zeros((WORK, WORK, 3), dtype=np.float32)
        self.a = np.zeros((WORK, WORK), dtype=np.float32)

    def over(self, rgb: np.ndarray, alpha: np.ndarray, clip: np.ndarray | None = None):
        if clip is not None:
            alpha = alpha * clip
        alpha = np.clip(alpha, 0.0, 1.0)
        self.rgb = rgb * alpha[..., None] + self.rgb * (1.0 - alpha[..., None])
        self.a = alpha + self.a * (1.0 - alpha)

    def over_color(self, color: np.ndarray, alpha: np.ndarray, clip: np.ndarray | None = None):
        self.over(np.broadcast_to(color, (WORK, WORK, 3)), alpha, clip)

    def result(self) -> Image.Image:
        a = np.clip(self.a, 0.0, 1.0)
        rgb = np.zeros_like(self.rgb)
        nz = a > 1e-6
        rgb[nz] = self.rgb[nz] / a[nz, None]
        rgba = np.dstack([np.clip(rgb, 0, 1), a[..., None]])
        arr = (rgba * 255.0 + 0.5).astype(np.uint8)
        return Image.fromarray(arr, "RGBA")


def build_master() -> Image.Image:
    c = Canvas()

    # 1. Soft neutral shadow below the white tile.
    tile_box = (21.5, 24.5, 246.5, 248.5)
    tile_r = 41.0
    tile = rrect_mask(tile_box, tile_r)

    outer_shadow = blur_mask(shift_mask(tile, 0.6, 4.2), 4.6) * 0.50
    c.over_color(hex_rgb("#0A1120"), outer_shadow)

    # 2. White rounded tile with a bright outer lip and a restrained bevel.
    tile_rgb = radial_gradient(150, 118, 168, 168, [(0.0, "#FFFFFF"), (0.60, "#FEFEFE"), (1.0, "#F7F7F7")])
    c.over(tile_rgb, tile)

    inner = rrect_mask((23.6, 26.6, 244.4, 246.4), tile_r - 2.0)
    rim = np.clip(tile - inner, 0.0, 1.0)
    c.over_color(hex_rgb("#FFFFFF"), blur_mask(rim, 0.45) * 0.90)

    bevel_shade = np.clip(tile - rrect_mask((26.5, 29.5, 241.5, 243.5), tile_r - 5.0), 0.0, 1.0)
    c.over_color(hex_rgb("#C6CDD6"), blur_mask(bevel_shade, 1.8) * 0.20, clip=tile)

    top_edge = np.clip(tile - shift_mask(tile, 0.0, 2.2), 0.0, 1.0)
    c.over_color(hex_rgb("#FFFFFF"), blur_mask(top_edge, 0.4) * 0.95, clip=tile)

    # 3. Blue slab geometry: rounded rectangle with a chamfered open corner.
    ax0, ay0, ax1, ay1 = 34.5, 29.5, 236.5, 211.0
    face_base = rrect_mask((ax0, ay0, ax1, ay1), 15.0)
    outer_curve = [
        (236.5, 104.5),
        (232.5, 108.0),
        (227.0, 112.4),
        (221.0, 116.6),
        (214.5, 120.8),
        (208.0, 125.4),
        (202.0, 130.4),
        (198.2, 134.8),
        (196.4, 139.0),
    ]
    inner_curve = [
        (221.0, 105.2),
        (216.5, 108.8),
        (211.0, 113.2),
        (205.0, 118.0),
        (199.8, 122.8),
        (196.8, 127.2),
        (196.0, 131.5),
    ]
    cut_poly = outer_curve + [(196.0, 240.0), (260.0, 240.0), (260.0, 104.5)]
    notch = poly_mask(cut_poly)
    face = np.clip(face_base - notch, 0.0, 1.0)

    # Gently round the inside corner where the vertical cut meets the bottom edge.
    corner_r = 5.5
    cx, cy = 196.0 - corner_r, 211.0 - corner_r
    corner_cut = (XX > cx) & (YY > cy) & (((XX - cx) ** 2 + (YY - cy) ** 2) > corner_r * corner_r)
    face = np.where(corner_cut, 0.0, face)
    bevel = poly_mask(outer_curve + list(reversed(inner_curve))) * face

    lip = rrect_mask((34.5, 188.0, 195.5, 232.0), 15.5)
    lip = np.clip(lip - (YY < 200.0).astype(np.float32), 0.0, 1.0)

    # Neutral contact and ambient shadows cast by the blue slab onto the tile.
    silhouette = np.clip(np.maximum.reduce([face, lip]), 0.0, 1.0)
    shadow_far = blur_mask(shift_mask(silhouette, 1.4, 6.8), 6.8) * 0.62
    c.over_color(hex_rgb("#2E2F33"), shadow_far, clip=tile)
    shadow_near = blur_mask(shift_mask(silhouette, 0.8, 1.8), 2.1) * 0.50
    c.over_color(hex_rgb("#26282C"), shadow_near, clip=tile)

    # 4. Layered blue lip: bright rim, deep edge, pale reflective band, base.
    # The lip stops flush with the vertical cut; the white tile below the open
    # corner only receives the soft cast shadow, with no detached protrusion.
    lip_grad = vgradient(
        [
            (188.0, "#35ABFC"),
            (207.4, "#44B2FC"),
            (208.8, "#64BDFD"),
            (212.7, "#64BDFD"),
            (213.7, "#0A6EC7"),
            (217.8, "#0A6EC7"),
            (218.9, "#A3B8CB"),
            (225.9, "#A3B8CB"),
            (226.9, "#0F5FA4"),
            (231.0, "#0C5DA3"),
            (233.0, "#0C5DA3"),
        ]
    )
    c.over(lip_grad, lip)

    seam = np.clip(lip - rrect_mask((35.6, 189.0, 194.4, 231.0), 11.5), 0.0, 1.0)
    c.over_color(hex_rgb("#5DA9E8"), blur_mask(seam, 0.3) * 0.28, clip=np.clip(YY > 212, 0, 1).astype(np.float32))

    # 5. Sky-blue top face with a soft radial highlight.
    face_rgb = radial_gradient(
        130.0,
        101.0,
        106.0,
        106.0,
        [(0.0, "#45BEFF"), (0.28, "#3DB7FE"), (0.55, "#36B0FC"), (0.80, "#2FA9FC"), (1.0, "#29A4FB")],
    )
    c.over(face_rgb, face)

    sheen = np.clip((38.0 - YY) / 8.5, 0.0, 1.0)
    c.over_color(hex_rgb("#B7E4FF"), sheen * sheen * 0.30, clip=face)

    bottom_band = np.clip((YY - 203.5) / 7.0, 0.0, 1.0)
    c.over_color(hex_rgb("#65BEFD"), bottom_band * 0.92, clip=face)

    # 6. Thick bevelled edge along the chamfer, with a crisp specular rim.
    c.over_color(hex_rgb("#1D8EE6"), bevel)
    inner_glow = curve_line(inner_curve, 5.0)
    c.over_color(hex_rgb("#3F9FEA"), blur_mask(inner_glow, 1.4) * 0.42, clip=bevel)
    outer_dark = curve_line(outer_curve, 3.0)
    c.over_color(hex_rgb("#1579CD"), blur_mask(outer_dark, 1.0) * 0.34, clip=face)

    rim_mask = curve_line(inner_curve, 2.0)
    c.over_color(hex_rgb("#8FD3FD"), blur_mask(rim_mask, 0.55) * 0.34)
    c.over_color(hex_rgb("#9BD8FF"), rim_mask * 0.90)
    core_mask = curve_line([(x - 0.35, y - 0.35) for x, y in inner_curve], 0.8)
    c.over_color(hex_rgb("#D8F2FF"), core_mask * 0.72)

    edge_shade_top = np.clip(face - shift_mask(face, 0.0, -1.6), 0.0, 1.0)
    c.over_color(hex_rgb("#FFFFFF"), blur_mask(edge_shade_top, 0.45) * 0.42, clip=face)
    edge_shade_left = np.clip(face - shift_mask(face, 1.8, 0.0), 0.0, 1.0)
    c.over_color(hex_rgb("#1C90E8"), blur_mask(edge_shade_left, 0.8) * 0.30, clip=face)

    return c.result()


PNG_SIZES = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256, 512, 1024]
TRAY_SIZES = [16, 20, 24, 32, 48]
ICO_SIZES = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]


def main():
    ICON_DIR.mkdir(parents=True, exist_ok=True)
    TRAY_DIR.mkdir(parents=True, exist_ok=True)

    work_master = build_master()
    frames: dict[int, Image.Image] = {}

    for size in PNG_SIZES:
        if size == 1024:
            img = work_master.resize((1024, 1024), Image.LANCZOS)
        else:
            img = work_master.resize((size, size), Image.LANCZOS)
        frames[size] = img
        img.save(ICON_DIR / f"tianruo-ocr-{size}.png", optimize=True)

    for size in TRAY_SIZES:
        frames[size].save(TRAY_DIR / f"tray-{size}.png", optimize=True)
    # Legacy 32 px tray asset kept in sync at the app crate root.
    frames[32].save(ROOT / "apps" / "desktop" / "tray.png", optimize=True)

    # Multi-resolution Windows icon: 32-bit frames with alpha, PNG-compressed at every size.
    frames[256].save(
        ICON_DIR / "tianruo-ocr.ico",
        format="ICO",
        sizes=[(s, s) for s in ICO_SIZES],
    )
    print(f"Wrote {len(PNG_SIZES)} PNG sizes, {len(TRAY_SIZES)} tray icons and app.ico")


if __name__ == "__main__":
    main()
