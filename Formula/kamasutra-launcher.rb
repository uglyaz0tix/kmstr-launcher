class KamasutraLauncher < Formula
  desc "Launcher for the kamasutra Minecraft 1.20.1 client"
  homepage "https://github.com/uglyaz0tix/kmstr-launcher"
  version "0.1.0"
  license "Proprietary"

  on_macos do
    on_arm do
      url "https://github.com/uglyaz0tix/kmstr-launcher/releases/download/launcher-macos/kmstr-launcher-macos-arm64"
      sha256 "c198a3932c902108c8fcee8ea5925ee6e375814f15fad0434bd3e8b73bb209a1" # macos-arm64
    end

    on_intel do
      url "https://github.com/uglyaz0tix/kmstr-launcher/releases/download/launcher-macos/kmstr-launcher-macos-x86_64"
      sha256 "0000000000000000000000000000000000000000000000000000000000000000" # macos-x86_64
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/uglyaz0tix/kmstr-launcher/releases/download/launcher-linux/kmstr-launcher-linux-x64"
      sha256 "94da807e271d1980613147852735f4386e857e107be720769dcf8502c6fb57be" # linux-x64
    end
  end

  def install
    if OS.mac? && Hardware::CPU.arm?
      bin.install "kmstr-launcher-macos-arm64" => "kamasutra-launcher"
    elsif OS.mac?
      bin.install "kmstr-launcher-macos-x86_64" => "kamasutra-launcher"
    else
      bin.install "kmstr-launcher-linux-x64" => "kamasutra-launcher"
    end
  end

  def caveats
    <<~EOS
      kamasutra-launcher still needs Java 17+ to run the game and a client folder
      (libs/cef with the CEF jars, libs/authlib-injector.jar for ely.by accounts).
      Point KMSTR_CLIENT_DIR at it or pick the folder in Settings.
      The release repository is private, so downloading the binary needs a token
      with access to uglyaz0tix/kmstr-launcher.
    EOS
  end
end
