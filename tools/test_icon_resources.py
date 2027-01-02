"""Checks for the committed Tianruo OCR icon assets and their consumers."""

from __future__ import annotations

import struct
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
DESKTOP = ROOT / "apps" / "desktop"
ICON_DIR = DESKTOP / "assets" / "icon"
TRAY_DIR = DESKTOP / "assets" / "tray"


def png_ihdr(path: Path) -> tuple[int, int, int, int]:
    data = path.read_bytes()[:33]
    if data[:8] != b"\x89PNG\r\n\x1a\n" or data[12:16] != b"IHDR":
        raise ValueError(f"not a PNG: {path}")
    width, height, depth, color_type = struct.unpack(">IIBB", data[16:26])
    return width, height, depth, color_type


class IconResourceTests(unittest.TestCase):
    def test_png_sizes_are_rgba_8bit(self) -> None:
        for size in (16, 20, 24, 32, 40, 48, 64, 96, 128, 256, 512, 1024):
            path = ICON_DIR / f"tianruo-ocr-{size}.png"
            self.assertTrue(path.is_file(), path)
            width, height, depth, color_type = png_ihdr(path)
            self.assertEqual((width, height), (size, size))
            self.assertEqual((depth, color_type), (8, 6))

    def test_tray_icons_match_runtime_sizes(self) -> None:
        for size in (16, 20, 24, 32, 48):
            path = TRAY_DIR / f"tray-{size}.png"
            self.assertTrue(path.is_file(), path)
            width, height, depth, color_type = png_ihdr(path)
            self.assertEqual((width, height, depth, color_type), (size, size, 8, 6))
        self.assertEqual(png_ihdr(DESKTOP / "tray.png"), (32, 32, 8, 6))

    def test_ico_contains_all_windows_frames(self) -> None:
        data = (ICON_DIR / "tianruo-ocr.ico").read_bytes()
        reserved, kind, count = struct.unpack_from("<HHH", data, 0)
        self.assertEqual((reserved, kind), (0, 1))
        sizes = set()
        for index in range(count):
            width_byte, height_byte = struct.unpack_from("<BB", data, 6 + index * 16)
            sizes.add((width_byte or 256, height_byte or 256))
        self.assertEqual(sizes, {(16, 16), (20, 20), (24, 24), (32, 32), (40, 40), (48, 48), (64, 64), (96, 96), (128, 128), (256, 256)})

    def test_desktop_build_embeds_icon_and_metadata(self) -> None:
        build_rs = (DESKTOP / "build.rs").read_text(encoding="utf-8")
        cargo_toml = (DESKTOP / "Cargo.toml").read_text(encoding="utf-8")
        self.assertIn('res.set_icon("assets/icon/tianruo-ocr.ico")', build_rs)
        self.assertIn("winresource", cargo_toml)
        self.assertIn('res.set("ProductName", "天若 OCR")', build_rs)

    def test_runtime_consumers_use_dedicated_icons(self) -> None:
        init_rs = (DESKTOP / "src" / "app" / "init.rs").read_text(encoding="utf-8")
        shell_rs = (DESKTOP / "src" / "shell.rs").read_text(encoding="utf-8")
        self.assertIn("assets/icon/tianruo-ocr-256.png", init_rs)
        for size in (16, 20, 24, 32, 48):
            self.assertIn(f"assets/tray/tray-{size}.png", shell_rs)


if __name__ == "__main__":
    unittest.main()
