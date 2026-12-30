# Task Plan: RDF desktop PDF reader and editor

## Goal
Build an offline Windows PDF editor that can take on the work people use paid desktop PDF software for. Use [Acrobat Pro](https://www.adobe.com/acrobat/pricing/compare-versions.html) as a reference for editing, page organization, review, forms and document protection. Judge each workflow by how quickly a person can finish it, what survives saving, and whether an independent reader can open the result.

## RDF v0.1.0 verification guide

These 21 phases cover the Windows x64 reader and editor. Examples use synthetic documents. Windows screenshots come from replayed input and portable app tests across development stages. The linked tests and sample files also show how to check saved output independently.

| Phase | Workflow | Checks and limits | Evidence |
| ---: | --- | --- | --- |
| 1 | Reading and editing requirements | Reported failures in gestures, copying and editing became regression cases. Windows captures cover light and dark themes in regular and compact windows. | [Controls](README.md) · [Windows gallery](docs/visual-validation.md#packaged-windows-application) |
| 2 | Zoom, selection and copy | Pinch zoom and scrolling worked on a physical Windows trackpad. Tests covered pointer-anchored Ctrl+wheel, reverse multiline selection, rotated text and cursor contrast. Image-only pages need OCR for text selection. | [Gestures](docs/visual-validation.md#reading-and-navigation) · [Input tests](src/app.rs) |
| 3 | Direct edits and page tools | Moving ink and resizing rectangles and ellipses survived undo, redo, saving and reopening. Tests also cover text corrections, notes, images, highlights, page rotation, cropping, extraction and insertion. | [Move and resize](docs/editing.md#shapes-ink-and-page-cropping) · [Markup](docs/visual-validation.md#editing-and-markup) · [Sample annotations](tests/fixtures/phase3-annotations.pdf) · [PDF tests](src/pdf.rs) |
| 4 | Tabs, bookmarks, forms and output | Checks covered tab histories, nested bookmarks, choice values, Tab and Shift+Tab across pages, navigation in a 270-page PDF, PNG export and Microsoft Print to PDF. | [Keyboard focus](docs/visual/stable/focus-region.png) · [Bookmarks](docs/visual/stable/outline-region.png) · [Navigation](docs/visual-validation.md#reading-and-navigation) · [Sample form](tests/fixtures/phase4-navigation.pdf) · [Print output](docs/layouts.md#printing) |
| 5 | Documents, scans and performance | Reopened copies confirmed password protection, certificate signatures and image-only redaction. Checks covered multilingual text (5b), object edits (5c), markup (5d) and blank pages (5e). Repeated searches were over 100× faster than the first full search. Overall speed fell short of 100×. Size fell short of a 100× reduction (5f). English and Traditional Chinese OCR checks covered small print (5g), word bounds (5h) and tilted underlines (5i). Preserving table rows when copying scans (5j) remains deferred. | [Protection](docs/visual-validation.md#protected-documents-signing-and-redaction) · [Page creation](docs/visual-validation.md#creating-and-organizing-pdfs) · [OCR](docs/visual-validation.md#ocr-on-windows) · [Measurements](docs/performance.md#download-and-installation-size) |
| 6 | Portable release checks | Tests reject altered or incomplete ZIPs. Windows checks included SHA-256 comparison, extraction and launching RDF.exe. Keep the full folder together, including rdf-guard.exe and PDFium. | [Package tests](scripts/test_windows_package.py) · [Windows build](scripts/package-windows.ps1) |
| 7 | Paragraphs and form design | Reflow, missing glyph and overlap checks covered English and Traditional Chinese. All eight supported AcroForm field types were exercised. Reopened forms retained values and appearances after design edits. | [Paragraph preview](docs/visual/paragraph-actual.png) · [Form design](docs/visual/form-designer.png) · [Output checks](scripts/verify_editing.py) |
| 8 | Scrolling, colours and replacement | Continuous scrolling opens by default. Eight tools retained their colours. Search returned results in batches. F3 navigation and Ctrl+H covered one match, one page or the document, with one undo for a batch. | [Scrolling](docs/visual/scroll-between.png) · [Colours](docs/visual/palette-page.png) · [Replacement](docs/visual/replace-review.png) · [Checks](scripts/verify_find.py) |
| 9 | Cross-page reading and zoom | Selection skipped a blank page in both directions. Saved marks retained their positions. Checks covered links, per-tab history, reopening, fit modes, 14 presets and typed zoom at 137.5%. Fixed zoom accepts 10–800%. | [Selection and navigation](docs/reading-recovery.md) · [Percentage zoom](docs/zoom.md) |
| 10 | Autosave and recovery | An interrupted session recovered an edit in a separate copy. Tests covered recent files, damaged drafts, live sessions and passwords. Only applied edits in the last successful checkpoint survive. Undo history is lost. | [Recovery](docs/reading-recovery.md#recover-after-an-interruption) · [Tests](src/pdf/recovery_verification.rs) |
| 11 | Comments, search and copying | Saved replies, filtered summaries, bookmark and multi-file search, cancellation and copy restrictions were checked. Eight synthetic pictures and snapshots matched the clipboard output pixel for pixel. | [Windows review](docs/review.md) · [Checks](scripts/verify_review.py) |
| 12 | Layouts, printing and Fill & Sign | Checks covered facing pages, a separate cover, full screen, reusable marks and optional autofill. Microsoft Print to PDF produced 12 sides across five layouts. Physical printers and duplex feeding remain untested. | [Layouts and marks](docs/layouts.md) · [Print checks](scripts/verify_print_layouts.py) |
| 13 | Accessibility and restricted viewing | A listener confirmed that Narrator reads paragraphs with F7 and that F8 speaks complete sentences. Windows UI Automation checked 17 stops per window size, including page changes. Tests covered display colours, single-column reading and cleanup after a three-page session in the optional Windows AppContainer viewer. | [Accessible reading](docs/accessibility.md) · [Restricted viewing](docs/restricted.md) |
| 14 | Merge, split and reorder | Tests covered group reordering, merge previews, named splits, cancellation, collisions and splitting 1,600 pages. Reopened samples preserved page order, values and bookmark targets. Signed or protected PDF files cannot be merged or split. | [Organizer](docs/organizer.md) · [Output checks](scripts/verify_organizer.py) |
| 15 | Distribution and notices | Rust is pinned to 1.101.0. Checks cover locked dependencies, PDFium, fonts, the source-available project licence and third-party notices. Embedded samples retained font names, permissions and checksums. | [Licence](LICENSE) · [Rust](rust-toolchain.toml) · [Checks](scripts/check_licenses.py) · [Font samples](docs/reading-recovery.md#font-and-distribution-checks) |
| 16 | Paragraph alignment and pictures | Poppler checked alignment at four rotations, transparent replacement and cropping of one shared picture placement. Paragraphs require compatible lines and styles. | [Editing](docs/editing.md) · [Picture checks](scripts/verify_picture_edits.py) |
| 17 | Image optimization and privacy | Separate copies were checked for image quality, searchable text, metadata, attachments, hidden layers and earlier revisions. Visible personal information still requires redaction. | [Windows checks](docs/tools.md) · [Privacy checks](scripts/verify_privacy.py) |
| 18 | Office conversion | DOCX, XLSX and PPTX imports produced six checked PDF pages. Word, Excel and PowerPoint opened the exports. Layout can change and scans can remain pictures. RDF skips external resources and rejects macro-enabled files. | [Office results](docs/office.md) · [Export checks](scripts/verify_office.py) |
| 19 | Compare PDFs | Red and green markers beside the scrollbar located three edits within 0.2 percentage points of their rendered positions. Tests covered moved pages, scans, cancelled jumps and report bookmarks. Repeated pages may require manual review. | [Comparison](docs/compare.md) · [Report checks](scripts/verify_compare.py) |
| 20 | Advanced forms | Checks covered field suggestions, Tab order, ranges and four same-page calculations. After external edits, both invalid entries needed correction before the total and mean updated to 9 and 4.5. Recalculation requires RDF. | [Form results](docs/forms.md) · [Checks](scripts/verify_forms.py) |
| 21 | Redaction and signature checks | Independent checks covered 19 masks across 16 rebuilt and five image-only pages, plus 18 signed revisions. Fast drags in both directions covered the same region. An interrupted second drag left the first mark intact. Redaction removes interactive structures. Offline checks distinguish integrity, trust, timestamps and available revocation evidence. Missing revocation evidence leaves the result uncertain. | [Redaction](docs/redaction.md) · [Signature reports](docs/trust.md) · [Output checks](scripts/verify_selective.py) |


## Future work

### Phase 22: Batch workflows
- [ ] Save reusable action sequences with previews, cancellation, collision handling and per-file reports. Verify originals survive partial failures.

### Phase 23: Advanced OCR (deferred)
- [ ] Review and correct uncertain text, reading order, columns and tables. Measure multilingual accuracy, alignment and search after reopening.

### Phase 24: Standards, accessibility and print production
- [ ] Add PDF/A conversion and preflight, tagged reading order, alt text, PDF/UA checks, color profiles and print previews. Validate with independent tools and screen readers.

### Phase 25: Source-available release and maintenance
- [ ] Publish build instructions, a signed installer, portable packages and verified updates. Test upgrades, rollback, uninstall and offline use. Document license and contribution terms.

For subsequent phases, capture Windows screenshots for each new workflow, including error states. Verify document changes in a second reader and retain regression tests.

## Paid editor benchmark
Track the remaining professional workflows separately from v0.1.0 acceptance. Compare mixed-font paragraph and image editing, batch conversion and export, document comparison, advanced forms, redaction that preserves unaffected content, signature validation and print fidelity. For each future workflow record a sample input, actions, Windows screenshots and independently checked output. Keep local documents offline by default.

## Known limits in v0.1.0

| Workflow | What RDF supports | What remains open |
| --- | --- | --- |
| Follow PDF links | Local pages, fit page or width and vertical destinations, plus confirmed HTTP and HTTPS | Honouring every destination rectangle, horizontal coordinate and explicit PDF zoom factor |
| Recover after an interruption | The most recent successful local checkpoint of applied edits | Unapplied input inside dialogs, edits before the first checkpoint and recovery of undo stacks |
| Change existing text | Reflow compatible lines with left, centre or right alignment, adjustable width, spacing and PDF-rendered preview | Complex linked text frames, mixed-style paragraphs and automatic flow between pages |
| Recolour marks | Change the colour of supported highlights, underlines, strikeouts, shapes, ink and notes | Locked annotations and complex, multi-colour or state-dependent appearances |
| Work with Office | Create searchable PDFs from DOCX, XLSX and PPTX or export editable text, cells and pictures | Full layout fidelity, advanced charts, active content and editable scanned pages |
| Work with scans | Use installed Windows English and Traditional Chinese OCR, one selected language per run | Recognize only the image regions of a page that already has text, review or correct the hidden text layer, and preserve row order when copying tables |
| Use forms | Eight AcroForm field types, field suggestions, tab order, ranges and four same-page calculations | Arbitrary scripts, XFA design, nested field authoring and automatic recalculation outside RDF |
| Redact | Create an image-only copy or rebuild independently verifiable text, lines and rectangles outside the selected areas | Preserve interactive links, form structures and unsupported graphics as editable objects |
| Check signatures | Check integrity, signed versions, Windows trust, cached revocation evidence and supported timestamps | Online revocation, full PAdES archival validation and DocMDP change classification |
| Accessibility | Read paragraphs across pages with F7, select text, navigate links, adjust colours and use Windows speech | Tagged reading order for complex layouts, alt text and PDF/UA checks |
| Performance | Cached full-document search and faster history changes | First query before indexing, startup and the 100× target across the application. See [measurements](docs/performance.md). |
