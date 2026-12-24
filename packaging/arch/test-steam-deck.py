#!/usr/bin/env python3
import importlib.machinery
import importlib.util
from pathlib import Path
import struct
import tempfile
import unittest
from unittest.mock import patch

loader = importlib.machinery.SourceFileLoader("steam_helper", str(Path(__file__).with_name("buddy-add-to-steam")))
spec = importlib.util.spec_from_loader(loader.name, loader)
helper = importlib.util.module_from_spec(spec)
loader.exec_module(helper)


def vdf(target, name=helper.NAME):
    return (b"\x00shortcuts\0\x000\0\x02appid\0" + struct.pack("<I", 123)
            + b"\x01AppName\0" + name.encode() + b"\0\x01Exe\0"
            + target.encode() + b"\0\x08\x08\x08")


class SteamIntegration(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.home = Path(self.tmp.name)
        self.config = self.home / ".local/share/Steam/userdata/123/config"
        self.config.mkdir(parents=True)
        self.state = self.home / "state"

    def invoke(self, **kwargs):
        return helper.register(self.home, self.state, delay=lambda _: None,
                               running=lambda: True, **kwargs)

    @patch.object(helper.shutil, "which", return_value="/fake/steamos-add-to-steam")
    @patch.object(helper.subprocess, "run")
    def test_native_helper_and_no_repeat(self, run, which):
        self.assertIn("requested", self.invoke())
        self.assertIn("already requested", self.invoke())
        run.assert_called_once_with(["/fake/steamos-add-to-steam", helper.DESKTOP],
                                    check=True, timeout=30)
        self.assertFalse((self.config / "shortcuts.vdf").exists())

    @patch.object(helper.subprocess, "run")
    def test_existing_shortcut_preserved(self, run):
        file = self.config / "shortcuts.vdf"
        before = vdf('"'+helper.TARGET+'"', "Custom title")
        file.write_bytes(before)
        self.assertIn("already present", self.invoke())
        self.assertEqual(file.read_bytes(), before)
        run.assert_not_called()

    @patch.object(helper.subprocess, "run")
    def test_collision_rejected(self, run):
        (self.config / "shortcuts.vdf").write_bytes(vdf("/other"))
        with self.assertRaises(ValueError):
            self.invoke()
        run.assert_not_called()

    @patch.object(helper.subprocess, "run")
    def test_multiple_accounts_manual(self, run):
        (self.config.parent.parent / "456/config").mkdir(parents=True)
        self.assertIn("active Steam account", self.invoke())
        run.assert_not_called()

    @patch.object(helper.shutil, "which", return_value=None)
    def test_missing_native_helper(self, which):
        self.assertIn("Add a Non-Steam Game", self.invoke())

    @patch.object(helper.subprocess, "run")
    def test_corrupt_vdf_no_write(self, run):
        (self.config / "shortcuts.vdf").write_bytes(b"\x00bad")
        with self.assertRaises(ValueError):
            self.invoke()
        run.assert_not_called()


if __name__ == "__main__":
    unittest.main()
