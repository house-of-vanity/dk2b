"""Refresh the draft and assigned spells after update_ability_readiness.py."""
import argparse
import json
from pathlib import Path
from urllib.request import urlopen

from update_ability_readiness import ROOT, load


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cache-dir", type=Path, required=True)
    cache = parser.parse_args().cache_dir
    cache.mkdir(parents=True, exist_ok=True)
    roster, spells = {}, {}
    source = cache / "hero_abilities.json"
    if not source.exists():
        with urlopen("https://raw.githubusercontent.com/odota/dotaconstants/master/build/hero_abilities.json",
                     timeout=25) as response:
            source.write_bytes(response.read())
    assignments = json.loads(source.read_bytes())
    for hero in load("herolist", cache):
        key = hero["name"].removeprefix("npc_dota_hero_")
        hero_id = hero["id"]
        details = load("herodata", cache, hero_id)[0]
        if details["name"] != hero["name"] or key in roster:
            raise ValueError(f"Inconsistent roster for {key}")
        attack = {1: "Melee", 2: "Ranged"}[details["attack_capability"]]
        roster[key] = f"{key} {attack} {hero_id}"
        # Valve's web pages can omit secondary buttons. Prefer the actual
        # assignments when available, even for heroes with sub-abilities.
        abilities = assignments.get(hero["name"], {}).get("abilities") or [
            a["name"] for a in details["abilities"]
        ]
        spells[key] = " ".join([key] + [a for a in abilities if a != "generic_hidden"])
    assets = ROOT / "rust/app/assets"
    old = {s.split()[0] for s in (assets / "hero_attack_types.txt").read_text().splitlines()
           if s and not s.startswith("#")}
    if old - roster.keys():
        raise ValueError(f"Missing heroes: {old - roster.keys()}")
    for name, header, rows in [
        ("hero_attack_types", "Valve datafeed/herodata: hero, attack capability, hero ID.", roster),
        ("hero_abilities", "OpenDota dotaconstants build/hero_abilities.json, assigned ability IDs by hero.", spells),
    ]:
        (assets / f"{name}.txt").write_text(
            f"# {header}\n" + "".join(rows[k] + "\n" for k in sorted(rows)),
            encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
