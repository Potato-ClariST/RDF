# Windows visual checks for RDF v0.1.0-alpha.15

## Reading and recovery in alpha.15

The [Windows walkthrough](reading-recovery.md) covers selections and markup across pages, PDF links, fit width, view history, reopening recent files and recovering interrupted edits. It includes compact and standard views, password prompts, failure cases and instructions for repeating the package tests.

[![Highlighter crossing the page boundary on Windows](visual/alpha15/drag.png)](reading-recovery.md)

## Scrolling and colour selection in alpha.14

These Windows captures use a [three-page schedule](../tests/fixtures/schedule.pdf), a synthetic ledger and generated PDF fixtures. The standard size is 1,280 × 850 logical points and compact is 720 × 560. Page colours stay the same when the app switches themes.

![Two highlight colours on the same line, shapes, pen, note and added text](visual/palette-page.png)

| Check | Windows views |
| --- | --- |
| New PDF opens in continuous view | [Scroll between pages 1 and 2](visual/scroll-between.png) · [Drag the scrollbar to page 3](visual/scroll-thumb.png) |
| Use the mouse wheel immediately after opening the released EXE | [Dark mode](visual/wheel-crossing.png) · [Compact light mode](visual/wheel-compact.png) · [Page 2 becomes active](visual/wheel-second.png) |
| Highlight while moving through the document | [Pink on page 2](visual/highlight-second.png) · [Reopen with blue on page 3](visual/highlight-third.png) |
| Preserve the active page | [Single page](visual/scroll-single.png) · [Back to continuous](visual/scroll-return.png) · [Open editing on page 154](visual/scroll-edit-compact.png) |
| Pick a colour for selected text | [Right-click in compact reading mode](visual/quick-colours.png) · [Custom teal highlighter](visual/highlight-custom.png) |
| Choose a custom colour | [Pen spectrum](visual/ink-spectrum.png) · [Compact editor](visual/palette-compact.png) · [Reject an invalid HEX value](visual/ink-invalid.png) · [Enter changes the colour and keeps the text draft](visual/palette-text.png) |
| Recolour the first of two highlights | [Undo](visual/highlight-undo.png) · [Redo](visual/highlight-redo.png) · [Reopen in dark mode](visual/highlight-reopened.png) |
| Keep the highlighter colour across app launches | [Select green](visual/highlight-choice.png) · [Restart](visual/highlight-restored.png) · [Double-click a word](visual/highlight-word.png) · [Apply, undo, redo and save](visual/highlight-saved.png) |

The published Windows EXE opened the schedule in reading mode without a view override. Windows sent wheel messages directly to that window. The check looks for two white page margins separated by the canvas during the scroll. It verifies that both navigation buttons are enabled on the middle page, including after Page Down and switching back and forth between modes. The original and final PDF hashes must match.

Windows UI Automation also selected green in light mode, highlighted the first Monday, used undo and redo, and saved the file. After restarting in dark mode the same workflow [saved green again](visual/published-colour.png) with the restored setting. All eight tools retained their separate colours across restarts on the local build. An isolated Windows replay covered highlighter drags, right-click swatches, the custom picker and zoom gestures. Physical trackpad testing was last confirmed on alpha.10.

Independent checks extracted the PDFs with pypdf and rendered them with Poppler at 120 dpi. Checks cover the seven annotation types, note contents, colour, opacity, bounds, unchanged pixels outside the marks and clean pages. A separate test covers shared appearances.

## Finding and replacing text in alpha.14

![Review the highlighted original text and the exact proposed changes](visual/replace-review.png)

- The current match stayed in view at [360% zoom](visual/search-zoom.png) and after wrapping to the [last of 270 matches](visual/search-270.png).
- For a single replacement, only the second occurrence on a line changed. See the [compact review](visual/replace-compact.png), the [same line in dark mode](visual/replace-current.png) and the [next active result](visual/replace-follow.png).
- The [current page](visual/replace-page.png) had four occurrences. The whole file had seven. [Leaving one row unchecked](visual/replace-skip.png) kept that text in place. A complete batch used [one undo step](visual/replace-undo.png), followed by [redo and save](visual/replace-saved.png).
- Checked [Traditional Chinese replacement](visual/replace-traditional.png), [clipped and invisible text skipped](visual/replace-limited.png), [explicit deletion](visual/replace-delete.png) and [an unchanged document after overflow](visual/replace-refused.png).

### Repeat the checks

