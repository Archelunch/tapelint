class Tapelint < Formula
  desc "Check structured output schemas and inspect model responses"
  homepage "https://github.com/Archelunch/tapelint"
  license "MIT"
  head "https://github.com/Archelunch/tapelint.git", branch: "main"

  depends_on "rust" => :build

  def install
    system "cargo", "install", *std_cargo_args(path: "crates/tapelint-cli")
  end

  test do
    (testpath/"schema.json").write '{"properties":{"after":{},"before":{}}}'
    assert_match "TL001", shell_output("#{bin}/tapelint check schema.json")
    assert_match "TL001", shell_output("#{bin}/tapelint check --strict schema.json", 1)
    system bin/"tapelint", "check", "--fix", "schema.json"
    system bin/"tapelint", "check", "--strict", "schema.json"
  end
end
