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
parser.add_argument("--skip-idle", action="store_true", help="Skip the baseline with no active scene")
parser.add_argument("--video-only", action="store_true", help="Measure the video without idle and shader runs")
parser.add_argument("--freeze-test", action="store_true", help="Pause at 5 seconds and resume at 10 seconds")
parser.add_argument("--desktop", action="store_true", help="Temporarily apply the benchmark scene to the real desktop")
args = parser.parse_args()
if args.freeze_test and (args.desktop or args.package or args.seconds < 10):
    parser.error("--freeze-test needs an offscreen movie and at least 10 measurement seconds")
fps = [15, 24, 30, 45, 60, 90, 120, 144].index(args.fps)
if args.package and (args.desktop or not args.package.is_file()):
    parser.error("--package needs a local scene in offscreen mode")
assert args.exe.is_file() and args.movie.is_file() and 5 <= args.seconds <= 75


def scene(layer):
    return {"name": "Measure", "duration": 12, "aspect": 16/9, "layers": [layer]}


spectrum = scene({"source": "Shader", "style": 0})
spectrum["layers"].append({"source": "Particles", "style": 0, "amount": 350,
                         "alpha": 76, "speed": 0.11, "size": 2})
video = scene({"source": {"File": str(args.movie.resolve())}})


def measure(name, active, package=None):
    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp) / "EverEngine"
        folder.mkdir()
        state = {"scenes": [spectrum]*5, "active": active,
                 "prefs": {"fps": fps, "fullscreen": "Continue", "battery": "Continue"}}
        (folder / "library.json").write_text(json.dumps(state), encoding="utf-8")
        env = dict(os.environ, LOCALAPPDATA=tmp)
        flags = ["--tray", "--stats"] if args.desktop else ["--benchmark"]
        if args.freeze_test:
            flags.extend([str(args.movie.resolve()), "--freeze-test"])
        if package:
            flags.append(str(package.resolve()))
        started = time.monotonic()
        p = subprocess.Popen([str(args.exe.resolve()), *flags], env=env)
        try:
            time.sleep(4)
            assert p.poll() is None, "Close other EverEngine instances before measuring"
            proc = psutil.Process(p.pid)
            proc.cpu_percent()
            samples = []
            for _ in range(args.seconds):
                time.sleep(1)
                mem = proc.memory_full_info()
                samples.append((proc.cpu_percent()/psutil.cpu_count(),
                                mem.rss/2**20, mem.private/2**20, mem.uss/2**20))
                if args.freeze_test:
                    print(f"{time.monotonic() - started:.1f} s, RSS {mem.rss/2**20:.2f} MiB, USS {mem.uss/2**20:.2f} MiB", flush=True)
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
            if args.freeze_test:
                paused = [int(row["movie_frames"]) for row in frames if row["state"] == "1"]
                assert len(paused) >= 3 and len(set(paused)) == 1, "Decoder did not pause"
                assert int(frames[-1]["movie_frames"]) > paused[-1], "Decoder did not resume"
                print("Pause and resume verified", paused, frames[-1]["movie_frames"])
            print(name, "CPU %, working set MiB, private commit MiB, USS MiB, rendered frames/s, video frames/s",
                  *(round(statistics.mean(values), 3) for values in zip(*samples)),
                  *(round(v, 2) for v in rates), flush=True)
            print(f"Sampled RSS {min(v[1] for v in samples):.2f} to {max(v[1] for v in samples):.2f} MiB,"
                  f" peak since launch {mem.peak_wset/2**20:.2f} MiB", flush=True)
        finally:
            if p.poll() is None:
                p.terminate()
            p.wait(timeout=10)


for mode, content in [("Idle", None), ("Spectrum", spectrum), ("Video", video)]:
    if mode == "Idle" and args.skip_idle:
        continue
    if mode == "Video" or not (args.video_only or args.freeze_test):
        measure(mode, content)
if args.package:
    measure("PKG", None, args.package)
