# Releases through OpenArtifact

`dk2b` is an example producer for the shared publisher in
[house-of-vanity/arch_repo](https://github.com/house-of-vanity/arch_repo).
Projects build their own packages. One publisher imports completed GitHub
releases and publishes Arch packages and the signed Windows WinGet catalog.
The producer needs no OpenArtifact token, cross-repository PAT, or signing key.

## What happens on a tag

1. Push `vMAJOR.MINOR.PATCH` or `vMAJOR.MINOR.PATCH-rcN` to the GitHub mirror
   `house-of-vanity/dk2b`. Its commit must belong to the default branch.
2. The release workflow builds Windows x64 and Arch x86_64 with the version from
   the tag, including RC suffixes. No version commit is made.
3. Both builds must pass before the draft GitHub Release receives all assets
   and SHA256SUMS and becomes public. RC tags create prereleases.
4. The shared publisher checks registered projects every five minutes. It
   validates the required files and publishes both platforms through OIDC.
5. The producer's final CI job waits for a public completion receipt matching
   this repository, tag, and GitHub release ID. It succeeds after both pacman
   and WinGet publication have been verified.

GitHub scheduling can be delayed. A wait timeout fails CI instead of claiming
publication succeeded. After correcting a publisher failure, rerun the final job
or invoke the central publisher manually for the repository and tag. Rebuilding
is unnecessary. Example receipt:

```text
https://repo.hexor.cy/repos/raw/hexor-winget/release-receipts/house-of-vanity/dk2b/v0.1.0.json
```

## One-time setup

Merge the [shared publisher change](https://github.com/house-of-vanity/arch_repo/pull/2)
before the first dk2b tag. Commit and sync the homelab OpenArtifact changes in
`k8s-ng/apps/openartifact/winget-publisher.yaml` and `apply-sso.py`.
The shared OIDC trust pins the publisher repository ID, owner ID, main branch,
and exact workflow. It accepts scheduled and manual publisher runs and exchanges
GitHub identity for a short-lived token. The publisher retains its existing
`WINGET_PFX_BASE64` and `WINGET_PFX_PASSWORD` secrets for signing the shared source.

The existing destinations are `hexor-pacman` (hosted pacman) and `hexor-winget`
(raw). The added pacman permission permits only registered `dk2b`, `tsunagi`, and
`tsunagi-gui` package paths with read/write and no delete or admin rights.
The earlier producer-specific `github-dk2b-release` trust is unused by this flow.

Enable Actions in the mirror and allow `contents: write` for GitHub Releases.
GitHub supplies `GITHUB_TOKEN` automatically. No custom secret is needed in dk2b
for desktop releases. The separate report-server DockerHub workflow still uses
its existing `DOCKERHUB_USERNAME` and `DOCKERHUB_TOKEN` secrets.

## Register another project

Keep build commands and packaging in that project's repository. Register its
public GitHub repository in the publisher's `publisher/projects.json`:

```json
{
  "your-owner/your-app": {
    "pacman_repository": "hexor-pacman",
    "pacman": [
      {
        "asset": "your-app-{arch_version}-1-x86_64.pkg.tar.zst",
        "package": "your-app",
        "architecture": "x86_64"
      }
    ]
  }
}
```

Add matching Windows metadata and the installer URL template to
`winget/packages.json`. Use dk2b's portable executable or Tsunagi's Inno Setup
installer as examples. Extend homelab's pacman permission to the new package
identity and architectures. No new publishing logic, PAT, or duplicated signing
secret is required for projects using the existing destinations.

Attach the registered filenames to GitHub Releases and copy the final
`Confirm OpenArtifact publication` job from this repository, retaining the
pinned shared-action commit. Registry entries are the allowlist: a release cannot
choose arbitrary package identities or destinations. The publisher README
explains optional RC destinations, allowed epochs, and limits.

## Outputs and installation

Each GitHub Release contains a Windows EXE, portable ZIP, Arch `.pkg.tar.zst`,
and SHA256SUMS. The ZIP includes README and the embedded Phosphor font license.
There is no root application license yet; WinGet says `License not specified`.

The Arch package installs `/usr/bin/dk2b` and a desktop launcher with GTK, tray,
X11, Wayland and xdotool dependencies. Arch version `0.1.0rc1` sorts before
`0.1.0`; the application retains `0.1.0-rc1`. Stable and RC packages share the
configured repository by default. A future-version RC can become the latest
package. Use a separate authorized testing destination in the registry if needed.

After trusting the repository signing key, add to `/etc/pacman.conf`:

```ini
[hexor-pacman]
SigLevel = Required
Server = https://repo.hexor.cy/repos/hexor-pacman/os/$arch
```

For Windows, follow the certificate trust instructions in the
[Hexor source setup](https://github.com/house-of-vanity/arch_repo#windows-setup-with-winget),
then run:

```powershell
winget install --source hexor --id Hexor.Dk2b --exact
```

## Retry and verification

Published files are immutable. Reruns preserve release assets and accept an
existing OpenArtifact package only when its bytes match. Receipts are written
after both platforms are verified. Partial publication is retried without
deleting other packages or dropping earlier WinGet manifests. One shared
publisher serializes catalog updates across projects.

Local checks cover release metadata, publisher fixtures and script syntax.
The publisher PR also builds and verifies a signed test WinGet source on Windows
without writing to production. End-to-end dk2b publication requires the homelab
sync, merged publisher, and the first real GitHub release.
