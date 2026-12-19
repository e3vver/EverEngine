from collections import defaultdict
from pathlib import Path
import subprocess
import json

root = Path(__file__).resolve().parents[1]
metadata = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--locked", "--format-version", "1",
     "--filter-platform", "x86_64-pc-windows-msvc"],cwd=root))
tree = subprocess.check_output(
    ["cargo","tree","-e","normal,build","--locked","--prefix","none",
     "--target","x86_64-pc-windows-msvc"],cwd=root,encoding="utf-8")
included = {tuple(line.split()[:2]) for line in tree.splitlines()}
packages = [p for p in metadata["packages"] if
            (p["name"], "v"+p["version"]) in included and p["name"]!="EverEngine"]
index = ["EverEngine · Windows x64 · dependency notices",
         "Includes runtime and build dependencies from Cargo.lock.",
         "Slint components use the Slint Royalty-free Desktop, Mobile, and Web Applications License 2.0.",
         "Unbounded is provided separately under SIL OFL 1.1.",
         "Alternative license texts shipped upstream are retained where available.",""]
notices = defaultdict(list)
for p in sorted(packages,key=lambda p:(p["name"],p["version"])):
    base = Path(p["manifest_path"]).parent
    label = p["name"]+" "+p["version"]
    index.append(f"{label}  |  {p['license']}  |  https://crates.io/crates/{p['name']}/{p['version']}")
    if p['authors']:
        index.append("    " + ", ".join(p["authors"]))
    files = [q for q in sorted(base.iterdir()) if q.is_file() and
             q.name.lower().startswith(("license","licence","copyright","notice","copying"))]
    if "LicenseRef-Slint" in p["license"]:
        files = [root/"licenses"/"LicenseRef-Slint-Royalty-free-2.0.md"]
    if not files:
        if p["name"].startswith("webview2-com"):
            files=[root/"licenses"/"webview2-rs-MIT.txt"]
        elif p["name"]=="taffy":
            files=[root/"licenses"/"taffy-MIT.txt"]
        elif p["license"]=="BSL-1.0":
            files=[root/"licenses"/"BSL-1.0.txt"]
        elif "Apache-2.0" in p["license"]:
            files=[root/"licenses"/"Apache-2.0.txt"]
        else:
            raise ValueError(f"No license text for {label}")
    for path in files:
        lines=path.read_text(encoding="utf-8-sig").strip().splitlines()
        text="\n".join(line.rstrip() for line in lines)
        if label not in notices[text]:
            notices[text].append(label)
for text, labels in notices.items():
    index.extend(["","="*78,"\n".join(labels),"",text])
(root/"licenses"/"THIRD-PARTY.txt").write_text("\n".join(index)+"\n", encoding="utf-8",newline="\n")
print(len(packages), "packages,", len(notices), "unique notices")
