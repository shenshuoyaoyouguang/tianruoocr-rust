"""Prepare, finalize, and verify a deterministic Windows release kit."""

import argparse
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import shutil
import subprocess
import sys
import tempfile


RECORD = "release-record.json"
SIGNATURE = "release-record.sig"
SUMS = "SHA256SUMS"
RESERVED = {RECORD, SIGNATURE, SUMS}


def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def validate_label(value, label):
    if not isinstance(value, str) or not value or value != value.strip() or any(ord(char) < 32 for char in value):
        raise ValueError(f"{label} must be a non-empty string without surrounding whitespace or control characters")


def safe_name(name):
    if not isinstance(name, str) or "\\" in name or ":" in name:
        raise ValueError(f"unsafe release path: {name!r}")
    path = PurePosixPath(name)
    if not name or path.is_absolute() or any(part in ("", ".", "..") for part in path.parts):
        raise ValueError(f"unsafe release path: {name!r}")
    return path.as_posix()


def regular_file(path):
    return path.is_file() and not path.is_symlink()


def files_under(root):
    files = []
    for path in sorted(root.rglob("*")):
        if path.is_symlink():
            raise ValueError(f"symbolic links are not allowed: {path}")
        if path.is_file():
            files.append(path)
    return files


def source_entries(artifacts, licenses):
    entries = {}
    folded_names = set()
    for category, sources in (("artifact", artifacts), ("license", licenses)):
        for name, source in sources.items():
            name = safe_name(name)
            if (name.casefold() in {reserved.casefold() for reserved in RESERVED | {"licenses"}}
                    or name.casefold().startswith("licenses/")):
                raise ValueError(f"reserved release path: {name}")
            folded = name.casefold()
            if folded in folded_names:
                raise ValueError(f"duplicate release path: {name}")
            source = Path(source)
            if not regular_file(source):
                raise ValueError(f"release input must be a regular file: {source}")
            path = f"licenses/{name}" if category == "license" else name
            if path.casefold() in folded_names:
                raise ValueError(f"duplicate release path: {path}")
            entries[path] = (source, category)
            folded_names.add(path.casefold())
    return entries


def prepare_release(destination, version, target, artifacts, licenses=None):
    validate_label(version, "version")
    validate_label(target, "target")
    destination = Path(destination)
    if destination.exists():
        raise FileExistsError(f"{destination} already exists")
    entries = source_entries(artifacts, licenses or {})
    if not any(category == "artifact" for _, category in entries.values()):
        raise ValueError("release kit must contain at least one artifact")

    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=destination.parent) as temporary:
        prepared = Path(temporary) / "kit"
        prepared.mkdir()
        records = []
        for name, (source, category) in sorted(entries.items()):
            output = prepared / name
            output.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source, output)
            records.append({"path": name, "category": category, "size": output.stat().st_size,
                            "sha256": digest(output)})
        record = {"schema": 1, "version": version, "target": target, "files": records}
        (prepared / RECORD).write_text(
            json.dumps(record, sort_keys=True, indent=2) + "\n", encoding="utf-8", newline="\n"
        )
        destination.mkdir()
        try:
            # Destination was checked absent above. `rename` also fails closed if a publisher wins the race.
            os.rename(prepared, destination)
        except OSError:
            try:
                destination.rmdir()
            except OSError:
                pass
            raise


def finalize_release(root, signature):
    root = Path(root)
    signature = Path(signature)
    if root.is_symlink() or not root.is_dir():
        raise ValueError("prepared kit must be a regular directory")
    if not regular_file(signature):
        raise ValueError("an externally supplied regular signature file is required")
    record_path = verified_path(root, RECORD)
    signature_path = root / SIGNATURE
    sums_path = root / SUMS
    if signature_path.exists() or sums_path.exists():
        raise FileExistsError("prepared kit already contains signature or checksum sidecars")
    record = json.loads(record_path.read_text(encoding="utf-8"))
    payload = [(item["path"], item["sha256"]) for item in record["files"]
               if item["category"] == "artifact"]
    with tempfile.TemporaryDirectory(dir=root) as temporary:
        staged_signature = Path(temporary) / SIGNATURE
        staged_sums = Path(temporary) / SUMS
        shutil.copyfile(signature, staged_signature)
        staged_sums.write_text(
            "".join(f"{checksum}  {name}\n" for name, checksum in sorted(payload)),
            encoding="ascii", newline="\n",
        )
        signature_created = False
        sums_created = False
        try:
            os.link(staged_signature, signature_path)
            signature_created = True
            os.link(staged_sums, sums_path)
            sums_created = True
        except OSError:
            if signature_created:
                signature_path.unlink(missing_ok=True)
            if sums_created:
                sums_path.unlink(missing_ok=True)
            raise


