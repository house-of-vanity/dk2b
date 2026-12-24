"""Offline regression tests for direct split-pacman publication."""
import importlib.util
from io import BytesIO
from pathlib import Path
import tarfile
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("arch_publish", ROOT / "packaging/arch/publish.py")
publish = importlib.util.module_from_spec(spec)
spec.loader.exec_module(publish)


class ArchPublishTests(unittest.TestCase):
    def test_exact_package_paths_and_route(self):
        self.assertEqual(publish.release_info("v0.1.1"), ("0.1.1-1", "hexor-pacman"))
        self.assertEqual(publish.release_info("v0.1.1-rc1"), ("0.1.1rc1-1", "hexor-pacman-rc"))
        self.assertLess(publish.version_key("0.1.1rc2-1"), publish.version_key("0.1.1-1"))
        with self.assertRaises(ValueError):
            publish.release_info("v0.1.1/../bad")

    def test_only_exact_manifest_verified_packages_are_selected(self):
        with tempfile.TemporaryDirectory() as temp:
            dist = Path(temp)
            version, _ = publish.release_info("v0.1.1-rc1")
            sums = []
            for name in publish.PACKAGE_NAMES:
                path = dist / f"{name}-{version}-x86_64.pkg.tar.zst"
                path.write_bytes(name.encode())
                sums.append(f"{publish.digest(path)}  ./{path.name}\n")
            (dist / "SHA256SUMS").write_text("".join(sums), encoding="utf-8")
            (dist / "another.pkg.tar.zst").write_bytes(b"not authorized")
            files = publish.release_files("v0.1.1-rc1", dist)
            self.assertEqual(tuple(files), publish.PACKAGE_NAMES)
            files["dk2b-buddy"][0].write_bytes(b"changed")
            with self.assertRaises(ValueError):
                publish.release_files("v0.1.1-rc1", dist)

    def test_index_verifies_exact_names_and_release_checksums(self):
        version = "0.1.1rc1-1"
        files = {}
        archive_bytes = BytesIO()
        with tarfile.open(fileobj=archive_bytes, mode="w:gz") as archive:
            for name in publish.PACKAGE_NAMES:
                filename = f"{name}-{version}-x86_64.pkg.tar.zst"
                checksum = "a" * 64
                files[name] = (Path(filename), checksum)
                data = (f"%NAME%\n{name}\n\n%VERSION%\n{version}\n\n"
                        f"%ARCH%\nx86_64\n\n%FILENAME%\n{filename}\n\n%SHA256SUM%\n{checksum}\n").encode()
                member = tarfile.TarInfo(f"{name}-{version}/desc")
                member.size = len(data)
                archive.addfile(member, BytesIO(data))
        entries = publish.database_entries(archive_bytes.getvalue())
        prefix = "https://repo.invalid/repos/hexor-pacman-rc/os/x86_64/"
        with patch.object(publish, "remote_digest", return_value="a" * 64) as remote:
            self.assertTrue(publish.verify_entries(entries, files, version, prefix, "test"))
            self.assertEqual(remote.call_count, 3)
        entries["dk2b-buddy"]["SHA256SUM"] = "b" * 64
        with self.assertRaisesRegex(ValueError, "Index disagrees"):
            publish.verify_entries(entries, files, version, prefix, "test")
        entries.pop("dk2b-ravenswatch")
        self.assertFalse(publish.verify_entries(entries, files, version, prefix, "test"))


if __name__ == "__main__":
    unittest.main()
