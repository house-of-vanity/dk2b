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


def set_manifest(path, name, value):
    manifest = Path(path)
    text = manifest.read_text(encoding="utf-8")
    old = tomllib.loads(text)["package"]["version"]
    text, count = re.subn(r'(?m)^version = "' + re.escape(old) + r'"$',
                          f'version = "{value}"', text, count=1)
    if count != 1:
        raise ValueError(f"Cannot locate {name} package version")
    manifest.write_text(text, encoding="utf-8", newline="\n")


def set_lock(path, names, value):
    lock = Path(path)
    locked = lock.read_text(encoding="utf-8")
    for name in names:
        locked, count = re.subn(
            r'(\[\[package\]\]\nname = "' + re.escape(name) + r'"\nversion = ")[^"]+("\n)',
            lambda m: m[1] + value + m[2], locked, count=1)
        if count != 1:
            raise ValueError(f"Cannot locate {name} version in {path}")
    lock.write_text(locked, encoding="utf-8", newline="\n")


def prepare(tag):
    value = version(tag)
    set_manifest("rust/app/Cargo.toml", "dk2b", value)
    set_manifest("buddy/Cargo.toml", "buddy", value)
    set_manifest("rust/reports-server/Cargo.toml", "dk2b-reports", value)
    set_manifest("rust/reports-web/Cargo.toml", "dk2b-reports-web", value)
    set_lock("Cargo.lock", ["dk2b", "dk2b-reports", "dk2b-reports-web"], value)
    # The Windows installer ships the combined host, which has its own lockfile.
    set_lock("buddy/Cargo.lock", ["buddy", "dk2b"], value)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(__doc__)
    parser.add_argument("command", choices=["validate", "prepare"])
    parser.add_argument("tag")
    args = parser.parse_args()
    if args.command == "validate":
        print(version(args.tag))
    elif args.command == "prepare":
        prepare(args.tag)
