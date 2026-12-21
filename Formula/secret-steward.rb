class SecretSteward < Formula
  desc "Keeps secrets that Claude Code can use but not read"
  homepage "https://github.com/evertonstz/secret-steward"
  # Private repo: cloned over SSH with the user's key. Do not pin `revision:` (needs a second commit).
  url "ssh://git@github.com/evertonstz/secret-steward.git",
      tag: "v0.6.0" # x-release-please-version
  license :cannot_represent
  head "ssh://git@github.com/evertonstz/secret-steward.git", branch: "main"

  depends_on "rust" => :build
  depends_on macos: :sonoma

  def install
    system "cargo", "install", *std_cargo_args(path: "crates/secret-steward")
    system "cargo", "install", *std_cargo_args(root: buildpath/"checker", path: "crates/steward-checker")
    # `secret-steward setup` installs these in a protected folder.
    pkgshare.install "plugin", ".claude-plugin", "checker/bin/steward-checker"
  end

  def caveats
    <<~EOS
      Finish every install and upgrade with:
        secret-steward setup
      It asks for your passphrase and your Mac password, signs the program and
      installs it with its Claude Code plugin. Until then the earlier version stays.
      `secret-steward status` shows which version is installed.
    EOS
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/secret-steward --version")
    # Not `status`: that one is about the program `setup` installed.
    assert_match "\"signed\":false", pipe_output("#{bin}/secret-steward call", '{"op":"status"}')
  end
end
