"""Check and pack the Windows executable produced by either linker."""
import argparse
import hashlib
import os
from pathlib import Path
import re
import struct
import zipfile


def check_binary(data, build):
    def number(fmt, pos):
        return struct.unpack_from("<" + fmt, data, pos)[0]

    pe = number("I", 0x3C)
    if data[:2] != b"MZ" or data[pe:pe + 4] != b"PE\0\0" or number("H", pe + 4) != 0x8664:
        raise ValueError("Expected an x86-64 Windows executable")
    opt = pe + 24
    if number("H", opt) != 0x20B or number("H", opt + 68) != 2:
        raise ValueError("Expected a GUI PE32+ binary")
    if number("Q", opt + 72) < 8 * 1024 * 1024:
        raise ValueError("Windows needs an 8 MiB main stack for the first run")
    for root in (Path.home(), Path.cwd(), os.environ.get("CARGO_HOME"),
                 os.environ.get("CARGO_TARGET_DIR")):
        if not root or not Path(root).is_absolute():
            continue
        for prefix in {str(root), Path(root).as_posix()}:
            if any(prefix.encode(enc) in data for enc in ("utf-8", "utf-16le")):
                raise ValueError("Local build path in executable")
    table = opt + number("H", pe + 20)
    for pos in range(table, table + number("H", pe + 6) * 40, 40):
        if data[pos:pos + 8].rstrip(b"\0") == b".rsrc":
            start = number("I", pos + 20)
            resources = data[start:start + number("I", pos + 16)]
            count = sum(struct.unpack_from("<HH", resources, 12))
            types = {number("I", start + 16 + i * 8) for i in range(count)}
            if {3, 14, 16} <= types and build.encode("utf-16le") in resources:
                return
    raise ValueError("Missing Windows icon or mismatched build stamp")


def package(build):
    dest = Path("dist")
    exe = dest / "Firn.exe"
    check_binary(exe.read_bytes(), build)
    notices = dest / "THIRD-PARTY-LICENSES.txt"
    if "x86_64-pc-windows-" not in notices.read_text(encoding="utf-8").splitlines()[1]:
        raise ValueError("Expected Windows licenses")
    files = [exe, Path("LICENSE"), Path("NOTICE.md"), Path("assets/audio/SOURCES.md"), notices]
    archive = dest / "Firn-Windows-x86_64.zip"
    with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as out:
        for path in files:
            out.write(path, "Firn/" + path.name)
    with zipfile.ZipFile(archive) as check:
        for path in files:
            if check.read("Firn/" + path.name) != path.read_bytes():
                raise ValueError(f"Corrupt ZIP entry for {path.name}")
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    archive.with_suffix(".zip.sha256").write_bytes(f"{digest}  {archive.name}\n".encode("ascii"))
    print(f"Firn {build}\n{archive.resolve()}\n{digest}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("build")
    args = parser.parse_args()
    if not re.fullmatch(r"\d+\.\d+\.\d+ \(\d{4}\.\d{2}\.\d{2}, [a-f0-9]{7,40}\)", args.build):
        parser.error("Expected the version, date and commit in Firn.rc")
    package(args.build)
