# Windows verification

## RDF v0.1.0

The [21-phase verification guide](task_plan.md) links to each workflow, synthetic documents, Windows screenshots and limitations. The [release notes](RELEASE_NOTES.md) describe the main changes since the previous preview.

The Windows x64 build passed 337 tests in each of the debug and optimized profiles. Three benchmarks and an isolated AppContainer smoke test ran separately. [Package OCR](docs/editing.md#recognize-a-scan) preserved all ten pages visually. Independent checks covered 30 OCR pages, 26 saved underlines, 1,600 split files, 19 redaction regions, 18 signed revisions and form values changed in an external reader. [Measurements](docs/performance.md) separate the initial search from later searches and in-memory processing from disk output.

Rust 1.101.0 was used for both runtime executables. The [license check](scripts/check_licenses.py) reviewed 203 Windows packages and 140 distinct notices. The 10 files inside the portable ZIP matched the extracted application, PDFium, notices and documentation. The package scripts reject local compiler paths and binaries that differ from the reviewed build.

## Alpha.15

The [Windows walkthrough](docs/reading-recovery.md) contains 88 screenshots of normal and compact layouts, both themes, recovery and failure cases. The [earlier walkthrough](docs/visual-validation.md) covers text, forms, OCR and other editing features.

The optimized Windows build passed 64 regular tests. The two optional performance tests were run separately. In seven local runs on a generated 270-page ledger, the median worker time was 8.279 ms for the first search batch and 212.451 ms for all pages. The measurements exclude the request queue and display time.

UI Automation selected a word, highlighted it, undid and redid the change and waited for a recovery file. A second window left the live document alone. After terminating the test process, a new session offered the draft and saved a recovered copy. The original PDF was unchanged. Windows also exercised cross-page marking, link confirmation, history and reopening the same view.

Independent checks used pypdf for text, links, annotations and embedded font metadata, and Poppler for rendering. A normal PDF and a recovered password-protected PDF both retained the original font name, embedding flags and a valid subset checksum.

The package inventory covers 198 locked Windows dependencies with 136 distinct notice texts. The packaging step compares license and notice files, the build output and the PDFium DLL with the ZIP contents. See [CI and release checks](https://github.com/Potato-ClariST/RDF/actions).

## Earlier previews

See [performance data](docs/performance.md) and [Windows workflows](docs/visual-validation.md).
