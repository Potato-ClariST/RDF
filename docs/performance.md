# RDF on Windows x64

## Editing preview in alpha.13

Four new batches compared three local versions on the same 270-page ledger. Each batch ran all versions and reversed the order on alternate rounds. The table reports median milliseconds across 28 samples per operation. Compare columns within the table. Machine load and absolute timings differ from the earlier run below. See the [1,624 individual measurements](performance-edit-samples.csv) and [reproduction steps](#reproduction).

| Operation | alpha.10 | alpha.12 | alpha.13 |
| --- | ---: | ---: | ---: |
| Open the document | 2.7005 | 2.2567 | 2.3563 |
| Page sizes immediately after open | 1.5672 | 1.5600 | 1.7046 |
| Read annotated page | 16.3203 | 3.6978 | 4.1029 |
| Read ordinary page | 1.9489 | 1.6191 | 1.7883 |
| Page sizes after reading text | 0.2738 | 1.5894 | 1.6474 |
| Render at 1,280 px | 8.8926 | 5.5810 | 6.0404 |
| Render at 2,816 px | 34.5620 | 19.2289 | 22.0297 |
| Render an image page | 10.8577 | 7.8523 | 8.2431 |
| Eight thumbnails | 7.3150 | 7.2783 | 7.7273 |
| Search all pages without preparation | 188.4830 | 202.0597 | 214.4295 |
| Prepare the index on a separate copy | — | 199.7488 | 211.9566 |
| Submit a query with the index ready | — | 0.2656 | 0.2943 |
| Find a different term | 189.9267 | 0.2037 | 0.2229 |
| Find the same term again | 191.3424 | 0.1270 | 0.1431 |
| Find a missing term | 192.7568 | 0.0920 | 0.0885 |
| Lay out the search sidebar | 0.3029 | 0.0376 | 0.0371 |
| Rotate page 2 | 20.2142 | 14.9182 | 15.9628 |
| Undo rotation | 10.3144 | 0.1494 | 0.1752 |
| Redo rotation | 10.2014 | 0.1171 | 0.1419 |
| Save a new copy | 16.9087 | 8.9729 | 8.2873 |

The first search on an unprepared document took about 26 ms longer than the original. The worker reads the entire file for this query and retains the text and case-folded strings within the cache limit. The preparation row measures that work independently. If preparation finishes while the search panel is open, the query itself takes under 0.3 ms. This does not include preparation time. Repeat queries benefit most. They were over 1,300× faster than the original. Some operations also took longer than alpha.12, including rendering and undo. Further investigation is needed before attributing those changes to specific code.

The local alpha.13 folder is 13,504,962 bytes with a 6,350,336-byte executable and 6,583,968-byte ZIP. Paragraph reflow and form design bring the folder 1.8% above the local alpha.12 build. Relative to the original, the folder is 22.2% smaller and the executable is 37.9% smaller. Whole-application size and speed remain well short of 100×. The same offline PDFium library is included.

The [GitHub alpha.13 Windows build](https://github.com/potato-clarist-lab/RDF/releases/tag/v0.1.0-alpha.13) has a 6,306,816-byte executable. Its six files add up to 13,461,463 bytes and the ZIP is 6,571,599 bytes. The downloaded package produced the same 11 Windows screenshots as the locally measured application.

## Earlier alpha.12 comparison

## Download and installation size

The comparison uses the earlier trackpad-tested alpha.10 build from commit `634e2c2` and the locally packaged alpha.12 preview. Both contain the Windows PDFium 7763 library. Byte counts exclude temporary files, screenshots, the compiler cache and source code. The [published preview](https://github.com/potato-clarist-lab/RDF/releases/tag/v0.1.0-alpha.12) was checked separately. It contains a 6,072,832-byte executable in a 13,226,009-byte folder. Its ZIP is 6,483,682 bytes. The local builds below ran the paired comparisons.

| Item | Earlier bytes | Optimized bytes | Reduction |
| --- | ---: | ---: | ---: |
| Windows executable | 10,222,592 | 6,114,816 | 40.2% |
| Portable folder, six files | 17,358,272 | 13,267,972 | 23.6% |
| Downloadable ZIP | 7,880,538 | 6,494,769 | 17.6% |

The requested 100× reduction would allow **173,582 bytes** for the full portable folder. The unchanged offline PDFium DLL takes 7,122,944 bytes by itself. This target remains unmet. Fallback fonts, accessibility, supported editing and offline operation are retained. No first-launch download is required. Windows provides the installed OCR languages.

The release profile uses size optimization, one code generation unit, full link-time optimization and stripped symbols. A comparison on the earlier code put the size-optimized `s` build at 7,255,552 bytes and `z` at 6,635,520 bytes. The optimized preview additionally compresses the bundled UI fonts losslessly. An automated test checks their bytes, ordering and scaling. The portable ZIP contains only the EXE, PDFium, the notices and the README.

## Saved scans

Across the original 28-page Windows OCR set, the increase in PDF bytes fell from 102,827 on [alpha.10](https://github.com/potato-clarist-lab/RDF/releases/tag/v0.1.0-alpha.10) to 78,953 on alpha.12. This is a 23.2% reduction in the added data. Each total subtracts the size of its own nine input files. The generated inputs differed by one byte overall. Two additional pages tilted by 4° in opposite directions were verified separately and excluded from the size comparison. The new text layer preserves the width of each word and separator and compresses the generated streams. The independent reader verified the text and unchanged page pixels after saving and opening again.

## Timings

Median milliseconds over 28 samples per operation on the same Windows computer. The last column divides the earlier median by the optimized median. Values below one indicate a slowdown. Timings cover the PDF worker or the named UI operation and exclude keyboard input and monitor presentation.

| Operation | Earlier ms | Optimized ms | Speed ratio |
| --- | ---: | ---: | ---: |
| Read and open PDF | 4.104 | 3.318 | 1.24× |
| Page sizes just after open | 2.565 | 2.949 | 0.87× |
| Text and metadata on annotated page | 26.217 | 6.520 | 4.02× |
| Text on ordinary page | 2.795 | 2.756 | 1.01× |
| Page sizes after both text reads | 0.440 | 2.397 | 0.18× |
| Draw text page at 1,280 px | 13.318 | 9.397 | 1.42× |
| Draw same page at 2,816 px | 51.206 | 30.497 | 1.68× |
| Draw image page at 1,280 px | 16.908 | 12.905 | 1.31× |
| Draw eight thumbnails at 176 px | 12.174 | 12.227 | 1.00× |
| Search without preparation, 270 hits | 335.716 | 357.307 | 0.94× |
| New term after first search, one hit | 324.715 | 0.279 | 1,164× |
| Repeat same term | 327.421 | 0.185 | 1,772× |
| Absent term | 324.246 | 0.135 | 2,407× |
| Build visible search sidebar per frame | 0.598 | 0.054 | 11.06× |
| Rotate second page | 30.688 | 24.575 | 1.25× |
| Undo rotation | 16.743 | 0.312 | 53.73× |
| Redo rotation | 16.044 | 0.228 | 70.40× |
| Save to new local file | 56.936 | 44.982 | 1.27× |

- When the search panel opens, idle worker time can prepare up to 512 pages with an approximate 16 MiB budget per document. Foreground requests take priority between pages. On a separate fresh copy of this file, preparation itself took **364.659 ms**. With that work complete, the first query for all 270 headings took **0.379 ms** after submission. The unprepared row above includes full extraction. Expect variability in that measurement. In the [run before the small-print OCR change](https://github.com/potato-clarist-lab/RDF/blob/0930bf568b1cf3ea54bfdafee6e57493a21ec3e1/docs/performance.md) the first unprepared search took 347.8 ms before optimization and 375.8 ms after. Any benefit at first submission depends on how much text is ready when the user presses Enter.
- Search checks every page, including ones outside the cache. Unreadable pages do not shift result page numbers. Edits, OCR, undo and redo invalidate the index. No search text is written to disk. The large factors here apply to cached work. A 100× speedup across the application was not achieved.
- The old annotation lookup serialized the entire document before the later page-size request. That incidentally warmed more page metadata. The new lookup reads the relevant annotation flags directly. The two text reads plus the following page sizes cost 29.452 ms and 11.673 ms respectively, adding their separate medians. The table also shows page sizes in isolation.
- Page rendering uses an opaque RGBA allocation directly and checks for translucent pixels. The regression suite compares complete pixel buffers against the old conversion at multiple rotations and scales. Nonvisible nearby textures have a separate 32 MiB budget. Pinch events update the display immediately and coalesce full-resolution requests for 55 ms.
- Edits share immutable PDF bytes between history and the PDFium reader. The save measurement includes the existing flush to disk. Every timed round reopens the saved PDF and checks page count and orientation.
- These are ordinary reading and editing benchmarks. OCR workloads are verified separately for accuracy and appearance. Small print and some fragmented Chinese headings on tilted scans can require another recognition pass. A fragmented decimal may also use the local English engine if installed.

### Startup

Seven alternating launches per case after one discarded launch per variant, timed in instrumented copies of the earlier build and the size-optimized build before the last search and language-dialog changes.

| First ready frame | Earlier ms | Optimized ms |
| --- | ---: | ---: |
| Home | 572.95 | 560.54 |
| First page of the 270-page PDF | 680.06 | 657.14 |

The timer starts inside Rust main and ends when the UI has built the home frame or has both the first text layer and its full-size page texture. It excludes process creation, final presentation and the screenshot delay. The small differences are within ordinary launch variability.

## Reproduction

Windows x64, Rust 1.100.1, locked dependencies and the same PDFium DLL. The [generated fixture](../scripts/performance_fixture.py) is 7,557,393 bytes in this run. Its 270 mixed portrait and landscape pages contain 270 headings, 8,514 station rows, 13 images and 27 notes. The generator creates a new file and refuses to overwrite it.

```powershell
python scripts/fetch_pdfium.py .rdf-runtime
python scripts/performance_fixture.py dist/bench/Ledger-270.pdf
$env:RDF_PDFIUM_DIR = (Resolve-Path .rdf-runtime).Path
$env:RDF_BENCH_PDF = (Resolve-Path dist/bench/Ledger-270.pdf).Path
cargo +stable test --release --locked --target x86_64-pc-windows-msvc measure_document_workflow -- --ignored --nocapture --test-threads=1
cargo +stable test --release --locked --target x86_64-pc-windows-msvc measure_search_layout -- --ignored --nocapture --test-threads=1
```

The [document benchmark](../src/pdf/benchmark.rs) runs a warm-up and seven measured passes, creating a fresh document per pass. The [sidebar benchmark](../src/app/benchmark.rs) measures 24 frames per sample. Four paired batches alternate which build goes first. The baseline uses a separate checkout with the same test-only timing blocks for the common operations. Preparation runs only in the optimized build on a different document instance. File system caches were left enabled. [Per-batch samples](performance-samples.csv) are sorted within each group of seven as printed by the harness. [Windows screenshots](visual-validation.md) cover the reader, search, OCR and editor workflows.
