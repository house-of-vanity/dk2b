#!/usr/bin/env python3
"""Release metadata shared by the GitHub Actions jobs (stdlib only)."""
import argparse
from pathlib import Path
import re
import tomllib


def version(tag):
    if not re.fullmatch(r"v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(-rc[1-9]\d*)?", tag):
        raise ValueError("Expected vMAJOR.MINOR.PATCH or vMAJOR.MINOR.PATCH-rcN")
    return tag[1:]


def prepare(tag):
    value = version(tag)
    manifest = Path("rust/app/Cargo.toml")
    text = manifest.read_text(encoding="utf-8")
    old = tomllib.loads(text)["package"]["version"]
    text, count = re.subn(r'(?m)^version = "' + re.escape(old) + r'"$',
                         f'version = "{value}"', text, count=1)
    if count != 1:
        raise ValueError("Cannot locate dk2b package version")
    lock = Path("Cargo.lock")
    locked, count = re.subn(r'(\[\[package\]\]\nname = "dk2b"\nversion = ")[^"]+("\n)',
                            lambda m: m[1] + value + m[2],
                            lock.read_text(encoding="utf-8"), count=1)
    if count != 1:
        raise ValueError("Cannot locate dk2b lockfile version")
    manifest.write_text(text, encoding="utf-8", newline="\n")
    lock.write_text(locked, encoding="utf-8", newline="\n")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(__doc__)
    parser.add_argument("command", choices=["validate", "prepare"])
    parser.add_argument("tag")
    args = parser.parse_args()
    if args.command == "validate":
        print(version(args.tag))
    elif args.command == "prepare":
        prepare(args.tag)
