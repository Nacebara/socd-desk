"""Materialize only the EXE from a successful Windows release artifact."""

import hashlib
import re
import sys
from pathlib import Path
from zipfile import ZipFile


def main(portable, evidence, commit, dest):
    packages = list(portable.glob("SOCD-Desk-*-unsigned-Windows-x64.zip"))
    if len(packages) != 1:
        raise SystemExit("Expected one unsigned package from the checked run")
    package = packages[0]
    lines = (portable / "SHA256SUMS.txt").read_text(encoding="ascii").splitlines()
    parsed = [re.fullmatch(r"([a-f0-9]{64})  ([^/\\]+)", line) for line in lines]
    if len(parsed) != 2 or not all(parsed):
        raise SystemExit("Invalid SHA256SUMS.txt")
    hashes = {name: digest for digest, name in (entry.groups() for entry in parsed)}
    if set(hashes) != {package.name, "socd-desk.exe"}:
        raise SystemExit("Unexpected checksum entries")
    if hashlib.sha256(package.read_bytes()).hexdigest() != hashes[package.name]:
        raise SystemExit("Package SHA-256 mismatch")
    if (evidence / "environment.txt").read_text(encoding="utf-8-sig").splitlines()[0] != commit:
        raise SystemExit("Evidence belongs to a different commit")
    if (evidence / "selftest-status.txt").read_text(encoding="utf-8-sig").strip() != "0":
        raise SystemExit("Windows self-test did not pass")
    expected = hashes["socd-desk.exe"]
    proof = (evidence / "reproducibility.txt").read_text(encoding="utf-8-sig").splitlines()
    if [line.lower() for line in proof] != [f"first={expected}", f"repeat={expected}"]:
        raise SystemExit("EXE SHA-256 does not match the repeated build")
    with ZipFile(package) as archive:
        items = ["socd-desk.exe", "README-RU.md", "README-EN.md", "LICENSE.txt", "CHANGELOG.md"]
        if sorted(archive.namelist()) != sorted(items) or archive.testzip() is not None:
            raise SystemExit("Unexpected archive contents")
        for item in items[1:]:
            if archive.read(item) != Path(item).read_bytes():
                raise SystemExit(f"Archive documentation differs from checkout: {item}")
        exe = archive.read("socd-desk.exe")
    if hashlib.sha256(exe).hexdigest() != expected:
        raise SystemExit("EXE SHA-256 mismatch")
    with dest.open("xb") as stream:
        stream.write(exe)
    print(f"Verified EXE from {commit}: {expected}")


if __name__ == "__main__":
    portable, evidence, commit, dest = sys.argv[1:]
    main(Path(portable), Path(evidence), commit, Path(dest))
