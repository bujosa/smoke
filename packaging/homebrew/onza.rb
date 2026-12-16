class Onza < Formula
  desc "Zero-dependency full-stack programming language for humans and AI agents"
  homepage "https://github.com/bujosa/onza"
  version "1.9.0"
  license "MIT"

  on_macos do
    if Hardware::CPU.arm?
      url "https://github.com/bujosa/onza/releases/download/v1.9.0/onza-v1.9.0-darwin-arm64.tar.gz"
    else
      url "https://github.com/bujosa/onza/releases/download/v1.9.0/onza-v1.9.0-darwin-x64.tar.gz"
    end
  end

  on_linux do
    if Hardware::CPU.arm?
      url "https://github.com/bujosa/onza/releases/download/v1.9.0/onza-v1.9.0-linux-arm64.tar.gz"
    else
      url "https://github.com/bujosa/onza/releases/download/v1.9.0/onza-v1.9.0-linux-x64.tar.gz"
    end
  end

  def install
    bin.install "onza"
  end

  test do
    assert_match "onza", shell_output("#{bin}/onza --version")
  end
end
