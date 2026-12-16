# Releasing ALG

## Steps

1. Set the version in two places: `version` in the root `Cargo.toml`, and `npm version <x.y.z> --no-git-tag-version` in `app/`. Run `cargo check` so that `Cargo.lock` follows, and commit. `scripts/release` stops if the two differ.
2. Run `scripts/check.ps1`.
3. Run `scripts/release.ps1` (or `scripts/release.sh`) from a clean tree. The files for this platform go to `target/release-artifacts/v<version>/`:
   - the installers: on Windows `…-setup.exe` (NSIS, for one user, no admin prompt) and `.msi` (for the whole machine); on macOS a `.dmg`; on Linux `.deb`, `.rpm` and `.AppImage`
   - the CLI alone: `alg-cli-<version>-<target>.zip` or `.tar.gz`
   - `THIRD-PARTY-NOTICES-<target>.txt`
   - `SHA256SUMS`
4. Install and try it.
5. Push `main` and test the release workflow without a tag: on GitHub, Actions → Release → **Run workflow** (or `gh workflow run release.yml`). It builds everything and keeps the files as the run's `release-all` artifact.
6. To publish, push the tag:

   ```
   git tag v<version>
   git push origin v<version>
   ```

   `.github/workflows/release.yml` builds the same files on Windows, macOS and Linux and puts them into a **draft** GitHub Release. Check the draft, edit its notes and publish it. Nothing is public as a release until then.

## Unsigned builds

Releases are not signed yet.

- **Windows:** SmartScreen may say "Windows protected your PC". Choose **More info → Run anyway**. Windows' ransomware protection (Controlled folder access), if it is on, may also block saving into protected folders until ALG is allowed there.
- **macOS:** the app is blocked at first. Allow it under System Settings → Privacy & Security → **Open Anyway**.
- Anyone can compare a download with `SHA256SUMS`: `Get-FileHash <file>` or `sha256sum -c SHA256SUMS`.

## Switching signing on

**Windows.** Tauri runs `app/scripts/sign.ts` on each binary and installer, and the release script runs it on the CLI. It runs the command in the environment variable `ALG_SIGN_COMMAND`, a JSON array in which `"%1"` stands for the file. For example, with a certificate in the Windows certificate store:

```json
["signtool", "sign", "/sha1", "<thumbprint>", "/fd", "sha256", "/tr", "http://timestamp.digicert.com", "/td", "sha256", "%1"]
```

Azure Trusted Signing works the same way, with its own signing tool as the command. In the release workflow the variable comes from the repository secret `ALG_SIGN_COMMAND`; the tool's own credentials need their own secrets and a step that installs the tool.

**macOS.** Signing and notarising need an Apple Developer account. Tauri reads the certificate and account from `APPLE_*` environment variables (see Tauri's macOS signing guide); add them to the build step.