Use Windows PowerShell 7 with the full portable folder, a desktop that fits the standard test window, Python with pypdf and Pillow, and Poppler's `pdftoppm` on PATH. The [packaged test](../scripts/verify_packaged_find.ps1) uses separate settings and refuses to overwrite an existing test PDF. Run from the repo root with the EXE path assigned to `$exe`.

```powershell
$qa = (New-Item -ItemType Directory -Path "dist/check-$(Get-Date -Format yyyyMMdd-HHmmss)").FullName
foreach ($case in 'Color','SavedColor','Scroll','One','Batch') {
    $theme = if ($case -in 'SavedColor','Scroll','Batch') { 'dark' } else { 'light' }
    ./scripts/verify_packaged_find.ps1 -Executable $exe -TestFolder $qa -Case $case -RunName "Pilot$case" -ProfileName Pilot -Theme $theme -Compact:($case -eq 'One')
}
python scripts/verify_find.py $qa --packaged-prefix Pilot
./scripts/verify_packaged_find.ps1 -Executable $exe -TestFolder $qa -Case Scroll -RunName CompactScroll -Theme light -Compact
```

To repeat the independent PDF checks, set `RDF_PDFIUM_DIR` to the directory containing PDFium and set `RDF_VERIFY_FIND` to an empty test directory before running `cargo test --locked`. With the Traditional Chinese font installed on Windows, run `python scripts/verify_find.py $env:RDF_VERIFY_FIND --chinese --renders "$env:RDF_VERIFY_FIND/renders"`. See the [measurements and reproduction steps](performance.md) for the two separate benchmarks.

## Editing text and forms in alpha.13

All the documents below use synthetic data. The first group comes from a local Windows x64 package with the same executable made available for testing. Windows UI Automation, targeted mouse input and keyboard events operated on separate copies. New processes opened the saved PDFs. The full-size 2,560 × 1,700 and compact 1,440 × 1,120 screenshots are displayed here at the logical size of each window.

![Paragraph preview generated by the PDF renderer](visual/paragraph-actual.png)

- [Adjust a paragraph and check the PDF preview](visual/paragraph-actual.png)
- [Undo returns to the original two lines](visual/paragraph-undo.png)
- [Redo restores the third line](visual/paragraph-redo.png)
- [Reopen the saved paragraph with the other theme](visual/paragraph-open.png)
- [Open the separate form design section](visual/form-designer.png)
- [Add a required name with Insert](visual/form-required.png)
- [Undo field creation](visual/form-removed.png)
- [Redo field creation](visual/form-restored.png)
- [Fill a required text field in Traditional Chinese](visual/form-entry.png)
- [Reopen the form created in the app](visual/form-created.png)
- [Enter a name and move to a dropdown using Tab](visual/form-dropdown.png)
- [Undo the choice while retaining the name](visual/form-choice-undo.png)
- [Redo just the dropdown change](visual/form-choice-redo.png)
- [Reopen the saved choice and name](visual/form-filled.png)
- [Eight types in the compact dark designer](visual/form-compact.png)
- [Preserve imported dimensions and export values](visual/form-import.png)

The original page and the page after Undo matched pixel for pixel. Redo and Save gave identical pages. pypdf independently extracted the three edited lines before the unmodified side label and next section. In the form workflow it read the name 林嘉欣, the required flag in the new field and the choice Afternoon in the separate eight-field example.

### Additional editing cases

A development build replayed pointer and keyboard input and directed Save As to disposable files. Earlier captures show the controls before the final Insert and F6 hints. The release executable does not contain the replay code.

![The saved Traditional Chinese form with two choices selected](visual/fields-many.png)

- [English reflow with original Helvetica, width and spacing controls](visual/paragraph-preview.png)
- [Traditional Chinese local font preview in compact dark mode](visual/paragraph-local.png)
- [A correction that would cover a neighboring object stays in the editor](visual/paragraph-overlap.png)
- [Expanding the selection retains the single-line correction](visual/paragraph-scope.png)
- [A new dropdown with three Traditional Chinese choices](visual/fields-options.png)
- [Renamed Contact as Visitor without losing its value](visual/fields-move.png)
- [Adjusted the dimensions of a filled text field](visual/fields-resize.png)
- [Regenerated appearance in the resized field](visual/fields-narrow.png)
- [Confirmation before removing a populated field](visual/fields-confirm.png)
- [Removed the notes field](visual/fields-deleted.png)
- [Undo restored the notes and their value](visual/fields-undo.png)
- [Redo and Save As kept the other seven fields](visual/fields-redo.png)
- [Arrow keys selected 下午 in a Chinese dropdown](visual/fields-keys.png)
- [Saved a Traditional Chinese name and selected time](visual/fields-chinese.png)
- [Keyboard selection of two nonadjacent choices](visual/fields-space.png)
- [Two saved selections in the multi-select list](visual/fields-many.png)
- [Compact multiline text editor with keyboard hint](visual/fields-paragraph.png)
- [Traditional Chinese form text after soft wrapping](visual/fields-wrapped.png)

