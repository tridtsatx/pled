class PledHarness < Formula
  desc "Background-first TUI coding agent with a daemon, ACP and remote control"
  homepage "https://pled.sh"

  # macOS (Apple Silicon): built from the source tarball. The .dmg holds a signed
  # `Pled Harness.app`, not a binary to link, so the Cask installs that instead.
  on_macos do
    url "https://github.com/tridtsatx/pled/releases/download/v1.2.0/pled-harness-src-1.2.0.tar.gz"
    sha256 "TODO: sha256 of the source tarball, see packaging/README.md"

    depends_on "rust" => :build
    depends_on "pkgconf" => :build
  end

  # Linux x86_64: the static musl binary (no GUI, a bare `pled` starts the TUI).
  on_linux do
    on_intel do
      url "https://github.com/tridtsatx/pled/releases/download/v1.2.0/pled-harness-1.2.0-x86_64-linux-musl",
          using: :nounzip
      sha256 "TODO: sha256 of the musl release binary, see packaging/README.md"
    end
  end

  license "AGPL-3.0-or-later"

  def install
    if OS.mac?
      # The source tarball is the workspace plus the pgpui GUI and rush-p shell forks it
      # needs, side by side: pled-harness/, pgpui/ and rush-p/, with the workspace's `../pgpui`
      # and `../rush-p` path dependencies resolving inside it.
      cd "pled-harness" do
        system "cargo", "install", *std_cargo_args(path: "crates/pled-harness")
      end
    else
      bin.install "pled-harness-#{version}-x86_64-linux-musl" => "pled"
    end
    bin.install_symlink "pled" => "pled-harness"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/pled --version")
  end
end
