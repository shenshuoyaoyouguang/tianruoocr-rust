"""Refresh the pinned ONNX Runtime Windows x64 CPU archive from GitHub Releases."""

import hashlib
import io
import json
import os
from pathlib import Path
import re
import tempfile
from urllib.request import Request, urlopen
import zipfile


REPOSITORY = "microsoft/onnxruntime"
API_URL = f"https://api.github.com/repos/{REPOSITORY}/releases/latest"
LOCK = Path(__file__).with_name("onnxruntime.lock.json")
FILES = (
    "lib/onnxruntime.dll",
    "lib/onnxruntime_providers_shared.dll",
    "LICENSE",
    "ThirdPartyNotices.txt",
)
MAX_ARCHIVE_BYTES = 1024 * 1024 * 1024


def get_json(url):
    headers = {"Accept": "application/vnd.github+json", "User-Agent": "tianruoocr-ort-updater"}
    token = os.environ.get("GH_TOKEN")
    if token:
        headers["Authorization"] = f"Bearer {token}"
    request = Request(url, headers=headers)
    with urlopen(request, timeout=30) as response:
        if not response.geturl().startswith("https://"):
            raise ValueError("GitHub API redirected to a non-HTTPS URL")
        return json.load(response)


def get_bytes(url, expected_size):
    request = Request(url, headers={"User-Agent": "tianruoocr-ort-updater"})
    with urlopen(request, timeout=60) as response:
        if not response.geturl().startswith("https://"):
            raise ValueError("ONNX Runtime asset redirected to a non-HTTPS URL")
        content = response.read(MAX_ARCHIVE_BYTES + 1)
    if len(content) > MAX_ARCHIVE_BYTES or len(content) != expected_size:
        raise ValueError("ONNX Runtime archive size differs from GitHub release metadata")
    return content


def release_asset(release):
    tag = release.get("tag_name", "")
    match = re.fullmatch(r"v(\d+\.\d+\.\d+)", tag)
    if not match or release.get("draft") or release.get("prerelease"):
        raise ValueError("latest release must be a published stable vMAJOR.MINOR.PATCH tag")
    version = match.group(1)
    name = f"onnxruntime-win-x64-{version}.zip"
    assets = [asset for asset in release.get("assets", []) if asset.get("name") == name]
    if len(assets) != 1:
        raise ValueError(f"expected one Windows x64 CPU asset named {name}")
    asset = assets[0]
    digest = asset.get("digest")
    if not isinstance(digest, str) or not re.fullmatch(r"sha256:[0-9a-fA-F]{64}", digest):
        raise ValueError("GitHub release asset has no supported SHA-256 digest")
    url = asset.get("browser_download_url", "")
    expected_url = f"https://github.com/{REPOSITORY}/releases/download/{tag}/{name}"
    if url != expected_url:
        raise ValueError("unexpected ONNX Runtime release asset URL")
    size = asset.get("size")
    if not isinstance(size, int) or size <= 0 or size > MAX_ARCHIVE_BYTES:
        raise ValueError("invalid ONNX Runtime archive size in GitHub metadata")
    return version, name, url, digest.split(":", 1)[1].lower(), size


def is_x64_pe(content):
    if len(content) < 0x86 or content[:2] != b"MZ":
        return False
    offset = int.from_bytes(content[0x3C:0x40], "little")
    return offset + 6 <= len(content) and content[offset : offset + 4] == b"PE\0\0" and int.from_bytes(
        content[offset + 4 : offset + 6], "little"
    ) == 0x8664


def lock_from_archive(release, content):
    version, name, url, expected_archive_hash, expected_size = release_asset(release)
    actual_archive_hash = hashlib.sha256(content).hexdigest()
    if len(content) != expected_size or actual_archive_hash != expected_archive_hash:
        raise ValueError("downloaded ONNX Runtime archive does not match its GitHub SHA-256 and size")

    prefix = f"onnxruntime-win-x64-{version}/"
    files = {}
    try:
        with zipfile.ZipFile(io.BytesIO(content)) as archive:
            names = archive.namelist()
            version_files = [name for name in names if name == prefix + "VERSION_NUMBER"]
            if len(version_files) != 1 or archive.read(version_files[0]).decode("ascii").strip() != version:
                raise ValueError("ONNX Runtime VERSION_NUMBER does not match its release tag")
            for relative in FILES:
                matches = [name for name in names if name == prefix + relative]
                if len(matches) != 1:
                    raise ValueError(f"missing or duplicate ONNX Runtime file {relative}")
                data = archive.read(matches[0])
                if relative.endswith(".dll") and not is_x64_pe(data):
                    raise ValueError(f"ONNX Runtime file is not x64 PE: {relative}")
                files[relative] = hashlib.sha256(data).hexdigest()
    except zipfile.BadZipFile as error:
        raise ValueError("ONNX Runtime release asset is not a valid ZIP archive") from error

    return {
        "version": version,
        "asset": name,
        "source_url": url,
        "archive_sha256": expected_archive_hash,
        "files": files,
    }


def update_lock(path=LOCK):
    path = Path(path)
    current = json.loads(path.read_text(encoding="utf-8"))
    release = get_json(API_URL)
    version, name, url, archive_hash, size = release_asset(release)
    if version == current.get("version"):
        if name != current.get("asset") or archive_hash != current.get("archive_sha256"):
            raise ValueError("published ONNX Runtime asset changed without a version bump")

    content = get_bytes(url, size)
    updated = lock_from_archive(release, content)
    if updated == current:
        print(f"ONNX Runtime {version} is already pinned and verified")
        return False
    output = json.dumps(updated, sort_keys=True, indent=2) + "\n"
    with tempfile.NamedTemporaryFile("w", encoding="utf-8", newline="\n", dir=path.parent, delete=False) as file:
        file.write(output)
        temporary = Path(file.name)
    temporary.replace(path)
    print(f"Pinned ONNX Runtime {version} ({name})")
    return True


if __name__ == "__main__":
    update_lock()