### Recheck the saved documents

Use an empty output directory. The Windows integration test writes fixed names for the synthetic fixtures. The [independent verification script](../scripts/verify_editing.py) requires pypdf, Pillow and Poppler's pdftoppm on PATH. It checks 18 documents covering paragraph text and re-editing, field data, appearance streams and rotated pages. Inspect the rendered pages as well as the assertions.

```powershell
python scripts/fetch_pdfium.py .rdf-runtime
$env:RDF_PDFIUM_DIR = (Resolve-Path .rdf-runtime).Path
$env:RDF_VERIFY_EDIT = (New-Item -ItemType Directory -Path dist/edit-check -ErrorAction Stop).FullName
cargo test --locked edited_pdf_reopens -- --nocapture
python -B scripts/verify_editing.py "$env:RDF_VERIFY_EDIT"
Remove-Item Env:RDF_VERIFY_EDIT
```

## Previous Windows checks through alpha.12

All pages and credentials shown here are test data. The packaged application and comparison screenshots, the scan prompt and both recognition confirmations come from portable Windows x64 builds using their bundled PDFium. The other workflow images were taken during alpha.10 development in native windows with scripted keyboard, mouse and gesture input. They show the screens reached during each check. They are scaled to the window’s logical size.

![Dark editor](visual/optimized-editor.png)

For the interaction runs, a separate build replayed events and directed file pickers to temporary copies. The test harness recorded the copy command’s text before it reached the system clipboard. The public build has no replay hook. A physical Windows trackpad was also tested on the earlier alpha.10 build. See [workflow checks](../progress.md) and [timings](performance.md).

The screenshot checks cover visibility, alignment, focus, contrast and reachable controls. The [Windows OCR test](../scripts/verify_windows_ocr.py) independently checks saved text, document geometry and appearance using pypdf and Poppler. Its `--package` option uses Windows accessibility controls to open, cancel and reopen OCR, select each language, start recognition and save. The mixed-file check also undoes and redoes the first recognition, switches languages and applies OCR to all pages. An additional two-page order checks 10-point type, decimal amounts, small rotations and JPEG compression. Both packs were installed for the recognition runs. The three missing-pack tests supplied simulated availability flags to the dialog in the test build. No system languages were removed. Proofread the inferred text before sharing.

## Selection and markup on scans in alpha.12

The downloaded Windows preview recognized the headings in light and dark mode. New RDF processes reopened the saved scans. The screenshots below show live search, drag selection and permanent PDF annotations. The two earlier comparison images show a development build and the published alpha.11.

![A saved underline on a tilted Traditional Chinese scan](visual/ink-slope-underline.png)

Windows supplied the recognition angle. An independent comparison used the original scan angle. At 2,400 pixels on the long side, the English and Chinese headings at 4° both cleared the underline by four pixels after reversing the tilt. On the two narrow crops, the underline stayed inside the page and cleared the letters by three and five pixels respectively. Individual character positions remain approximate. Proofread the extracted text, especially on small print.

- [Drag across the full English heading after reopening](visual/ink-english-drag.png)
- [Select the Traditional Chinese heading in dark mode](visual/ink-chinese-drag.png)
- [Check the recognized page count on the second purchase order](visual/ink-recognition.png)
- [Find the total on both order pages](visual/ink-totals.png)
- [Find the full six-character Chinese heading on the second page of a mixed PDF](visual/ink-mixed-query.png)
- [Before the correction, neighboring letters overlap on a slanted search result](visual/ink-skew-before.png)
- [After the correction, the live search follows the English baseline](visual/ink-skew-after.png)
- [Drag over the tilted Chinese heading](visual/ink-slope-select.png)
- [Reopen the highlighted English scan](visual/ink-slope-highlight.png)
- [Reopen the underlined Chinese scan](visual/ink-slope-underline.png)
- [Compare the previous alpha.11 underline](visual/ink-baseline.png)
- [Check that the line is clear of the characters after reopening](visual/ink-underline.png)
- [Undo the underline while keeping the search result](visual/ink-undo.png)
- [Redo the underline on the same page](visual/ink-redo.png)
- [Check the upright English highlight after saving and reopening](visual/ink-upright.png)
- [Check the English underline on a tightly cropped page](visual/ink-edge-en.png)
- [Check the Traditional Chinese underline at the lower crop edge](visual/ink-edge-zh.png)

