"""Stage an already verified Windows ZIP for SteamPipe. No login or upload."""
import argparse
from hashlib import sha256
from pathlib import Path
import re
import sys
import zipfile

# Keep the sibling PE validator available under python -I.
sys.path.insert(0, str(Path(__file__).resolve().parent))
from package import check_binary

FILES = ("Firn.exe", "LICENSE", "NOTICE.md", "SOURCES.md", "THIRD-PARTY-LICENSES.txt")


def read_package(archive, build):
    checksum = archive.with_suffix(".zip.sha256").read_text(encoding="ascii").strip()
    with archive.open("rb") as stream:
        digest = sha256()
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
        if checksum != f"{digest.hexdigest()}  {archive.name}":
            raise ValueError("ZIP and checksum disagree")
        with zipfile.ZipFile(stream) as package:
            if sorted(package.namelist()) != sorted("Firn/" + name for name in FILES):
                raise ValueError("Expected just the game and its four credit files")
            for entry in package.infolist():
                if not 0 < entry.file_size <= 256 * 1024 * 1024:
                    raise ValueError("Unexpected file size in Windows ZIP")
            files = {name: package.read("Firn/" + name) for name in FILES}
    check_binary(files["Firn.exe"], build)
    if b"x86_64-pc-windows-" not in files["THIRD-PARTY-LICENSES.txt"][:256]:
        raise ValueError("Expected Windows notices")
    return files


def script(build, app, depot, preview):
    # List individual files. Local saves, debug symbols and SDK files never match.
    mappings = "\n".join(
        f'            "FileMapping" {{ "LocalPath" "{name}" "DepotPath" "." }}'
        for name in FILES
    )
    return f'''"AppBuild"
{{
    "AppID" "{app}"
    "Desc" "Firn Windows {build}"
    "Preview" "{int(preview)}"
    "ContentRoot" "../content"
    "BuildOutput" "../output"
    "Depots"
    {{
        "{depot}"
        {{
{mappings}
        }}
    }}
}}
'''


def steam_id(text):
    if not re.fullmatch(r"[1-9][0-9]{0,9}", text) or int(text) > 4294967295:
        raise argparse.ArgumentTypeError("Expected a positive Steam ID")
    return text


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("build", help="Exact stamp in Firn.rc, including date and commit")
    parser.add_argument("destination", type=Path, help="New directory outside the game install")
    parser.add_argument("--app-id", type=steam_id)
    parser.add_argument("--depot-id", type=steam_id)
    args = parser.parse_args()
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+ \([0-9]{4}\.[0-9]{2}\.[0-9]{2}, [a-f0-9]{7,40}\)", args.build):
        parser.error("Expected the version, date and commit in Firn.rc")
    if bool(args.app_id) != bool(args.depot_id):
        parser.error("Supply both Steamworks IDs or neither")
    files = read_package(args.archive, args.build)
    root = args.destination
    root.mkdir(parents=True)
    for folder in ("content", "output", "scripts"):
        (root / folder).mkdir()
    hashes = []
    for name, data in files.items():
        dest = root / "content" / name
        dest.write_bytes(data)
        if dest.read_bytes() != data:
            raise OSError(f"Could not verify {name}")
        hashes.append(f"{sha256(data).hexdigest()}  content/{name}\n")
    (root / "SHA256SUMS").write_bytes("".join(hashes).encode("ascii"))
    suffix = ".vdf" if args.app_id else ".vdf.in"
    for name in ("preview", "upload"):
        vdf = script(args.build, args.app_id or "@APP_ID@",
                     args.depot_id or "@DEPOT_ID@", name == "preview")
        (root / "scripts" / (name + suffix)).write_bytes(vdf.encode("ascii"))
    print(f"Staged {args.build} in {root}. Launch Firn.exe from the install root.")
    if not args.app_id:
        print("Templates only. Configure both Steamworks IDs before using SteamCMD.")


if __name__ == "__main__":
    main()
