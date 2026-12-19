# Publishing to winget and Homebrew (not done yet: needs Jon's yes)

Both files are ready for the first release that has the new install scripts (`install-windows.ps1` and `uninstall-windows.ps1` inside `hekaton-windows-x64.zip`, and `voice.sh`, `uninstall.sh` and the ear inside `hekaton.app`).

## winget

1. Put the release version in all three files under `manifests/b/Basecut/Hekaton/<version>/` (folder name, `PackageVersion`, `InstallerUrl`).
2. Put the SHA-256 of `hekaton-windows-x64.zip` from the release's `SHA256SUMS.txt` in `InstallerSha256`.
3. Check: `winget validate --manifest packaging/winget/manifests/b/Basecut/Hekaton/<version>`.
4. Publish: a pull request to github.com/microsoft/winget-pkgs adding that folder (or `wingetcreate submit`). Microsoft's checks run a real install in a sandbox; the first review can take days.

winget unpacks the zip and runs `hekaton.exe install --quiet`, which runs `install-windows.ps1` from the same folder with no download and no questions. The person then runs `hekaton acknowledge` for the notice and questions. `winget uninstall Basecut.Hekaton` uses the Installed apps entry the script writes.

## Homebrew

The main Homebrew list only takes apps signed with a Developer ID and notarized. Until then, a tap of Basecut's own:

1. Make the repository github.com/BasecutApp/homebrew-hekaton with `Casks/hekaton.rb` copied from `packaging/homebrew/hekaton.rb`.
2. Fill in `version` and `sha256` (SHA-256 of `hekaton-macos.zip`).
3. People install with `brew install basecutapp/hekaton/hekaton`.
