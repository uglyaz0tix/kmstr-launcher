#!/usr/bin/env python3
"""Updates the Homebrew formula and the MacPorts Portfile after a CI build.

    update-packaging.py <version> <sha_macos_arm64> <sha_macos_x86_64> <sha_linux_x64> [repo_root]

Called by the `packaging` job in .github/workflows/build.yml with the digests
that GitHub reports for the freshly published release assets. Pass an empty
string for an asset that was not built in this run (its old checksum is kept).
"""
import pathlib
import re
import sys

PLACEHOLDER = "0" * 64


def replace_sha(text, marker, sha):
    if not sha:
        return text
    pattern = re.compile(r'(sha256 ")[0-9a-f]{64}(" # ' + re.escape(marker) + r")")
    new_text, n = pattern.subn(lambda m: m.group(1) + sha + m.group(2), text)
    if n == 0:
        # the formula no longer ships that platform (e.g. Intel mac) - nothing to update
        return text
    if n != 1:
        raise SystemExit("marker %s found more than once in formula" % marker)
    return new_text


def main():
    if len(sys.argv) < 5:
        print(__doc__)
        return 2
    version, sha_mac_arm, sha_mac_x64, sha_linux = sys.argv[1:5]
    root = pathlib.Path(sys.argv[5] if len(sys.argv) > 5 else ".").resolve()

    formula_path = root / "Formula" / "kamasutra-launcher.rb"
    formula = formula_path.read_text(encoding="utf-8")
    formula = re.sub(r'version "[^"]+"', 'version "%s"' % version, formula, count=1)
    formula = replace_sha(formula, "macos-arm64", sha_mac_arm)
    formula = replace_sha(formula, "macos-x86_64", sha_mac_x64)
    formula = replace_sha(formula, "linux-x64", sha_linux)
    formula_path.write_text(formula, encoding="utf-8")

    portfile_path = root / "macports" / "Portfile"
    portfile = portfile_path.read_text(encoding="utf-8")
    portfile = re.sub(r"^version\s+\S+", "version             %s" % version, portfile, count=1, flags=re.M)
    if sha_mac_arm:
        portfile = re.sub(r"^checksums\s+sha256\s+[0-9a-f]+",
                          "checksums           sha256 %s" % sha_mac_arm,
                          portfile, count=1, flags=re.M)
    portfile_path.write_text(portfile, encoding="utf-8")
    print("packaging updated: version %s" % version)
    return 0


if __name__ == "__main__":
    sys.exit(main())
