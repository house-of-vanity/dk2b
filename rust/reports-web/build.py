"""Build the browser files served by dk2b-reports, on Linux, macOS or Windows."""
import argparse
import gzip
import json
import os
from pathlib import Path
import hashlib
import subprocess


def build():
    root = Path(__file__).resolve().parents[2]
    parser = argparse.ArgumentParser()
    parser.add_argument("--wasm-bindgen", default=os.environ.get("WASM_BINDGEN", "wasm-bindgen"))
    parser.add_argument("--out", type=Path, default=root / "target/reports-web")
    parser.add_argument("--offline", action="store_true")
    parser.add_argument("--games", default=os.environ.get("BUDDY_REPORT_GAMES", "dota2,ravenswatch"))
    args = parser.parse_args()
    common = ["--locked"] + (["--offline"] if args.offline else [])
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--no-deps", "--format-version", "1", *common], cwd=root))
    target = Path(metadata["target_directory"])
    subprocess.run(["cargo", "build", "--release", "-p", "dk2b-reports-web",
                    "--target", "wasm32-unknown-unknown", "--no-default-features", "--features", args.games, *common], cwd=root, check=True)
    args.out.mkdir(parents=True, exist_ok=True)
    subprocess.run([args.wasm_bindgen, "--target", "web", "--no-typescript", "--out-name", "reports",
                    "--out-dir", str(args.out),
                    str(target / "wasm32-unknown-unknown/release/dk2b_reports_web.wasm")], check=True)
    revision = hashlib.sha256()
    for name in ("reports.js", "reports_bg.wasm"):
        revision.update((args.out / name).read_bytes())
    html = Path(__file__).with_name("index.html").read_text(encoding="utf-8")
    (args.out / "index.html").write_text(html.replace("__REPORT_BUILD__", revision.hexdigest()[:16]), encoding="utf-8")
    # ServeDir negotiates these files; browsers decompress before WASM initialization.
    for name in ("reports_bg.wasm", "reports.js", "index.html"):
        path = args.out / name
        path.with_name(name + ".gz").write_bytes(gzip.compress(path.read_bytes(), compresslevel=9, mtime=0))


if __name__ == "__main__":
    build()
