# Names match the files that .github/workflows/release.yml uploads.
# The first release with a `smoke` binary comes after 1.9.0: set its version and
# the digests from SHA256SUMS.txt before publishing this formula in a tap.
class Smoke < Formula
  desc "Full-stack language that checks the server, the page and the phone together"
  homepage "https://github.com/bujosa/smoke"
  version "1.10.0"
  license "MIT"

  on_macos do
    on_arm { url "#{homepage}/releases/download/v#{version}/smoke-aarch64-apple-darwin.tar.gz" }
    on_intel { url "#{homepage}/releases/download/v#{version}/smoke-x86_64-apple-darwin.tar.gz" }
  end

  on_linux do
    on_arm { url "#{homepage}/releases/download/v#{version}/smoke-aarch64-unknown-linux-gnu.tar.gz" }
    on_intel { url "#{homepage}/releases/download/v#{version}/smoke-x86_64-unknown-linux-gnu.tar.gz" }
  end

  def install
    bin.install "smoke"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/smoke --version")
  end
end
