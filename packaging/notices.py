#!/usr/bin/env python3
"""Bundle the pinned native dependency notices, including embedded fonts.

Run from the workspace root after Cargo has built this target. No network,
third-party Python packages or dependencies beyond the installed toolchain.
"""
import argparse
import json
import re
import subprocess
from pathlib import Path

LICENSES = Path(__file__).resolve().parent / "licenses"
FONTS = ("Hack-Regular.txt", "OFL.txt", "UFL.txt",
         "egui-icons.txt", "emoji-icon-font-mit-license.txt")
EXTRA = {
    "epaint_default_fonts": tuple("fonts/" + name for name in FONTS),
    "gilrs": ("SDL_GameControllerDB/LICENSE",),
    "tracing-core": ("src/spin/LICENSE",),
}


def command(*args):
    return subprocess.check_output(args, encoding="utf-8").strip()


def crates(target):
    # cargo tree selects the actual dependency graph for firn-app alone.
    tree = command("cargo", "tree", "--offline", "--locked", "-p", "firn-app",
                   "--target", target, "--edges", "normal,build",
                   "--prefix", "none", "--format", "{p}")
    wanted = {tuple(row.split()[:2]) for row in tree.splitlines()}
    # Build scripts run on the host. For example, cross-building AWS-LC for
    # Windows on macOS pulls in host libc and pkg-config. Include both when
    # resolving metadata, then select only the packages in the tree above.
    platforms = ["--filter-platform", target]
    host = command("rustc", "--print", "host-tuple")
    if host != target:
        platforms.extend(["--filter-platform", host])
    graph = json.loads(command("cargo", "metadata", "--offline", "--locked",
                               "--format-version", "1", *platforms))
    for pkg in sorted(graph["packages"], key=lambda p: p["id"]):
        pair = pkg["name"], "v" + pkg["version"]
        if pair not in wanted:
            continue
        wanted.remove(pair)
        if pkg["id"] in graph["workspace_members"]:
            continue
        if not pkg["source"] or not pkg["source"].startswith("registry+"):
            raise ValueError(f"Review non-registry dependency {pair}")
        yield pkg
    if wanted:
        raise ValueError(f"No package metadata for {sorted(wanted)}")


def texts(pkg, pins):
    folder = Path(pkg["manifest_path"]).parent
    # Include accompanying notices even when multiple license options exist.
    files = sorted(p for p in folder.iterdir() if p.is_file() and
                   re.match(r"(?i)^(licen[cs]e|copying|copyright|notice|unlicense|authors)", p.name))
    if not any(p.name.lower().startswith(("license", "licence", "copying")) for p in files):
        # Some published crates omit the license from the repository root.
        # Require the exact crate AND source revision when using a saved copy.
        revision = json.loads((folder / ".cargo_vcs_info.json").read_bytes())["git"]["sha1"]
        pin = pins.get(revision, {})
        if pkg["name"] + " " + pkg["version"] not in pin.get("crates", []):
            raise ValueError(f"Missing notices for {pkg['id']}")
        files.extend(LICENSES / name for name in pin["files"])
    files.extend(folder / name for name in EXTRA.get(pkg["name"], ()))
    for file in files:
        text = file.read_text(encoding="utf-8-sig").strip()
        if not text or "\0" in text:
            raise ValueError(f"Check notice for {pkg['name']} / {file.name}")
        yield file.name, text


def render(target, mingw):
    pins = json.loads((LICENSES / "sources.json").read_bytes())
    index = ["Firn | Third-party notices", target, "",
             "The following libraries and assets retain their own licenses.",
             "The numbers in brackets refer to the complete texts below.",
             "Where a project offers a choice, its alternatives remain alternatives.", ""]
    numbers = {}

    def number(text):
        return numbers.setdefault(text, len(numbers) + 1)

    packages = list(crates(target))
    if not any(p["name"] == "epaint_default_fonts" for p in packages):
        raise ValueError("Check the embedded font set")
    for pkg in sorted(packages, key=lambda p: (p["name"], p["version"])):
        index.append(f"{pkg['name']} {pkg['version']}  |  {pkg['license']}")
        index.append(f"  https://crates.io/crates/{pkg['name']}/{pkg['version']}")
        if pkg["authors"]:
            index.append("  " + ", ".join(a.split("<")[0].strip() for a in pkg["authors"]))
        for name, text in texts(pkg, pins):
            index.append(f"  [{number(text)}] {name}")
        index.append("")
    water = (LICENSES / "wobble-fx.txt").read_text(encoding="utf-8").strip()
    index.extend(["wobble-fx  |  MIT", "  https://github.com/dxu/wobble-fx/tree/abe3211b5e9fefaa2e286e913003f81a0a2a4124/how-graphics-work/realistic-water/docs",
                  f"  [{number(water)}] pond.mjs", ""])
    # Minimal toolchains may omit local documentation. Keep exact copies
    # from the pinned compiler's share/doc/rust/licenses in the repository.
    compiler = command("rustc", "--version")
    if compiler.split()[1] != "1.100.1":
        raise ValueError("Update the bundled Rust licenses for this toolchain")
    index.extend([compiler, "Rust standard library and contributors"])
    for name in ("MIT", "Apache-2.0"):
        text = (LICENSES / f"rust-{name}.txt").read_text(encoding="utf-8")
        index.append(f"  [{number(text.strip())}] {name}")
    index.append("  https://doc.rust-lang.org/std/  |  https://github.com/rust-lang/rust")
    if target.endswith("-windows-gnu"):
        if not mingw:
            raise ValueError("Supply --mingw-copying from the MinGW-w64 installation")
        text = mingw.read_text(encoding="utf-8").strip()
        if "mingw" not in text.lower():
            raise ValueError("Expected the MinGW-w64 license")
        index.append(f"\nMinGW-w64  [{number(text)}] COPYING")
    for text, i in numbers.items():
        index.extend(["", "=" * 72, f"[{i}]", "", text])
    return "\n".join(index) + "\n"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("target")
    parser.add_argument("output", type=Path)
    parser.add_argument("--mingw-copying", type=Path)
    args = parser.parse_args()
    args.output.write_bytes(render(args.target, args.mingw_copying).encode("utf-8"))
