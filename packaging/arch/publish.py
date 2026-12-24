#!/usr/bin/env python3
"""Publish exact released Arch split packages using the producer's OIDC trust.

No catalog signing key or static deploy token is used. OpenArtifact maintains
its hosted pacman indexes; this publisher verifies both stored bytes and index.
"""
import argparse
import hashlib
from io import BytesIO
import json
import os
from pathlib import Path
import re
import subprocess
import tarfile
import time
from urllib.error import HTTPError
from urllib.parse import quote
from urllib.request import Request, urlopen

SERVER = "https://repo.hexor.cy"
PACKAGE_NAMES = ("dk2b-buddy", "dk2b-dota2", "dk2b-ravenswatch")
TAG = re.compile(r"v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(-rc[1-9]\d*)?")
VERSION = re.compile(r"(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:rc([1-9]\d*))?-([1-9]\d*)")
CHECKSUM = re.compile(r"[0-9a-f]{64}")


def release_info(tag):
    if not TAG.fullmatch(tag):
        raise ValueError("Expected vMAJOR.MINOR.PATCH or vMAJOR.MINOR.PATCH-rcN")
    version = tag[1:].replace("-rc", "rc") + "-1"
    repository = "hexor-pacman-rc" if "-rc" in tag else "hexor-pacman"
    return version, repository


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def release_files(tag, dist):
    version, _ = release_info(tag)
    sums = {}
    for line in (dist / "SHA256SUMS").read_text(encoding="utf-8").splitlines():
        checksum, separator, name = line.partition("  ")
        if separator and CHECKSUM.fullmatch(checksum):
            name = name.removeprefix("./")
            if name in sums:
                raise ValueError(f"Duplicate checksum in released manifest: {name}")
            sums[name] = checksum
    files = {}
    for package in PACKAGE_NAMES:
        path = dist / f"{package}-{version}-x86_64.pkg.tar.zst"
        if not path.is_file():
            raise FileNotFoundError(f"Missing released package: {path.name}")
        checksum = digest(path)
        if sums.get(path.name) != checksum:
            raise ValueError(f"GitHub Release SHA256SUMS mismatch: {path.name}")
        files[package] = (path, checksum)
    return files


def oidc_token(policy):
    request_url = os.environ["ACTIONS_ID_TOKEN_REQUEST_URL"]
    separator = "&" if "?" in request_url else "?"
    request = Request(request_url + separator + "audience=" + quote(SERVER, safe=""),
                      headers={"Authorization": "Bearer " + os.environ["ACTIONS_ID_TOKEN_REQUEST_TOKEN"]})
    with urlopen(request, timeout=30) as response:
        jwt = json.load(response)["value"]
    print("::add-mask::" + jwt, flush=True)
    data = json.dumps({"policy": policy, "token": jwt}).encode()
    request = Request(SERVER + "/api/v1/auth/oidc/exchange", data=data,
                      headers={"Content-Type": "application/json"})
    try:
        with urlopen(request, timeout=30) as response:
            token = json.load(response)["access_token"]
    except HTTPError as error:
        if error.code in (401, 403):
            raise RuntimeError(f"OpenArtifact refused OIDC policy {policy}; sync the HomeLab publisher policy first") from error
        raise
    print("::add-mask::" + token, flush=True)
    if any(c in token for c in '\r\n"\\'):
        raise ValueError("Invalid deploy token")
    return token


def authorized(url, token):
    return Request(url, headers={"Authorization": "Bearer " + token})


def remote_digest(url, token):
    with urlopen(authorized(url, token), timeout=180) as response:
        return hashlib.file_digest(response, "sha256").hexdigest()


