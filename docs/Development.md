# Development

This guide covers local development for BoogieBox.

## Requirements

### Windows (full stack)

- Windows
- Git
- Node.js
- Rust and the MSVC toolchain
- WebView2 runtime
- FFmpeg and FFprobe
- Semgrep
- Optional: Python for BoogieMix deep analysis
- Optional: Inno Setup for installer builds

Run `setup-dev.bat` from the repo root to install or verify the common development prerequisites.

### Linux (server only)

- Rust toolchain (`rustup`)
- Node.js and npm (for the React client build)
- FFmpeg and FFprobe (bundled automatically by `build-server-rust.sh`)
- Optional: Python 3.10+ for BoogieMix deep analysis (`python3.12` / `python3.11` etc. from your distro)

## Install Dependencies

```bat
npm run install:all
```

The root `npm install` installs repo-level tooling. The client and Tauri desktop shell have their own package manifests under `client/` and `desktop/`.

## Run In Development

Windows:

```bat
dev.bat
```

Linux:

```bash
./dev.sh
```

Both prefer a matching Rust release server (`Releases\boogiebox-VERSION-win-rs\` on Windows, `Releases/boogiebox-VERSION-linux-rs/` on Linux), start it with development configuration, then start the Vite client when Node tooling is available. `dev.sh` mirrors `dev.bat`.

## Build

### Windows

Build the Rust standalone server release:

```bat
build-server-rust.bat
```

Build only the Rust server release folder without an installer:

```bat
build-server-rust.bat --no-installer
```

Build, then run the Playwright UI release suite against that build (combines with the other flags):

```bat
build-server-rust.bat --e2e
build-server-rust.bat --no-test --no-installer --e2e
```

Build the desktop shell:

```bat
build-desktop.bat
```

Build the desktop shell release folder without an installer:

```bat
build-desktop.bat --no-installer
```

### Linux

Build the Rust standalone server release folder (auto-downloads static FFmpeg on first run):

```bash
./build-server-rust.sh
```

Build without smoke test:

```bash
./build-server-rust.sh --no-test
```

Build and run a smoke probe:

```bash
./build-server-rust.sh --smoke
```

Build and run the Playwright UI release suite against that build:

```bash
./build-server-rust.sh --e2e
```

Output is placed in `Releases/boogiebox-VERSION-linux-rs/`.

## Verification

After code changes, run:

```bat
npm test
npm run lint
npm run security:semgrep
cargo clippy --manifest-path server-rs/Cargo.toml --all-targets --all-features -- -D warnings
```

### UI release suite

Browser end-to-end tests in `e2e/` drive the packaged server from `Releases/boogiebox-VERSION-*-rs` against a
generated music library in a throwaway folder (`tmp/e2e-run/`). Run them before publishing a release:

```bat
npm run e2e:install                 :: once: Playwright's Chromium
build-server-rust.bat --e2e         :: build + suite in one step
npm run e2e                         :: suite only, against the existing build for VERSION
npm run e2e:report                  :: HTML report with traces and videos of failures
```

`npm run e2e` checks that Playwright and Chromium are installed first and prints the install command if not.
Set `BOOGIEBOX_E2E_STRICT_VERSION=1` to fail when the `VERSION` build is missing instead of testing the newest
release folder. Commands, options and coverage: `e2e/README.md`.

Useful focused Rust commands:

```bat
cargo test --manifest-path server-rs/Cargo.toml
cargo fmt --manifest-path server-rs/Cargo.toml --all --check
cargo check --manifest-path server-rs/Cargo.toml
```

## Versioning

If a code file changes, run:

```bat
npm run version:bump
```

Then keep these version fields aligned:

- `client/src/version.ts`
- `desktop/package.json`
- `desktop/src-tauri/tauri.conf.json`
- `desktop/src-tauri/Cargo.toml`
- Rust workspace metadata in `server-rs/Cargo.toml`

Docs-only changes do not require a version bump.

## Publishing A Release

Build first (`build-server-rust.bat`, `build-desktop.bat`; copy the Linux `tar.gz` into `Releases\` from the
Linux build), write `wip/WHATS-NEW-<version>.md`, commit and push, then:

```bat
publish-release.bat 0.9.132 --dry-run
publish-release.bat 0.9.132
```

It checks that every version file matches and the notes exist, that HEAD is pushed and the tag is new, that
the installers are in `Releases\`, and their signatures (a warning while code signing is paused;
`--require-signed` makes it fatal). It writes `Releases\v<version>\SHA256SUMS.txt`, asks, uploads everything
as a draft pre-release, publishes it only after every upload succeeded, checks every download link and
prints the two installer URLs for Partner Center. Other options: `--yes`, `--no-linux`, `--allow-dirty`,
`--no-store`. On Linux: `node scripts/publish-release.mjs <version>`.

Never delete a release whose installer a Store listing still points to.

## Database

BoogieBox creates and migrates SQLite during first-run setup. The database lives in the user-selected data folder. Packaged server installs store the database-folder locator at `%PROGRAMDATA%\BoogieBox\boogiebox-config.json`; development runs use the repo-root `boogiebox-config.json`.

Do not commit local database files, runtime config, logs, release output, temporary files, or dependency folders.

## Logs

**Windows:** Packaged server logs default to `%PROGRAMDATA%\BoogieBox\logs\boogiebox-server.log`.

**Linux:** The systemd service writes to `/var/lib/boogiebox/logs/boogiebox-server.log` (the unit sets `BOOGIEBOX_CONFIG_DIR=/var/lib/boogiebox`). A manual run with `BOOGIEBOX_CONFIG_DIR` set uses `<that folder>/logs`; otherwise logs go to a `logs` folder next to the executable.

The dated scan and deep-analysis debug logs are written to the same folder when turned on. Admins can read, search, follow and download all of them in **Settings → Logs** (secrets masked).

The server supports:

- `BOOGIEBOX_LOG_PATH`
- `BOOGIEBOX_LOG_DIR`
- `BOOGIEBOX_LOG_LEVEL`

## Linux Install

After building with `build-server-rust.sh`, use the bundled installer:

```bash
sudo ./Releases/boogiebox-VERSION-linux-rs/install/install.sh
```

This copies the binary and resources to `/opt/boogiebox/`, creates a `boogiebox` system user, installs the systemd unit, and prints the first-run setup URL.

When run interactively the installer will prompt whether to also install BoogieMix deep analysis. Pass `--with-boogiemix` to enable it non-interactively:

```bash
sudo ./Releases/boogiebox-VERSION-linux-rs/install/install.sh --with-boogiemix
```

BoogieMix setup requires Python 3.10+, an internet connection, ~2–5 GB of disk space, and 10–30 minutes. It auto-detects an NVIDIA GPU and installs CUDA PyTorch when available, otherwise installs the CPU build. Installer output is logged to `/var/lib/boogiebox/installer-boogiemix.log`.

To install or re-run BoogieMix setup manually after the initial install:

```bash
sudo -u boogiebox TORCH_HOME=/var/lib/boogiebox/model-cache/torch \
  bash /opt/boogiebox/resources/Services/boogiemix/python/bootstrap_env.sh \
  --prime-model
```

Additional bootstrap flags:

| Flag | Description |
|------|-------------|
| `--cpu-only` | Force CPU PyTorch even if an NVIDIA GPU is present |
| `--cuda` | Force CUDA PyTorch |
| `--force` | Delete and recreate the existing `.venv` |
| `--log <file>` | Append output to a log file |

The systemd service sets `TORCH_HOME=/var/lib/boogiebox/model-cache/torch` so the model cache persists in the data directory across updates.

Override the config path for non-system installs:

```bash
BOOGIEBOX_CONFIG_DIR=~/.config/boogiebox ./boogiebox-server
```

## Public Repo Hygiene

Keep public-facing docs free of private machine paths, personal credentials, local database paths, provider tokens, and machine-specific assistant state. Local runtime artifacts should stay ignored.
