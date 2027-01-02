import base64
import hashlib
import json
from pathlib import Path
import tempfile
import unittest

from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.exceptions import InvalidSignature

import sign_release


class ReleaseSigningTests(unittest.TestCase):
    def test_signs_exact_record_bytes_and_rejects_mutation(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            version = "1.2.3"
            installer_name = f"TianruoOCR-v{version}-win-x64-setup.exe"
            installer = root / installer_name
            installer.write_bytes(b"installer fixture")
            private_key = Ed25519PrivateKey.generate()
            pem = private_key.private_bytes(
                serialization.Encoding.PEM,
                serialization.PrivateFormat.PKCS8,
                serialization.NoEncryption(),
            )
            key_b64 = base64.b64encode(pem).decode("ascii")

            sign_release.sign_release(installer, version, root, key_b64)

            record_bytes = (root / "release-record.json").read_bytes()
            record = json.loads(record_bytes)
            self.assertEqual(record, {
                "schema": 1,
                "version": version,
                "target": "x86_64-pc-windows-msvc",
                "files": [{
                    "path": installer_name,
                    "category": "artifact",
                    "size": len(b"installer fixture"),
                    "sha256": hashlib.sha256(b"installer fixture").hexdigest(),
                }],
            })
            signature = (root / "release-record.sig").read_bytes()
            private_key.public_key().verify(signature, record_bytes)
            with self.assertRaises(InvalidSignature):
                private_key.public_key().verify(signature, record_bytes + b" ")
            self.assertEqual(
                (root / "SHA256SUMS").read_text(encoding="ascii"),
                f"{hashlib.sha256(b'installer fixture').hexdigest()}  {installer_name}\n",
            )


if __name__ == "__main__":
    unittest.main()
