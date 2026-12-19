from hashlib import sha256
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont
from zipfile import ZipFile
import math
import os
import subprocess
import tomllib

root = Path(__file__).resolve().parents[1]
dist = root / "dist"
target = root / "target"
version = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
binary = dist / "EverEngine.exe"
archive = dist / f"EverEngine-{version}-windows-x64.zip"
setup = dist / f"EverEngine-Setup-{version}.exe"
icon = max(target.glob("x86_64-pc-windows-msvc/release/build/EverEngine-*/out/EverEngine.ico"),
           key=lambda p: p.stat().st_mtime)
(target / "setup.ico").write_bytes(icon.read_bytes())
img = Image.new("RGB", (656, 1256), "#101119")
draw = ImageDraw.Draw(img)
for x in range(img.width):
    for y in range(img.height):
        wave = y - 920 + 135 * math.sin(x / 190 - 1.7)
        glow = 0.6 * math.exp(-abs(wave) / 140) + 0.35 * math.exp(-abs(wave) / 17)
        draw.point((x, y), (16 + int(glow*113), 17 + int(glow*132), 25 + int(glow*230)))
logo = Image.open(icon).convert("RGBA").resize((208, 208), Image.Resampling.LANCZOS)
img.paste(logo, (224, 240), logo)
for y, label, size, color in [(522, "EverEngine", 68, "white"), (611, version, 37, "#afb6d3")]:
    font = ImageFont.truetype(str(root / "src/fonts/Unbounded-600.ttf"), size)
    draw.text((328, y), label, font=font, fill=color, anchor="mm")
img.resize((164, 314), Image.Resampling.LANCZOS).save(target / "welcome.bmp")
install, remove = [], []
with ZipFile(archive) as z:
    assert z.read(binary.name) == binary.read_bytes()
    for name in z.namelist():
        path = Path(name)
        assert not path.is_absolute() and ".." not in path.parts
        payload = target / "setup-files" / path
        payload.parent.mkdir(parents=True, exist_ok=True)
        payload.write_bytes(z.read(name))
        install.append(f'SetOutPath "$INSTDIR\\{path.parent}"\nFile "..\\target\\setup-files\\{path}"')
        if name != binary.name:
            remove.append(f'Delete "$INSTDIR\\{path}"')
for name, lines in [("install", install), ("remove", remove)]:
    (target / f"{name}-files.nsh").write_text("\n".join(lines), encoding="utf-8")
compiler = os.getenv("MAKENSIS", target / "nsis/makensis.exe")
subprocess.run([compiler, "/INPUTCHARSET", "UTF8", f"/DVERSION={version}", root / "tools/setup.nsi"],
               cwd=root, check=True)
sums = "".join(f"{sha256(p.read_bytes()).hexdigest()}  {p.name}\n" for p in (binary, archive, setup))
(dist / "SHA256SUMS.txt").write_text(sums, encoding="ascii", newline="\n")
print(sums)
