"""Exercise two independent dk2b endpoints using only the ID a player would copy."""
import argparse
import binascii
from contextlib import closing
from pathlib import Path
import struct
import tempfile
import time
import urllib.request
import zlib

from smoke import Agent, STEAM_ID, TOKEN, WebSocket, require


def command(agent, action, value=None):
    body = {"action": action}
    if value is not None:
        body["value"] = value
    with closing(WebSocket(agent.port)) as ws:
        result = ws.command("party", body)
    require(not result.get("error"), f"{action}: {result.get('error')}")


def until(agent, predicate, description, timeout=90):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        status, result = agent.http("/health")
        require(status == 200, f"Health endpoint returned {status}")
        party = result["party"]
        if predicate(party):
            return party
        time.sleep(.2)
    raise AssertionError(f"Timed out waiting for {description}. Last state: {party}")


def peer(party, collection, endpoint):
    return next((p for p in party[collection] if p["endpoint_id"] == endpoint), {})


def steam_avatar(agent, color):
    def chunk(kind, data):
        return (struct.pack(">I", len(data)) + kind + data +
                struct.pack(">I", binascii.crc32(kind + data) & 0xffffffff))
    path = Path(agent.env["DOKA_STEAM_DIR"]) / "config/avatarcache" / (STEAM_ID + ".png")
    path.parent.mkdir(exist_ok=True)
    size = 96
    pixels = (b"\x00" + bytes(color) * size) * size
    path.write_bytes(b"\x89PNG\r\n\x1a\n" +
                     chunk(b"IHDR", struct.pack(">IIBBBBB", size, size, 8, 2, 0, 0, 0)) +
                     chunk(b"IDAT", zlib.compress(pixels)) + chunk(b"IEND", b""))


def avatar_bytes(agent, digest):
    req = urllib.request.Request(f"http://127.0.0.1:{agent.port}/assets/avatars/{digest}",
                                 headers={"Authorization": f"Bearer {TOKEN}"})
    with urllib.request.urlopen(req, timeout=3) as response:
        data = response.read()
    require(data.startswith(b"\x89PNG") and struct.unpack(">II", data[16:24]) == (48, 48),
            "Avatar endpoint did not return a normalized portrait")
    return data


def check_probe(sender, endpoint):
    before = until(sender, lambda s: peer(s, "members", endpoint).get("online"), "peer online")
    previous = peer(before, "members", endpoint).get("probe") or {}
    command(sender, "ping", endpoint)

    def completed(state):
        probe = peer(state, "members", endpoint).get("probe") or {}
        return probe.get("requested_at") != previous.get("requested_at") and probe.get("completed_at")

    result = until(sender, completed, "an authenticated version reply")
    probe = peer(result, "members", endpoint)["probe"]
    require(not probe["error"] and probe["version"] and probe["rtt_ms"] is not None, str(probe))
    return probe


def run(binary):
    with tempfile.TemporaryDirectory(prefix="dk2b-pair-") as temp:
        agents = []
        try:
            for name in ("left", "right"):
                root = Path(temp) / name
                root.mkdir()
                a = Agent(binary, root)
                steam_avatar(a, (220, 20, 65) if name == "left" else (0, 156, 190))
                agents.append(a)
                a.start()
            a, b = agents
            a_id, b_id = [until(x, lambda s: s["endpoint_id"] and s["nickname"],
                                "endpoint identity")["endpoint_id"] for x in agents]
            require(a_id != b_id, "Separate installations share an identity")
            command(a, "set_nickname", "North")
            command(b, "set_nickname", "Юг")
            command(a, "invite", b_id)
            until(b, lambda s: peer(s, "incoming", a_id).get("nickname") == "North", "invitation")
            command(b, "decline", a_id)
            until(a, lambda s: not s["outgoing"] and not s["members"], "decline at inviter")
            command(a, "invite", b_id)
            until(b, lambda s: peer(s, "incoming", a_id), "second invitation")
            command(b, "accept", a_id)
            a_party = until(a, lambda s: peer(s, "members", b_id).get("online"), "mutual membership")
            party_id = a_party["party_id"]
            require(party_id and peer(a_party, "contacts", b_id), "Inviter's contact missing")
            until(b, lambda s: s["party_id"] == party_id and peer(s, "contacts", a_id), "saved inviter")
            print("Paired using a single shared Endpoint ID", flush=True)
            b_hash = until(b, lambda s: s["avatar_hash"], "Steam profile avatar")["avatar_hash"]
            until(a, lambda s: peer(s, "contacts", b_id).get("avatar_hash") == b_hash, "peer avatar on disk")
            original = avatar_bytes(a, b_hash)
            require(original == avatar_bytes(b, b_hash), "Peer received a different avatar")
            steam_avatar(b, (140, 50, 150))
            new_hash = until(b, lambda s: s["avatar_hash"] and s["avatar_hash"] != b_hash,
                             "changed Steam avatar")["avatar_hash"]
            until(a, lambda s: peer(s, "members", b_id).get("avatar_hash") == new_hash, "new peer avatar")
            updated = avatar_bytes(a, new_hash)
            require(updated != original, "Old avatar survived profile refresh")
            print("Verified original and changed Steam portraits on the other agent", flush=True)
            first = check_probe(a, b_id)
            check_probe(b, a_id)
            command(b, "set_nickname", "Юг 2")
            until(a, lambda s: peer(s, "members", b_id).get("nickname") == "Юг 2", "live rename")
            b.stop(hard=True)
            until(a, lambda s: bool(peer(s, "members", b_id)) and not peer(s, "members", b_id)["online"],
                  "offline member retained")
            require(avatar_bytes(a, new_hash) == updated and
                    peer(a.http("/health")[1]["party"], "contacts", b_id).get("avatar_hash") == new_hash,
                    "Offline saved portrait unavailable")
            b.start()
            until(b, lambda s: s["endpoint_id"] == b_id and s["nickname"] == "Юг 2", "identity after restart")
            until(a, lambda s: s["party_id"] == party_id and peer(s, "members", b_id).get("online"),
                  "reconnect to previous party")
            check_probe(a, b_id)
            print("Restored membership and verified a fresh version reply after restart", flush=True)
            command(b, "leave")
            until(a, lambda s: not s["members"] and peer(s, "contacts", b_id), "departure with contact kept")
            until(b, lambda s: not s["party_id"], "local departure")
            command(a, "invite", b_id)
            until(b, lambda s: peer(s, "incoming", a_id), "invitation from saved contact")
            command(b, "accept", a_id)
            check_probe(b, a_id)
            a.stop(hard=True)
            command(b, "leave")
            until(b, lambda s: not s["party_id"], "leave while the inviter is unreachable")
            a.start()
            until(a, lambda s: not s["members"] and peer(s, "contacts", b_id),
                  "offline leave delivered after reconnect")
            command(b, "rotate_identity")
            changed = until(b, lambda s: s["endpoint_id"] and s["endpoint_id"] != b_id and not s["party_id"],
                            "identity rotation")
            b.stop()
            b.start()
            until(b, lambda s: s["endpoint_id"] == changed["endpoint_id"], "new persistent identity")
            require(a.counts() == b.counts() == (0, 0, 0), "Peer traffic entered match storage")
            print(f"PASS: ID-only invite, decline/accept, saved contacts, UTF-8 rename, "
                  f"Steam avatar sync/change/offline cache, two-way ping (dk2b {first['version']}), "
                  f"restart/reconnect, leave, rejoin, rotation")
        finally:
            for a in agents:
                a.stop(hard=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", type=Path, required=True)
    run(parser.parse_args().binary.resolve())
