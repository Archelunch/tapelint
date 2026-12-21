// Stage a native npm package from a release binary without changing the wrapper.
const { copyFileSync, chmodSync, mkdirSync, writeFileSync } = require("node:fs");
const { join, resolve } = require("node:path");
const { execFileSync } = require("node:child_process");
const { PLATFORM_PACKAGES } = require("../bindings/npm");
const { version, author, license, repository, optionalDependencies } = require("../bindings/npm/package.json");

const [platform, binary, dest] = process.argv.slice(2);
const name = PLATFORM_PACKAGES[platform];
if (!name || optionalDependencies[name] !== version) throw Error("Invalid platform or version");
const [os, cpu] = platform.split("-");
const dir = join(dest, platform);
const exe = join(dir, "bin", os === "win32" ? "tapelint.exe" : "tapelint");
mkdirSync(join(dir, "bin"), { recursive: true });
copyFileSync(binary, exe);
copyFileSync(join(resolve(binary, ".."), "tapelint.node"), join(dir, "bin", "tapelint.node"));
chmodSync(exe, 0o755);
copyFileSync("LICENSE", join(dir, "LICENSE"));
writeFileSync(join(dir, "package.json"), JSON.stringify({
  name, version, author, license, repository: repository.url, os: [os], cpu: [cpu], files: ["bin/"],
}, null, 2));
execFileSync("npm", ["pack", resolve(dir), "--pack-destination", dest], { stdio: "inherit" });
