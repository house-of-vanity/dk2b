# Releases through OpenArtifact

The producer builds Windows x64, the split Arch x86_64 packages, and the
macOS Apple Silicon DMG. All three are published as release assets on the
GitHub mirror. Arch and macOS are then published directly to OpenArtifact
through dedicated short-lived OIDC tokens. No shared publisher trigger,
catalog signing key, or long-running Arch Repo wait job is needed for either.

## What happens on a tag

1. Push `vMAJOR.MINOR.PATCH` or `vMAJOR.MINOR.PATCH-rcN` to the GitHub mirror
   `house-of-vanity/dk2b`. Its commit must belong to the default branch.
   When pushing through the Gitea origin, publish the branch first and wait
   until the GitHub mirror contains the commit before publishing the tag.
2. The release workflow builds Windows x64, Arch x86_64 and macOS arm64 with the
   version from the tag, including RC suffixes. No version commit is required.
3. All three builds must pass before the draft GitHub Release receives all
   assets and SHA256SUMS and becomes public. RC tags create prereleases.
4. Separate post-release jobs download the exact released Arch packages or
   DMG, verify SHA256SUMS and publish those canonical bytes directly. Arch
   publication also checks that the server-generated pacman index exposes
   all three packages. A raw registry authentication failure cannot block
   the GitHub release or the other direct publication.
5. The Windows installer remains available as a GitHub Release asset.
   WinGet catalogue publication is separate. The updated
   `house-of-vanity/arch_repo` publisher registers dk2b as WinGet-only and
   discovers the released Windows installer independently of the three Arch
   packages. Publish the compatible publisher branch to its default branch
   before the dk2b tag. The separate Windows publication job dispatches
   the exact tag and waits for the signed catalogue receipt. The dedicated
   new_winget_package event does not launch the legacy Arch Pages updater.

## One-time setup

Enable Actions on the GitHub mirror. GitHub supplies its own release token.
The separate report-server workflow tests the WASM and native receiver, then
publishes SHA and release tags to `ghcr.io/house-of-vanity/dk2b-reports`.
Docker Hub publication remains enabled when `DOCKERHUB_USERNAME` and
`DOCKERHUB_TOKEN` are configured. A missing Docker Hub secret no longer
prevents building and validating the image. See rust/reports-server/README.md.

The HomeLab deployment generates the dedicated dk2b OIDC policies from
k8s-ng/apps/openartifact/policies/github-release-publishers.json during
OpenArtifact PostSync. Merge the corresponding HomeLab change and wait for its
Argo CD sync to succeed before pushing the dk2b release tag. The registry entry
pins this GitHub repository ID and owner ID. For ordinary new Arch projects,
a repository name and ID suffice; dk2b explicitly lists its three package names.

These producer-side manifests are reference outputs, not additional files to
install alongside the generated policies:

- [Arch policy reference](../packaging/arch/openartifact-policy.yaml) grants
  github-dk2b-arch-publish read/write access only to the three split x86_64
  package names in hexor-pacman and hexor-pacman-rc, plus read-only access to
  the matching package indexes.
- [macOS policy reference](../packaging/macos/openartifact-policy.yaml) grants
  github-dk2b-binaries-publish read/write access only to the dk2b macOS DMG
  and checksum paths in binaries.


Both policies pin the GitHub repository and owner IDs, release workflow,
tag trigger, audience and hosted runner. HTTP 401 during the OIDC exchange
indicates a missing or nonmatching policy; rerun the affected publication job
after correcting it. The canonical files remain available on GitHub in the
meantime. No static OpenArtifact token or PAT is required.

## Outputs and installation

Each GitHub Release contains a Windows installer (`dk2b-setup-VERSION-x86_64.exe`),
a standalone EXE, portable ZIP, macOS Apple Silicon DMG (`buddy-VERSION-macos-arm64.dmg`),
three Arch `.pkg.tar.zst` packages, and SHA256SUMS.
On Windows and macOS these ship the combined `buddy` host with both Dota 2 and
Ravenswatch plugins. The Windows installer offers both plugins as components
(enabled by default) and writes the selection to `plugins.txt`; the portable
build and the macOS `.app` bundle without `plugins.txt` load both.
The macOS DMG contains `Buddy.app` and an `Applications` symlink for drag-and-drop
installation, and is also uploaded directly to the OpenArtifact `binaries` raw
repository (`dk2b/TAG/macos-arm64/`).
CI checks out `house-of-vanity/mod-ravenswatch-buddy` at the integration
commit recorded in [buddy/ravenswatch-revision.txt](../buddy/ravenswatch-revision.txt)
(upstream Ravenswatch v0.4.1) next to this repository. Push that exact commit
to the integration fork before publishing the Buddy tag.
The ZIP, DMG and installer include README and all embedded fonts' license notices.
There is no root application license yet; WinGet says `License not specified`.

The Windows installer stores its Vulkan layer as
`dk2b_vulkan_layer-VERSION.dll`. The app prefers that release's versioned file;
portable ZIPs still use `dk2b_vulkan_layer.dll`. Release DLLs are immutable, so
reinstalling does not overwrite a file held open by Dota. An already running game
keeps its loaded layer until exit; its next launch uses the manifest registered
by the updated app. The installer does not terminate Dota. Older installers that
replace the unversioned DLL require closing Dota before choosing Try again.
CI verifies both an upgrade alongside a locked legacy DLL and a same-release
reinstall with the versioned DLL locked.

