"""Check the repository toolchain before testing, building or packaging RDF."""
import argparse
from pathlib import Path
import re
import subprocess
import tomllib


def check(install=False):
    path = Path(__file__).resolve().parents[1] / "rust-toolchain.toml"
    settings = tomllib.loads(path.read_text("utf8"))["toolchain"]
    version = settings["channel"]
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise SystemExit(f"Expected an exact Rust release in {path.name}")
    if install:
        command = ["rustup", "toolchain", "install", version, "--no-self-update",
                   "--profile", settings["profile"]]
        for component in settings["components"]:
            command.extend(["--component", component])
        subprocess.run(command, check=True)
    # An environment override or a rustup directory override can take precedence.
    actual = subprocess.check_output(["rustc", "--version"], text=True).strip()
    if actual.split()[:2] != ["rustc", version]:
        raise SystemExit(f"Expected Rust {version}, found {actual}. Check rustup overrides.")
    return actual


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--install", action="store_true", help="Install the pinned toolchain via rustup")
    print(check(parser.parse_args().install))
