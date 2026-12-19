# Homebrew cask for Hekaton. Prepared, not published: publishing needs Jon's yes.
# It is meant for a tap of Basecut's own (github.com/BasecutApp/homebrew-hekaton, file Casks/hekaton.rb):
#
#   brew install basecutapp/hekaton/hekaton
#
# The main Homebrew list only takes apps that are signed with a Developer ID and notarized, which
# the release is not yet (see .github/workflows/release.yml). Fill in version and sha256 (the
# SHA-256 of hekaton-macos.zip, from the release's SHA256SUMS.txt) for each release.
cask "hekaton" do
  version "0.7.0"
  sha256 "0000000000000000000000000000000000000000000000000000000000000000"

  url "https://github.com/BasecutApp/hekaton/releases/download/v#{version}/hekaton-macos.zip"
  name "Hekaton"
  desc "Lets your AI app see and use this Mac, and lets you talk to it"
  homepage "https://github.com/BasecutApp/hekaton"

  livecheck do
    url :url
    strategy :github_latest
  end

  depends_on macos: ">= :sonoma"

  app "hekaton-macos/hekaton.app"
  binary "#{appdir}/hekaton.app/Contents/MacOS/hekaton"

  postflight do
    system_command "#{appdir}/hekaton.app/Contents/MacOS/hekaton",
                   args:         ["connect"],
                   print_stdout: true
  end

  # Out of the AI apps; the ear, its Python setup and the speech readers it fetched removed.
  # Homebrew then removes the app itself.
  uninstall_preflight do
    system_command "/bin/bash",
                   args:         ["#{appdir}/hekaton.app/Contents/Resources/uninstall.sh",
                                  "--everything", "--leave-app", "--keep-settings", "--yes"],
                   print_stdout: true
  end

  uninstall launchctl: ["org.hekaton.ear", "org.hekaton.app"],
            quit:      "org.hekaton.app"

  zap trash: [
    "~/Library/Application Support/hekaton",
    "~/Library/Application Support/hekaton-ear",
    "~/Library/LaunchAgents/org.hekaton.app.plist",
    "~/Library/LaunchAgents/org.hekaton.ear.plist",
    "~/Library/Logs/hekaton",
  ]

  caveats <<~EOS
    Hekaton is in the AI apps it found. Two steps are yours, once:
      1. System Settings > Privacy & Security: switch Hekaton on under Accessibility
         and under Screen & System Audio Recording.
      2. In Terminal:  hekaton acknowledge
         (the safety notice and 4 setup questions; say yes to voice for "hey Hekaton")
    Then open your AI app and ask it to do something on this Mac.
  EOS
end
