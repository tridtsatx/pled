cask "pled-harness" do
  version "1.2.0"
  sha256 "TODO: sha256 of the .dmg, see packaging/README.md"

  url "https://github.com/tridtsatx/pled/releases/download/v#{version}/pled-harness-#{version}-aarch64-macos.dmg"
  name "Pled Harness"
  desc "Background-first coding agent with a GPUI desktop GUI"
  homepage "https://pled.sh"

  depends_on arch: :arm64
  depends_on macos: :sonoma

  app "Pled Harness.app"
  binary "#{appdir}/Pled Harness.app/Contents/MacOS/pled", target: "pled"
  binary "#{appdir}/Pled Harness.app/Contents/MacOS/pled", target: "pled-harness"
end
