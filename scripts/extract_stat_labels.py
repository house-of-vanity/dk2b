"""Rebuild the paired tooltip stat labels from an installed Valve Dota 2 client.

Usage: python scripts/extract_stat_labels.py PATH/TO/game/dota/pak01_dir.vpk KNOWLEDGE_DIR
The second directory contains the item's and ability's English OpenDota JSON catalogs.
Only short labels referenced by their attribute keys are exported. No descriptions,
notes, lore, names, icons, audio or numeric game values are exported.
"""
import argparse
from collections import defaultdict
from pathlib import Path
import json
import re
import struct


def localization_files(vpk):
    tree = vpk.read_bytes()
    signature, version, length = struct.unpack_from("<III", tree)
    if (signature, version) != (0x55AA1234, 2):
        raise ValueError("Expected a Valve VPK version 2 directory")
    pos = 28

    def cstring():
        nonlocal pos
        end = tree.index(0, pos)
        token = tree[pos:end].decode()
        pos = end + 1
        return token

    tables = {}
    while ext := cstring():
        while folder := cstring():
            while name := cstring():
                _, pre, chunk, offset, size, end = struct.unpack_from("<IHHIIH", tree, pos)
                if end != 65535:
                    raise ValueError("Malformed VPK entry")
                pos += 18 + pre
                if ext != "txt" or folder != "resource/localization" or name not in ("abilities_english", "abilities_russian"):
                    continue
                file = vpk if chunk == 0x7FFF else vpk.with_name(f"pak01_{chunk:03}.vpk")
                with file.open("rb") as stream:
                    stream.seek(offset + (28 + length if chunk == 0x7FFF else 0))
                    raw = tree[pos-pre:pos] + stream.read(size)
                pairs = re.findall(r'^\s*"([^"]+)"\s*"([^"\r\n]+)"', raw.decode("utf-8-sig"), re.M)
                tables[name] = {k.lower(): v for k, v in pairs}
                if len(tables) == 2:
                    return tables["abilities_english"], tables["abilities_russian"]
    raise ValueError("Missing English or Russian ability localization")


def label(table, key):
    text = table.get(key, "").strip(" +-%:")
    if text.startswith("$"):
        text = table.get("dota_ability_variable_" + text[1:], "")
    text = re.sub(r"<[^>]*>", "", text).strip(" +-%:")
    if not text or len(text) > 80 or any(c in text for c in "{}$\\\t"):
        return ""
    if text.isupper():
        text = text.lower()
    return text[:1].upper() + text[1:]


def extract(vpk, directory, destination):
    en, ru = localization_files(vpk)
    by_key = defaultdict(dict)
    for kind in ("items", "abilities"):
        entries = json.loads((directory / f"{kind}.json").read_bytes())
        for entity, data in entries.items():
            game_name = ("item_" if kind == "items" else "") + entity
            for attr in data.get("attrib", []):
                key = attr["key"].lower()
                lookup = f"dota_tooltip_ability_{game_name}_{key}"
                pair = label(en, lookup), label(ru, lookup)
                if all(pair) and re.search("[А-Яа-яЁё]", pair[1]):
                    by_key[key][game_name] = pair
    rows = []
    for key, matches in by_key.items():
        pairs = set(matches.values())
        if len(matches) > 1 and len(pairs) == 1:
            rows.append((key, *pairs.pop()))
        else:
            rows.extend((f"{entity}/{key}", *pair) for entity, pair in matches.items())
    destination.write_text("".join("\t".join(r) + "\n" for r in sorted(rows)), encoding="utf-8", newline="\n")
    print(f"{len(rows)} paired gameplay labels -> {destination}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("vpk", type=Path)
    parser.add_argument("knowledge", type=Path)
    parser.add_argument("--output", type=Path, default=Path(__file__).resolve().parents[1] / "rust/app/assets/stat_labels.tsv")
    args = parser.parse_args()
    extract(args.vpk, args.knowledge, args.output)
