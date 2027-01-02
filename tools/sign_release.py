"""Create and Ed25519-sign the installer release record and checksum sidecar."""

import argparse
import base64
import hashlib
import json
import os
from pathlib import Path

from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey


def sign_release(installer, version, output_dir, signing_key_b64):
    installer = Path(installer)
    output_dir = Path(output_dir)
    if not installer.is_file():
        raise ValueError(f"installer is not a regular file: {installer}")
    if not version or version != version.strip():
        raise ValueError("version must be a non-empty string without surrounding whitespace")

    try:
        pem = base64.b64decode(signing_key_b64, validate=True)
        private_key = serialization.load_pem_private_key(pem, password=None)
    except (ValueError, TypeError) as error:
        raise ValueError("release signing key must be base64-encoded unencrypted PKCS8 PEM") from error
    if not isinstance(private_key, Ed25519PrivateKey):
        raise ValueError("release signing key must be Ed25519")

    output_dir.mkdir(parents=True, exist_ok=True)
    installer_name = f"TianruoOCR-v{version}-win-x64-setup.exe"
    if installer.name != installer_name:
        raise ValueError(f"installer must be named {installer_name}")
    with installer.open("rb") as source:
        checksum = hashlib.file_digest(source, "sha256").hexdigest()
    record = {
        "schema": 1,
        "version": version,
        "target": "x86_64-pc-windows-msvc",
        "files": [{
            "path": installer_name,
            "category": "artifact",
            "size": installer.stat().st_size,
            "sha256": checksum,
        }],
    }
    record_bytes = (json.dumps(record, sort_keys=True, indent=2) + "\n").encode("utf-8")
    signature = private_key.sign(record_bytes)

    (output_dir / "release-record.json").write_bytes(record_bytes)
    (output_dir / "release-record.sig").write_bytes(signature)
    (output_dir / "SHA256SUMS").write_text(f"{checksum}  {installer_name}\n", encoding="ascii", newline="\n")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--installer", type=Path, required=True)
    parser.add_argument("--version", required=True)
    parser.add_argument("--output-dir", type=Path, required=True)
    args = parser.parse_args()
    signing_key_b64 = os.environ.get("TIANRUO_RELEASE_SIGNING_KEY_B64")
    if not signing_key_b64:
        parser.error("TIANRUO_RELEASE_SIGNING_KEY_B64 is required")
    sign_release(args.installer, args.version, args.output_dir, signing_key_b64)


if __name__ == "__main__":
    main()
