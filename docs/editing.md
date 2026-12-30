# Editing text, pictures and scans in RDF

Use **編輯 → 選取物件** to select text and pictures. F2 steps through the objects on this page in drawing order. Shift+F2 goes back. This reaches small targets and objects underneath others. If the object is outside the view, RDF scrolls to it. Press Enter on text or double-click the text itself.

## Paragraphs

Choose **段落** and include neighbouring lines if the proposed group matches the intended paragraph. Choose the alignment, width and line spacing. **預覽排版** uses the PDF renderer. Press Ctrl+Enter to apply or Esc to discard. When the original font cannot draw the new characters, try **改用本機字型** and check the result again.

RDF looks for matching style, alignment and spacing. Reopening a PDF reconstructs the group from the lines on the page. The proposed width can change after an edit. Complex columns, runs with mixed styles and text flowing between pages still need individual edits. A collision check covers text, images, links and fields. Inspect decorative lines and backgrounds visually.

## Pictures

Choose **替換圖片…** for a PNG or JPEG. RDF fits the replacement in the original frame and preserves its aspect ratio. **裁切圖片** shows the source image and its transparency. Drag the part to keep, move the box, adjust its handles or type the number of pixels to remove on each edge. Enter in a number field finishes that field. Apply when the preview is correct. You can undo or redo both operations.

A shared picture can appear multiple times. Only the selected placement changes. Cropping or replacing a picture can leave the old data in the PDF. Use the permanent redaction workflow to export a flattened copy when removing sensitive information. Visible signatures, form marks and scans overlapping hidden OCR text have editing restrictions.

## Shapes, ink and page cropping

In the Edit sidebar, select 方框 or 橢圓 and drag across the page. For a page crop, choose 頁面 → 裁切本頁. The final pointer position determines the bounds even when the last movement and release arrive together. Press Esc to cancel the drag. Use Ctrl+Z to undo, Ctrl+Y to redo and Ctrl+Shift+S to save a copy. Cropping can leave content outside the visible area. Use [permanent redaction](redaction.md) to remove sensitive information.

[Move ink and resize a rectangle](visual/stable/workflow-review.png) shows the original, the edited page and the reopened copy. The following Windows tests deliberately released the pointer beyond the last preview. The saved Square, Circle and CropBox bounds matched the intended PDF coordinates within 0.001 point on a 560 × 760 point page.

| Tool | Preview and history | Saved PDF |
| --- | --- |
| Rectangle | [Drag](visual/stable/Rect32Draft.png) · [Released](visual/stable/Rect32Applied.png) · [Undo](visual/stable/Rect32Undo.png) · [Redo](visual/stable/Rect32Redo.png) | [Reopen](visual/stable/RectReopen32.png) |
| Ellipse, reverse drag | [Drag](visual/stable/Oval32Draft.png) · [Released](visual/stable/Oval32Applied.png) · [Undo](visual/stable/Oval32Undo.png) · [Redo](visual/stable/Oval32Redo.png) | [Reopen](visual/stable/OvalReopen32.png) |
| Page crop | [Drag](visual/stable/Crop32Draft.png) · [Released](visual/stable/Crop32Applied.png) · [Undo](visual/stable/Crop32Undo.png) · [Redo](visual/stable/Crop32Redo.png) | [Reopen](visual/stable/CropReopen32.png) |

## Recognize a scan

Choose **辨識本頁文字 (OCR)** at the bottom of a scan or open OCR from **工具**. Select the installed Windows recognition language, check the page range and choose **開始辨識**. Save a copy and check the words with Ctrl+F. The original image remains visible. Review numbers, punctuation and table reading order against it before relying on the text.

Windows screenshots from the v0.1.0 ZIP show [English](visual/stable/English-recognized.png) and [Traditional Chinese](visual/stable/TraditionalChinese-recognized.png) recognition. A mixed document included both scans, an existing text page and a blank page. The test exercised [undo](visual/stable/Mixed-undo.png), [redo](visual/stable/Mixed-redo.png), [all pages](visual/stable/Mixed-all.png) and [the result](visual/stable/Mixed-processed.png). Other examples used [order forms](visual/stable/Orders-processed.png) and [tilted scans](visual/stable/Skew-saved.png).

