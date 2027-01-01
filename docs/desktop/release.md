# Release verification for Windows x86-64

The current candidate deliberately ships without a trusted key. Keep the public GitHub release page and check action accessible. Never accept a key from an update response. Adam or Roy must independently approve the studio Ed25519 public key over a trusted channel before a reviewed source change pins its 64 hexadecimal characters in PUBLISHER. The private key stays in the studio signing environment.

## Packaging

After review and manual validation, use the annotated version tag on verified main. Run the Windows release workflow at that tag. It builds the portable program and uninstaller before Setup, then checks their resource versions and icons. It prepares unsigned assets for the studio, without publishing them. Sign only the manifests for the exact final bytes, after any changes to the executables.

Each asset has its own canonical manifest in UTF-8 without BOM. Use LF after every line, including the last. The six lines are the product name, tag, platform, exact file name, decimal size in bytes and lowercase SHA-256 digest. The verifier reconstructs the manifest from the release tag, the selected asset metadata and the downloaded bytes. Publish each detached 64-byte raw signature under the full asset name followed by .manifest.sig alongside the executable and manifest. Do not use the device fingerprint.

## Release gates

- Test both older public Setup and portable downloads on disposable Windows profiles with preexisting settings, favorites, history, identity, shortcuts and received files.
- Verify a second controlled signed candidate with the approved key, including transfer deferral, network interruption, digest mismatch, wrong publisher, locked files, interrupted replacement and rollback after launch failure.
- Confirm Explorer, tray restore, pinned shortcuts and the official LocalSend peer in both directions. Check scaling at 100%, 125% and 150%.
- If a worker cannot restore a locked file, preserve the .velocity-rollback directory alongside the application for recovery. When installation is enabled, the next launch checks for an abandoned pending marker and starts recovery after the executable and instance lock are released. Keep the original files until startup is acknowledged. Exercise each interruption with tools/test-update.ps1 before enabling installation.
- Preview the January 1–3 greeting with VELOCITY_PREVIEW_NEW_YEAR=1. The preview does not consume the annual greeting.
