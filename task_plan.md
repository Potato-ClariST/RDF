# Task Plan: RDF desktop PDF reader and editor

## Goal
Build an offline Windows PDF editor that can take on the work people use paid desktop PDF software for. Use [Acrobat Pro](https://www.adobe.com/acrobat/pricing/compare-versions.html) as a reference for editing, page organization, review, forms and document protection. Judge each workflow by how quickly a person can finish it, what survives saving, and whether an independent reader can open the result.

## Next Step
Add toolbar zoom presets and a percentage field. Resume Phase 11 after Windows validation. Phase 14 covers merging, splitting and reordering.

## Current Phase
Alpha.15 · Reading and recovery, source distribution and package checks

## Phases

### Phase 1: Requirements and discovery
- [x] Record the reported gesture, copy and editing failures.
- [x] Include dark mode, Windows screenshots, CI and a Windows release.
- **Status:** complete

### Phase 2: Core reading interactions
- [x] Route Ctrl+wheel and pinch events to pointer-anchored page zoom. Keep normal scrolling independent and support buttons, keyboard, and fit-to-page.
- [x] Implement drag selection and copy. Test reverse drags, multiline selections, and rotated text. Give a clear message for pages without selectable text.
- [x] Capture normal and compact Windows layouts in light and dark mode.
- Verified with event replay and user confirmation on a physical Windows trackpad in the alpha.10 build.
- **Status:** complete

### Phase 3: Direct editing and page organization
- [x] Place text by clicking the PDF and typing, or double-click a supported text run to replace it. Reject replacement if it cannot be read back with the original font. Test undo and save/reopen in PDFium.
- [x] Save standard text highlights. Support rotate, insert, remove, crop, extract, split, merge, and PNG or JPEG to PDF. Check file contents and page order for the covered operations.
- [x] Reorder pages without recreating the page tree. Add editable and movable text notes, rectangles, removable ink, image placement, and visible signatures through images. Verify that Poppler renders the saved image, rectangle, and ink.
- [x] Verify the structure of saved ink and the text of a Traditional Chinese note in pypdf.
- [x] Add drag-to-move for ink and corner handles for rectangle and ellipse annotations. Verify undo, redo, save/reopen, and preserved annotation data on Windows.
- **Status:** complete

### Phase 4: Navigation, forms and output
- [x] Display the PDF's embedded outline and highlight search matches on the page. Export the current page as PNG.
- [x] Open multiple PDFs in tabs and keep separate positions, edits, and undo histories. Verify save and close with unsaved inactive tabs.
- [x] Add continuous reading with mixed page sizes, anchored zoom and text selection within the visible pages.
- [x] Add and rename PDF bookmarks. Verify nested bookmarks, their siblings, and page destinations after reopening the file.
- [x] Remove bookmark branches, reorder siblings, change nesting, and update destinations. Verify save/reopen and undo/redo.
- [x] Fill and save AcroForm text fields, checkboxes and radio groups. Verify the actual saved field values in pypdf.
- [x] Add standard and editable dropdowns, single-select lists, and multi-select lists. Verify Tab and Shift+Tab across pages, plus saved appearance, export values, and custom text.
- [x] Implement Windows printing and verify a selected page through Microsoft Print to PDF.
- [x] Select Microsoft Print to PDF in the native Windows dialog, cancel, and verify that RDF returns to the document.
- [x] Verify keyboard navigation and form control labels, and exercise continuous navigation on a 270-page synthetic document with scanned, multilingual, landscape and mixed-size pages. Workflow evidence is recorded in [progress.md](progress.md).
- **Status:** complete

### Phase 5: Advanced document handling
- [x] Add local English and Traditional Chinese OCR with a selectable, searchable text layer.
- [x] Check OCR placement, copying, undo, saved output, mixed pages and missing/empty input. Compare page pixels before and after OCR.
- [x] Open protected documents with passwords and preserve protection on save where supported.
- [x] Review the password prompt, wrong password and cancellation. Check permissions and re-open an edited, still-protected copy.
- [x] Validate and create certificate-based signatures. Test modification detection with independent tooling.
- [x] Check the signing workflow with a disposable test identity, inspect valid and modified document states and keep signed originals intact.
- [x] Apply permanent redaction only after verifying removal from text, images, vector content, and saved document revisions. Record any engine and licensing constraints.
- [x] Review selection, cancellation and export of a separate sanitized copy. Inspect pixels, objects and the absence of source revisions.
- **Status:** complete

### Phase 5b: Text insertion and correction
- [x] Add selectable Traditional Chinese and mixed-language text using embeddable local fonts. Preserve English insertion and avoid writing unreadable text.
- [x] Support multiline placement and style controls. Keep page coordinates correct for rotation and cropping. Support editing and undo after reopening.
- [x] Check the text dialog, page placement, selection, missing glyphs and edit history visually at normal and compact sizes. Reopen in PDFium and confirm text and appearance independently.
- **Status:** complete

### Phase 5c: Direct page-object editing
- [x] Select an individual text run or image on the page, with visible bounds and an unambiguous cursor. Keep regular reading, OCR selection, annotations and form inputs independent.
- [x] Drag to move, resize proportionally from any corner, edit text or remove a selected object. Keep movement within the page and make each gesture a single undo step.
- [x] Check object changes and unaffected neighbors after undo, redo, save and reopen, including rotated and cropped pages. Review the Windows UI in both themes at normal and compact sizes and inspect the output in another PDF reader.
- **Status:** complete

### Phase 5d: Review and markup
- [x] Make placement, drawing and text markup discoverable in the side panel. Keep page management within reach in compact layouts.
- [x] Add underline, strikeout and ellipse creation. Preserve multiline text geometry, including rotated pages, and keep standard PDF appearances readable in other viewers.
- [x] Allow direct drag of selected shapes, show readable notes, and enforce annotation locks in the interface and document worker.
- [x] Exercise review and page actions on Windows in light and dark mode. Check history, reopening, annotation dictionaries and pixels with independent tools.
- **Status:** complete

### Phase 5e: Create documents and pages
- [x] Create a blank document via the start screen, the File menu or Ctrl+N. Support portrait and landscape paper sizes, custom dimensions and multiple pages.
- [x] Reuse the page controls for inserting pages into an existing document, preserving the original page order and supporting undo and redo.
- [x] Confirm the Windows layouts, cancelled dialog, separate tabs, unsaved state and a saved document with actual edits. Independently check page count and sizes after reopening.
- **Status:** complete

### Phase 5f: Footprint and responsiveness
- [x] Establish a Windows baseline for the tested alpha.10 EXE, offline distribution and ZIP. Target a 100-fold reduction and speedup, report measured limits and preserve every existing workflow, offline runtime and document quality.
- [x] Repeat the same work on original and optimized release code. Time opening, initial text and page rendering, reading, search, edits, undo and saving. Include a long mixed document, repeated queries and cache invalidation.
- [x] Profile expensive paths, minimize redundant parsing, layout, bitmap conversions, render requests and copies. Bound retained caches. Compare size-oriented and balanced compiler settings.
- [x] Gate the preview on real Windows OCR for English and Traditional Chinese. Exercise selection, copy, search before and after recognition, undo/redo and reopening. Check unmodified pixels, digital text and blank pages in an independent reader.
- [x] Verify complete OCR phrases and selection coordinates for rotated, cropped and differently sized scans, manual orientation, and the scan prompt on editable and protected documents.
- [x] Regression test successive language checks and OCR in one worker after reproducing an access violation between the two calls.
- [x] Check installed Windows language packs when opening the OCR dialog, including a single available language and actionable guidance if neither is available. Verify OCR and Save via Windows accessibility controls in the portable EXE.
- [x] Include a repeated language check and an exported example scan in the default Windows tests on hosts with English OCR installed.
- [x] Exercise undo, redo, switching languages and skipping previously recognized, born-digital and blank pages in one packaged-app session.
- [x] Run the full suite and visually compare the same Windows reader and editor cases before and after optimization. Document timings, methodology and remaining limits.
- **Status:** measured and verified for the preview. The [results](docs/performance.md) exceed 100× on cached searches only. The overall size and speed targets remain unmet.

### Phase 5g: Small type on scans
- [x] Check a second, compressed bilingual document with small print, tabular amounts and slight skew in the portable app. Record both the successful and incorrect fields.
- [x] Compare OCR scale choices on large and small Traditional Chinese text. Check numbers, punctuation and complete phrases, using separate examples to verify the choice.
- [x] Retain all orientation, cropping, appearance, search, copy and undo checks. Repeat the packaged Windows flows and review screenshots.
- **Status:** verified on 28 test pages and eight pages through the portable EXE. Low-resolution scans still need proofreading.

### Phase 5h: Selection width on multiword scans
- [x] Reproduce the short highlight at the end of Project Archive in the portable app after reopening. Compare the full word against the OCR rectangle.
- [x] Test words of unequal widths and narrow spaces in a single line. Keep search and copying in the original order at all four rotations. Add a geometric regression that also runs without Windows OCR packs.
- [x] Compare rendered pixels, phrase search, drag selection, exports and document size. Repeat the desktop flows on the next candidate and keep the earlier build available.
- **Status:** verified on the alpha.11 Windows candidate. See the [word alignment screenshots](docs/visual-validation.md#word-alignment-in-alpha11) and [saved scan sizes](docs/performance.md#saved-scans).

### Phase 5i: Annotations on recognized text
- [x] In the portable Windows app, recognize, save, reopen, drag across a heading, highlight or underline it, undo, redo and save. Check the resulting annotation and a high-resolution rendering in another viewer.
- [x] Place underlines below the tight text boxes on scanned pages. Preserve the exact selection quads, ordinary text placement and the visible crop. Exercise all four orientations.
- [x] Check headings at +4° and −4° in the actual English and Traditional Chinese engines. Investigate fragmented characters without adding extra recognition work to ordinary, upright pages.
- [x] Verify the angle reported by Windows on tilted scans. Map the searchable layer back to the printed words and compare underlined headings against the source image.
- [x] Remove the overlapping bands visible in live search and drag selection on tilted text. Verify whole lines, reverse drags, partial words, and all four orientations.
- [x] Compare the saved and reopened annotations in the English and Traditional Chinese examples with independent renders. Check that the original scan and recognized text do not change. Verify the new package against the earlier workflows.
- **Status:** verified in the alpha.12 Windows app. See the [screenshots and independent measurements](docs/visual-validation.md#selection-and-markup-on-scans-in-alpha12).

### Phase 5j: Copying rows from scanned tables
- [x] Reproduce the interleaved item names, quantities and prices on the bilingual order. Check whether changing only the order of the existing text objects fixes both PDFium and pypdf.
- [ ] Recognize repeated aligned numeric columns conservatively. Keep ambiguous layouts, independent columns of prose and all original images and character positions intact.
- [ ] Verify search, forward and reverse selection and copy across complete rows in the saved document. Compare both languages in the Windows application and verify the PDF in an independent reader.
- [ ] Run the complete Windows and Linux checks and compare application size and performance. Keep older builds available.
- **Status:** paused by request after the bilingual prototype. The shipped version already outputs searchable text. Further scan-specific work is deferred.

### Phase 6: Release acceptance
- [x] Re-test the complete reader and editor journeys on Windows and record screenshots from the running build.
- [x] Verify zoom and scrolling on a physical Windows trackpad.
- [x] Check patches and run the Rust test suite on Linux.
- [x] Publish the Windows x64 ZIP and checksum to GitHub and run the downloaded alpha.10 executable. Keep releases labelled as previews until the full scope passes.
- [x] Repeat CI, Windows release and end-to-end acceptance after the selection geometry correction.
- [x] Verify CI and the Windows package after the underline correction.
- Preview evidence is recorded in [progress.md](progress.md). This checklist tracks acceptance for the full release.
- **Status:** passed for the alpha.12 preview.

### Phase 7: Everyday editing and form design
- [x] Keep quick one-line corrections. Add a paragraph editor for a line or adjacent compatible lines, with adjustable width, automatic wrapping and explicit line breaks. Preserve the original font wherever it can represent the replacement. Keep local substitution explicit.
- [x] Detect overflow and collisions with nearby text, form controls and page edges before committing. Test failure without mutation, undo and redo, saving and opening the result in another reader.
- [x] Add placement, naming, choices and properties for new AcroForm fields. Support editing the design and removing a field without losing existing fields or their values.
- [x] Verify keyboard navigation, fill, undo and save/reopen on Windows. Capture editing and form workflows at normal and compact sizes in light and dark modes.
- [x] Review the remaining limits for permanent redaction, signature checks, accessibility and performance. Record what was tested separately from what remains open.
- [x] Publish the editing preview after the Linux checks and verify the downloaded Windows ZIP.
- **Status:** passed for alpha.13 on Windows. Further OCR work stays deferred.

### Phase 8: Find, navigate, replace and annotate
- [x] Start every document in continuous scrolling mode by default. Keep single page view available, with the document's reading position retained during a switch.
- [x] Provide named swatches and a custom colour option for highlights, other text markup, pen, shapes, notes and placed text. Preserve a tool's chosen colour while switching tools. Apply colours to previews and saved output and allow recolouring compatible annotations.
- [x] Verify default scrolling, colour pickers and document contrast in both themes, compact and standard layouts, undo and redo, original and reopened PDF content. Check with an independent PDF reader.
- [x] Show the first useful results while a large document is still being searched. Keep reading, switching tabs, edits and cancellation responsive. Compare time to first results and total time, with the original 270-page benchmark kept intact.
- [x] Add previous and next occurrence navigation, F3 and Shift+F3. Show the active occurrence and reveal it even at high zoom or in continuous view. Keep the search behavior available in read-only files when copying is allowed.
- [x] Add Ctrl+H and a reviewable replacement workflow. Support a single occurrence, a page and a whole document. Keep original fonts and re-read all edited text before accepting an edit. Keep scanned, clipped or incompatible text and protected documents safe. Treat a batch as one undo step.
- [x] Check keyboard navigation, dark and light themes, compact and standard Windows layouts, save/reopen, undo/redo and error handling. Verify the PDFs independently, include screenshots, and retest the performance and package.
- [x] Run Linux CI and verify a downloaded Windows preview.
- **Status:** passed for the alpha.14 preview on Windows. See [Windows evidence](docs/visual-validation.md).

### Phase 9: Reading across pages and navigating documents
- [x] Select text in either direction across continuous pages, scroll at the viewport edges while dragging, and copy in reading order. Respect copy permissions and skip empty pages.
- [x] Apply a highlighter colour across pages in one gesture or from a selection. Keep underline and strikeout consistent. Verify one undo and redo, then save, reopen and independently check the marks.
- [x] Offer Fit Width in single and continuous modes. Keep the reading position when resizing or changing panels. Keep manual zoom and Fit Page available.
- [x] Follow links embedded in PDF pages, including page destinations and web links. Show the destination before opening a website. Ignore unsupported actions and keep text selection usable.
- [x] Add per-tab previous and next view history for navigation jumps, including keyboard shortcuts. Retain page position and zoom without adding an entry for each scroll event.
- [x] Reopen a saved PDF at its reading position and view mode, handle a changed page count, and provide control over remembered documents.
- [x] Capture every workflow in the Windows app using synthetic documents. Include compact and standard layouts, both themes and failure cases.
- **Status:** the Windows development and packaged builds passed. See the [screenshots and repeatable checks](docs/reading-recovery.md).

### Phase 10: Autosave, recovery and recent files
- [x] Periodically save modified documents to local recovery copies, including untitled documents and inactive tabs. Preserve the original until an explicit save. Show when a draft is safe or could not be saved.
- [x] After an unexpected exit, offer to open a recovered copy, keep it for later or discard it. Handle missing, changed and damaged files, and protect live sessions. Do not store passwords or create plaintext recovery copies of protected PDFs.
- [x] Clear obsolete drafts on successful save, explicit discard or return to a clean state. Verify the correct copy is retained on failure.
- [x] Show recent files on startup and in the file menu. Support reopening, removing and clearing entries and handle missing files without changing them.
- [x] Validate every feature with Windows screenshots, including an interrupted disposable process, restored content, an unchanged source and a separately saved result.
- [x] Check the Windows preview and independently verify saved PDFs, including after recovery.
- **Status:** Windows checks passed. See [results](progress.md).

### Phase 11: Review, search and copying
- [ ] Provide a document-wide comments list with navigation, replies, filters by type, colour and author, and a printable summary.
- [ ] Add case-sensitive and whole-word search, search in comments and bookmarks, and search across local PDFs with cancellation and result previews.
- [ ] Copy a selected image or a rectangular snapshot to the clipboard. Respect permissions and verify scale, rotation and pasted content.
- **Status:** planned.

### Phase 12: Printing, facing pages and reusable signatures
- [ ] Preview and print multiple pages per sheet, booklets, tiled posters and a selected region. Verify output page order and scaling.
- [ ] Add facing pages, continuous spreads, a separate cover option and a full-screen reading mode.
- [ ] Reuse signatures and initials locally with explicit consent and deletion controls. Support flat-form symbols and optional autofill. Keep certificate signing distinct.
- **Status:** planned.

### Phase 13: Accessibility, document colours and protected viewing
- [ ] Check complete keyboard and screen reader workflows. Add read-aloud and single-column reading for suitable documents.
- [ ] Offer an optional high-contrast or dark document view without changing saved or printed colours.
- [ ] Design and verify isolated document processing and restricted viewing for untrusted files, including explicit access to external resources.
- **Status:** planned.

### Phase 14: Make merging, splitting and reordering intuitive
- [ ] Provide one page organizer with large thumbnails, page numbers, source filenames and multi-selection. Make Merge, Split and Reorder easy to discover in the same workspace.
- [ ] Merge by dropping multiple files, choosing ranges and dragging sources into order. Preview the final sequence and choose the output name before writing.
- [ ] Split by clicking between pages, selecting ranges or choosing a page count. Show each output file, page count and destination. Prevent accidental overwrites.
- [ ] Reorder selected pages as a group with a visible insertion point, edge scrolling, keyboard controls and undo. Keep selection and the active page meaningful.
- [ ] Validate each workflow visually on Windows with a first-time user scenario. Check cancellations, source integrity, page order, bookmarks, links, annotations and forms in independently reopened outputs.
- **Status:** planned following feedback that the existing controls take too much effort to discover.

### Phase 15: Source-available distribution and third-party notices
These checks apply to the source tree and the Windows package for alpha.15.

- [x] Account for locked dependencies, shipped Rust libraries, PDFium and its bundled components, fonts, copyrights and notices. Block unreviewed dependency or notice changes.
- [x] Respect embedding and subsetting permissions. Retain the original embedding flags and legal names. Test allowed and denied fonts and inspect a saved Windows PDF.
- [x] Make Linux checks and Windows tests prerequisites for publishing the verified ZIP.
- [x] Include the project license in the repository and the Windows package. Keep third-party terms separate.
- [x] Pin the Rust toolchain for local development, public Linux and Windows CI, and Windows packaging.
- [ ] Download and verify both release assets and repeat the reading and recovery workflows.
- **Status:** the project uses [Apache 2.0-NC](LICENSE). See the publication checks in [GitHub Actions](https://github.com/Potato-ClariST/RDF/actions).

Alpha.15 development checks verified the Windows dependency inventory and the Microsoft JhengHei subsets extracted from ordinary and password-protected PDFs. Both retained the original OS/2 and name tables, editable flag 0x0008 and valid font checksum. See [progress.md](progress.md) for the package evidence.

Run `python scripts/check_toolchain.py --install` and `python scripts/check_licenses.py` with Python 3.11+. After a dependency change, inspect the upstream terms and notice files, then run `python scripts/check_licenses.py --refresh` and review the generated diff. The pinned rustc supplies the Rust library notice.

### Phase 9 follow-up: Percentage zoom
- [ ] Offer common presets and a percentage entry in the reading toolbar. Reflect changes from gestures, commands and fit modes. Support compact layouts.
- [ ] Verify the visible anchor, keyboard interaction, invalid input, both reading modes, restart and Windows screenshots before delivery.

### Phase 16: Professional text, image and layout editing
- [ ] Edit paragraphs with reflow, font fallback and alignment. Replace, crop and move images. Verify rotated pages, Chinese text, undo and independent rendering after save.

### Phase 17: Optimization and privacy
- [ ] Preview size and quality tradeoffs, downsample images and remove unused objects. Inspect and selectively remove metadata, hidden layers, attachments and prior revisions. Verify the resulting bytes.

### Phase 18: Office conversion
- [ ] Import and export DOCX, XLSX and PPTX. Compare editable paragraphs, tables, images and page breaks against independent Office readers. Report unsupported content.

### Phase 19: Document comparison
- [ ] Align inserted and reordered pages, highlight text and visual differences side by side and export a review report. Test scanned documents and unchanged controls.

### Phase 20: Advanced forms
- [ ] Detect likely fields for confirmation, add calculations and validation, and check tab order, values and appearance after filling in another reader.

### Phase 21: Selective redaction and signature validation
- [ ] Permanently remove selected content while preserving unrelated searchable text and vectors. Check extraction, hidden objects and previous revisions.
- [ ] Validate certificate chains, timestamps, revocation status and signed revisions. Distinguish modified files, unknown trust and offline results.

### Phase 22: Batch workflows
- [ ] Save reusable action sequences with previews, cancellation, collision handling and per-file reports. Verify originals survive partial failures.

### Phase 23: Advanced OCR (deferred)
- [ ] Review and correct uncertain text, reading order, columns and tables. Measure multilingual accuracy, alignment and search after reopening.

### Phase 24: Standards, accessibility and print production
- [ ] Add PDF/A conversion and preflight, tagged reading order, alt text, PDF/UA checks, color profiles and print previews. Validate with independent tools and screen readers.

### Phase 25: Source-available release and maintenance
- [ ] Publish build instructions, a signed installer, portable packages and verified updates. Test upgrades, rollback, uninstall and offline use. Document license and contribution terms.

For Phases 16–25, capture Windows screenshots for each new workflow, including error states. Verify document changes in a second reader and retain regression tests.

## Paid editor benchmark
Track the remaining professional workflows separately from preview acceptance. Compare mixed-font paragraph and image editing, batch conversion and export, document comparison, advanced forms, redaction that preserves unaffected content, signature validation and print fidelity. For each future workflow record a sample input, actions, Windows screenshots and independently checked output. Keep local documents offline by default.

## Known limits of this preview

| Workflow | What the preview supports | What remains open |
| --- | --- | --- |
| Follow PDF links | Local pages, fit page or width and vertical destinations, plus confirmed HTTP and HTTPS | Honouring every destination rectangle, horizontal coordinate and explicit PDF zoom factor |
| Recover after an interruption | The most recent successful local checkpoint of applied edits | Unapplied input inside dialogs, edits before the first checkpoint and recovery of undo stacks |
| Change existing text | Reflow compatible lines with an adjustable width, spacing and PDF-rendered preview | Complex linked text frames, mixed-style paragraphs and automatic flow between pages |
| Recolour marks | Change the colour of supported highlights, underlines, strikeouts, shapes, ink and notes | Locked annotations and complex, multi-colour or state-dependent appearances |
| Work with scans | Use installed Windows English and Traditional Chinese OCR, one selected language per run | Recognize only the image regions of a page that already has text, review or correct the hidden text layer, and preserve row order when copying tables |
| Use forms | Create, fill and edit eight standard AcroForm field types, including groups of radio buttons | Author nested field hierarchies, scripted calculations and XFA forms |
| Redact | Export a flattened copy of the whole document | Keep unaffected text, links and form fields interactive after removing sensitive material |
| Check signatures | Check integrity, signed revision and locally available trust | Online revocation and trusted timestamp verification |
| Accessibility | Use keyboard navigation and exposed control labels | Complete a manual screen reader session on Windows |
| Performance | Cached full-document search, quick history changes and a smaller offline folder | First query before indexing, startup and further size reduction. See [measurements](docs/performance.md). |
