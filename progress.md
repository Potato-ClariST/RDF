# Windows verification

## Alpha.15

The [Windows walkthrough](docs/reading-recovery.md) contains 88 screenshots of normal and compact layouts, both themes, recovery and failure cases. The [earlier walkthrough](docs/visual-validation.md) covers text, forms, OCR and other editing features.

The optimized Windows build passed 64 regular tests. The two optional performance tests were run separately. In seven local runs on a generated 270-page ledger, the median worker time was 8.279 ms for the first search batch and 212.451 ms for all pages. The measurements exclude the request queue and display time.

UI Automation selected a word, highlighted it, undid and redid the change and waited for a recovery file. A second window left the live document alone. After terminating the test process, a new session offered the draft and saved a recovered copy. The original PDF was unchanged. Windows also exercised cross-page marking, link confirmation, history and reopening the same view.

Independent checks used pypdf for text, links, annotations and embedded font metadata, and Poppler for rendering. A normal PDF and a recovered password-protected PDF both retained the original font name, embedding flags and a valid subset checksum.

The package inventory covers 198 locked Windows dependencies with 136 distinct notice texts. The packaging step compares license and notice files, the build output and the PDFium DLL with the ZIP contents. See [CI and release checks](https://github.com/Potato-ClariST/RDF/actions).

## Earlier previews

See [performance data](docs/performance.md) and [Windows workflows](docs/visual-validation.md).
