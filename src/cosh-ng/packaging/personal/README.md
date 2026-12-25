# Personal cosh distribution

This is the personal channel of [casparant/anolisa](https://github.com/casparant/anolisa).
It includes native agy conversations and live `/harness` switching.
The upstream workspace version stays unchanged. Personal tags use
`cosh-caspar-v0.31.0-1` and installed builds use `0.31.0-caspar.1`.

## Install

You need Bash, curl and Python 3.9 or later on macOS or Linux.
Use a regular user account. Choose a personal prerelease, check its source,
then download the manager and checksum list. For the first release:

```bash
tag=cosh-caspar-v0.31.0-1
base="https://github.com/casparant/anolisa/releases/download/$tag"
curl -fLO "$base/coshctl"
curl -fLO "$base/SHA256SUMS"
grep '  coshctl$' SHA256SUMS | shasum -a 256 -c -
python3 coshctl install --version 0.31.0-caspar.1
export PATH="$HOME/.local/bin:$PATH"
coshctl status
cosh --version
```

The manager checks SHA-256 against the same release. This detects damaged
downloads. It does not independently authenticate the publisher.
macOS binaries are not notarized. To build locally with Rust stable and
the system developer tools, use a clean checkout matching the release:

```bash
git clone --depth 1 --branch "$tag" https://github.com/casparant/anolisa.git cosh-source
python3 coshctl install --version 0.31.0-caspar.1 --source "$PWD/cosh-source"
```

The source option builds the four Rust programs in the version directory.
It takes the launcher, manager and static resources from the release.
You can remove the checkout after installation.

## Update or roll back

```bash
coshctl upgrade
coshctl list
coshctl rollback
coshctl rollback 0.31.0-caspar.1
```

Updates select the highest personal revision for your OS and architecture
among the 100 most recent GitHub releases. For a local build, check out the
new tag and use `coshctl upgrade --source /path/to/checkout`. For offline
installation or upgrade, replace `--version VERSION` with
`--archive /path/to/cosh-ng-VERSION-OS-ARCH.tar.gz` and keep the matching
`SHA256SUMS` beside it. Revision zero is reserved for local fallback builds.

The manager installs under `~/.local/opt/cosh-caspar/versions` and switches
`current` after checking the files and starting the launcher and Gateway.
The next Shell sees the new build. Existing processes keep running.
`rollback` selects the previous installation without network access. It
does not revert configuration, conversations, login shells or system
services. Keep previous versions available to running terminals.
Set `COSHCTL_PREFIX` consistently to use a different user prefix.
The manager refuses to replace unrelated commands in `bin`.

## Maintain the channel

Keep `main` synchronized with the official upstream. Merge selected upstream
changes into `personal/cosh-next`, run the affected cosh tests and build a
candidate from the repository root with Python 3.11+:

```bash
python3 src/cosh-ng/packaging/personal/package.py 2 --output dist/candidate
COSHCTL_PREFIX="$PWD/dist/trial" python3 dist/candidate/coshctl install --archive dist/candidate/*.tar.gz
```

After validation, fast-forward `personal/cosh` to the candidate. Push a new
tag pointing at that commit. Never move a published tag.

```bash
git push casparant personal/cosh-next personal/cosh
git tag -a cosh-caspar-v0.31.0-2 personal/cosh -m 'Personal cosh 0.31.0-caspar.2'
git push casparant refs/tags/cosh-caspar-v0.31.0-2
```

The fork-only workflow builds and smoke-tests the native macOS and Linux
ARM64 and x86_64 packages. The publishing job needs all four packages and
creates a GitHub prerelease. If a job fails, inspect its logs before
retrying. A source fix requires a new revision.
