"""Run with python -m unittest discover -s scripts -p test_release.py."""
import os
from pathlib import Path
import tempfile
import tomllib
import unittest

import release


class ReleaseTests(unittest.TestCase):
    def test_supported_tags(self):
        for tag in ("v0.1.0", "v0.1.0-rc1", "v12.30.40-rc15"):
            self.assertEqual(release.version(tag), tag[1:])

    def test_rejects_ambiguous_and_unsafe_tags(self):
        for tag in ("0.1.0", "v01.2.3", "v1.2", "v1.2.3-rc0", "v1.2.3-beta1",
                    "v1.2.3;echo hacked", "v1.2.3\n", "v1.2.3+build"):
            with self.subTest(tag=tag), self.assertRaises(ValueError):
                release.version(tag)

    def test_tag_version_updates_only_application(self):
        root = Path(__file__).resolve().parents[1]
        for tag in ("v2.3.4", "v2.3.4-rc2"):
            with self.subTest(tag=tag), tempfile.TemporaryDirectory() as directory:
                destination = Path(directory)
                (destination / "rust/app").mkdir(parents=True)
                (destination / "buddy").mkdir()
                for name in ("Cargo.lock", "rust/app/Cargo.toml",
                             "buddy/Cargo.toml", "buddy/Cargo.lock"):
                    (destination / name).write_bytes((root / name).read_bytes())
                before = tomllib.loads((destination / "Cargo.lock").read_text())
                before_buddy = tomllib.loads((destination / "buddy/Cargo.lock").read_text())
                previous = Path.cwd()
                try:
                    os.chdir(destination)
                    release.prepare(tag)
                    release.prepare(tag)  # Idempotent after a retry.
                finally:
                    os.chdir(previous)
                after = tomllib.loads((destination / "Cargo.lock").read_text())
                for package in before["package"]:
                    if package["name"] == "dk2b":
                        package["version"] = tag[1:]
                self.assertEqual(before, after)
                for package in before_buddy["package"]:
                    if package["name"] in ("dk2b", "buddy"):
                        package["version"] = tag[1:]
                self.assertEqual(before_buddy, tomllib.loads((destination / "buddy/Cargo.lock").read_text()))
                for manifest in ("rust/app/Cargo.toml", "buddy/Cargo.toml"):
                    self.assertEqual(tomllib.loads((destination / manifest).read_text())["package"]["version"], tag[1:])


if __name__ == "__main__":
    unittest.main()
