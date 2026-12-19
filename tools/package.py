from hashlib import sha256
from pathlib import Path
from shutil import copyfile
from zipfile import ZIP_DEFLATED, ZipFile
import os
import subprocess
import tomllib

root = Path(__file__).resolve().parents[1]
dist = root / "dist"
dist.mkdir(exist_ok=True)
version = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
binary = dist / "EverEngine.exe"
archive = dist / f"EverEngine-{version}-windows-x64.zip"
target = "x86_64-pc-windows-msvc"
flags = ["-Ctarget-feature=+crt-static", f"--remap-path-prefix={Path.home()}=/home",
         f"--remap-path-prefix={root}=/src"]
cargo_home = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo"))
flags.append(f"--remap-path-prefix={cargo_home}=/cargo")
env = dict(os.environ, CARGO_ENCODED_RUSTFLAGS="\x1f".join(flags))
subprocess.run(["cargo", "build", "--release", "--locked", "--target", target,
                "--target-dir", "target", "-j", "4"], cwd=root, env=env, check=True)
built = root / "target" / target / "release" / binary.name
data = built.read_bytes().lower()
for folder in (Path.home(), root, cargo_home):
    if str(folder).lower().encode() in data:
        raise RuntimeError("A local build path remains in the binary")
copyfile(built, binary)
files = {
    binary.name: binary,
    "LICENSE": root / "LICENSE",
    "GUIDE.md": root / "docs/guide.md",
    "licenses/Unbounded-OFL.txt": root / "src/fonts/OFL.txt",
}
for path in sorted((root / "licenses").iterdir()):
    if path.is_file() and path.suffix in (".txt", ".md"):
        files[f"licenses/{path.name}"] = path

with ZipFile(archive, "w", compression=ZIP_DEFLATED, compresslevel=9) as package:
    for name, path in files.items():
        package.write(path, name)
with ZipFile(archive) as package:
    assert package.testzip() is None
    assert package.namelist() == list(files)
    for name, path in files.items():
        assert package.read(name) == path.read_bytes()
sums = "".join(f"{sha256(p.read_bytes()).hexdigest()}  {p.name}\n" for p in (binary, archive))
(dist / "SHA256SUMS.txt").write_text(sums, encoding="ascii", newline="\n")
print(sums, end="")
