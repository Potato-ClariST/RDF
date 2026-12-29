# Findings & Decisions

## Requirements
- The user reported missing trackpad and Ctrl+scroll zoom, no selectable/copyable text, and an indirect editing workflow.
- The repository plan is the source of truth for work remaining before full release acceptance.

## Footprint and OCR

- In the newly recognized order, dragging from the first item to its amount traverses the next two names, the total and other quantities. The order is already wrong in the PDF text layer. PDFium and pypdf both reproduced it. Reordering only the existing `Tm` and `Tj` pairs on a disposable copy preserved every placement and gave both readers the rows “Packing paper 24 32.50” and “包裝用紙 24 32.50”. General column sorting could scramble multi-column articles. Limit the correction to repeated aligned numeric cells, and check uncertain layouts separately.

- A large Traditional Chinese heading at −4° split into unrelated pieces. In 169 Windows readings of the same synthetic page (13 angles between −8° and +8° and 13 raster sizes), 1.6 pixels per point recognized the whole heading at 10 angles. At 1.35 it found 13, but the full-page transcription sometimes deteriorated. Keep the original reading and retry just when tilted Han fragments are stacked above each other with several single neighbors. A replacement must be a unique whole word observed by the same local engine, with overlapping geometry, similar angle and at least half the character positions confirmed. The headings then passed for the 13 angles and ten additional angles. Mean string similarity ignoring whitespace rose from 98.59% to 99.38% on the first 13 pages. Ten of all 23 transcriptions matched the whole page exactly under that metric. Missing punctuation and isolated errors remain. These checks cover one synthetic layout. Results will vary on other documents.
- A verification run read a partial PNG while a second rendering used the same temporary path. The independent check now reads each Poppler rendering from its own output pipe.

