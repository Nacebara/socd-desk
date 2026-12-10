"""Validate the set of scenario PNGs and logical window dimensions at each DPI."""

import struct
import sys
from pathlib import Path

SCREENS = """
home check check-idle check-running check-mismatch check-interrupted settings
off connecting awaiting outside privilege hook remote
desktop no-keyboard multiple-keyboards shared-key monitoring held delivery pairs-off
shortcut-edit rebind
shortcut-conflict write-failure welcome-1 welcome-2 welcome-3 about
settings-focus settings-high-contrast tray-menu
""".split()

directory = Path(sys.argv[1])
expected = {
    f"{lang}-{scale}-{screen}.png": (760 * scale // 100, 580 * scale // 100)
    for lang in ("ru", "en")
    for scale in (100, 125, 150, 200)
    for screen in SCREENS
}
actual = {file.name for file in directory.glob("*.png")}
if actual != expected.keys():
    raise SystemExit(f"Missing: {sorted(expected.keys() - actual)}. Extra: {sorted(actual - expected.keys())}")
for name, dimensions in expected.items():
    with (directory / name).open("rb") as png:
        header = png.read(24)
    if not header.startswith(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"):
        raise SystemExit(f"{name}: invalid PNG header")
    if struct.unpack(">II", header[16:24]) != dimensions:
        raise SystemExit(f"{name}: expected {dimensions}")
print(f"Verified the dimensions and scenario names of {len(actual)} PNGs")