The Windows installer installs per user without elevation, registers dk2b in
Start menu search and Installed apps, and provides a proper uninstaller.
The optional desktop shortcut, Start menu entry, EXE, application window and tray
share the same application icon and `cy.hexor.dk2b` identity. The desktop header
shows `v` plus Cargo's package version beside the application name.

Arch publishes exactly three packages. The current Buddy host statically
links the integrations; the game packages independently enable their
registration and install game-specific assets rather than separate executable
plugin libraries.

- `dk2b-buddy`: `/usr/bin/buddy`, shared icons, desktop integration, licenses,
  and a marker for package-managed plugins. It does not activate either game.
- `dk2b-dota2`: Dota 2 marker, Vulkan layer, and legacy `dk2b` CLI symlink.
  It depends on the exact matching Buddy base package and replaces the old
  standalone `dk2b` package (legacy users migrate to Dota only).
- `dk2b-ravenswatch`: Ravenswatch marker, with an exact matching Buddy base
  dependency. It does not activate Dota 2.

Install one or both game packages; the base is pulled in automatically.
Removing a game package leaves the other game unchanged. Arch version
`0.1.1rc1` sorts before `0.1.1`; the application retains `0.1.1-rc1`.
Prereleases go directly to `hexor-pacman-rc`; stable releases go directly
to `hexor-pacman`.

After trusting the repository signing key, add to `/etc/pacman.conf`:

```ini
[hexor-pacman-rc]
SigLevel = Required
Server = https://repo.hexor.cy/repos/hexor-pacman-rc/os/$arch
```

Then choose one or both games, for example:

```bash
sudo pacman -S dk2b-dota2
sudo pacman -S dk2b-ravenswatch
```

For Windows, download the installer from the tagged GitHub Release or use the
[Hexor WinGet source](https://github.com/house-of-vanity/arch_repo#windows-setup-with-winget)
after the independent signed catalogue publisher has completed. For RC5,
verify availability explicitly:

```powershell
winget source update --name hexor
winget show --source hexor --id Hexor.Dk2b --exact --version 0.1.1-rc5
```

A successful GitHub Release alone does not establish WinGet availability.

The application data directory is outside the installation directory and is not
deleted by the new uninstaller.

## Retry and verification

Published files are immutable. Reruns preserve release assets and accept
existing OpenArtifact files only when their checksums match. If direct Arch
publication fails after a partial upload, rerun only that job: already present
identical packages are reused and the pacman index is verified again. No shared
catalogue rebuild is triggered.

Platform builds run regression tests before publishing. Windows
also verifies a real per-user install, Start menu registration, executable metadata
and uninstall on the disposable runner; Arch installs the base alone, each plugin separately and both together, checks
exact dependency metadata and runtime registration, then validates its desktop launcher,
AppStream metadata and Vulkan layer. macOS mounts the built
DMG read-only and verifies the Applications link, arm64 executable, bundle
metadata, code signature, bundled resources and both enabled plugins. The app is ad-hoc signed,
not Developer ID signed or notarized; macOS security prompts may remain.

Local checks cover release metadata, publisher fixtures and script syntax.
End-to-end direct Arch and macOS publication requires the HomeLab policy sync
and a real tagged GitHub release. The pinned integration-fork commit must
already be pushed to its GitHub repository before this release starts.

### Recording storage v3

0.1.1 uses schema version 3 for Dota's SQLite recorder. The append-only
packet metadata and IDs stay unchanged; settled packets are stored in
versioned, checksum-checked Buddy Zstandard blocks (up to 64 packets).
The connection-local `gsi_packets_read` view exposes exact JSON to existing
replay/AI/export readers. New recordings pack in the background, and
existing uncompressed rows remain readable without automatic migration.
The report receiver uses the exact same block codec on PostgreSQL, while
the existing authenticated Iroh report envelope remains interoperable.
The completed-match analytics index is versioned and invalidated by new
packets, plans or indexed combat observations. A cold review shows the
selected snapshot immediately while computing its index separately.

Keep a backup before upgrading a production archive. An older executable
that supports only schema v2 refuses v3 rather than guessing the format.
To downgrade, restore its corresponding pre-upgrade backup, not the
compressed database. Do not automatically delete or migrate legacy rows
as part of package installation.

### Windows Installer publication

The release workflow includes a distinct `winget-publication` job. As in
Tsunagi, it dispatches the canonical published release (using the dedicated
`new_winget_package` event) to the existing
`house-of-vanity/arch_repo` workflow using `ARCH_REPO_TOKEN` (fine-grained
Contents: write permission on arch_repo). The signing certificate and
OpenArtifact OIDC identity remain exclusively in the serialized catalog
publisher. The job waits for the exact release ID's signed WinGet receipt;
a missing token or failed publication is visible as a failed job rather
than a green release with no package.

If the producer token needs restoring, set the same type of secret used
by Tsunagi; do not copy the WinGet signing certificate to the producer.
The owner can also dispatch directly from an authenticated terminal:

```sh
gh workflow run publish-winget.yml -R house-of-vanity/arch_repo -f repository=house-of-vanity/dk2b -f tag=v0.1.1
```
