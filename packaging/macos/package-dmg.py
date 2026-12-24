#!/usr/bin/env python3
"""Package Buddy.app into a drag-to-Applications macOS DMG and publish to OpenArtifact."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import tempfile
from urllib.error import HTTPError
from urllib.parse import quote, urlsplit
from urllib.request import Request, urlopen

ROOT = Path(__file__).resolve().parents[2]
APP_NAME = "Buddy"
EXECUTABLE = "buddy"
BUNDLE_ID = "cy.hexor.dk2b"


def digest(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def bundle_versions(version: str) -> tuple[str, str]:
    release = version.split("-", 1)[0].split("+", 1)[0]
    candidate = re.fullmatch(r"[0-9.]+-rc([1-9][0-9]*)(?:\+.*)?", version)
    build = f"{release}fc{candidate[1]}" if candidate else release
    return release, build


def build_icns(source_png: Path, destination: Path) -> None:
    with tempfile.TemporaryDirectory() as temp:
        iconset = Path(temp) / "AppIcon.iconset"
        iconset.mkdir()
        for size in (16, 32, 128, 256, 512):
            subprocess.run(
                ["sips", "-z", str(size), str(size), str(source_png),
                 "--out", str(iconset / f"icon_{size}x{size}.png")],
                check=True, stdout=subprocess.DEVNULL,
            )
            retina = size * 2
            subprocess.run(
                ["sips", "-z", str(retina), str(retina), str(source_png),
                 "--out", str(iconset / f"icon_{size}x{size}@2x.png")],
                check=True, stdout=subprocess.DEVNULL,
            )
        subprocess.run(
            ["iconutil", "-c", "icns", str(iconset), "-o", str(destination)],
            check=True,
        )


def copy_licenses(resources: Path, raven_dir: Path | None) -> None:
    licenses = resources / "licenses"
    licenses.mkdir(parents=True, exist_ok=True)
    shutil.copy2(ROOT / "README.md", resources / "README.md")
    shutil.copy2(ROOT / "rust/app/assets/phosphor/LICENSE", licenses / "phosphor-LICENSE")
    shutil.copy2(ROOT / "rust/app/assets/noto-sans-jp/OFL.txt", licenses / "NotoSansJP-OFL.txt")
    if raven_dir and raven_dir.is_dir():
        germania = raven_dir / "data/germania-one/OFL.txt"
        if germania.is_file():
            shutil.copy2(germania, licenses / "GermaniaOne-OFL.txt")
        extra = raven_dir / "packaging/licenses"
        if extra.is_dir():
            for item in sorted(extra.iterdir()):
                if item.is_file():
                    shutil.copy2(item, licenses / item.name)


def package(binary: Path, version: str, output_dir: Path, raven_dir: Path | None) -> Path:
    binary = binary.resolve()
    if not binary.is_file():
        raise FileNotFoundError(f"Missing macOS binary: {binary}")
    output_dir = output_dir.resolve()
    output_dir.mkdir(parents=True, exist_ok=True)
    release, build = bundle_versions(version)

    with tempfile.TemporaryDirectory() as temp:
        stage = Path(temp)
        app = stage / f"{APP_NAME}.app"
        contents = app / "Contents"
        macos = contents / "MacOS"
        resources = contents / "Resources"
        macos.mkdir(parents=True)
        resources.mkdir(parents=True)

        target_bin = macos / EXECUTABLE
        shutil.copy2(binary, target_bin)
        target_bin.chmod(0o755)

        build_icns(ROOT / "packaging/assets/dk2b-512.png", resources / "AppIcon.icns")
        copy_licenses(resources, raven_dir)

        with (contents / "Info.plist").open("wb") as stream:
            plistlib.dump({
                "CFBundleExecutable": EXECUTABLE,
                "CFBundleIconFile": "AppIcon.icns",
                "CFBundleIdentifier": BUNDLE_ID,
                "CFBundleInfoDictionaryVersion": "6.0",
                "CFBundleName": APP_NAME,
                "CFBundleDisplayName": APP_NAME,
                "CFBundlePackageType": "APPL",
                "CFBundleShortVersionString": release,
                "CFBundleVersion": build,
                "NSHighResolutionCapable": True,
                "NSLocalNetworkUsageDescription": "Find nearby devices and sync Buddy recordings.",
                "NSBluetoothAlwaysUsageDescription": "Buddy uses connected game controllers for navigation.",
            }, stream)

        subprocess.run(["codesign", "--force", "--sign", "-", str(app)], check=True)
        subprocess.run(["codesign", "--verify", "--deep", "--strict", str(app)], check=True)

        image = stage / "image"
        image.mkdir()
        shutil.move(str(app), image / app.name)
        (image / "Applications").symlink_to("/Applications")

        dmg = output_dir / f"buddy-{version}-macos-arm64.dmg"
        if dmg.exists():
            dmg.unlink()
        subprocess.run(
            ["hdiutil", "create", "-volname", APP_NAME, "-srcfolder", str(image),
             "-format", "UDZO", str(dmg)],
            check=True,
        )
        subprocess.run(["hdiutil", "verify", str(dmg)], check=True)

    checksum = digest(dmg)
    (output_dir / f"{dmg.name}.sha256").write_text(f"{checksum}  {dmg.name}\n", encoding="utf-8")
    print(f"Built {dmg} ({dmg.stat().st_size} bytes, SHA256 {checksum})")
    return dmg


def oidc_token(server: str, policy: str) -> str:
    request_url = os.environ["ACTIONS_ID_TOKEN_REQUEST_URL"]
    separator = "&" if "?" in request_url else "?"
    request = Request(
        request_url + separator + "audience=" + quote(server, safe=""),
        headers={"Authorization": "Bearer " + os.environ["ACTIONS_ID_TOKEN_REQUEST_TOKEN"]},
    )
    with urlopen(request, timeout=30) as response:
        jwt = json.load(response)["value"]
    print("::add-mask::" + jwt, flush=True)
    payload = json.dumps({"policy": policy, "token": jwt}).encode()
    request = Request(
        server + "/api/v1/auth/oidc/exchange",
        data=payload,
        headers={"Content-Type": "application/json"},
    )
    with urlopen(request, timeout=30) as response:
        token = json.load(response)["access_token"]
    print("::add-mask::" + token, flush=True)
    return token


def upload(path: Path, url: str, token: str) -> None:
    if any(c in token for c in '\r\n"\\'):
        raise ValueError("Invalid deploy token")
    request = Request(url, headers={"Authorization": "Bearer " + token})
    try:
        with urlopen(request, timeout=180) as response:
            existing = hashlib.file_digest(response, "sha256").hexdigest()
    except HTTPError as error:
        error.close()
        if error.code != 404:
            raise
    else:
        if existing != digest(path):
            raise ValueError(f"Release already exists with different bytes: {path.name}; publish a new version")
        return
    result = subprocess.run([
        "curl", "--config", "-", "--http1.1", "--silent", "--show-error",
        "--fail-with-body", "--retry", "4", "--retry-all-errors",
        "--retry-delay", "3", "--connect-timeout", "30", "--max-time", "600",
        "--header", "Expect: 100-continue", "--header", "Content-Type: application/octet-stream",
        "--upload-file", str(path), url,
    ], input=f'header = "Authorization: Bearer {token}"\n', text=True, capture_output=True)
    if result.returncode:
        detail = (result.stderr + "\n" + result.stdout).replace(token, "[masked]")
        raise RuntimeError(f"Upload failed for {path.name}: {detail[:2000]}")
    if json.loads(result.stdout).get("sha256") != digest(path):
        raise ValueError("OpenArtifact upload checksum mismatch")


def publish(tag: str, dist_dir: Path) -> None:
    base = os.environ["BINARIES_REPOSITORY_URL"].rstrip("/")
    parts = urlsplit(base)
    if parts.scheme != "https" or not parts.netloc or parts.query or parts.fragment or parts.username:
        raise ValueError("Expected an HTTPS OpenArtifact raw repository URL")
    policy = os.environ["BINARIES_OIDC_POLICY"]
    token = oidc_token(f"{parts.scheme}://{parts.netloc}", policy)
    files = sorted(
        (p for p in dist_dir.iterdir() if p.is_file() and (p.name.endswith(".dmg") or p.name.endswith(".dmg.sha256"))),
        key=lambda p: (p.name.endswith(".sha256"), p.name),
    )
    if not files:
        raise FileNotFoundError(f"No DMG files found in {dist_dir}")
    for path in files:
        url = f"{base}/dk2b/{quote(tag)}/macos-arm64/{quote(path.name)}"
        upload(path, url, token)
        print(f"Published {path.name} -> {url}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    pkg = sub.add_parser("package")
    pkg.add_argument("--binary", type=Path, required=True)
    pkg.add_argument("--version", required=True)
    pkg.add_argument("--output-dir", type=Path, required=True)
    pkg.add_argument("--raven-dir", type=Path, default=None)
    pub = sub.add_parser("publish")
    pub.add_argument("--tag", required=True)
    pub.add_argument("--dist-dir", type=Path, required=True)
    args = parser.parse_args()
    if args.command == "package":
        package(args.binary, args.version, args.output_dir, args.raven_dir)
    else:
        publish(args.tag, args.dist_dir)