def upload(path, url, token, checksum):
    # Reuse canonical bytes on retries and never overwrite a release.
    try:
        actual = remote_digest(url, token)
    except HTTPError as error:
        error.close()
        if error.code != 404:
            raise
    else:
        if actual != checksum:
            raise ValueError(f"Immutable package conflict: {path.name}")
        return
    result = subprocess.run([
        "curl", "--config", "-", "--http1.1", "--silent", "--show-error",
        "--retry", "4", "--retry-all-errors", "--connect-timeout", "30",
        "--max-time", "600", "--output", os.devnull, "--write-out", "%{http_code}",
        "--upload-file", str(path), url,
    ], input=f'header = "Authorization: Bearer {token}"\n', text=True, capture_output=True)
    if result.returncode or not (result.stdout.startswith("2") or result.stdout == "409"):
        raise RuntimeError(f"Pacman upload failed for {path.name} (curl {result.returncode}, HTTP {result.stdout})")
    if remote_digest(url, token) != checksum:
        raise ValueError(f"Published package SHA256 mismatch: {path.name}")


def database_entries(data):
    entries = {}
    with tarfile.open(fileobj=BytesIO(data), mode="r:gz") as archive:
        for member in archive:
            if not member.name.endswith("/desc") or not member.isfile():
                continue
            if member.size > 1024 * 1024:
                raise ValueError("Oversized pacman database entry")
            lines = archive.extractfile(member).read().decode("utf-8").splitlines()
            fields = {}
            for index, line in enumerate(lines[:-1]):
                if line.startswith("%") and line.endswith("%"):
                    fields[line.strip("%")] = lines[index + 1]
            name = fields.get("NAME")
            if name in PACKAGE_NAMES:
                if name in entries:
                    raise ValueError(f"Duplicate managed package in index: {name}")
                entries[name] = fields
    return entries


def version_key(version):
    match = VERSION.fullmatch(version)
    if not match:
        raise ValueError(f"Unsupported indexed package version: {version}")
    major, minor, patch, rc, pkgrel = match.groups()
    return int(major), int(minor), int(patch), rc is None, int(rc or 0), int(pkgrel)


def verify_entries(entries, files, version, prefix, token):
    for name in PACKAGE_NAMES:
        entry = entries.get(name)
        if not entry or version_key(entry.get("VERSION", "")) < version_key(version):
            return False
    for name in PACKAGE_NAMES:
        entry = entries[name]
        indexed_version = entry["VERSION"]
        filename = f"{name}-{indexed_version}-x86_64.pkg.tar.zst"
        checksum = entry.get("SHA256SUM", "")
        if (entry.get("ARCH") != "x86_64" or entry.get("FILENAME") != filename
                or not CHECKSUM.fullmatch(checksum)):
            raise ValueError(f"Invalid managed package in index: {name}")
        if indexed_version == version:
            path, expected = files[name]
            if filename != path.name or checksum != expected:
                raise ValueError(f"Index disagrees with released bytes: {name}")
        # A concurrent newer release may already be visible. In either case
        # verify the package that clients will actually download from the index.
        if remote_digest(prefix + quote(filename, safe=""), token) != checksum:
            raise ValueError(f"Indexed package checksum mismatch: {name}")
    return True


def verify_index(repository, version, files, token, timeout=120):
    prefix = f"{SERVER}/repos/{repository}/os/x86_64/"
    deadline = time.monotonic() + timeout
    while True:
        try:
            with urlopen(authorized(prefix + repository + ".db", token), timeout=30) as response:
                data = response.read(64 * 1024 * 1024 + 1)
            if len(data) > 64 * 1024 * 1024:
                raise ValueError("Oversized pacman index")
            if verify_entries(database_entries(data), files, version, prefix, token):
                return
        except HTTPError as error:
            error.close()
            if error.code != 404:
                raise
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise TimeoutError("OpenArtifact did not expose all three Arch packages in the pacman index")
        time.sleep(min(5, remaining))


def publish(tag, dist):
    version, repository = release_info(tag)
    files = release_files(tag, dist)
    token = oidc_token(os.environ.get("ARCH_OIDC_POLICY", "github-dk2b-arch-publish"))
    prefix = f"{SERVER}/repos/{repository}/os/x86_64/"
    for name, (path, checksum) in files.items():
        upload(path, prefix + quote(path.name, safe=""), token, checksum)
        print(f"Published and verified {name}: {repository}/{path.name}")
    verify_index(repository, version, files, token)
    print(f"Verified all three packages in {repository} package index")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tag", required=True)
    parser.add_argument("--dist-dir", required=True, type=Path)
    args = parser.parse_args()
    publish(args.tag, args.dist_dir)
