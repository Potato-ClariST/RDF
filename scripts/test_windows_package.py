"""Exercise the Windows ZIP check with synthetic local files, without launching any binaries."""
from contextlib import chdir
import hashlib
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import warnings
import zipfile

import check_licenses


class PortablePackage(unittest.TestCase):
    def setUp(self):
        repo = Path(__file__).resolve().parents[1]
        workspace = self.enterContext(tempfile.TemporaryDirectory(dir=repo))
        self.enterContext(chdir(workspace))
        # Only the external rustc sysroot lookup is simulated. No toolchain,
        # installed runtime, real application or certificate is required.
        rust = Path("synthetic-rust")
        self.enterContext(patch("check_licenses.subprocess.check_output", return_value=str(rust)))
        self.enterContext(patch.dict("os.environ", {"CARGO_TARGET_DIR": "custom target"}))
        self.target = Path("custom target") / "x86_64-pc-windows-msvc" / "release"
        self.target.mkdir(parents=True)
        self.notices = ["Font-LICENSES.txt", "Lopdf-LICENSE.txt", "PDFium-LICENSE.txt",
                        "THIRD-PARTY-NOTICES.txt"]
        self.files = {name: name.encode() for name in [*self.notices, "LICENSE", "README.md"]}
        for name, data in self.files.items():
            Path(name).write_bytes(data)
        runtime = rust / "share/doc/rust/COPYRIGHT-library.html"
        runtime.parent.mkdir(parents=True)
        runtime.write_bytes(b"runtime notices")
        self.files[runtime.name] = runtime.read_bytes()
        self.files["RDF.exe"] = b"synthetic desktop executable"
        self.files["rdf-guard.exe"] = b"synthetic helper"
        self.files["pdfium.dll"] = b"synthetic runtime"
        for name in ["RDF.exe", "rdf-guard.exe"]:
            (self.target / name.lower()).write_bytes(self.files[name])
        self.review = {name: hashlib.sha256(self.files[name]).hexdigest()
                       for name in [*self.notices, "pdfium.dll"]}
        self.zip = Path("RDF-v1.2.3-windows-x64.zip")

    def verify(self, *, omit=(), extra=(), replace=None):
        members = self.files | (replace or {})
        with warnings.catch_warnings(), zipfile.ZipFile(self.zip, "w", zipfile.ZIP_DEFLATED) as out:
            warnings.filterwarnings("ignore", "Duplicate name", UserWarning)
            for name, body in [*members.items(), *extra]:
                if name not in omit:
                    out.writestr(f"{self.zip.stem}/{name}", body)
        check_licenses.verify_zip(self.zip, self.review)

    def test_two_executables_and_all_notices(self):
        self.verify()

    def test_exact_manifest(self):
        for name in self.files:
            with self.subTest(missing=name), self.assertRaisesRegex(SystemExit, "missing ZIP"):
                self.verify(omit=[name])
        for name in ["rdf-guard.exe", "RDF-GUARD.EXE", "helper/rdf-guard.exe", "unrelated.txt"]:
            with self.subTest(extra=name), self.assertRaisesRegex(SystemExit, "Unexpected"):
                self.verify(extra=[(name, self.files["rdf-guard.exe"])])

    def test_swapped_and_changed_binaries(self):
        for name in ["RDF.exe", "rdf-guard.exe", "pdfium.dll", "LICENSE", *self.notices]:
            with self.subTest(changed=name), self.assertRaisesRegex(SystemExit, "Incorrect|Unreviewed"):
                self.verify(replace={name: self.files[name] + b"!"})
        with self.assertRaisesRegex(SystemExit, "Incorrect"):
            self.verify(replace={"RDF.exe": self.files["rdf-guard.exe"],
                                 "rdf-guard.exe": self.files["RDF.exe"]})

    def test_helper_cannot_be_empty_or_a_second_desktop_binary(self):
        for data in [b"", self.files["RDF.exe"]]:
            with self.subTest(size=len(data)), self.assertRaisesRegex(SystemExit, "rdf-guard.exe"):
                (self.target / "rdf-guard.exe").write_bytes(data)
                self.verify(replace={"rdf-guard.exe": data})

    def test_local_paths_in_otherwise_matching_executables(self):
        for name in ("RDF.exe", "rdf-guard.exe"):
            for root in (Path.home(), Path.cwd()):
                for encoding in ("utf-8", "utf-16le"):
                    data = self.files[name] + str(root / "private" / "file.rs").encode(encoding)
                    target = self.target / name.lower()
                    target.write_bytes(data)
                    with self.subTest(name=name, encoding=encoding), self.assertRaisesRegex(
                            SystemExit, "Local build path"):
                        self.verify(replace={name: data})
                    target.write_bytes(self.files[name])

    def test_does_not_fall_back_to_a_stale_build_directory(self):
        alternate = Path("another target") / "x86_64-pc-windows-msvc" / "release"
        alternate.mkdir(parents=True)
        (alternate / "rdf.exe").write_bytes(self.files["RDF.exe"])
        with patch.dict("os.environ", {"CARGO_TARGET_DIR": "another target"}):
            with self.assertRaisesRegex(SystemExit, "Missing or empty rdf-guard.exe"):
                self.verify()


if __name__ == "__main__":
    unittest.main()
