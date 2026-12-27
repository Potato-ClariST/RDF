# Progress Log

## Phase 7 · Editing priorities

- The user asked to prioritize the remaining editor workflows once OCR produced usable text. Moved to paragraph layout and form design. Further recognition tuning and a standalone OCR release are deferred.
- Kept the completed reading-order fix. PDFium copied a header together with unrelated rows before the change. The new check reads the whole table, copies individual rows in both directions and highlights only the three intended fields at all four orientations. The Windows worker passed the bilingual order checks before and after saving, including rotating both saved pages. The 30-page set retained all 28 image streams. The changes are not part of the alpha.12 tag.

## Phase 6 · Published alpha.12

- [CI 52111307029](https://github.com/potato-clarist-lab/RDF/actions/runs/52111307029) passed on `5d172e9`. The linux-light-1 runner checked the diff. The linux-heavy runner completed formatting, Clippy, 33 tests and the release build.
- [Windows build 52111607413](https://github.com/potato-clarist-lab/RDF/actions/runs/52111607413) passed 36 tests and published the [preview](https://github.com/potato-clarist-lab/RDF/releases/tag/v0.1.0-alpha.12). The downloaded 6,483,682-byte ZIP matched both the published checksum and the GitHub digest `a1ceaa88a1a579428fe85170c7753848e9e8d9142ece19de19520b4482b646f2`. Its six files totaled 13,226,009 bytes, including a 6,072,832-byte EXE. Checked the PDFium digest separately.
- The downloaded Windows app passed the ten-page recognition workflow. The saved English highlight and Chinese underline on tilted pages matched the local candidate in Poppler at 2,400 pixels. The six-character query, selection edges, undo, redo, crop and re-open checks passed. Compared eight desktop views. Three were pixel identical and the other five differed at the page cursor only. Refreshed the [Windows gallery](docs/visual-validation.md#selection-and-markup-on-scans-in-alpha12).

## Phase 5i · Underlines on scanned pages

- Reproduced the misplaced Traditional Chinese underline with the downloaded alpha.11 EXE. A second check on the English purchase order found a 21-pixel offset at a page height of 2,400 pixels. The corrected English underline starts within two pixels of the heading. The original image remains visible.
- A test using text tilted by 0.12 radians failed with 無法標記斜向排列的文字. With the correction, the ordinary Windows tests passed. They check that tilted underlines follow the text, stay below the selected word and disappear on undo in each of four page orientations. Narrow crop boxes are checked independently.
- Added an extra pair of scans tilted by 4° in opposite directions. The first Windows run preserved the English heading but split the first two Traditional Chinese characters into unrelated fragments. Compared 169 pairs of scale and angle. Retried only the broken line groups that matched the original position and at least half of the distinct letter positions. Windows then read the complete heading at the original 13 angles and ten more. Other parts of some pages still had missing punctuation and isolated errors.
- Windows passed the tilted and upright scan checks. The initial user-interface screenshots showed dark bands between letters during search and drag selection on tilted lines. The saved English highlight and Traditional Chinese underline already followed the baseline. Changed the live paint to use the same corners as the saved PDF. A record of each angled glyph is kept only for scans that need it.
- Compared underlines on two tightly cropped pages with Poppler at 2,400 pixels across the page. Each appearance stopped at the lower crop edge, leaving a three-pixel gap after the English descender and five pixels after the Chinese strokes. The PDF retained the original text coordinates.
- A strict comparison of upright selection coordinates found a change of 0.00002 PDF points caused by subtracting the image center and adding it back. Skipping that calculation on unskewed text preserved all 218 text matrices for the 26 pages without tilt. Reopening an upright Chinese heading confirmed that its original selection coordinates matched alpha.11 exactly. The new line cleared its lowest stroke by six pixels at a page height of 2,400 pixels.
- Verified [live search](docs/visual/ink-skew-after.png) and [drag selection](docs/visual/ink-slope-select.png) in full-resolution Windows captures. The first implementation painted 1,876 nearby background pixels twice on the English heading and 879 on the Chinese heading. The corrected overlay painted none of these pixels twice. The only changed regions were the selected headings. The saved annotation renders and the reopened pages remained identical. The PDFium regression includes a reverse selection of three letters within a tilted word at all four rotations. It also checks the exact word and space boundaries when the scan has no tilt.
- Rendered the original and OCR copies with Poppler and compared extracted strings with pypdf. All 30 pages passed, including the unchanged digital page and blank page. All 28 original image streams remained intact. For all 26 headings that received an underline, the line cleared the letters and the annotation preserved the page boxes and text. At 2,400 pixels on the long side, both 4° samples had a four-pixel gap after compensating for the tilt. Poppler reported missing display fonts for Symbol and ArialUnicode on this machine while reading the mixed file. The original and saved digital page rendered identically.
- Across the same nine PDFs and 28 pages as alpha.10, the saved OCR layer added 78,953 bytes. This is 23.2% less data than in alpha.10. The four decimal amounts and both complete headings survived recognition on the bilingual order.
- Windows passed 36 debug tests, 36 release tests, Clippy with warnings denied, formatting and eleven independent saved-document checks. The two timing tests ran separately.
- Eight ordinary desktop views were compared against the alpha.11 download. The home, editor and two compact views were identical down to the pixel. The other four changed only under the page cursor and in the four-pixel scrollbar strip on the 270-page file. The portable EXE opened, cancelled and restarted recognition in both languages. Reopened copies retained the search hits, selection and saved marks in light and dark modes. See the [Windows gallery](docs/visual-validation.md#selection-and-markup-on-scans-in-alpha12).
- Checked ten pages in five documents through the [packaged Windows test](scripts/verify_packaged_ocr.ps1). In a separate desktop replay the mixed-file result count was still one when the simulated text input sent only two of six characters. Sending one character per key sequence and comparing the actual [query and highlight](docs/visual/ink-mixed-query.png) verified all six. Independent extraction also returned the complete heading from the saved document. The first local batch looked in the wrong temporary folder for the mixed-file output. Reran it with the sample path and the other test files in the same folder.
- [Paired Windows benchmarks](docs/performance.md) ran 28 samples per operation. The median time for a repeat query changed from 327.421 to 0.185 ms, the first unprepared search from 335.716 to 357.307 ms, rendering at 2,816 pixels from 51.206 to 30.497 ms and undo from 16.743 to 0.312 ms. The local package shrank from 17,358,272 to 13,267,972 bytes. The requested 100× speedup was confined to cached operations. The size and overall speed targets remain unmet.

## Phase 6 · Published alpha.11

- [CI 52103949393](https://github.com/potato-clarist-lab/RDF/actions/runs/52103949393) passed at `89d0f79`. The organization's linux-light-1 runner checked the patch. The linux-heavy runner ran formatting, Clippy, 29 tests and the release build.
- [Windows build 52104224362](https://github.com/potato-clarist-lab/RDF/actions/runs/52104224362) passed 32 tests and published the [preview](https://github.com/potato-clarist-lab/RDF/releases/tag/v0.1.0-alpha.11). Downloaded the 6,477,622-byte ZIP. Its SHA-256 matched the published checksum and asset digest `f0be1f65c88b769c823715d72f7cb33bcaee804cb0a2142fd49d48e5d91fdfe6`. The extracted folder contained 13,214,306 bytes, including a 6,061,568-byte EXE.
- Repeated the eight portable OCR pages and eight desktop views from the download. The views matched the local package pixel for pixel. After saving and reopening, both the search highlight and drag selection matched the printed English heading at both ends. The Traditional Chinese edges were within one pixel. Verified the same two headings again after highlighting or underlining, undo, redo and reopening. A close-up showed the Chinese underline crossing the bottom strokes. Phase 5i addresses the placement.

## Phase 5h · Word alignment and smaller saved files

- Compared the same scan in two fresh processes after OCR and a save. In alpha.10 the highlight and drag stopped 13 physical pixels short of the last letter of Project Archive. In the alpha.11 candidate the English selection matches both outer edges and the Traditional Chinese selection remains within one pixel. See the [before](docs/visual/alignment-before-word.png) and [after](docs/visual/alignment-English-drag.png) selections.
- Added a regression with the same word at two widths, a wide word and a narrow space. Search, copying and every boundary pass at all four orientations even without Windows OCR packs. The installed-engine test checks that the last glyph itself covers the printed edge before and after reopening.
- Reran the 28-page Windows check. Text, page boxes and page images passed independent verification with pypdf and Poppler. The new text layer added 78,806 bytes across nine PDFs compared to 102,827 in alpha.10. Visible Traditional Chinese text was also inserted and replaced on pages at four rotations, then rendered outside RDF.
- Ran the portable app through English and Traditional Chinese recognition, cancellation, undo, redo, skipping already searchable and blank pages and saving. Fresh instances found both headings, the Chinese page of the mixed document and both occurrences of 184.50 on the tilted orders. Dragging the headings enabled the copy command. The separate interaction test checked the string sent for copying.
- Compared eight views, including both themes, the 270-page file, annotations and compact layouts. All eight matched the preceding local package pixel for pixel. The [gallery](https://github.com/potato-clarist-lab/RDF/blob/v0.1.0-alpha.11/docs/visual-validation.md) includes 89 images. Windows passed formatting and Clippy, 32 debug and 32 release tests, plus eleven independent document checks. The two ignored benchmarks ran separately.
- In [28 samples per operation](https://github.com/potato-clarist-lab/RDF/blob/v0.1.0-alpha.11/docs/performance.md), the median repeated search changed from 286.871 to 0.170 ms, the first unprepared search from 294.5 to 302.6 ms, drawing at 2,816 px from 45.3 to 26.4 ms, and undo from 15.365 to 0.230 ms. The local portable folder shrank from 17,358,272 to 13,257,293 bytes. The result falls short of 100× across the application.

## Phase 6 · Published alpha.10

- [CI 52101089459](https://github.com/potato-clarist-lab/RDF/actions/runs/52101089459) passed at `96a7b96`. The organization's ARM64 linux-light-2 runner checked the patch. The linux-heavy runner ran rustfmt, Clippy, 29 tests and the optimized build. The two timing tests were run separately on Windows.
- [Windows build 52101369225](https://github.com/potato-clarist-lab/RDF/actions/runs/52101369225) passed 32 tests and published the [Windows preview](https://github.com/potato-clarist-lab/RDF/releases/tag/v0.1.0-alpha.10). Downloaded the 6,475,393-byte ZIP and verified SHA-256 `d85b7342ccf38c6aee4a5c771f457cdcdd7fed0da5a86cc45c4e029ab9bdf3cf` against the checksum and the GitHub asset digest. The extracted folder contained exactly six expected files, 13,209,005 bytes total. RDF.exe was 6,056,448 bytes. The PDFium DLL matched the original.
- Ran the extracted EXE without a PDFium override. All eight reader and editor screenshots matched the corresponding local build pixel for pixel. All eight packaged OCR pages passed the text, geometry and pixel checks. Fresh instances found the English and Traditional Chinese headings and enabled copy after a drag. At full resolution, part of the last English letter fell outside the selection. Phase 5h follows up on the alignment.

## Phase 5g · OCR on small printed text

- Tested image-only purchase orders with 10–12 pt type on a tinted background, JPEG quality 47 and slight skew. The English page is 145 dpi at +1.15° and the Traditional Chinese page is 190 dpi at −0.85°. The earlier run misread 包裝用紙 and split or misread the four amounts on the Chinese page. It passed the large-type tests.
- Retested small Traditional Chinese text at higher resolution when the first pass found mostly short word boxes. For split numeric fields only, RDF can use an independent English reading of the same pixels when the pack is installed, the field edges coincide and the digits agree. The original scan stays visible. The text layer can still misread data or give table cells in column order.
- Both pages now yield `32.50`, `98.00`, `54.00` and `184.50` exactly with both packs installed. PDFium found and copied each value. After reopening, the reader highlighted [the total on both pages](docs/visual/orders-total.png), copied [54.00](docs/visual/orders-copy.png) and [付款前請先核對發票明細。](docs/visual/orders-sentence.png) exactly, and [found the Chinese phrase](docs/visual/orders-search-zh.png). The interaction replay records the text submitted to the clipboard.
- Windows passed formatting and Clippy, 32 debug tests and 32 release tests. The two performance tests run separately. The 28-page OCR check passed, including both types of page rotation, cropping and scaling. A separate desktop run through the portable EXE opened, cancelled and reopened OCR, used both language packs, undid and redid recognition and saved four disposable PDFs. pypdf checked the resulting text and page geometry. Poppler returned identical before and after pixels on all eight pages, including the existing digital page and the blank page.
- Compared eight portable views before and after the small-print changes. Seven screenshots were pixel-identical. In the eighth, the changed pixels were confined to a toolbar button. The local EXE is 6,098,432 bytes, the six-file distribution 13,250,968 and the ZIP 6,488,404. On the 270-page fixture, unprepared search time rose from 313.8 to 325.1 ms while repeated search fell from 323.4 to 0.173 ms. Drawing at 2,816 px fell from 63.3 to 28.8 ms and undo from 17.45 to 0.265 ms.
- See the [81 Windows screenshots](https://github.com/potato-clarist-lab/RDF/blob/v0.1.0-alpha.10/docs/visual-validation.md) and [paired performance measurements](https://github.com/potato-clarist-lab/RDF/blob/v0.1.0-alpha.10/docs/performance.md). The Phase 5f measurements below refer to the preceding build.

## Phase 5f · Size and performance

- The user requested a 100× size and speed improvement while preserving all features. The original working preview remains available for comparison. Its EXE is 10,222,592 bytes, PDFium is 7,122,944 bytes, and the ZIP is 7,880,538 bytes. The baseline CI passed on linux-light-1 and linux-heavy in run 52088587478.

- Windows OCR now exposes a direct action on editable image pages, including cropped scans. When a search is open, the active query is refreshed after OCR, edits, undo and redo. The same Windows replay showed zero matches before OCR, one after OCR, zero after undo and one after redo. Selecting the saved heading after reopening produced the full phrase.
- Verified English and Traditional Chinese with the installed Windows OCR engines, PDFium and two independent readers. The 26-page set includes two image-only pages, an existing digital page, a blank page, both languages at all four rotations with and without the PDF rotation flag, plus crops, half-size pages and 1.8× magnification. The checks cover heading search, the number 2486, geometric selection, unchanged page boxes and unchanged rendered pixels. Reproduce with `python scripts/verify_windows_ocr.py`.
- Compared the four bundled fonts byte for byte after lossless compression, including fallback order and scale. Checked all available glyph bounds on an example page at four rotations with and without cropping against PDFium's coordinate conversion. The maximum permitted difference was one grid unit in 10,000. The old and new page renderers also produced identical pixels in the regression suite.

- Tested OCR via the toolbar in the portable application as well as through the worker. The two generated, image-only PDF copies reopened in pypdf with the exact headings Project Archive and 繁體中文文件 and reference AC 2486. Windows missed one final punctuation mark on a Chinese body line. Poppler reported unavailable fallback fonts on this PC, with identical pre/post OCR page pixels and independent PDFium coverage.
- Replaced per-search text extraction with a 16 MiB in-memory index tied to a document revision and bounded look-ahead while the search panel is open. Verified foreground priority, panel cancellation, tab changes, edits, history invalidation, a deliberately tiny cache and missing page text. Explicit searches still visit every page. Compared cached and fresh page numbers, counts and excerpts on the 270-page fixture.

- Reproduced a Windows access violation between language detection and the next OCR operation. Kept the Windows Runtime initialized for the PDF worker's lifetime. Default Windows tests now query available packs twice and, where English OCR is available, export the example as an image, recognize it and check the saved page for the heading and identical pixels. The optional bilingual suite requires both packs and tests all four orientations.
- Ran the portable EXE on separate English and Traditional Chinese scans and a four-page mixed document. Windows accessibility controls opened, cancelled and reopened the dialog in each run. In the mixed document we recognized the English scan, undid and redid that change, switched to Traditional Chinese and selected all four pages. Exactly one new page was recognized and three skipped. pypdf and Poppler verified all six saved pages. The dialog also remembered English for the next page in a separate input replay. Checked the single-language and no-pack layouts with simulated availability.
- Windows formatting and Clippy passed. The release and debug suites each passed 29 tests with the two benchmarks run separately. Ran all eleven local output checks for creation and insertion, layout, notes, objects, OCR, pages, protection, redaction, review and signatures. The [Windows gallery](https://github.com/potato-clarist-lab/RDF/blob/0930bf568b1cf3ea54bfdafee6e57493a21ec3e1/docs/visual-validation.md) contained 77 captures. The compact reader was pixel-identical to the earlier preview. Only the hovered ink button changed in the editor comparison.
- The [paired Windows measurements](https://github.com/potato-clarist-lab/RDF/blob/0930bf568b1cf3ea54bfdafee6e57493a21ec3e1/docs/performance.md) include 28 timed samples per operation. The EXE shrank 40.5%, the extracted folder 23.8% and the ZIP 17.8%. At 2,816 px, drawing fell from 52.0 to 32.3 ms. Undo fell from 17.90 to 0.32 ms and a repeated search from 344.64 to 0.244 ms. The cold search in this run took 28.0 ms longer and one page-size query after text extraction also took longer. Only cached searches exceeded 100×. The requested whole-app speed and size factors remain unmet.

## Phase 5e · Blank documents and pages

- Opened the creation dialog from the home screen, File menu and Ctrl+N in regular and compact layouts. Verified cancellation, creating a separate unsaved tab, preset dimensions and landscape orientation. Saved three A5 landscape pages with the text 第一份文件 2026 on the first page. Reopened it and found the new text in the UI.
- Inserted two custom 180.5 × 245 mm pages between a statement and a retention policy. Verified undo, redo, save and reopen. pypdf checked every page dimension to within 0.02 mm and the original order. Poppler confirmed the blank page was white and the edited first page contained visible text.

## Phase 5d · Review and markup

- The user confirmed the physical Windows trackpad worked in the alpha.10 build. Windows replay screenshots also show Ctrl+wheel and pinch at 256% in single-page mode, including the position after editing, and 187% in continuous mode.

- Verified highlights, underlines, strikeouts, ellipses and squares in the updated editor. A two-line selection made two quads in one annotation. PDFium and Poppler rendered them on all four cropped page orientations. The tests compare undo, redo and reopen against the corresponding renders. Page markup also works from the context menu and with a markup tool selected before dragging.
- Saved two pen strokes, moved an ellipse, undid, redid and opened a fresh copy. pypdf read the expected coordinates and the Chinese note. Confirmed the tooltip in reading mode, editing on double-click, the compact note panel, and removal with Delete. A separately created LockedContents fixture exposed a wrapper flag mismatch. Reading the actual PDF flags now prevents changing the locked note and shape. Test fixtures write the raw flags independently.
- Verified that all ten page controls are visible in the compact window. Reordered, inserted, deleted, rotated, cropped, merged, extracted, split and exported PNG using disposable files. pypdf verified page order and crop bounds. The extracted and split pages rendered pixel-identically in Poppler, including the annotations, and the PNG measured 2400 × 3200.
- All 19 debug and optimized Windows tests passed, plus Clippy and rustfmt. Started the local portable build with its packaged DLL and reviewed the home screen and reader in light and dark modes. The test build is kept separate for physical trackpad feedback.

## Phase 5c · Direct object editing

- In Windows light and dark mode, selected a text run and an image, dragged each one and changed its size from a corner. Four undos returned the document to its original layout and clean state. Repeated with redo, save and a fresh app process. Checked cancellation, focus via Enter, and removal of text and images including undo and reopen.
- Verified original and changed regions separately in Poppler and checked text in pypdf. PDFium also verified cropped and rotated pages. Fixed a false rejection when PDFium inferred a space between neighboring runs after one moved. The editor still checks each neighbor before committing a change.
- The compact view now explains why an image with overlapping invisible OCR text cannot move independently. Delete did nothing on the protected scan. All 18 Windows tests and Clippy passed before the review tool changes.

## Phase 5b · Text placement and correction

- Reviewed new multiline text in light and dark Windows layouts. The compact dialog keeps long text scrollable, indicates the chosen color with a checkmark and keeps the draft intact on missing glyphs or overflow. Tested both Apply and Ctrl+Enter.
- Inserted bold blue mixed Chinese and English text on cropped pages in all four orientations. After undo, redo, save and reopening, PDFium and pypdf found both lines in order. Poppler showed the same positions before and after a correction to the first line. Checked selection and copying in the app and visually inspected the reopened text at 200% zoom.
- Verified changing the first line again to English after redoing the correction. Each replacement now also checks the unchanged text objects before committing. Rechecked standard and CAdES detached signatures from another signing program.

## Phase 5 · Windows visual acceptance

- Reviewed the existing Windows reader and editor before adding the document tools. Tests use synthetic documents, an isolated replay build with native egui screenshots, and independent file inspection. Replay code and test identities stay outside the release.
- OCR on English and Traditional Chinese image pages preserved every compared pixel in both PDFium and Poppler. The original digital and blank pages remained unchanged. pypdf extracted both headings and complete lines. Reviewed compact OCR settings, English and Traditional Chinese selection, undo, and the reopened Chinese search result.
- The rotated regression caught clipping of the first character at 270 degrees. Searching and copying now use actual crop coordinates. All four orientations passed. A single-cell embedded metrics font and joining adjacent Han characters also fixed missing characters and spurious spaces in other readers.
- Created AES-256 copies, opened encrypted fixtures, tested wrong passwords, and saved annotations with AES-128 and AES-256. pypdf independently reopened both outputs with both owner and reader passwords and checked the Chinese note. Reviewed password entry, retry, password creation, protected editing and the restricted view. Some AES-128 owner credentials produced an unusable editable document. The worker now compares each working page against PDFium's original rendering and text, retaining the original read-only on a mismatch.

- Windows signed a copy using a disposable test identity. Verified detached CMS content separately from the Windows chain result. The unknown local issuer was reported. A changed MediaBox failed, appended bytes were reported as outside coverage, and the read-only save was byte-identical. pyHanko independently confirmed all three cases offline with the fixture certificate as a local test anchor.
- Reviewed dark and light redaction previews including page thumbnails, undo, redo, confirmation, discard and mid-export cancellation. PDFium, Poppler and pypdf checked masked text, an embedded PIN image, vector circles, a second page and a cropped rotated page. A two-revision source had a note, an attachment, metadata and a bookmark. The export contained one RGB image per page, no prior revisions, searchable text, annotations or attachments. Checked the source remained unchanged and refused attempts to overwrite an existing output.

## Session: 2026-12-11

### Phase 3 completion

- Added direct ink dragging and four corner handles for rectangle and ellipse annotations in Edit mode. Each completed gesture submits one PDF edit.
- Canvas replay checked one edit per gesture, and PDFium verified undo, redo, and save/reopen on normal and rotated, cropped pages. Windows formatting and Clippy checks passed.
- In the native app, replayed an ink drag and a rectangle resize. Two Ctrl+Z presses returned the PDF to its original layout. Repeated both edits, pressed Ctrl+S, and opened the saved PDF in a new app process.
- pypdf independently confirmed both paths in the moved ink, the resized bounds, and the preserved annotation metadata, border style and existing appearance streams. Poppler rendered the moved ink and both resized shapes.
- Reviewed native Windows screenshots for the dark-mode resize handles, light-mode ink drag, undo, save, and reopening. Interaction captures used an isolated build with replayed input.
- The alpha.8 release run caught a race between two tests initializing the process-wide PDFium library. The annotation round-trip checks now use the existing PDF integration test's binding. The release candidate advanced to alpha.9 so the failed tag retains its original commit.
- All 14 tests passed in three consecutive optimized Windows runs. A separate native replay confirmed that resizing an imported ellipse saved its new bounds and left the rectangle at its original size.

### Phase 4 completion

- Added the four AcroForm choice controls. PDFium reopened each edit, pypdf confirmed export values and custom text, and the Poppler render displayed the saved selections. The editable dropdown uses PDFium character input so it commits the custom value through the form engine.
- Replayed F6, Tab, Shift+Tab, and Enter on Windows. Confirmed the focus ring, accessible field labels, modal activation, and forward and reverse traversal across a page without fields.
- Verified bookmark branch removal, sibling reordering, nesting, and retargeting after reopening. Undo and redo restored the expected hierarchy. Reviewed the bookmark commands in dark mode and replaced a missing menu glyph with a three-dot label.
- Navigated a 270-page synthetic PDF in the Windows app. Verified rendered image-only landscape content, mixed page sizes, and English and Traditional Chinese text extraction. Captured the landscape page and adjacent portrait page together.
- Selected Microsoft Print to PDF in the native dialog, captured the dialog, cancelled, and confirmed the app returned to the document. The single-page print-output check is recorded in the previous session.
- Captured Windows keyboard focus, the multi-select dialog, the bookmark menu, mixed-page navigation, and the native print dialog. Screenshots used an instrumented test build with replayed input. The accessibility check inspected the AccessKit tree. Manual screen-reader testing remains open.
- All 13 Windows tests, formatting, and Clippy passed.

## Session: 2026-12-10

### Current Status
- **Phase:** 4 - Navigation, forms and output
- **Started:** 2026-12-10

### Actions Taken
- Recorded the full application plan and acceptance gates before implementation.
- Added canvas zoom, character selection, selected-text clipboard copying, click-to-insert, and double-click original text editing.
- Captured Windows editor screenshots in both themes at normal and compact window sizes.
- Exercised a page-tools round trip with a real rendered highlight, crop, extraction, import and image-to-PDF creation.
- Added split and PNG export and reopened both split parts. Added on-page search marks and embedded outline navigation.
- Published alpha.3, verified the downloaded ZIP checksum, launched RDF.exe, and captured the dark-mode editor. Git-only CI ran on `linux-light-2` and Rust CI ran on `linux-heavy` in [run 48481310467](https://github.com/potato-clarist-lab/RDF/actions/runs/48481310467).
- Added page reordering, editable text notes, rectangular and ink annotations, and image placement. Verified undo and confirmed that Poppler displays the rectangle, ink, and image on the rotated test page.
- Added document tabs. Tested independent undo and redo, restoring page and zoom, saving to a new file, protecting a path used by another tab, and finding unsaved inactive tabs on quit. Captured the Windows app at normal width in dark mode and compact width in light mode.
- Published and downloaded [alpha.4](https://github.com/potato-clarist-lab/RDF/releases/tag/v0.1.0-alpha.4), verified SHA-256, then launched the packaged Windows executable with its bundled PDFium. [CI](https://github.com/potato-clarist-lab/RDF/actions/runs/48483817643) passed on `linux-light-1` and `linux-heavy`.
- Added continuous reading. Verified mixed page geometry and zoom anchoring, replayed selection and copy on the second visible page, and reviewed a live dark-mode screenshot with mixed sizes and rotation.
- Verified a saved square, ink list, and Traditional Chinese note with pypdf.
- Added and renamed embedded bookmarks, including Traditional Chinese titles. Verified existing parent/child structure and page destinations using a pypdf-generated fixture and reopened the result in pypdf.
- Published [alpha.5](https://github.com/potato-clarist-lab/RDF/releases/tag/v0.1.0-alpha.5). Verified its ZIP checksum and captured its dark-mode continuous layout from the downloaded Windows executable. [CI](https://github.com/potato-clarist-lab/RDF/actions/runs/48485674652) passed on `linux-light-1` and `linux-heavy`.
- Added PDFium AcroForm text and checkbox input. Used a ReportLab-generated PDF with one text field and one checkbox, then reopened the saved values in pypdf. The compact synthetic form fixture is also exercised in CI.
- Added Windows printing with a native printer and page range dialog. Verified the print path generated a one-page PDF by sending one synthetic page to Microsoft Print to PDF. Printer selection and cancellation through the visible dialog remain open.
- Added radio group selection. The synthetic two-option field retained exactly one checked widget after switching, and pypdf read the expected group value from the saved file.
- Addressed white cursors on white PDF pages. A canvas regression reproduced delegation to the system crosshair, then verified black and white strokes in both themes and restoration of the system cursor outside the page.

### Test Results
| Test | Expected | Actual | Status |
|------|----------|--------|--------|
| Canvas zoom replay on alpha.2 baseline | Ctrl+wheel and pinch change the page zoom | The first Ctrl+wheel input left the zoom unchanged | Reproduced |
| Canvas zoom replay after routing inputs | Both inputs change the page zoom | Both cases passed | Passed |
| Reverse drag, clipboard and placement | Copy the exact two-line range and focus the editor after a click | Windows tests passed | Passed |
| PDF round trip | Preserve text after edit, undo and rotation, and reopen saved documents | Windows PDFium test passed | Passed |
| Preview candidate | Seven tests, Clippy and formatting checks pass | All passed on Windows | Passed |
| Tabs | Keep documents, dirty flags, view positions and history separate | Eight tests and Clippy passed on Windows | Passed |

### Errors
| Error | Resolution |
|-------|------------|
| PDFium returns quadrilateral bounds and a page object retains its page borrow | Convert the bounds with `to_rect` and release the object before regenerating the page. |
| The installed annotation wrapper has no `append` method | Use its attachment-point creation API and verify a color change in the PDF raster. |
| Native window automation reported local input | Leave the live test window alone. Use input-event regressions and native app screenshots for repeatable verification. |
| Poppler reported an invalid ink list for a path-only annotation | Create the standard InkList with PDFium and verify the saved stroke in Poppler. |

### Phase 7 · Paragraph layout

- The user chose to keep the current OCR output and prioritize other editing work. Added single-line and paragraph modes, opt-in adjacent lines, a PDF-rendered preview, line width and spacing controls, and checks for newly covered content.
- A Windows experiment showed that PDFium emitted a single-string TJ array for Helvetica. Support both plain strings and these arrays. Reject unexpected positioning and verify every saved line, neighboring text, positions and page bounds before committing.
- The Windows PDF integration test passed reflow, conflicts, preview without history mutation, undo, redo and reopen. pypdf read the correct text and sequence in eight English and Traditional Chinese outputs at four rotations. Poppler rendered all eight. Pixel changes on the two upright samples were confined to the edited area despite a font configuration warning for two unused display fonts.
- Windows captures showed a long single-line correction could trigger an overlap warning. Allow the draft to expand to adjacent lines without retyping. Keep the line and paragraph drafts separate when switching scope.
- Windows replay checked the compact dark Chinese preview, standard light English preview, a blocked overlap, switching scope with a correction, undo, redo and Save As. The saved page and the reopened page in dark mode matched pixel for pixel inside the page. The test harness was corrected to paste real line breaks. Windows tests passed 40 cases with two benchmark-only cases ignored. Clippy passed.

### Phase 7 · Form design

- Added text, multiline text, checkbox, radio group, fixed or editable dropdown, single and multiple list selection. The designer works independently from filling. Users can draw a field, move it, resize it or enter exact bounds in points, name it, set a description and required flag, and confirm removal.
- Windows tests exercise adding all eight types, entering data, moving and renaming fields, retaining filled values when choices change order, undo and redo, deletion, reopening, overlap rejection, imported export values and four rotations on a cropped page. PDFium initially reported an empty radio group as entirely checked. Testing now verifies no initial selection and exactly one selection after switching.
- Windows captures show the light and compact dark designer. The UI replay created Contact and 時段 with three Chinese options. F6, Tab and Shift+Tab focused the expected fields. A separate replay moved Contact and renamed it Visitor. pypdf confirmed that the other values and the entered name survived the change.
- The first external rendering of a resized filled field exposed distorted text. The 154.77 × 54.72 pt widget retained the old 208.35 × 37.89 pt appearance. Rebuild RDF variable appearances after resizing and filling. Use actual font advances, embed available permitted CJK subsets and wrap the appearance separately from the stored line breaks.
- The revised Windows tests passed 41 cases with two opt-in benchmarks skipped. pypdf verified the new appearance dimensions, text values, Unicode maps and explicit newline. Poppler displayed the resized English and Traditional Chinese names and the wrapped Chinese notes at the intended aspect ratio. Added arrow navigation, Enter to submit and Ctrl+Enter for multiline forms.

- A new test edits the wrapped paragraph twice after reopening. The first edit uses local Helvetica, the second uses the saved font. The next paragraph after an intentional blank line and the side label retain their positions. pypdf and Poppler confirmed the second edit.
- A first packaging check completed 41 optimized Windows tests. Windows accessibility controls filled the name and dropdown, then applied undo, redo and save. A separate run displayed the import dialog at 720 × 560. A focused toolbar button consumed the Insert workflow. Add a regression with keyboard focus on the button and on the search field, and expose an accessible insertion button.

- The packaged app now accepts Insert after activating the designer from the keyboard. Keyboard shortcuts leave search editing intact. The new regression covers both cases. Windows debug and optimized builds passed 41 tests each. The two opt-in benchmarks ran separately, and formatting and Clippy passed.
- Windows UI Automation and targeted window input exercised the local package. Double-clicking the original text, including the next line and previewing the change produced three lines. The page exactly matched the original after Undo and matched the applied image after Redo and Save. The first scripted click missed its target while packaging. A repeat on a fresh copy after measurement reached the dialog and completed the workflow.
- A separate run inserted the required field 姓名, undid and redid it, entered 林嘉欣 and saved. A third run filled the eight-field form and used Tab and the arrow keys to select Afternoon. Undo kept the name, and Redo followed by Save produced the same page pixels. A new process opened each PDF. pypdf checked the paragraph, flag, name and selected value. The [Windows gallery](docs/visual-validation.md) adds 16 package views and 18 development cases. The [external checks](scripts/verify_editing.py) passed 18 synthetic PDFs in pypdf and Poppler.
- [The paired measurements](docs/performance.md) show faster repeat searches, rotation history, page rendering and saving compared with the initial build. First search before indexing is slower. The local portable folder is 22.2% smaller. Total size and speed do not meet a 100× target.
- Redaction still flattens the entire output. Signature checks use locally available trust information. Automated Windows accessibility controls do not establish that a manual screen reader session passes. These limits remain visible in the plan.

- [CI](https://github.com/potato-clarist-lab/RDF/actions/runs/52119585413) passed for `f5c853f`. The self-hosted linux-light-1 runner checked the Git patch. The self-hosted linux-heavy runner passed formatting, Clippy, 38 tests and an optimized Rust build. Two benchmarks were opt-in. Pushed the alpha.13 tag for the Windows build.

- The [alpha.13 Windows workflow](https://github.com/potato-clarist-lab/RDF/actions/runs/52119877493) passed all 41 regular tests. Downloaded both [published assets](https://github.com/potato-clarist-lab/RDF/releases/tag/v0.1.0-alpha.13), compared GitHub digests, matched the ZIP checksum and verified all six files and the PDFium binary. ZIP SHA-256 was `77a6363f55ec52daabbda00b6e82a60ca8f1c1b403f4790da485515b0a89a7b2`. The downloaded EXE, folder and ZIP measured 6,306,816, 13,461,463 and 6,571,599 bytes. All 11 Windows views matched the local package pixel for pixel, including the saved paragraph, the new required name field and the completed name and dropdown.

### Phase 8 · Finding and replacing text

- The unprepared search blocks the PDF worker while reading every page. On the latest 270-page run that took 214.43 ms. A cached query took 0.14 ms. The existing search sidebar links to pages, with no way to move between individual occurrences or replace them. Keep the existing full-query measurement and measure time to the first usable results separately.

- The worker now checks queued requests between batches. The first batch has an 8 ms budget and later batches have 16 ms. Each finishes at least one page. A cancellation flag prevents an old query from updating a new search. When copying is restricted the worker omits excerpts.
- The first seven optimized passes on the 270-page ledger returned the first matching batch in 8.451 ms and the complete result in 196.892 ms, excluding queue and display time. The previous complete scan measured 214.429 ms in a different run. Use a paired comparison for the release.
- Windows replay checked two occurrences on one line, F3 and Shift+F3, wrapping through the last occurrence on page 3, changing the query with Ctrl+F, a 360% continuous view and page 270 of the ledger. The zoomed page and the result list both followed the active match.
