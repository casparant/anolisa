# Personal cosh distribution

[中文](README_zh.md)

Use the ANOLISA CLI from [casparant/anolisa](https://github.com/casparant/anolisa)
to manage the `cosh-ng` component. Run `cosh` to start the shell. The personal
build supports native agy conversations and live `/harness` switching.

## Install for the current user

The fork adds per-component sources and explicit rollback. Use a regular
user account. First check for existing commands in `~/.local/bin` and move
any conflicting personal installations aside. The macOS binaries are not
notarized. The checksum file detects download errors and comes from the
same release.

```bash
tag=cosh-caspar-v0.31.0-2
base="https://github.com/casparant/anolisa/releases/download/$tag"
case "$(uname -s)" in Darwin) os=macos ;; Linux) os=linux ;; esac
case "$(uname -m)" in arm64|aarch64) arch=aarch64 ;; x86_64) arch=x86_64 ;; esac
file="anolisa-$os-$arch.tar.gz"
(
  set -e
  tmp=$(mktemp -d)
  cd "$tmp"
  curl -fLO "$base/$file"
  curl -fLO "$base/SHA256SUMS"
  awk -v f="$file" '$2 == f' SHA256SUMS | shasum -a 256 -c -
  mkdir -p "$HOME/.local/bin"
  tar -xzf "$file" -C "$HOME/.local/bin" anolisa
)
export PATH="$HOME/.local/bin:$PATH"
anolisa rollback --help
```

Run `anolisa list` once to initialize the default repository configuration
if necessary. Add the following table to `~/.config/anolisa/repo.toml` with
the default raw backend. Preserve the existing backend definitions.
An explicit `install --repo` takes precedence.

```toml
[raw_sources]
cosh-ng = "https://raw.githubusercontent.com/casparant/anolisa/cosh-caspar-index/v1"
```

```bash
anolisa install cosh-ng
anolisa status cosh-ng
anolisa doctor cosh-ng
cosh --version
cosh agent list
```

## Manage versions

Choose the command for the desired operation. A rollback without a pin
selects the highest compatible release below the installed version.
Rollback requires access to the configured index and archive. It changes
component files only. Conversations and harness settings stay in place.

```bash
anolisa update cosh-ng
anolisa --dry-run rollback cosh-ng
anolisa rollback cosh-ng
anolisa rollback cosh-ng --to 0.31.0-caspar.1
anolisa uninstall cosh-ng
```

Use the fork release assets to update the CLI itself. The official
`anolisa update self` channel does not carry the fork extensions.

## Publish

Sync upstream into `personal/cosh-next`, validate the candidate and
fast-forward `personal/cosh`. Push a fresh tag such as
`cosh-caspar-v0.31.0-3` for version `0.31.0-caspar.3`. The workflow builds
and tests the CLI and raw packages on macOS and Linux for aarch64 and
x86_64. After publishing the prerelease, it appends the verified package
locations and SHA-256 digests to the `cosh-caspar-index` branch. Keep old
entries and assets available for rollback.