- On the tilted English order the recognized P started 21 pixels to the right of the original at 2,400 px. Windows reports the [clockwise angle for overlaying text boxes](https://learn.microsoft.com/en-us/uwp/api/windows.media.ocr.ocrresult.textangle?view=winrt-26100) relative to the center of the image. Use it in physical page coordinates after inverting any quarter turns. Normalized display coordinates would distort a non-square page. The reported angle was −1.3° for the +1.15° PDF transformation. Lower-resolution and higher-resolution readings can differ.

- A 2,400 px independent rendering of the saved alpha.11 underline shows the line at y=491–497 crossing the bottom strokes of 繁體中文文件. Its text bounds match the actual printed ink. The conventional offset of 10% above the bottom of a font box is too high on these scans. The English highlight covers the heading precisely. Preserve its geometry and the original markup quads.

- The reopened English heading in the alpha.10 portable app copied exactly, but its highlight stopped about 13 physical pixels short of the last letter on a 2560 × 1700 window. Traditional Chinese covered its heading. The text layer positioned the start of each recognized word but used the whole line’s average advance for each glyph. The new test covers both ends of words with different widths, repeated letters, small spaces and all four orientations.

- Giving each word its own width was only part of the fix. PDFium's loose bounds also include the glyph outline. For a word ending at 20% of the page width, the old layer extended to 24.72% and the first correction reached 20.94%. The final layer uses the narrowest advance on the line for that outline. A character can have several widths, each mapped to its Unicode value and the same nonprinting glyph. The corrected regression requires each word and space boundary to be within 0.05% of the page dimension.
- On newly recognized PDFs, the English highlight ends at the right edge of the printed heading and the Traditional Chinese highlight still covers the full heading. Letter positions within a word are approximate. Lossless compression of the generated streams reduced the added data across nine PDFs from 102,827 to 78,806 bytes. The source image streams were left alone.

- The bilingual tests initially passed on large type. A separate low-quality JPEG order with skew, a tinted background and 10–12 pt body text revealed lost Chinese characters and incorrect amounts. In one cell the Chinese engine returned the separated fragments `54` and `0` for `54.00`. It split the total `184.50` around a middle dot. The English engine returned all four decimal amounts intact at ten raster scales. The corresponding pixel rectangles matched those of the Chinese fragments exactly at 2.75 pixels per point.
- A single large raster was unreliable across type sizes. Compared the local engines at several resolutions on scans at 8, 9, 10, 12, 14, 18, 24 and 32 pt. Larger scale helped the smallest print but damaged several large-type lines. Keep the first pass for large text. Retry small Chinese print at a higher resolution, only in the chosen direction when available. Never infer an amount from arithmetic. Require an observed OCR token with the same position and matching digits.

- In eight additional synthetic Traditional Chinese examples, whitespace-insensitive string similarity (Python SequenceMatcher, autojunk disabled) rose from 90.73% to 95.62% on average. The 8 pt, 300 dpi page went from 77.2% to 97.6%. The 9 pt, 100 dpi scan only rose from 59.1% to 74.1%, with missing characters and an incorrect amount. The 14–32 pt samples were unchanged. These are exploratory checks on these eight pages. Accuracy on other documents will vary. Higher resolution takes another pass, so the original raster is kept for large type. Proofread numbers, punctuation, and table order.

- The working portable preview was 17,358,272 bytes. A 100-fold reduction would require at most 173,582 bytes including the runtime. The unchanged offline PDFium library alone is 7,122,944 bytes. Keep all editing and accessibility features and distinguish EXE size, extracted folder size and ZIP size.
- A PDF rotation flag can describe a sideways page or correct a rotated scan. The same pixels may instead be embedded sideways without any flag. Windows OCR sometimes returned enough upside-down symbols to look plausible. The automatic mode compares opposite readings, tries both sideways directions on sparse text or a sideways hint, and lets the user override the choice.
- PDFium reordered separate word objects on the 180° test page. The initial drag across Project Archive copied only "e P". Writing each compatible line in reading order with PDF text-array positioning fixed both phrase search and copying after reopen. Poppler and pypdf verified the saved outputs.
- Direct grayscale rendering requires grayscale mode with reverse byte order disabled and a four-byte aligned stride. A first attempt produced a blank bitmap. The 26-page test catches this and also compares output pixels with the original scans.
- An extra PDFium document and a custom UTF-16 reader did not provide a clear gain over ordinary extraction on cold searches. Removed that experiment. When Ctrl+F opens, the PDF worker now reads one page at a time between foreground requests. The first 512 pages or 16 MiB of indexed text bound speculative work. Explicit searches still include the remainder. No text cache is written to disk.
- On a 270-page fixture the previous annotation path serialized the whole document, incidentally warming page geometry. The revised path is much faster in total, but a subsequent page-size lookup alone can take longer. The performance table includes both cases.
- Windows OCR language detection initially created a new WinRT apartment for each call. Logs reproduced an access violation at the next language creation after the first apartment had shut down. The single PDF worker now owns a lazily initialized apartment across dialogs, documents and recognition jobs. The recognizer borrows the guard and the guard cannot move to another thread.
- The physical Windows trackpad test used the original alpha.10 candidate. Subsequent checks used the same event types in the optimized reader.

## Research Findings
- The current copy control requests all text on the active page. The canvas renders one bitmap and has no text hit targets.
- The current text workflow asks for text in the right panel before users can pick a position on the PDF.
- The native egui integration can supply both control-wheel and pinch events to the canvas.
- The baseline canvas ignored the zoom value egui produced. The regression test first failed on Ctrl+wheel and now passes for both event forms.
- PDFium exposes positioned Unicode characters and PDF text objects separately. The app can select across objects, while editing replaces a specific native text object and checks the saved result before accepting it.
- The live window captured the page tools and the new edit hint at normal and compact sizes. The user confirmed physical trackpad operation with alpha.10.

## Technical Decisions
| Decision | Rationale |
|----------|-----------|

## Issues Encountered
| Issue | Resolution |
|-------|------------|

## Advanced editing
- The OCR layer uses Windows OCR locally, a small original TrueType metrics font, invisible text and a ToUnicode map. Per-character recognition boxes in Traditional Chinese need joining to keep words searchable in other viewers.
- Keep password material in zeroizing buffers at the UI boundary. Preserve supported AES handlers on save. An editable conversion that changes a page falls back to the original document in read-only mode.
- Use Windows CryptoAPI for detached signing and integrity checks. Show local certificate trust separately from content coverage. No online status, archival timestamp or revocation claim is made.
- Redaction is an explicit export to a fresh document made only of masked page images. It sacrifices text, forms, links and outline functionality throughout the copy. The source and edits remain intact.
- Leave file permissions and native file dialogs in production. The screenshot harness replays inputs in a separate build using only synthetic documents and test destinations.
- A replacement appended as a new page object changed text extraction order. Replacing the target text block in its original position and giving each embedded subset its own font identifier preserved line order and mappings. Both PDFium and the independent reader must agree before closing the text work.

## Resources
- `src/app.rs` owns UI input and rendering.
- `src/pdf.rs` owns PDFium access and transactional edit history.

## Page editing and markup

- Object edits compare neighbors before committing. Text extraction can infer a trailing space when moving one run away from another. Ignore only that separator, while checking object positions and the other characters.
- Store each text selection as one annotation with a quad per marked line or column. PDF coordinates stay independent of display rotation. Explicit appearances allow PDFium and Poppler to render the same review.
- In pdfium-render 0.9.7 the LockedContents constant uses 1 << 10. A pypdf document with bit ten (1 << 9) exposed the mismatch. Check the PDF dictionary separately for read-only, locked and locked-content flags before changing or deleting an annotation.

## Paragraph layout

- An isolated PDFium edit can encode a replacement as a one-element TJ array, including for ordinary Helvetica. Preserve its font reference and color. Split only verified single-string data into line blocks and check new and neighboring objects with PDFium before committing. The fixture also verifies extraction order in pypdf.
- A Windows user may start with a short correction and need more space only after typing. The first expansion includes the correction. Retain each scope's draft on subsequent switches.

## Form design

- pdfium-render 0.9.7 may consider matching Off appearance and group values a selected radio button. Check that the group has a nonempty active value before interpreting the per-widget result. Verify both group and widget state in saved PDFs.
- Keep export/display pairs intact on imported choices. Only rewrite options on the simple fields created by RDF. Reordering a list requires updating selected indices, while a radio group's stored name must follow the selected label.

- Rebuild appearance streams at the new field size to avoid stretching on another reader. Imported fields keep their original dimensions. Store literal line breaks separately from visual wrapping.
- Verify shortcuts with focus on a toolbar button as well as an active text editor. The Windows Insert regression was visible only after keyboard activation of the designer.

## Reading and recovery

- A single-page restore needs the page aspect ratio before using the saved offset. Restoring against an estimated sheet first produced a second jump when the real page arrived. Keep the pending place until the text layer is ready.
- A Windows file picker can drop a folder typed with an absolute filename via automation. Suggest a separate name in the original local directory for recovered documents. The packaged test verifies the displayed folder and suggested filename before pressing Save.
- Keep a file lock on the slot while a draft is open, including during recovery. Only publish a complete replacement after writing and syncing it. Failed saves and interrupted recovery must leave a readable draft behind. A temporarily locked obsolete copy is retried before reuse.
