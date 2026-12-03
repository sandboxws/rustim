# The Homebrew formula, for a tap (a repository named homebrew-<name>).
# The release workflow writes the `url` and `sha256` of each release into
# a copy of this file, attached to the release as `rustim.rb`.
class Rustim < Formula
  desc "Indentation-based syntax for Rust, and the rim tool that builds it"
  homepage "https://github.com/sandboxws/rustim"
  url "https://github.com/sandboxws/rustim/archive/refs/tags/v1.0.0.tar.gz"
  sha256 "0000000000000000000000000000000000000000000000000000000000000000"
  license "MIT"
  head "https://github.com/sandboxws/rustim.git", branch: "main"

  depends_on "rust" => :build

  def install
    system "cargo", "install", *std_cargo_args(path: "crates/rim")
  end

  def caveats
    <<~EOS
      rim builds and runs projects with cargo, which it does not install.
      If you do not have Rust yet: https://rustup.rs
    EOS
  end

  test do
    (testpath/"hello.rim").write "fn main()\n  println(\"hello from {1 + 1}\")\n"
    assert_match "println!(\"hello from {}\", 1 + 1)", shell_output("#{bin}/rim emit #{testpath}/hello.rim")
    assert_match "RIM0003", shell_output("#{bin}/rim explain RIM0003")
  end
end
