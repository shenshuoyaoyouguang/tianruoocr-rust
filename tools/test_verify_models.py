import hashlib
from itertools import product
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

import verify_models


class PackageTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        script = self.root / "tools/verify_models.py"
        script.parent.mkdir(parents=True)
        shutil.copyfile(verify_models.__file__, script)
        self.manifest = self.root / "models/manifest.toml"
        self.manifest.parent.mkdir()
        with self.manifest.open("w", encoding="utf-8") as output:
            output.write('license = "Apache-2.0"\n')
            for size, role in product(("tiny", "small", "medium"), ("det", "rec")):
                folder = f"PP-OCRv6_{size}_{role}_onnx"
                self.write_model(output, f"{size}.{role}", folder)
        for name in ("LICENSE", "NOTICE"):
            (self.root / name).write_text(name, encoding="utf-8")
        self.destination = self.root / "release/models"
        self.command = [
            sys.executable, str(script), ".", "--package", "release",
            "--license", "LICENSE", "--notice", "NOTICE",
        ]

    def write_model(self, output, name, folder):
        model = self.root / folder
        model.mkdir()
        output.write(f'[{name}]\nsource = "https://huggingface.co/PaddlePaddle/{folder}"\n')
        output.write(f'revision = "{"a" * 40}"\n')
        for suffix in ("onnx", "yml"):
            content = f"{name}.{suffix}".encode()
            (model / f"inference.{suffix}").write_bytes(content)
            output.write(f'{suffix}_sha256 = "{hashlib.sha256(content).hexdigest()}"\n')

    def package(self, error=None, size="small"):
        command = self.command + (["--size", size] if size else [])
        result = subprocess.run(command, cwd=self.root, capture_output=True, text=True)
        if error:
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(error, result.stderr)
        else:
            self.assertEqual(result.returncode, 0, result.stderr)

    def test_manifest_schema(self):
        valid = self.manifest.read_bytes()
        verify_models.parse_manifest(valid)
        for field, replacement in (
            ("license", 'license = "MIT"'),
            ("source", 'source = "https://example.org"'),
            ("revision", "revision = 12"),
            ("revision", 'revision = "main"'),
            ("onnx_sha256", "onnx_sha256 = []"),
            ("yml_sha256", 'yml_sha256 = "' + "z" * 64 + '"'),
            ("onnx_sha256", ""),
            ("yml_sha256", ""),
        ):
            with self.subTest(field=field, replacement=replacement):
                line = next(line for line in valid.splitlines() if line.startswith(field.encode()))
                name = field if field == "license" else f"tiny.det.{field}"
                with self.assertRaisesRegex(ValueError, name):
                    verify_models.parse_manifest(valid.replace(line, replacement.encode(), 1))

    def test_incomplete_manifest_rejected_before_packaging_one_size(self):
        valid = self.manifest.read_text()
        without_medium = valid.split("[medium.det]")[0]
        for error, invalid in (
            ("medium.det", valid.replace("[medium.det]", "[other.det]")),
            ("medium.rec", valid.replace("[medium.rec]", "[other.rec]")),
            ("medium", without_medium),
            ("medium", "medium = 1\n" + without_medium),
            ("medium.det", without_medium + "[medium]\ndet = false\n"),
        ):
            with self.subTest(error=error):
                self.manifest.write_text(invalid)
                self.package(error)
                self.assertFalse(self.destination.exists())

    def assert_report(self, sizes, orientation=False):
        report = (self.destination / "SHA256SUMS").read_text().splitlines()
        expected = {"LICENSE", "NOTICE", "manifest.toml"}
        for size, role, suffix in product(sizes, ("det", "rec"), ("onnx", "yml")):
            expected.add(f"PP-OCRv6_{size}_{role}_onnx/inference.{suffix}")
        if orientation:
            for suffix in ("onnx", "yml"):
                expected.add(f"{verify_models.ORIENTATION}/inference.{suffix}")
        self.assertEqual([line.split("  ")[1] for line in report], sorted(expected))
        for line in report:
            digest, name = line.split("  ")
            self.assertEqual(digest, hashlib.sha256((self.destination / name).read_bytes()).hexdigest())
        return report

    def test_optional_orientation(self):
        self.command.append("--orientation")
        self.package("orientation: expected a model table")
        with self.manifest.open("a", encoding="utf-8") as output:
            self.write_model(output, "orientation", verify_models.ORIENTATION)
        model = self.root / verify_models.ORIENTATION / "inference.onnx"
        content = model.read_bytes()
        model.write_bytes(b"corrupt")
        self.package("SHA-256 expected")
        self.assertFalse(self.destination.exists())
        model.write_bytes(content)
        self.package()
        self.assert_report(("small",), orientation=True)

    def test_all_sizes(self):
        with self.manifest.open("a", encoding="utf-8") as output:
            self.write_model(output, "orientation", verify_models.ORIENTATION)
        shutil.rmtree(self.root / verify_models.ORIENTATION)
        self.package(size=None)
        self.assert_report(("tiny", "small", "medium"))
        self.assertEqual(self.manifest.read_bytes(), (self.destination / "manifest.toml").read_bytes())

    def test_corrupt_last_size_leaves_no_partial_package(self):
        (self.root / "PP-OCRv6_medium_rec_onnx/inference.yml").write_bytes(b"corrupt")
        self.package("SHA-256 expected", size=None)
        self.assertEqual(list(self.destination.parent.iterdir()), [])

    def test_report_and_existing_destination(self):
        self.package()
        report = self.assert_report(("small",))
        self.package("already exists")
        self.assertEqual(report, (self.destination / "SHA256SUMS").read_text().splitlines())

    def test_invalid_inputs_leave_no_package(self):
        dictionary = self.root / "PP-OCRv6_small_rec_onnx/inference.yml"
        dictionary.write_bytes(b"wrong dictionary")
        self.package("SHA-256 expected")
        dictionary.unlink()
        self.package("inference.yml")
        (self.root / "NOTICE").write_bytes(b" ")
        self.package("empty NOTICE")
        (self.root / "LICENSE").unlink()
        self.package("LICENSE")
        self.assertFalse(self.destination.exists())

    def test_tracked_weight(self):
        subprocess.run(["git", "add", "-f", "PP-OCRv6_small_det_onnx/inference.onnx"],
                       cwd=self.root, check=True)
        self.package("Git tracks model weights")
        self.assertFalse(self.destination.exists())


if __name__ == "__main__":
    unittest.main()
