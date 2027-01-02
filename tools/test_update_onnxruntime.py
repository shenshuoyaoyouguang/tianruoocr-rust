import hashlib
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest
import zipfile
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent / "ci"))
import update_onnxruntime as update


def make_release(version="1.32.0", data=None, digest=None):
    name = f"onnxruntime-win-x64-{version}.zip"
    data = data if data is not None else make_archive(version)
    archive_hash = digest or hashlib.sha256(data).hexdigest()
    return data, {
        "tag_name": f"v{version}",
        "draft": False,
        "prerelease": False,
        "assets": [{
            "name": name,
            "digest": f"sha256:{archive_hash}",
            "size": len(data),
            "browser_download_url": f"https://github.com/microsoft/onnxruntime/releases/download/v{version}/{name}",
        }],
    }


def make_pe():
    content = bytearray(0x100)
    content[:2] = b"MZ"
    content[0x3C:0x40] = (0x80).to_bytes(4, "little")
    content[0x80:0x84] = b"PE\0\0"
    content[0x84:0x86] = (0x8664).to_bytes(2, "little")
    return bytes(content)


def make_archive(version):
    root = f"onnxruntime-win-x64-{version}/"
    files = {
        "VERSION_NUMBER": f"{version}\n".encode(),
        "lib/onnxruntime.dll": make_pe(),
        "lib/onnxruntime_providers_shared.dll": make_pe(),
        "LICENSE": b"license",
        "ThirdPartyNotices.txt": b"notices",
    }
    buffer = io.BytesIO()
    with zipfile.ZipFile(buffer, "w", zipfile.ZIP_DEFLATED) as archive:
        for name, content in files.items():
            archive.writestr(root + name, content)
    return buffer.getvalue()


class ReleaseUpdaterTests(unittest.TestCase):
    def test_latest_cpu_asset_updates_exact_hashes(self):
        archive, release = make_release()
        result = update.lock_from_archive(release, archive)
        self.assertEqual(result["version"], "1.32.0")
        self.assertEqual(result["asset"], "onnxruntime-win-x64-1.32.0.zip")
        self.assertEqual(result["archive_sha256"], hashlib.sha256(archive).hexdigest())
        self.assertEqual(set(result["files"]), set(update.FILES))
        self.assertEqual(result["files"]["lib/onnxruntime.dll"], hashlib.sha256(make_pe()).hexdigest())

    def test_missing_digest_wrong_asset_or_prerelease_fail_closed(self):
        _, release = make_release()
        release["assets"][0]["digest"] = None
        with self.assertRaisesRegex(ValueError, "no supported SHA-256"):
            update.release_asset(release)

        _, release = make_release()
        release["assets"][0]["name"] = "onnxruntime-win-x64-gpu_cuda13-1.32.0.zip"
        with self.assertRaisesRegex(ValueError, "expected one Windows x64 CPU asset"):
            update.release_asset(release)

        _, release = make_release()
        release["prerelease"] = True
        with self.assertRaisesRegex(ValueError, "published stable"):
            update.release_asset(release)

    def test_archive_hash_version_files_and_architecture_are_checked(self):
        archive, release = make_release()
        with self.assertRaisesRegex(ValueError, "SHA-256 and size"):
            update.lock_from_archive(release, archive + b"tampered")

        wrong_version = make_archive("1.30.0")
        _, release = make_release(data=wrong_version)
        with self.assertRaisesRegex(ValueError, "VERSION_NUMBER"):
            update.lock_from_archive(release, wrong_version)

        buffer = io.BytesIO()
        root = "onnxruntime-win-x64-1.32.0/"
        with zipfile.ZipFile(buffer, "w") as archive_zip:
            for name in ("lib/onnxruntime.dll", "lib/onnxruntime_providers_shared.dll"):
                archive_zip.writestr(root + name, b"not a PE")
            for name, content in (("VERSION_NUMBER", b"1.32.0\n"), ("LICENSE", b"license"),
                                  ("ThirdPartyNotices.txt", b"notices")):
                archive_zip.writestr(root + name, content)
        bad_arch = buffer.getvalue()
        _, release = make_release(data=bad_arch)
        with self.assertRaisesRegex(ValueError, "not x64 PE"):
            update.lock_from_archive(release, bad_arch)

    def test_lock_update_is_atomic_and_same_release_is_a_noop(self):
        archive, release = make_release()
        current = update.lock_from_archive(release, archive)
        with tempfile.TemporaryDirectory() as directory:
            lock = Path(directory) / "onnxruntime.lock.json"
            lock.write_text(json.dumps({"version": "1.31.0"}), encoding="utf-8")
            with patch.object(update, "get_json", return_value=release), patch.object(
                update, "get_bytes", return_value=archive
            ):
                self.assertTrue(update.update_lock(lock))
            self.assertEqual(json.loads(lock.read_text(encoding="utf-8"))["version"], "1.32.0")

            with patch.object(update, "get_json", return_value=release), patch.object(
                update, "get_bytes", return_value=archive
            ):
                self.assertFalse(update.update_lock(lock))

            current["files"]["lib/onnxruntime.dll"] = "0" * 64
            lock.write_text(json.dumps(current), encoding="utf-8")
            with patch.object(update, "get_json", return_value=release), patch.object(
                update, "get_bytes", return_value=archive
            ):
                self.assertTrue(update.update_lock(lock))
            self.assertEqual(json.loads(lock.read_text(encoding="utf-8")), update.lock_from_archive(release, archive))


if __name__ == "__main__":
    unittest.main()
