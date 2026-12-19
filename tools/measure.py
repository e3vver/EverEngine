import argparse
import csv
import json
import os
from pathlib import Path
import statistics
import subprocess
import tempfile
import time

import psutil

parser = argparse.ArgumentParser()
parser.add_argument("exe", type=Path)
parser.add_argument("movie", type=Path)
parser.add_argument("--package", type=Path, help="Also render a local PKG in the offscreen benchmark")
parser.add_argument("--seconds", type=int, default=20)
parser.add_argument("--fps", type=int, default=30)
parser.add_argument("--desktop", action="store_true", help="Temporarily apply the benchmark scene to the real desktop")
args = parser.parse_args()
fps = [15, 24, 30, 45, 60, 90, 120, 144].index(args.fps)
if args.package and (args.desktop or not args.package.is_file()):
    parser.error("--package needs a local scene in offscreen mode")
assert args.exe.is_file() and args.movie.is_file() and 5 <= args.seconds <= 75


def scene(layer):
    return {"name": "Measure", "duration": 12, "aspect": 16/9, "layers": [layer]}


aurora = scene({"source": "Shader", "style": 0})
aurora["layers"].append({"source": "Particles", "style": 0, "amount": 350,
                         "alpha": 76, "speed": 0.11, "size": 2})
video = scene({"source": {"File": str(args.movie.resolve())}})


def measure(name, active, package=None):
    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp) / "EverEngine"
        folder.mkdir()
        state = {"scenes": [aurora]*5, "active": active,
                 "prefs": {"fps": fps, "fullscreen": "Continue", "battery": "Continue"}}
        (folder / "library.json").write_text(json.dumps(state), encoding="utf-8")
        env = dict(os.environ, LOCALAPPDATA=tmp)
        flags = ["--tray", "--stats"] if args.desktop else ["--benchmark"]
        if package:
            flags.append(str(package.resolve()))
        p = subprocess.Popen([str(args.exe.resolve()), *flags], env=env)
        try:
            time.sleep(4)
            assert p.poll() is None, "Close other EverEngine instances before measuring"
            proc = psutil.Process(p.pid)
            proc.cpu_percent()
            samples = []
            for _ in range(args.seconds):
                time.sleep(1)
                mem = proc.memory_info()
                samples.append((proc.cpu_percent()/psutil.cpu_count(),
                                mem.rss/2**20, mem.private/2**20))
            stats = (folder / "frames.csv").read_text().splitlines()
            frames = list(csv.DictReader(stats))
            rates = []
            if active or package:
                rows = [r for r in frames if float(r["seconds"]) >= 4]
                assert len(rows) >= 2, "No frames recorded"
                start, end = rows[0], rows[-1]
                for field in ("presented", "movie_frames"):
                    rates.append((int(end[field])-int(start[field])) /
                                 (float(end["seconds"])-float(start["seconds"])))
                assert rates[0] > 0, "No new frames"
            print(name, "CPU %, working set MiB, private commit MiB, rendered frames/s, video frames/s",
                  *(round(statistics.mean(values), 3) for values in zip(*samples)),
                  *(round(v, 2) for v in rates), flush=True)
        finally:
            if p.poll() is None:
                p.terminate()
            p.wait(timeout=10)


for mode, content in [("Idle", None), ("Aurora", aurora), ("Video", video)]:
    measure(mode, content)
if args.package:
    measure("PKG", None, args.package)