def verified_path(root, name):
    name = safe_name(name)
    path = root
    for part in PurePosixPath(name).parts:
        path = path / part
        if path.is_symlink():
            raise ValueError(f"symbolic links are not allowed: {path}")
    resolved_root = root.resolve(strict=True)
    resolved_path = path.resolve(strict=True)
    if not resolved_path.is_relative_to(resolved_root) or not resolved_path.is_file():
        raise ValueError(f"release path is not a regular in-kit file: {name}")
    return resolved_path


def verify_release(root, verifier=None):
    root = Path(root)
    if root.is_symlink() or not root.is_dir():
        raise ValueError("release kit root must be a regular directory")
    if verifier is None:
        raise ValueError("trusted signature verifier is required")
    record_path = verified_path(root, RECORD)
    signature_path = verified_path(root, SIGNATURE)

    record_bytes = record_path.read_bytes()
    signature_bytes = signature_path.read_bytes()
    command = [str(verifier)] if isinstance(verifier, (str, Path)) else [str(part) for part in verifier]
    with tempfile.TemporaryDirectory() as temporary:
        snapshot = Path(temporary)
        snapshot_record = snapshot / RECORD
        snapshot_signature = snapshot / SIGNATURE
        snapshot_record.write_bytes(record_bytes)
        snapshot_signature.write_bytes(signature_bytes)
        subprocess.run([*command, str(snapshot_signature), str(snapshot_record)], check=True)

    record = json.loads(record_bytes)
    if not isinstance(record, dict) or record.get("schema") != 1 or not isinstance(record.get("files"), list):
        raise ValueError("unsupported or malformed release record")
    validate_label(record.get("version"), "version")
    validate_label(record.get("target"), "target")

    expected_files = {RECORD, SIGNATURE, SUMS}
    expected_sums = []
    seen = set()
    folded_names = set()
    for item in record["files"]:
        if not isinstance(item, dict):
            raise ValueError("malformed release record file entry")
        name = safe_name(item.get("path"))
        folded = name.casefold()
        if name in RESERVED or name in seen or folded in folded_names:
            raise ValueError(f"duplicate or reserved release path: {name}")
        category = item.get("category")
        if category not in ("artifact", "license"):
            raise ValueError(f"unsupported release file category: {category!r}")
        if (category == "license") != name.startswith("licenses/"):
            raise ValueError(f"release path/category mismatch: {name}")
        path = verified_path(root, name)
        actual = digest(path)
        if actual != item.get("sha256") or path.stat().st_size != item.get("size"):
            raise ValueError(f"release record mismatch: {name}")
        if category == "artifact":
            expected_sums.append((name, actual))
        expected_files.add(name)
        seen.add(name)
        folded_names.add(folded)
    actual_files = {path.relative_to(root).as_posix() for path in files_under(root)}
    if actual_files != expected_files:
        raise ValueError("release kit file set differs from the release record")
    expected = "".join(f"{checksum}  {name}\n" for name, checksum in sorted(expected_sums))
    if verified_path(root, SUMS).read_text(encoding="ascii") != expected:
        raise ValueError("SHA256SUMS does not match the release artifacts")
    return record


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    prepare = commands.add_parser("prepare", help="copy release payload and write exact release record")
    prepare.add_argument("destination", type=Path)
    prepare.add_argument("--version", required=True)
    prepare.add_argument("--target", required=True)
    prepare.add_argument("--artifact", action="append", default=[], metavar="NAME=PATH")
    prepare.add_argument("--license", action="append", default=[], metavar="NAME=PATH")
    finalize = commands.add_parser("finalize", help="attach externally generated signature and checksums")
    finalize.add_argument("kit", type=Path)
    finalize.add_argument("--signature", type=Path, required=True)
    verify = commands.add_parser("verify", help="verify release record signature and kit inventory")
    verify.add_argument("kit", type=Path)
    verify.add_argument("--signature-verifier", type=Path, required=True,
                        help="trusted executable called as VERIFIER SIGNATURE RELEASE_RECORD")
    args = parser.parse_args()
    try:
        if args.command == "prepare":
            def parse_sources(values, label):
                result = {}
                for value in values:
                    name, separator, source = value.partition("=")
                    if not separator or not name or not source:
                        raise ValueError(f"expected NAME=PATH for --{label}, got {value!r}")
                    if name in result:
                        raise ValueError(f"duplicate {label} name: {name}")
                    result[name] = Path(source)
                return result
            prepare_release(args.destination, args.version, args.target,
                            parse_sources(args.artifact, "artifact"),
                            parse_sources(args.license, "license"))
        elif args.command == "finalize":
            finalize_release(args.kit, args.signature)
        else:
            record = verify_release(args.kit, args.signature_verifier)
            print(f"Verified {record['version']} for {record['target']}")
    except (OSError, ValueError, subprocess.CalledProcessError, KeyError, TypeError, json.JSONDecodeError) as error:
        sys.exit(str(error))


if __name__ == "__main__":
    main()
