"""Rebuild registered tooltip stat labels from an installed Valve Dota 2 client.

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


def localization_files(vpk, languages):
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
    wanted = {"abilities_" + name for name in languages.values()}
    while ext := cstring():
        while folder := cstring():
            while name := cstring():
                _, pre, chunk, offset, size, end = struct.unpack_from("<IHHIIH", tree, pos)
                if end != 65535:
                    raise ValueError("Malformed VPK entry")
                pos += 18 + pre
                if ext != "txt" or folder != "resource/localization" or name not in wanted:
                    continue
                file = vpk if chunk == 0x7FFF else vpk.with_name(f"pak01_{chunk:03}.vpk")
                with file.open("rb") as stream:
                    stream.seek(offset + (28 + length if chunk == 0x7FFF else 0))
                    raw = tree[pos-pre:pos] + stream.read(size)
                pairs = re.findall(r'^\s*"([^"]+)"\s*"([^"\r\n]+)"', raw.decode("utf-8-sig"), re.M)
                tables[name] = {k.lower(): v for k, v in pairs}
                if len(tables) == len(wanted):
                    return tables
    raise ValueError("Missing registered ability localization")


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


def extract(vpk, directory, destination, languages):
    tables = localization_files(vpk, languages)
    by_key = defaultdict(dict)
    for kind in ("items", "abilities"):
        entries = json.loads((directory / f"{kind}.json").read_bytes())
        for entity, data in entries.items():
            game_name = ("item_" if kind == "items" else "") + entity
            for attr in data.get("attrib", []):
                key = attr["key"].lower()
                lookup = f"dota_tooltip_ability_{game_name}_{key}"
                texts = tuple(label(tables["abilities_" + name], lookup) for name in languages.values())
                if all(texts):
                    by_key[key][game_name] = texts
    rows = []
    for key, matches in by_key.items():
        variants = set(matches.values())
        if len(matches) > 1 and len(variants) == 1:
            rows.append((key, variants.pop()))
        else:
            rows.extend((f"{entity}/{key}", texts) for entity, texts in matches.items())
    destination.mkdir(parents=True, exist_ok=True)
    for index, code in enumerate(languages):
        file = destination / f"{code}.tsv"
        existing = dict(line.split("\t", 1) for line in file.read_text(encoding="utf-8").splitlines())
        existing = {key: text for key, text in existing.items() if not key.startswith("stat.")}
        existing.update(("stat." + key, texts[index]) for key, texts in rows)
        file.write_text("".join(f"{key}\t{text}\n" for key, text in sorted(existing.items())), encoding="utf-8", newline="\n")
    print(f"{len(rows)} game labels -> {destination} ({', '.join(languages)})")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("vpk", type=Path)
    parser.add_argument("knowledge", type=Path)
    parser.add_argument("--output-dir", type=Path, default=Path(__file__).parents[1] / "rust/locales/assets")
    parser.add_argument("--languages", nargs="+", default=["en:english", "ru:russian", "ja:japanese"], help="Locale code and Valve resource language; additional locales use the same extraction path")
    args = parser.parse_args()
    extract(args.vpk, args.knowledge, args.output_dir, dict(value.split(":", 1) for value in args.languages))