## Word alignment in alpha.11

Compared the same English heading in the alpha.10 download and the alpha.11 download. Each run recognized a fresh scan, saved it and reopened it in a new RDF process. The search and drag selections now reach the final letter. The original scanned image remains intact. The boundaries of individual letters within one word are approximate. The fix applies when a new text layer is created.

Windows accessibility controls operated the portable viewer with its own PDFium library. Search input and mouse events were sent to the disposable test window. A drag enabled the copy command. The copy output was tested separately without replacing the system clipboard. Earlier screenshots below show the work leading up to this preview.

![Finding the full heading after closing and reopening RDF](visual/alignment-English-search-after.png)

- [Alpha.10 — incomplete final letter in the highlight on the English scan](visual/alignment-before-word.png)
- [Search for “project archive” in a fresh process](visual/alignment-English-search-after.png)
- [Select the English heading and check the copy command](visual/alignment-English-drag.png)
- [Select the Traditional Chinese heading and check the copy command](visual/alignment-TraditionalChinese-drag.png)
- [One new OCR page and three skipped pages in the four-page PDF](visual/alignment-Mixed-result.png)
- [Jump to the Chinese heading on page two of the mixed PDF](visual/alignment-Mixed-search-after.png)
- [One page recognized with each language, with the original image intact](visual/alignment-Orders-result.png)
- [Both tilted scans contain 184.50 and the second result highlights the total](visual/alignment-Orders-search-after.png)

## Packaged Windows application

- [Light home screen with file and creation actions](visual/optimized-home.png)
- [Dark editor with compact tool groups and three pages](visual/optimized-editor.png)
- [Light reader in a compact window](visual/optimized-small.png)
- [A saved Traditional Chinese scan with searchable text](visual/optimized-chinese.png)
- [Continuous view with the 270-page benchmark file](visual/optimized-reader.png)

## Before and after optimization

Compared the original full-resolution captures from the trackpad-tested preview and the optimized package. The compact reader matched pixel for pixel. The dark editor differed only within the ink button, which shows its hover state in the second image. The document and thumbnails matched exactly. The new start screen centers the actions and adds blank document creation.

- [Earlier home screen](visual/candidate-home.png)
- [Earlier markup screen with the two-page review file](visual/candidate-editor.png)
- [Optimized markup screen on the same page](visual/optimized-notes.png)
- [Earlier compact window after a page insertion](visual/candidate-small.png)
- [Optimized compact window with the same four pages](visual/optimized-inserted.png)

## Reading and navigation

- [Ctrl+wheel and pinch with an annotated page in dark mode](visual/verified-gestures.png)
- [A strikeout applied at high zoom in light mode](visual/verified-gestures-after.png)
- [Continuous scrolling and pointer-anchored zoom](visual/verified-continuous-zoom.png)
- [The third of 270 matches opened from the results list](visual/verified-redo-search-270.png)
- [8,514 matches and a two-line excerpt on a compact screen](visual/verified-many-latest.png)
- [Keyboard navigation in a choice field](visual/choice-tab.png)
- [Keyboard focus on a field on another page](visual/forms-cross.png)
- [Nested outline and bookmark controls](visual/bookmarks.png)

## Creating and organizing PDFs

![Custom page insertion](visual/paper-custom.png)

- [New document, PDF, images and example actions on the compact home screen](visual/verified-start-dark.png)
- [Ctrl+N opens the paper and page count controls](visual/verified-new-ctrl.png)
- [Three landscape A5 pages](visual/choose-a5.png)
- [Searching for the inserted Chinese title after saving and reopening](visual/verified-new-reopen.png)
- [Inserting two custom 180.5 by 245 mm pages](visual/paper-custom.png)
- [Undo restored the original page count](visual/paper-undo.png)
- [Redo and save restored both new pages](visual/paper-redo.png)
- [Page tools on a compact screen](visual/verified-pages-dim.png)
- [Rotated statement in the page manager](visual/verified-manage-rotated.png)
- [Crop preview before releasing the pointer](visual/pages-crop.png)
- [Inserted document pages after saving](visual/pages-inserted.png)

