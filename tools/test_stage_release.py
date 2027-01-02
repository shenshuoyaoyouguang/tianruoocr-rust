import hashlib
import json
from pathlib import Path
import sys
import subprocess
import tempfile
import unittest

import stage_release


class ReleaseKitTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.binary = self.root / "desktop.exe"
        self.binary.write_bytes(b"final bootstrapper bytes")
        self.bundle = self.root / "models.bundle"
        self.bundle.write_bytes(b"final model bundle bytes")
        self.license = self.root / "LICENSE"
        self.license.write_text("license text", encoding="utf-8")
        self.signature = self.root / "generated.sig"
        self.verifier = self.root / "verifier.py"
        self.verifier.write_text(
            "from pathlib import Path\n"
            "import hashlib, sys\n"
            "signature, record = map(Path, sys.argv[1:])\n"
            "expected = hashlib.sha256(record.read_bytes()).hexdigest().encode()\n"
            "raise SystemExit(0 if signature.read_bytes() == expected else 1)\n",
            encoding="utf-8",
        )

    def prepare_and_finalize(self, destination):
        stage_release.prepare_release(
            destination,
            "1.2.3",
            "x86_64-pc-windows-msvc",
            {"desktop.exe": self.binary, "models.bundle": self.bundle},
            {"LICENSE": self.license},
        )
        exact_record = (destination / stage_release.RECORD).read_bytes()
        self.signature.write_bytes(hashlib.sha256(exact_record).hexdigest().encode())
        stage_release.finalize_release(destination, self.signature)

    def verify(self, kit):
        return stage_release.verify_release(kit, [sys.executable, str(self.verifier)])

    def test_prepare_external_signature_finalize_and_verify(self):
        kit = self.root / "kit"
        self.prepare_and_finalize(kit)
        record_bytes = (kit / stage_release.RECORD).read_bytes()
        record = json.loads(record_bytes)
        self.assertEqual(record["version"], "1.2.3")
        self.assertEqual(record["target"], "x86_64-pc-windows-msvc")
        self.assertIn("licenses/LICENSE", {entry["path"] for entry in record["files"]})
        self.assertEqual((kit / stage_release.SIGNATURE).read_bytes(),
                         hashlib.sha256(record_bytes).hexdigest().encode())
        checksummed = {line.split("  ", 1)[1] for line in (kit / stage_release.SUMS).read_text().splitlines()}
        self.assertEqual(checksummed, {"desktop.exe", "models.bundle"})
        self.verify(kit)

    def test_record_tampering_is_rejected_before_record_parse(self):
        kit = self.root / "kit"
        self.prepare_and_finalize(kit)
        (kit / stage_release.RECORD).write_bytes(b"not valid json")
        with self.assertRaises(subprocess.CalledProcessError):
            self.verify(kit)

    def test_finalize_does_not_overwrite_or_leave_partial_sidecars(self):
        kit = self.root / "kit"
        self.signature.write_bytes(b"external signature")
        stage_release.prepare_release(kit, "1.2.3", "target", {"desktop.exe": self.binary})
        sums = kit / stage_release.SUMS
        sums.write_text("existing", encoding="ascii")
        with self.assertRaises(FileExistsError):
            stage_release.finalize_release(kit, self.signature)
        self.assertEqual(sums.read_text(encoding="ascii"), "existing")
        self.assertFalse((kit / stage_release.SIGNATURE).exists())

    def test_payload_and_inventory_tampering_are_rejected(self):
        kit = self.root / "kit"
        self.prepare_and_finalize(kit)
        (kit / "desktop.exe").write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "release record mismatch"):
            self.verify(kit)

        (kit / "desktop.exe").write_bytes(self.binary.read_bytes())
        (kit / "extra.txt").write_text("unexpected", encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "file set"):
            self.verify(kit)

    def test_symlink_in_kit_is_rejected_without_hashing_outside_root(self):
        kit = self.root / "kit"
        self.prepare_and_finalize(kit)
        (kit / "desktop.exe").unlink()
        try:
            (kit / "desktop.exe").symlink_to(self.binary)
        except OSError as error:
            self.skipTest(f"symlinks are unavailable on this runner: {error}")
        with self.assertRaisesRegex(ValueError, "symbolic links are not allowed"):
            self.verify(kit)

    def test_unsafe_duplicate_and_invalid_metadata_inputs_are_rejected(self):
        kit = self.root / "kit"
        with self.assertRaisesRegex(ValueError, "unsafe release path"):
            stage_release.prepare_release(kit, "1", "target", {r"..\escape": self.binary})
        with self.assertRaisesRegex(ValueError, "duplicate release path"):
            stage_release.prepare_release(kit, "1", "target",
                                          {"App.exe": self.binary, "app.exe": self.bundle})
        with self.assertRaisesRegex(ValueError, "version must"):
            stage_release.prepare_release(kit, " ", "target", {"desktop.exe": self.binary})
        self.assertFalse(kit.exists())


if __name__ == "__main__":
    unittest.main()
