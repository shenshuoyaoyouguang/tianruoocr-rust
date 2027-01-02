# Windows release artifact staging

The Windows release workflow is tag-triggered and publishes a per-user NSIS installer to GitHub Releases with `gh`. It runs Windows checks and real-model inference, stages the locked ONNX Runtime and pinned small OCR models, compiles an installer, and attaches `TianruoOCR-v<version>-win-x64-setup.exe`. The desktop checks GitHub Releases at startup, shows available versions in Settings, downloads with resume and SHA-256 verification, then hands off to the installer and exits. The installer waits for the app to close, upgrades the existing per-user install, relaunches on success, and removes its downloaded setup file.

The installer is per-user (`$LOCALAPPDATA\Programs\TianruoOCR`, no elevation). Its components page keeps the main program section read-only and offers the default-checked desktop shortcut; the Start Menu keeps a top-level “天若 OCR” shortcut plus an uninstall shortcut. The script is stored as UTF-8 with BOM so Chinese shortcut names survive NSIS parsing. On an upgrade, the desktop-shortcut section stays enabled only when the shortcut already exists, so silent updates refresh an existing shortcut without recreating one the user deleted; first-time interactive installs keep it checked by default. It removes known shortcuts from the legacy `TianruoOCR` Start Menu subfolder, including the GBK-decoded names left by BOM-less builds on Simplified Chinese Windows, and removes the folder only when empty so other user files remain. It verifies the new shortcuts exist and offers to launch the app from the finish page. `tools/test_installer_shortcuts.py` guards this configuration.

Release metadata is signed with a self-managed Ed25519 key. The exact bytes of `release-record.json` are signed, and the application embeds the corresponding public key. It verifies the signature before using the version, installer path, or SHA-256. GitHub Release checksums alone do not authorize an update. This requires no certificate authority application. The installer itself is not Authenticode-signed, so Windows may show an unknown-publisher SmartScreen warning. The installer includes the default small model, so first install and upgrades download the model payload.

The GitHub environment `windows-production` stores the signing secret `TIANRUO_RELEASE_SIGNING_KEY_B64`. A permission-restricted local backup is at `~/.config/tianruoocr/signing/release-ed25519-private.pem`. Keep that backup protected and offline. If it is lost, current app versions cannot trust a replacement public key without a separately planned key-rotation bridge. The environment requires approval from the repository's sole admin. That admin can create and approve a release, so this is a deliberate pause gate rather than independent two-person review. The write-capable GitHub token is isolated to the final publish job.

## ONNX Runtime pin updates

Windows CI and runtime packaging both read [onnxruntime.lock.json](../tools/ci/onnxruntime.lock.json). It pins the Windows x64 CPU release archive SHA-256 and hashes of the DLLs and license files. The weekly [Update ONNX Runtime workflow](../.github/workflows/update-onnxruntime.yml) checks GitHub's [latest published non-prerelease release](https://docs.github.com/en/rest/releases/releases#get-the-latest-release), rejects missing asset digests or unexpected files, downloads and verifies the archive, checks the embedded version and x64 PE headers, then runs Windows clippy, tests, real model inference, and a release build against that candidate before opening a PR. It also rechecks the locked DLL hashes when the release version is unchanged. Release builds use the merged pin rather than floating to whatever is latest during compilation.

On each normal Windows CI build, `stage-onnxruntime.ps1` copies the verified runtime DLLs and their license files beside `tianruo-desktop.exe`, writes `onnxruntime.json` provenance, and uploads that build directory as a seven-day workflow artifact. This gives the compiled executable its matching dynamic runtime. The artifact is a build validation output, not a signed installer or complete release package.

The lock currently points to ONNX Runtime 1.32.0. The workflow's Windows build is the compatibility gate for the project's `ort` API feature. A release update PR must pass the normal CI checks before merge.

## Offline kit helper

Run from the workspace root with Python 3.11 or newer. The bootstrapper and model bundle must already be built and signed by the release process. Keep licenses in the kit and list them with `--license`. Use a unique output directory for every version.

```powershell
python tools/stage_release.py prepare target/release-kit `
  --version 1.2.3 --target x86_64-pc-windows-msvc `
  --artifact TianruoOCR-1.2.3-win-x64-bootstrapper.exe=C:\release\bootstrapper.exe `
  --artifact tianruo-models-small-a1b2c3.bundle=C:\release\models-small.bundle `
  --license LICENSE=C:\release\LICENSE `
  --license NOTICE=C:\release\NOTICE
```

This helper can prepare and verify other offline kits with an externally configured verifier. The formal GitHub Release workflow uses `tools/sign_release.py` to sign its installer record with the environment secret.

```powershell
python tools/stage_release.py finalize target/release-kit `
  --signature C:\protected-output\release-record.sig
```

Verify the kit with a trusted verifier executable configured independently of the kit. The verifier receives the detached signature path and the exact record snapshot. It must validate the signature against the release publisher trust policy.

```powershell
python tools/stage_release.py verify target/release-kit `
  --signature-verifier C:\release-tools\verify-record-signature.exe
```

The kit contains the artifacts, detached record and signature, checksum list, and license/notice files. The helper checks inventory, file sizes and SHA-256 values, safe Windows-relative names, and symlink absence. It rejects extra or changed files. It does not establish Authenticode publisher identity.

## Release gates still required

Remaining gates include independently reviewing release key custody and rotation, pinned CRT source/version hashes, installer rollback and failure-injection tests, offline installation evidence, and Windows VM tests for install/upgrade/uninstall. Authenticode publisher reputation remains absent, so SmartScreen may warn. GitHub Release tags must exactly match the workspace package version. The full test matrix is in [the release plan](../.omx/plans/windows-release-pipeline.md) and [test specification](../.omx/specs/windows-release-pipeline-test-spec.md).
