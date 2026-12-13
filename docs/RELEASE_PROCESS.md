# Release Process

This repository uses a two-stage GitHub Actions pipeline.

## 1. Continuous integration

Every push to `main`, every pull request targeting `main`, and manual
workflow dispatch runs `.github/workflows/ci.yml`.

Required checks:

- npm dependency installation from the lockfile (`npm ci`)
- TypeScript typecheck
- Vite production build
- Rust tests using the committed Cargo lockfile
- Windows NSIS and MSI bundle build

A green CI run validates the current source; it does not publish a public release.

## 2. Official releases

A release is published only when a semantic-version tag is pushed:

```powershell
git tag v0.1.0
git push origin v0.1.0
```

Before tagging, update the version consistently in:

- `package.json`
- `src-tauri/tauri.conf.json`
- `src-tauri/Cargo.toml`

The release workflow verifies the tag against `tauri.conf.json` and verifies
that the frontend and Tauri versions match. It then reruns the quality gates,
builds the Windows NSIS and MSI installers, generates a release manifest and
SHA-256 checksums, and publishes the assets as a GitHub Release in
`Trobikus/grimoire-launcher-releases`.

The workflow deliberately does not publish a release if a build, test,
version check, or required asset validation fails.

## 3. Required GitHub Actions secrets

The private source repository uses these exact repository-secret names:

| Secret name | Purpose | Current integration status |
| --- | --- | --- |
| `RELEASES_TOKEN` | Authorizes publishing releases to `Trobikus/grimoire-launcher-releases` | Read by `.github/workflows/release.yml` |
| `TAURI_SIGNING_PRIVATE_KEY` | Private key for signing Tauri updater artifacts | Read by the release build to sign updater artifacts |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Password protecting the Tauri updater private key | Read by the release build to sign updater artifacts |

Create each secret directly in GitHub under:

`Trobikus/grimoire-launcher` → Settings → Secrets and variables → Actions → Repository secrets.

For `RELEASES_TOKEN`, create a fine-grained personal access token restricted to
`Trobikus/grimoire-launcher-releases`, with **Contents: Read and write** permission.

The two `TAURI_SIGNING_*` secrets sign the updater artifacts. The matching
public key is stored in `src-tauri/tauri.conf.json` (`plugins.updater.pubkey`).
If the private key is lost, installed launchers can no longer accept updates,
so keep a secure backup. Never commit secrets, place their values in workflow
files, or send them in chat.

## 4. Public release repository

The public repository is a distribution endpoint. Release binaries are
attached to GitHub Releases rather than committed to the Git history.
The repository's `main` branch remains small and contains distribution
documentation.

Every release also contains `latest.json` and the updater signatures (`*.sig`).
The launcher checks
`https://github.com/Trobikus/grimoire-launcher-releases/releases/latest/download/latest.json`
on start and every 6 hours, offers the update in a banner and installs it only
if the signature matches the embedded public key. Updates are blocked while a
game is running or being installed.

## 5. Signing and trust

SHA-256 checksums are generated for every published installer. They detect
accidental corruption but are not a cryptographic publisher signature.

Updater artifacts are signed with the Tauri updater key. No Windows
Authenticode certificate is used yet. Add those only as a separate, explicitly
configured security step. Never store private signing keys in the repository.
