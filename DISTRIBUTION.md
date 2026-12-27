# Windows distribution

The public source repository [`isolmaz/isolmaSS-app`](https://github.com/isolmaz/isolmaSS-app) builds the program, supplies the Cloudflare self-host template and hosts the signed releases. Versions up to 0.6.0 checked a separate release repository that is now private and archived; they report HTTP 404 when checking for updates and must install a current version from this repository once by hand (its releases start at 0.6.2). From 0.6.1 on, updates come only from here. A release tag is `vMAJOR.MINOR.PATCH` and must match `Cargo.toml`, the Rust PE resource and the NSIS installer version. Never commit secrets or the private signing key; GitHub's automatic source archives are the only source downloads.

## Build and sign on the publisher workstation

Windows x64, Visual Studio C++ Build Tools/Windows SDK, Rust 1.98.0, NSIS 3.10 and the non-exportable **isolmaSS Update Integrity** (`CN=isolmaSS Update Integrity`) RSA-3072 certificate in `Cert:\CurrentUser\My` are required. The signing script compares its public key with `resources/update-public-key.blob` before signing; the private key never leaves Windows certificate storage. Protect this account and machine: [losing the key](#signing-key-loss-and-compromise) ends automatic updates for every installed copy.

```powershell
$env:ISOLMASS_SIGNING_THUMBPRINT = '<thumbprint of the certificate>'
$env:ISOLMASS_BUILD_DIR = 'target\release-candidate' # Avoid a running target\release\isolmass.exe.
cmd /c release.bat
& "$env:ISOLMASS_BUILD_DIR\release\isolmass.exe" --verify-update "$env:ISOLMASS_BUILD_DIR\release\isolmass-setup.exe"
```

`release.bat` requires the signer and calls `package.bat`. A signed package is built only from a clean working tree whose checked-out commit has the tag `v<version>`; `scripts/check-release-source.ps1` refuses everything else, so create the tag first. Packaging builds a locked release, checks that the executable needs no Visual C++ runtime (it is linked statically through `.cargo/config.toml`; a `RUSTFLAGS` environment variable overrides that file) and does not contain the build user's profile path, checks the executable (≤2.5 MiB) and installer (≤3 MiB) budgets, checks PE file versions, compiles the installer, creates the detached `isolmass-setup.exe.sig` and verifies that signature with the **shipped executable's pinned key**. `scripts/makensis.ps1` names the required NSIS release and finds it through the `MAKENSIS` environment variable, on `PATH` or in `%LOCALAPPDATA%\Programs\nsis-3.10`; packaging stops when no NSIS of exactly this version is there. A package without the publisher key is not eligible for auto-update; it will not overwrite an already signed installer in that output directory.

A signed package ends with `scripts/release-assets.ps1`. It archives the same release executable with `LICENSE` and `THIRD_PARTY_NOTICES.md` as `isolmass-portable-windows-x64.zip`, a manual portable download, and writes `SHA256SUMS.txt` with the lowercase SHA-256 of the three release assets. Portable mode does not modify an installed copy, auto-update it or redirect its working **Start with Windows** entry. The ZIP is a manual artifact, not the installer that the in-app updater trusts.

## Public release contract

Publish exactly one each of `isolmass-setup.exe`, `isolmass-setup.exe.sig` (raw 384-byte detached signature) and `isolmass-portable-windows-x64.zip` to the matching `vMAJOR.MINOR.PATCH` GitHub Release. Copy the SHA-256 of all three assets from `SHA256SUMS.txt` into the release notes and keep that file outside GitHub too; the release tag identifies the source commit. Keep the GitHub asset digest available; the app refuses a missing/invalid digest, duplicate asset, draft/prerelease, unexpected release URL, mismatched version or invalid signature. Release builds are immutable once published; a correction uses a **new version** rather than replacing a signed artifact under an existing tag.

The signature covers the UTF-8 bytes `isolmaSS-update-v1\n<VERSION>\n<INSTALLER-SHA256-LOWERCASE-HEX>\n`. `scripts/sign-update.ps1` implements the version-general form. HTTPS delivery and SHA-256 establish transport/integrity; only the pinned publisher signature establishes update authenticity. The app re-verifies the staged file immediately before launch.

The installer is not Authenticode-signed; Windows SmartScreen may display a reputation warning. Never automate bypassing or acceptance of that warning. Installation asks for consent in the app before download and launch; `--check-update` only checks availability.

## Signing key loss and compromise

Every installed copy trusts exactly one key: the one in `resources/update-public-key.blob` of its own version. This has limits:

- There is no second key, no expiry date and no way to revoke the key in installed copies.
- A copy learns a new key only by installing a version that contains it, and `scripts/sign-update.ps1` signs only with the key that the source tree pins. There is no transitional release that is signed with the old key and brings the new one.
- The app reads only the latest release. After a key change, installed copies report that the signature does not match and stay as they are until the user runs a current setup once by hand.
- The key alone is not enough for an attack. The app downloads only from this repository's releases, so an attacker must also be able to publish there.

**If the key is lost** but nobody else can have it, for example after a disk failure or a Windows reinstallation:

1. Create a new RSA-3072 certificate for the publisher in `Cert:\CurrentUser\My`.
2. In one release commit, replace `resources/update-public-key.blob` with its public key, in the format that `scripts/sign-update.ps1` compares, and update the key's SHA-256 in `SECURITY.md`.
3. Publish a new version signed with the new key. Say at the top of the release notes, in the README and on the download page that every user must download and run the setup once by hand; settings and the Cloudflare connection are kept. Repeat this in later release notes, because older copies cannot be told in any other way.

**If somebody else has or may have the key:**

1. Secure the GitHub account and the repository first: end other sessions, revoke tokens and keys, renew the password and the second factor. While nobody else can publish releases here, the stolen key cannot reach installed copies.
2. Compare the assets of every release with your own copies of `SHA256SUMS.txt`, and delete every release or asset that you did not publish.
3. Delete the certificate from the certificate store. Do not sign anything with it again.
4. Publish a security advisory in this repository. Name the versions that trust the key, and tell users to refuse updates offered in the app and to install the new version by hand.
5. Replace the key as described for a lost key. Copies that are not reinstalled keep trusting the old key, so the repository must stay protected.

## Installation and rollback

The NSIS installer installs per user at `%LOCALAPPDATA%\isolmaSS` without elevation. It needs 64-bit Windows 10 version 1809 or later, or Windows 11; on Arm-based PCs it needs Windows 11. `isolmass.exe` runs as a background tray app; installer startup is not tied to double-clicking the EXE. An interactive setup closes a running app when the installation starts and offers to start it on the last page. It asks before it replaces a newer version with an older one; a silent setup refuses that.

Updates pass `/S /UPDATE /WAITPID=<pid>` after editing/settings and synchronous clipboard/save work finishes. The installer waits up to 10 minutes for the old process, stages the new executable, keeps `isolmass.previous.exe`, runs `--health-check` on the installed candidate (it opens no dialog and passes when another program merely holds the capture shortcut), starts the tray and checks that the window is present. If a step fails, it restores the previous executable and display version, shows a message with the reason although the update is silent, and starts the version in place again when the message is closed; when restoration is prevented it starts nothing and retains the backup.

Setup also resolves a backup that an interrupted installation left behind:

- Only `isolmass.previous.exe` is left: it becomes `isolmass.exe` again, and setup continues.
- Both executables exist and the installed one passes `--health-check`: setup deletes the backup and continues. Windows cannot delete a backup that still runs, for example a separately started capture with an open pin. Setup renames it to `isolmass.stale.exe`, and a later setup or the uninstaller deletes it.
- Both exist and the installed one does not pass: setup changes nothing and asks the user to uninstall, keeping the settings, and to install again.

A silent setup without `/UPDATE` shows no messages; its exit code tells the reason:

| Code | Meaning |
|---|---|
| 0 | Installed |
| 1 | Cancelled by the user |
| 2 | The running app did not close or could not be checked, or NSIS stopped the installation itself |
| 3 | The new executable could not be written |
| 4 | The installed executable is in use, or a leftover backup could not be resolved |
| 5 | The new executable could not be activated |
| 6 | Uninstall: the program is still running |
| 7 | Support files, shortcuts, the uninstaller or the registration could not be written |
| 8 | The new version failed its startup check, did not start or did not show its tray |
| 9 | Unsupported Windows version or processor |
| 10 | A newer version is installed |

`uninstall.exe` starts a copy of itself and ends at once; run it with `_?=<installation folder>` as the last argument to get the exit code.

The rollback covers application activation, **not** user screenshots or settings. Users should retain backups of personal data independently. Successful updates remove the rollback executable. Uninstall always removes the program, its downloaded updates and the temporary upload and drag copies in `%TEMP%\isolmaSS`, then asks whether to also remove your settings, Cloudflare connection keys and logs (the default is No). Saved screenshots and the Worker in your Cloudflare account are never touched, so existing links stay online until they expire; the prompt says so and how to manage or remove them. A Windows PrintScreen setting changed by `--fix-printscreen` or in Settings also stays; the [guide](docs/GUIDE.md#install-and-uninstall) tells how to restore it.

## Cloudflare deployment

The source release tag contains `cloudflare/` (a Worker with SQLite Durable Object storage). The Windows app explicitly requests `workers-scripts.write` and `memberships.read` from the publisher's verified Public OAuth client. Before publication, ensure both are configured as required scopes on that client and that the client is **public**: a private client can only be authorized by members of its own account, and other users then fail (for example with `HTTP 403` on the Workers subdomain check); the code is exchanged on the user's computer and installation targets only the account the user authorizes and selects. GitHub login, R2/D1 activation, secret pasting and a custom domain are unnecessary. `release.bat` and the updater do **not** touch Cloudflare resources; each account owner explicitly authorizes installation. See the [Worker API](docs/CLOUDFLARE.md#worker-api). `ss.isolmaz.com` is a static site maintained outside this repository and hosts no screenshots. It reads the latest release when it is built and is deployed by hand from its own repository, so deploy it again after publishing a release.

Local Worker tests, Rust tests and a signed package are **not** proof that Cloudflare accepts a real installation in another account. Before a release that changes setup or the Worker, install and upload with a real account; if that finds a defect, publish a corrected new version instead of replacing signed assets.

## Verification boundaries

```powershell
powershell -ExecutionPolicy Bypass -File scripts\check.ps1
```

The script runs `cargo fmt --check`, Clippy with `-D warnings` and `node --check cloudflare/worker.mjs`; tests do not run locally. GitHub Actions runs the complete test suite on every push to `main` and the tests of the changed and dependent modules on pull requests. Before tagging or packaging, run the **Release check** workflow (`release-check.yml`, Actions › Run workflow) on the release commit on `main` and require both it and the `main` CI run of that commit green. It runs the full test suite, requires 100% line coverage and runs the Worker tests and coverage. It also runs on `v*` tag pushes. The coverage gate leaves out the files in `scripts/coverage-exclude.txt`: window and system code that needs a desktop, a user or the internet. No automated check covers all of it, so work through the manual checks in the [guide](docs/GUIDE.md#build-and-command-line) before a release.

The `installer` job of the CI workflow compiles `installer.nsi` with the unsigned executable of that run and executes `scripts/installer-test.ps1` on the runner: silent installation, reinstallation, update, a refused older version, recovery from leftover backups, rollback of a version that fails its startup check, and uninstallation. The installer is only a test object and is not uploaded. GitHub Actions never signs or publishes a release: every release is built and verified on the publisher's machine.

The full interactive `--smoke-test` requires a disposable desktop because it captures the active screen and replaces the clipboard; it compiles a temporary installer without running it and removes it afterward. It exercises shortcuts, capture, editing, clipboard, PNG export, finding the window under the pointer and the tray, but opens no settings, Cloudflare, upload card or pin window and installs no update. `--verify-update PATH` is safe for a local installer and matching `.exe.sig` sidecar: it checks file version and the pinned signature without executing the installer. Test the installer and updater rollback with an isolated Windows profile or VM: `scripts\installer-test.ps1 -Force` replaces and removes the installation of the current user. The release and its source tag share one version in this repository; the release notes record the artifact hashes.
