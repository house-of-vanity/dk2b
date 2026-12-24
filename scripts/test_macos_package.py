"""Platform-independent tests for the DMG packaging/publishing helper."""
import importlib.util
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location(
    "macos_package", ROOT / "packaging/macos/package-dmg.py"
)
package = importlib.util.module_from_spec(spec)
spec.loader.exec_module(package)


class MacosPackageTests(unittest.TestCase):
    def test_bundled_dota_theme_font_license(self):
        with tempfile.TemporaryDirectory() as temp:
            package.copy_licenses(Path(temp), None)
            self.assertEqual((Path(temp) / "licenses/CormorantSC-OFL.txt").read_bytes(),
                             (ROOT / "rust/app/assets/cormorant-sc/OFL.txt").read_bytes())

    def test_release_and_candidate_bundle_versions(self):
        self.assertEqual(package.bundle_versions("0.1.1"), ("0.1.1", "0.1.1"))
        self.assertEqual(package.bundle_versions("0.1.1-rc1"), ("0.1.1", "0.1.1fc1"))

    def test_publication_requires_exact_version_and_checksum_pair(self):
        with tempfile.TemporaryDirectory() as temp:
            dist = Path(temp)
            image = dist / "buddy-0.1.1-rc1-macos-arm64.dmg"
            image.write_bytes(b"canonical DMG")
            checksum = dist / f"{image.name}.sha256"
            with self.assertRaises(FileNotFoundError):
                package.publication_files("v0.1.1-rc1", dist)
            checksum.write_text(f"{package.digest(image)}  {image.name}\n")
            self.assertEqual(package.publication_files("v0.1.1-rc1", dist), (image, checksum))
            # A different version, unrelated file, or malformed tag cannot be published.
            (dist / "other.dmg").write_bytes(b"unrelated")
            self.assertEqual(package.publication_files("v0.1.1-rc1", dist), (image, checksum))
            with self.assertRaises(FileNotFoundError):
                package.publication_files("v0.1.1-rc2", dist)
            with self.assertRaises(ValueError):
                package.publication_files("v0.1.1/../bad", dist)
            image.write_bytes(b"rebuilt bytes")
            with self.assertRaises(ValueError):
                package.publication_files("v0.1.1-rc1", dist)

    def test_verify_arch_passes_binary_before_architecture(self):
        def fake_run(command, **kwargs):
            if command[:2] == ["hdiutil", "attach"]:
                mount = Path(command[command.index("-mountpoint") + 1])
                binary = mount / "Buddy.app/Contents/MacOS/buddy"
                binary.parent.mkdir(parents=True)
                binary.write_bytes(b"mock executable")
                binary.chmod(0o755)
            elif command[0] == "lipo":
                self.assertEqual(command[2:], ["-verify_arch", "arm64"])
                self.assertTrue(Path(command[1]).is_file())
                raise RuntimeError("arch check reached")

        with patch.object(package.subprocess, "run", side_effect=fake_run) as run, \
                patch.object(Path, "is_symlink", return_value=True), \
                patch.object(package.os, "readlink", return_value="/Applications"):
            with self.assertRaisesRegex(RuntimeError, "arch check reached"):
                package.verify_image(Path("fake.dmg"), "0.1.1-rc2", True)
        self.assertEqual(run.call_args_list[-1].args[0][:2], ["hdiutil", "detach"])

    def test_invalid_mounted_image_is_detached(self):
        with patch.object(package.subprocess, "run") as run:
            with self.assertRaisesRegex(ValueError, "Applications symlink"):
                package.verify_image(Path("fake.dmg"), "0.1.1-rc1", True)
        self.assertEqual(run.call_args_list[0].args[0][:2], ["hdiutil", "attach"])
        self.assertEqual(run.call_args_list[-1].args[0][:2], ["hdiutil", "detach"])


if __name__ == "__main__":
    unittest.main()
