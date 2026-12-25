# Template. The release workflow fills it in with scripts/homebrew-formula.sh and
# uploads it as smoke.rb, ready to copy to a tap.
class Smoke < Formula
  desc "Full-stack language that checks the server, the page and the phone together"
  homepage "https://github.com/bujosa/smoke"
  version "@version@"
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/bujosa/smoke/releases/download/v@version@/smoke-aarch64-apple-darwin.tar.gz"
      sha256 "@aarch64-apple-darwin@"
    end
    on_intel do
      url "https://github.com/bujosa/smoke/releases/download/v@version@/smoke-x86_64-apple-darwin.tar.gz"
      sha256 "@x86_64-apple-darwin@"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/bujosa/smoke/releases/download/v@version@/smoke-aarch64-unknown-linux-musl.tar.gz"
      sha256 "@aarch64-unknown-linux-musl@"
    end
    on_intel do
      url "https://github.com/bujosa/smoke/releases/download/v@version@/smoke-x86_64-unknown-linux-musl.tar.gz"
      sha256 "@x86_64-unknown-linux-musl@"
    end
  end

  def install
    bin.install "smoke"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/smoke --version")
  end
end