Independent checks on all ten saved pages verified page geometry, visible pixels and extracted text, including the existing text and blank page. To reproduce these checks, follow the [OCR setup](../README.md#使用離線-ocr) and run [verify_windows_ocr.py](../scripts/verify_windows_ocr.py) with `--package` pointing to the extracted RDF.exe and `--evidence` pointing to a new folder.

## Windows checks

All samples are synthetic. The following application screenshots use Windows event replay, with the real PDF worker and PDFium renderer. A test build supplies the open and save paths. The small window is 620 × 470 logical pixels. The regular window is 1280 × 850.

| Workflow | Windows screenshots |
| --- | --- |
| Select objects in painting order | [First](visual/alpha21/obj-first-picture.png) · [Next](visual/alpha21/obj-second-picture.png) · [Shift+F2](visual/alpha21/obj-backward.png) · [Zoomed](visual/alpha21/obj-zoom-follow.png) · [Next-button](visual/alpha21/key-forward.png) · [Previous-button](visual/alpha21/key-previous.png) |
| Edit with the keyboard | [Body](visual/alpha21/key-next.png) · [Enter](visual/alpha21/key-line.png) · [Previous](visual/alpha21/key-back.png) · [Compact](visual/alpha21/key-small.png) · [Tab](visual/alpha21/key-tab.png) · [Activate](visual/alpha21/key-activate.png) |
| Choose paragraph alignment | [Left](visual/alpha21/align-left.png) · [Centre](visual/alpha21/align-centre.png) · [Right](visual/alpha21/align-right.png) · [Chinese](visual/alpha21/align-chinese.png) |
| Confirm or discard changes | [Cancel](visual/alpha21/save-cancel.png) · [Undo](visual/alpha21/save-undo.png) · [Redo](visual/alpha21/save-redo.png) · [Save](visual/alpha21/save-saved.png) · [Reopen](visual/alpha21/save-reopened.png) |
| Handle missing glyphs | [Warning](visual/alpha21/fallback-missing-font.png) · [Cancel](visual/alpha21/fallback-cancel-font.png) · [Save](visual/alpha21/fallback-saved-right.png) · [Reopen](visual/alpha21/fallback-reopened-right.png) |
| Reopen, re-edit and reset | [Centre](visual/alpha21/again-resume-centre.png) · [Right](visual/alpha21/again-resume-right.png) · [Latin](visual/alpha21/again-edit-centre.png) · [Chinese](visual/alpha21/again-edit-right.png) · [Saved-Latin](visual/alpha21/again-second-centre.png) · [Saved-Chinese](visual/alpha21/again-second-right.png) · [Reset](visual/alpha21/again-reset-alignment.png) |
| Edit on rotated pages | [90°](visual/alpha21/rotate-page-90.png) · [180°](visual/alpha21/rotate-page-180.png) · [270°](visual/alpha21/rotate-page-270.png) |
| Preview long text and detect collisions | [Start](visual/alpha21/bounds-long-preview.png) · [End](visual/alpha21/bounds-scroll-preview.png) · [Horizontal](visual/alpha21/bounds-wide.png) · [Vertical](visual/alpha21/bounds-overflow.png) |
| Adjust a crop | [Original](visual/alpha21/crop-before.png) · [Drag](visual/alpha21/crop-drag.png) · [Reverse](visual/alpha21/crop-compact.png) · [Move](visual/alpha21/crop-move-box.png) · [Resize](visual/alpha21/crop-resize-box.png) · [Reset](visual/alpha21/crop-reset.png) |
| Enter exact margins | [Pixels](visual/alpha21/precise-typed.png) · [Compact](visual/alpha21/precise-small-typed.png) · [Limits](visual/alpha21/precise-one-pixel.png) · [Saved](visual/alpha21/precise-saved.png) · [Reopen](visual/alpha21/key-reopen.png) |
| Check restrictions on selection | [Signature](visual/alpha21/state-signature.png) · [Form-mark](visual/alpha21/state-symbol.png) · [OCR](visual/alpha21/state-scan.png) |
| Transform an edited picture | [Move](visual/alpha21/transform-move.png) · [Scale](visual/alpha21/transform-resize.png) · [Replace](visual/alpha21/transform-replace-crop.png) |
| Undo and save a crop | [Cancel](visual/alpha21/history-cancel.png) · [Undo](visual/alpha21/history-undo.png) · [Redo](visual/alpha21/history-redo.png) · [Save](visual/alpha21/history-saved.png) · [Reopen](visual/alpha21/history-reopen.png) · [Shared](visual/alpha21/history-second-page.png) |
| Replace a picture with a transparent PNG | [Preview](visual/alpha21/replace-preview.png) · [Cancel](visual/alpha21/replace-cancel.png) · [Undo](visual/alpha21/replace-undo.png) · [Redo](visual/alpha21/replace-redo.png) · [Reopen](visual/alpha21/replace-reopen.png) · [Shared](visual/alpha21/replace-second-page.png) |
| Reopen rotated crops | [90°](visual/alpha21/rotated-read-90.png) · [180°](visual/alpha21/rotated-read-180.png) · [270°](visual/alpha21/rotated-read-270.png) |

## Extracted Windows package

The portable executable ran from the verified ZIP. UI Automation selected items and activated controls. The script sent key presses to the test window and saved disposable copies. The paragraph case re-centred the two original lines without changing the words. The picture case cancelled the first attempt, then entered 11, 12, 33 and 8 pixels for left, top, right and bottom.

| Workflow | Windows screenshots |
| --- | --- |
| Centre two lines | [Select](visual/alpha21/pkg-para-selected.png) · [Edit](visual/alpha21/pkg-para-line.png) · [Centre](visual/alpha21/pkg-para-center.png) · [Preview](visual/alpha21/pkg-para-preview.png) · [Apply](visual/alpha21/pkg-para-applied.png) · [Undo](visual/alpha21/pkg-para-undo.png) · [Redo](visual/alpha21/pkg-para-redo.png) · [Save](visual/alpha21/pkg-para-saved.png) |
| Crop by pixel count | [Select](visual/alpha21/pkg-art-selected.png) · [Crop](visual/alpha21/pkg-art-crop.png) · [Cancel](visual/alpha21/pkg-art-cancel.png) · [Preview](visual/alpha21/pkg-art-preview.png) · [Apply](visual/alpha21/pkg-art-applied.png) · [Undo](visual/alpha21/pkg-art-undo.png) · [Redo](visual/alpha21/pkg-art-redo.png) · [Save](visual/alpha21/pkg-art-saved.png) |

## Independent results

- Across 16 centred and right-aligned examples at four rotations, Poppler at 120 dpi placed the visible ink within 0.96 pt of the expected reference. These examples used the original font or a local font. In the Windows edit and re-edit cases, centres were within 0.34 pt and right edges within 0.07 pt. pypdf found all the new text. Poppler found no changed pixels on the other three pages.
- In the package's two-line example, the ink centres measured 185.7 and 186.0 pt. The saved page width differed in its last decimal places by 0.00003 pt. All four pages rendered at the original dimensions.
- Six synthetic picture cases cover all four page rotations, mirrored drawing and a turned image. At 144 dpi, Poppler showed the changes inside the selected placement. The shared image and the black shape in front stayed intact. The 76 × 60 crop matched all four channels of the corresponding source pixels. Pixel checks also covered a transparent 96 × 96 replacement.
- A failed keyboard test exposed an Enter key conflict after F2. The page now accepts Enter to edit selected text. When Tab moves focus to a button or menu, Enter activates that control. The small-window preview also scrolls while the action buttons stay visible.

## Repeat the checks

Use a new disposable folder for each run on Windows. Supply PDFium through `RDF_PDFIUM_DIR` and set `RDF_VERIFY_EDIT` to the folder's `Typeset21` subdirectory and `RDF_VERIFY_PICTURES_DIR` to its `Art21` subdirectory. Create the subdirectories first. Run `cargo test --locked` and then run [verify_editing.py](../scripts/verify_editing.py) and [verify_picture_edits.py](../scripts/verify_picture_edits.py) on their respective subdirectories with pypdf, Pillow and Poppler's `pdftoppm` installed.

Run [verify_packaged_find.ps1](../scripts/verify_packaged_find.ps1) twice with the portable executable and the parent folder as `-TestFolder`. Use `-Case Paragraph -RunName Lines` and `-Case Picture -RunName Picture -Theme dark`. Pass the parent folder, `--paragraph` with the path to `Lines.pdf` and `--picture` with the path to `Picture.pdf` to [verify_packaged_edits.py](../scripts/verify_packaged_edits.py). Use `--screenshots` for the default 1280 × 850 window.
