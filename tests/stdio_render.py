"""Offline check: python tests/stdio_render.py target/release/maimai-mcp /path/to/DejaVuSans.ttf.

Only the test needs Pillow and numpy. --report-only allows timing an older binary.
The golden is a decoded RGBA digest, independent of PNG compression. No game assets,
account, credentials or remote APIs are involved. Test data lives in a temporary folder.
"""
import argparse
import base64
import hashlib
import io
import json
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import tempfile
import time

import numpy as np
from PIL import Image

FONT_SHA = "57f73e11f51999432bf7ab22ce55b6f945d5eca1bf824404cfa9ec2e3718c84e"
CARD_SHA = "e9a574bdfe9585267f3b660552f073bf44c6d55649449c46c78c0aea51af8dd0"


def fixture(root, font):
    static = root / "static"
    data, pics, covers, fonts = [static / p for p in ("data", "mai/pic", "mai/cover", "font")]
    theme = pics / "prism_plus"
    for directory in (data, theme, covers, fonts):
        directory.mkdir(parents=True)
    notes = dict(total=21, tap=10, hold=5, slide=3, touch=1, brk=2)
    diffs = [dict(level_index=i, level=str(7+i), level_value=float(7+i), note_designer="Designer",
                  notes=notes, dx_score=63, stats=None) for i in range(5)]
    songs = [dict(song_id=i, song_name=f"Test Tune {i}", artist="Artist", genre="Game", bpm=180.,
                  version_str="testseason", type="DX", isnew=True, difficulties=diffs) for i in range(1, 2401)]
    aliases = [dict(song_id=i, song_name=f"Test Tune {i}", alias=[f"alias{i}", f"a{i}", f"other{i}"])
               for i in range(1, 2401)]
    for name, content in [("merge_music_data", songs), ("merge_music_alias", aliases), ("plate_data", {})]:
        (data / f"{name}.json").write_text(json.dumps(content), encoding="utf-8")
    for name in ["FOT-NewRodin Pro EB.otf", "ResourceHanRoundedCN-Bold.ttf", "Torus SemiBold.otf", "ShangguMonoSC-Regular.otf"]:
        shutil.copyfile(font, fonts / name)
    Image.new("RGBA", (1200, 1250), (20, 35, 60, 255)).save(theme / "chart_info.png")
    rng = np.random.Generator(np.random.PCG64(42))
    for dest, w, h in [(theme/"logo.png",82,39), (pics/"UI_CMN_TabTitle_NewSong.png",81,61),
                       (covers/"0.png",250,250), (pics/"testseason.png",183,59), (pics/"DX.png",64,40)]:
        Image.fromarray(rng.integers(0, 256, (h,w,4), dtype=np.uint8)).save(dest)


def check(root, args):
    fixture(root, args.font)
    proxy = "http://127.0.0.1:1"
    env = dict(os.environ, MAIMAI_UPDATE_HOUR="off", RUST_LOG="off", MAIMAI_BOT_NAME="Sakura",
               MAIMAI_DATA_DIR=str(root/"store"), MAIMAI_OUTPUT_DIR=str(root/"out"), MAIMAI_STATIC_DIR=str(root/"static"),
               HTTPS_PROXY=proxy, HTTP_PROXY=proxy, ALL_PROXY=proxy, NO_PROXY="")
    with subprocess.Popen([str(args.binary.resolve())], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          text=True, encoding="utf-8", env=env) as proc:
        seq = 0

        def send(method, params, notify=False):
            nonlocal seq
            req = dict(jsonrpc="2.0", method=method, params=params)
            if not notify:
                seq += 1
                req["id"] = seq
            proc.stdin.write(json.dumps(req) + "\n")
            proc.stdin.flush()
            if not notify:
                result = json.loads(proc.stdout.readline())
                assert result["id"] == seq and "result" in result, result
                return result["result"]

        try:
            send("initialize", dict(protocolVersion="2025-11-25", capabilities={}, clientInfo=dict(name="fixture", version="1")))
            send("notifications/initialized", {}, notify=True)
            names = {t["name"] for t in send("tools/list", {})["tools"]}
            assert {"mai_chart_info", "mai_alias_query", "mai_search_song"}.issubset(names)
            print(f"{len(names)} tools")
            for name, params, needle in [
                ("mai_search_song", dict(mode="bpm", keyword="180", output_format="text"), "2400"),
                ("mai_alias_query", dict(song="alias2400"), "2400"),
                ("mai_chart_info", dict(song="id2400", output_format="text"), "Test Tune 2400"),
                ("mai_chart_info", dict(song="alias2400", output_format="image"), "Test Tune 2400"),
            ]:
                image = params.get("output_format") == "image"
                n = min(args.samples, 15) if image else args.samples
                times = []
                for index in range(3 + n):
                    start = time.perf_counter_ns()
                    reply = send("tools/call", dict(name=name, arguments=params))
                    duration = (time.perf_counter_ns()-start)/1e6
                    assert not reply.get("isError") and any(needle in x.get("text","") for x in reply["content"]), name
                    if index >= 3:
                        times.append(duration)
                print(f"{name} {params}: n={n} p50={statistics.median(times):.3f} p95={sorted(times)[int(.95*(n-1))]:.3f} ms")
                if image:
                    png = base64.b64decode(next(x["data"] for x in reply["content"] if x["type"] == "image"))
                    with Image.open(io.BytesIO(png)) as card:
                        assert card.size == (1200, 1250)
                        digest = hashlib.sha256(card.convert("RGBA").tobytes()).hexdigest()
                    print("RGBA SHA256:", digest)
                    if not args.report_only:
                        assert hashlib.sha256(args.font.read_bytes()).hexdigest() == FONT_SHA, "Use the documented font or --report-only."
                        assert digest == CARD_SHA, "Card differs from the Pillow 12.2 reference."
        finally:
            proc.stdin.close()
            proc.terminate()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("font", type=Path)
    parser.add_argument("--samples", type=int, default=30)
    parser.add_argument("--report-only", action="store_true")
    args = parser.parse_args()
    if args.samples < 1:
        parser.error("--samples must be positive")
    with tempfile.TemporaryDirectory() as directory:
        check(Path(directory), args)