## OCR on Windows

![Reopened scan with the copied Traditional Chinese heading selected](visual/verified-selection-zh-after.png)

![Searching both order pages for the printed total](visual/orders-total.png)

- [The footer offers OCR on an editable scan](visual/optimized-archive.png)
- [Both Windows language packs detected](visual/ocr-packs-both.png)
- [English selected automatically when it is the only available pack (simulated)](visual/ocr-packs-en.png)
- [Traditional Chinese selected as the only available pack (simulated)](visual/ocr-packs-zh.png)
- [Neither language available, with installation instructions and OCR disabled (simulated)](visual/ocr-packs-none.png)
- [The packaged EXE confirms one recognized English page](visual/package-en-result.png)
- [The packaged EXE confirms one recognized Traditional Chinese page](visual/package-zh-result.png)
- [English stays selected after recognizing the previous page and reopening the dialog](visual/ocr-remembered.png)
- [All four pages selected after switching to Traditional Chinese](visual/mixed-all.png)
- [One more page recognized and three skipped after undoing and redoing the first scan](visual/mixed-verified.png)
- [Searching for 184.50 on both scanned orders at 448% zoom](visual/orders-total.png)
- [Dragging over the 54.00 line item and copying the exact number](visual/orders-copy.png)
- [Copying 付款前請先核對發票明細。 from a tilted 10-point JPEG scan](visual/orders-sentence.png)
- [Searching the same Chinese wording after reopening](visual/orders-search-zh.png)
- [Language, orientation and range in dark mode](visual/ocr-turn.png)
- [The four manual directions and automatic detection](visual/ocr-turn-menu.png)
- [English OCR and save on the first page](visual/ocr-english-new.png)
- [Traditional Chinese OCR and save on the second page](visual/ocr-chinese-new.png)
- [Manual left turn for a sideways scan](visual/manual-scan.png)
- [One live match after recognition](visual/final-manual-found.png)
- [Undo restores the scan prompt and zero matches](visual/final-manual-undo.png)
- [Redo restores the match and highlight](visual/final-manual-redo.png)
- [Selecting the recognized heading after reopening](visual/final-manual-reopen.png)
- [An upside-down scan copies Project Archive in reading order](visual/copyok-En-180.png)
- [Finding the complete English heading on all four rotated pages](visual/search-rotated.png)
- [Finding the complete Chinese heading on all four sideways or upright scans](visual/search-zh-reopen.png)
- [English OCR after reopening and copying a selection](visual/verified-selection-after.png)
- [The selected Chinese heading copies as 繁體中文文件](visual/verified-selection-zh-after.png)
- [The highlight follows the cropped scan](visual/crop-new-zh.png)
- [The read-only scan has no OCR shortcut](visual/ocr-locked.png)
- [Image editing cannot separate the scan from its searchable text](visual/verified-objects-protected.png)

## Editing and markup

- [Text formatting and color controls](visual/type-color.png)
- [A long multiline draft in the compact editor](visual/type-overflow.png)
- [Missing glyph warning](visual/type-unavailable.png)
- [Reading back inserted text](visual/typeset-read.png)
- [Dragging an image with the object tool](visual/verified-layout-drag.png)
- [Corner handles on a previously moved object](visual/verified-layout-selected.png)
- [Two lines of highlighted text on a rotated page](visual/review-quad.png)
- [Review markings and shape on the page](visual/review-added.png)
- [Freehand strokes after saving](visual/review-ink.png)
- [Saved comment visible on hover](visual/review-reopened.png)
- [A locked note after pressing Delete](visual/verified-locked-final.png)
- [A locked shape after pressing Delete](visual/verified-locked-ellipse.png)

## Protected documents, signing and redaction

- [Password prompt](visual/password.png)
- [Restricted-document controls](visual/limited.png)
- [Reopened protected document](visual/protected-reopen.png)
- [A signed PDF reopened with an untrusted, disposable test certificate](visual/verified-cert-reopen.png)
- [A change inside the signed bytes is flagged](visual/modified-final.png)
- [A later revision is distinguished from altered signed bytes](visual/appended-final.png)
- [Three proposed redactions on page one](visual/masked-3.png)
- [Confirmation before exporting an image-only copy](visual/masked-confirm.png)
- [The separately exported copy after reopening](visual/redacted-reopen.png)
