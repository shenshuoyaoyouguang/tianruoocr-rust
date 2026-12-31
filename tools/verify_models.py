"""Check or package an external PP-OCRv6 bundle against the pinned release manifest."""

import argparse
import hashlib
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib

MANIFEST = Path(__file__).resolve().parents[1] / "models" / "manifest.toml"
SIZES = ("tiny", "small", "medium")
ORIENTATION = "PP-LCNet_x1_0_textline_ori_onnx"


def sha256(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def validate_entry(entry, name, folder):
    if not isinstance(entry, dict):
        raise ValueError(f"{name}: expected a model table")
    if entry.get("source") != f"https://huggingface.co/PaddlePaddle/{folder}":
        raise ValueError(f"{name}.source: expected PaddlePaddle/{folder}")
    for field, length in (("revision", 40), ("onnx_sha256", 64), ("yml_sha256", 64)):
        value = entry.get(field)
        if not isinstance(value, str) or len(value) != length or not re.fullmatch("[0-9a-f]+", value):
            raise ValueError(f"{name}.{field}: expected {length} lowercase hex digits")


def parse_manifest(content, sizes=SIZES, orientation=False):
    entries = tomllib.loads(content.decode())
    if entries.get("license") != "Apache-2.0":
        raise ValueError("license: expected Apache-2.0")
    selected = {}
    for size in SIZES:
        pair = entries.get(size)
        if not isinstance(pair, dict):
            raise ValueError(f"{size}: expected a model pair")
        for role in ("det", "rec"):
            folder = f"PP-OCRv6_{size}_{role}_onnx"
            validate_entry(pair.get(role), f"{size}.{role}", folder)
            if size in sizes:
                selected[folder] = pair[role]
    if orientation or "orientation" in entries:
        validate_entry(entries.get("orientation"), "orientation", ORIENTATION)
    if orientation:
        selected[ORIENTATION] = entries["orientation"]
    return selected


def verify_models(root, selected, stage=None):
    checksums = {}
    for folder, entry in selected.items():
        if stage:
            (stage / folder).mkdir()
        for suffix in ("onnx", "yml"):
            relative = f"{folder}/inference.{suffix}"
            path = root / relative
            if stage:
                path = shutil.copyfile(path, stage / relative)
            expected = entry[f"{suffix}_sha256"]
            actual = sha256(path)
            if actual != expected:
                raise ValueError(f"{path}: SHA-256 expected {expected}, got {actual}")
            checksums[relative] = actual
        print(f"{folder}: verified")
    return checksums


def package(args, manifest, selected):
    tracked = subprocess.check_output(
        ["git", "ls-files", "--", ":(icase)*.onnx", ":(icase)*.pdiparams", ":(icase)*.pdmodel"],
        cwd=MANIFEST.parents[1],
    )
    if tracked:
        raise ValueError(f"Git tracks model weights: {tracked.decode(errors='replace')}")
    destination = args.package / "models"
    if destination.exists():
        raise FileExistsError(f"{destination} already exists")
    args.package.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=args.package) as temporary:
        stage = Path(temporary) / "models"
        stage.mkdir()
        checksums = {}
        for name, source in (("LICENSE", args.license), ("NOTICE", args.notice)):
            path = shutil.copyfile(source, stage / name)
            if not path.read_text(encoding="utf-8-sig").strip():
                raise ValueError(f"{source}: empty {name}")
            checksums[name] = sha256(path)
        (stage / "manifest.toml").write_bytes(manifest)
        checksums["manifest.toml"] = sha256(stage / "manifest.toml")
        checksums.update(verify_models(args.root, selected, stage))
        report = "".join(f"{digest}  {name}\n" for name, digest in sorted(checksums.items()))
        (stage / "SHA256SUMS").write_text(report, encoding="ascii", newline="\n")
        stage.rename(destination)
    print(f"Packaged {destination}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path, help="directory containing model folders")
    parser.add_argument("--size", choices=SIZES, help="verify one pair (default: all)")
    parser.add_argument("--orientation", action="store_true", help="also include the text-line orientation model")
    parser.add_argument("--package", type=Path, help="stage models beside the executable in DIR", metavar="DIR")
    parser.add_argument("--license", type=Path, help="UTF-8 model license text")
    parser.add_argument("--notice", type=Path, help="UTF-8 attribution and notices")
    args = parser.parse_args()
    if args.package and not (args.license and args.notice):
        parser.error("--package requires --license and --notice")
    sizes = (args.size,) if args.size else SIZES
    try:
        manifest = MANIFEST.read_bytes()
        selected = parse_manifest(manifest, sizes, args.orientation)
        if args.package:
            package(args, manifest, selected)
        else:
            verify_models(args.root, selected)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f"{MANIFEST}: {error}")


if __name__ == "__main__":
    main()
