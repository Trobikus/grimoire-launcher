# CI/CD Overview

## Repository roles

- `Trobikus/grimoire-launcher`: private application source and workflows.
- `Trobikus/grimoire-launcher-releases`: public release distribution.

## Release contract

| Event | Checks/build | Publishes |
| --- | --- | --- |
| Push to `main` | TypeScript, frontend, Rust tests, Windows bundles | Nothing |
| Pull request to `main` | TypeScript, frontend, Rust tests, Windows bundles | Nothing |
| Push tag `vX.Y.Z` | Version validation, all quality gates, Windows installers | Public GitHub Release |

## Current platform scope

The initial pipeline explicitly targets Windows x64 because the current
launcher configuration and documented installer outputs are Windows NSIS
and MSI. macOS and Linux release jobs must be added with their own runners,
packaging validation, and platform-specific acceptance tests before those
platforms are advertised as supported release targets.

## Security boundaries

- Workflow permissions default to read-only.
- Cross-repository publication uses the `RELEASES_TOKEN` repository secret.
- Tauri updater signing secrets use the exact names `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`; they remain unused until updater support is implemented.
- No credentials are stored in source control.
- Release tags must exactly match the application version.
- Installer checksums and a machine-readable release manifest accompany
  every published release.
- A failed release job does not create a public release.

## Not yet implemented

- Tauri self-update plugin, update endpoint and updater signature verification.
- Windows Authenticode signing.
- macOS and Linux release builds.
- Automated end-to-end installation and upgrade tests.
