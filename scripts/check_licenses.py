"""Run from repository root with Python 3.11+. Review all diffs after --refresh."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tomllib
import zipfile

from check_toolchain import check as check_toolchain

TARGET = "x86_64-pc-windows-msvc"
NOTICES = Path("THIRD-PARTY-NOTICES.txt")
PDFIUM = Path("PDFium-LICENSE.txt")
REVIEW = Path("scripts/license-review.json")
RUNTIME = "COPYRIGHT-library.html"


def digest(data):
    return hashlib.sha256(data).hexdigest()


def cargo(*args):
    return subprocess.check_output(["cargo", *args]).decode("utf8")


def render():
    metadata = json.loads(cargo("metadata", "--locked", "--format-version", "1",
                                "--filter-platform", TARGET))
    crates = {p["name"] + " v" + p["version"]: p for p in metadata["packages"]}
    tree = cargo("tree", "--locked", "--target", TARGET, "-e", "normal,build",
                 "--prefix", "none", "--format", "{p}")
    keys = sorted({row.removesuffix(" (*)").removesuffix(" (proc-macro)")
                   for row in tree.splitlines() if not row.startswith("rdf ")})
    texts = {}
    lines = ["RDF Windows x64 | Rust dependencies (including build tools)",
             "See Font-LICENSES.txt for bundled typefaces and PDFium-LICENSE.txt for PDFium.",
             "Rust standard library notices are in COPYRIGHT-library.html.", ""]
    for key in keys:
        package = crates[key]
        folder = Path(package["manifest_path"]).parent
        files = sorted((p for p in folder.iterdir() if p.is_file() and
                        p.name.lower().startswith(("license", "licence", "copying",
                                                   "copyright", "notice", "unlicense"))),
                       key=lambda p: p.name)
        license_id = package["license"]
        if not files:
            # Some workspaces omit shared license files from published crates.
            # Use Apache when offered, and the same upstream BSD or Boost text
            # for the Dropbox and clipboard crates respectively.
            if key == "alloc-stdlib v0.2.4":
                provider = "alloc-no-stdlib v2.0.4"
            elif key == "clipboard-win v5.5.0":
                provider = "error-code v3.4.0"
            elif license_id in ("MIT OR Apache-2.0", "Apache-2.0") or key == "epaint_default_fonts v0.33.3":
                provider = "winit v0.30.13"
            else:
                raise SystemExit(f"Missing license text for {key}")
            files = [Path(crates[provider]["manifest_path"]).with_name("LICENSE")]
        refs = []
        for path in files:
            body = "\n".join(line.rstrip() for line in path.read_text("utf8").splitlines()).strip()
            if not body:
                raise SystemExit(f"Empty notice for {key}")
            refs.append(str(texts.setdefault(body, len(texts) + 1)))
        lines.append(f"{key} | {license_id} | texts {', '.join(refs)}")
    for body, index in texts.items():
        lines.extend(["", f"===== Text {index} =====", body])
    print(f"{len(keys)} Windows packages, {len(texts)} distinct notices")
    return "\n".join(lines) + "\n"


def review():
    deps = [p for p in tomllib.loads(Path("Cargo.lock").read_text("utf8"))["package"]
            if p["name"] != "rdf"]
    pins = {p["name"] + " " + p["version"]: p["checksum"] for p in deps}
    if len(pins) != len(deps):
        raise SystemExit("Ambiguous dependency identity")
    result = {"packages": pins, "pdfium.dll": "a63949dc46a7314bba619ac6cc1b3849627e137f542ae31b2b36b302841f77ae"}
    for path in [Path("LICENSE"), NOTICES, PDFIUM, Path("Font-LICENSES.txt"), Path("Lopdf-LICENSE.txt")]:
        result[path.name] = digest(path.read_text("utf8").encode())
    result["src/search.ttf"] = digest(Path("src/search.ttf").read_bytes())
    return result


def check_build_paths(name, data):
    """Reject compiler source paths from this checkout, profile or target."""
    roots = {Path.home(), Path.cwd(), Path(os.environ.get("CARGO_TARGET_DIR") or "target").resolve()}
    if os.environ.get("CARGO_HOME"):
        roots.add(Path(os.environ["CARGO_HOME"]).resolve())
    for root in roots:
        if root.parent == root:
            continue
        for prefix in (str(root) + os.sep, root.as_posix() + "/"):
            if prefix.encode() in data or prefix.encode("utf-16le") in data:
                raise SystemExit(f"Local build path in {name}. Rebuild with package-windows.ps1")


def verify_zip(path, reviewed):
    root = Path(subprocess.check_output(["rustc", "--print", "sysroot"],
                                        text=True).strip())
    expected = {name: Path(name) for name in reviewed if name.endswith(".txt")}
    expected["LICENSE"] = Path("LICENSE")
    expected[RUNTIME] = root / "share/doc/rust" / RUNTIME
    expected["README.md"] = Path("README.md")
    release = Path(os.environ.get("CARGO_TARGET_DIR") or "target") / TARGET / "release"
    expected["RDF.exe"] = release / "rdf.exe"
    expected["rdf-guard.exe"] = release / "rdf-guard.exe"
    with zipfile.ZipFile(path) as archive:
        prefix = path.stem + "/"
        names = [prefix + name for name in [*expected, "pdfium.dll"]]
        if sorted(archive.namelist()) != sorted(names):
            raise SystemExit("Unexpected or missing ZIP entries")
        for name in ("RDF.exe", "rdf-guard.exe"):
            if not expected[name].is_file() or not expected[name].stat().st_size:
                raise SystemExit(f"Missing or empty {name}")
        helper, desktop = expected["rdf-guard.exe"], expected["RDF.exe"]
        if (helper.stat().st_size == desktop.stat().st_size
                and helper.read_bytes() == desktop.read_bytes()):
            raise SystemExit("rdf-guard.exe duplicates the desktop executable")
        for name, source in expected.items():
            data = archive.read(prefix + name)
            if data != source.read_bytes():
                raise SystemExit(f"Incorrect ZIP entry: {name}")
            if name.endswith(".exe"):
                check_build_paths(name, data)
        if digest(archive.read(prefix + "pdfium.dll")) != reviewed["pdfium.dll"]:
            raise SystemExit("Unreviewed PDFium binary")
        print(f"RDF.exe {desktop.stat().st_size:,} bytes, rdf-guard.exe {helper.stat().st_size:,} bytes")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--refresh", action="store_true")
    mode.add_argument("--zip", type=Path)
    args = parser.parse_args()
    print(check_toolchain())
    notices = render()
    if args.refresh:
        NOTICES.write_text(notices, encoding="utf8", newline="\n")
        REVIEW.write_text(json.dumps(review(), indent=2, sort_keys=True) + "\n",
                          encoding="utf8", newline="\n")
        return
    reviewed = json.loads(REVIEW.read_text("utf8"))
    if review() != reviewed or notices != NOTICES.read_text("utf8"):
        raise SystemExit("Dependencies or notices changed. Review before refreshing the inventory.")
    if args.zip:
        verify_zip(args.zip, reviewed)
    print("License inventory verified")


if __name__ == "__main__":
    main()
