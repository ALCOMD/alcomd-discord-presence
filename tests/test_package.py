from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from tools import package, check_release


class PackageTests(unittest.TestCase):
    def setUp(self):
        self.root = Path(self.enterContext(TemporaryDirectory()))
        self.program = self.root / "sample"
        self.program.write_bytes(b"\x7fELF\x02\x01" + bytes(12) + b"\x3e\x00" + bytes(64))

    def test_rejects_wrong_or_duplicate_targets(self):
        for args in (
            [f"windows-x86_64={self.program}"],
            [f"linux-x86_64={self.program}"] * 2,
            [f"unknown={self.program}"],
        ):
            with self.subTest(args=args), self.assertRaises(ValueError):
                package.build_files(args)

    def test_preview_only_includes_built_targets_and_cannot_publish(self):
        files = package.build_files([f"linux-x86_64={self.program}"])
        assets = self.root / "release"
        package.write_release(assets, files)
        self.assertEqual(set(files), {"package.json", "ui/pages.json", package.TARGETS["linux-x86_64"]})
        check_release.verify_assets("v0.1.0", assets)
        with self.assertRaisesRegex(ValueError, "all supported"):
            check_release.verify_assets("v0.1.0", assets, all_targets=True)

    def test_rejects_undeclared_program_even_with_valid_checksums(self):
        files = package.build_files([f"linux-x86_64={self.program}"])
        files["bin/linux-x86_64/extra"] = b"undeclared"
        assets = self.root / "release"
        package.write_release(assets, files)
        with self.assertRaisesRegex(ValueError, "contents"):
            check_release.verify_assets("v0.1.0", assets)
