# Image optimization and privacy inspection

This guide covers Windows x64 alpha.22. Both tools write a separate PDF. Keep the source and check the new tab before sharing. Encrypted, signed or restricted files cannot be processed.

## Reduce image size

1. Open **工具 → 最佳化圖片** on a page with a photograph. The first preview uses 150 DPI and JPEG quality 82. Compare the two images in the centre or at a corner. If the current page has no eligible picture, check the page number printed above the close-up.
2. Change the resolution or JPEG quality. **更新預覽** rebuilds the comparison. Saving is unavailable while the result is stale or the new file would be no smaller. Small detail can disappear with lower settings.
3. Choose **另存副本…**, use a new name and press **開啟副本** to check the result in a new tab. The original tab keeps its position and edits.

The five-page sample has four illustrations, four rotations, selectable OCR labels, a shared image, a masked image, a form value, a link, a note, an attachment and metadata. The comparison starts at the most affected area of the chosen picture. The buttons keep their order. A Windows capture revealed that the closed selector initially lost its DPI value. The selected value now has a rendering regression test.

| Setting | Exact size | Reduction | First picture |
| --- | ---: | ---: | ---: |
| Input | 2,366,083 bytes | — | 1440 × 900 |
| 150 DPI, quality 82 | 170,035 bytes | 92.8% | 900 × 563 |
| 150 DPI, quality 58 | 114,903 bytes | 95.1% | 900 × 563 |
| 96 DPI, quality 82 | 95,582 bytes | 96.0% | 576 × 360 |
| 600 DPI, quality 82 | No file | 0% | Unchanged |

These results apply to this sample. At the default settings, the mean absolute difference per channel on the 0–255 scale was 0.96243, 0.24334, 0.24571 and 0.24143 on pages one to four at 120 DPI in Poppler. The fifth page matched pixel for pixel in all three saved versions. pypdf verified the text, crops, page sizes, rotation, note and form values, shared image identity, alpha mask, attachment and metadata. The default copy was byte-identical across two Windows runs.

## Review information before sharing

1. Open **工具 → 檢查隱私**. Select individual categories or choose **全選可移除項目**. The inspector skips categories it cannot handle. **取消全選** clears the checkboxes. Rewriting still drops old revisions and unused objects when present.
2. Read the note about layers. Removing supported hidden layers leaves the currently visible layers fixed on the page. Removing attachments also removes their file icons and associated replies. Check the document itself for personal data in page text, annotations, forms, pictures and OCR.
3. Choose **另存清理副本…**. The report lists what was removed and what remains. Use **開啟副本** and inspect again. Visible content that needs redaction requires a separate operation.

The 3,437-byte input has two revisions and two unused objects. A full clean produced 1,158 bytes. Removing attachments alone produced 2,113 bytes and retained document properties, XMP and the hidden layer. Both retained ordinary comments and the named destination. A second inspection found no eligible categories in the fully cleaned copy.

The independent check walked references, inventories of allocated objects and decoded streams. It looked for the test strings in the original bytes and the decoded contents, checked that the requested ones were removed, then compared both pages with Poppler at 144 DPI. When attachment icons were removed, the visual comparison hid annotations on both sides and checked the remaining note separately. Properties plus XMP, layers only, history only and a document with unsupported layers were checked too. These tests make no claim that the result is anonymous.

## Windows evidence

Event replay ran against the desktop UI in light and dark themes with isolated settings. A test path replaced the native save picker. Cancellation left no new file and a name collision left the existing file and its SHA-256 unchanged. The restricted cases use synthetic password-protected documents and signature markers. The latter exercise read-only handling, without asserting signer identity.

| Workflow | Screenshots |
| --- | --- |
| Open the tools | [Tools](visual/alpha22/Info22.png) · [Light](visual/alpha22/OptA22.png) · [Compact](visual/alpha22/OptB22.png) |
| Inspect each area | [Centre](visual/alpha22/OptCentre22.png) · [Northwest](visual/alpha22/OptNW22.png) · [Northeast](visual/alpha22/OptNE22.png) · [Southwest](visual/alpha22/OptSW22.png) · [Southeast](visual/alpha22/OptSE22.png) |
| Page rotation and fallback | [90°](visual/alpha22/OptPage222.png) · [180°](visual/alpha22/OptPage322.png) · [270°](visual/alpha22/OptPage422.png) · [No change on page five](visual/alpha22/OptPage522.png) |
| Resolution and quality | [All presets](visual/alpha22/Dpifixed22.png) · [Compact menu](visual/alpha22/DpiSmall22.png) · [Stale preview](visual/alpha22/Update22.png) · [Quality 58](visual/alpha22/DpiT22.png) |
| Compare output sizes | [96 DPI](visual/alpha22/DpiL22.png) · [600 DPI](visual/alpha22/DpiM22.png) · [Default](visual/alpha22/DpiK22.png) · [96 DPI saved](visual/alpha22/DpiN22.png) · [Quality 58 saved](visual/alpha22/DpiJ22.png) |
| Finish or cancel | [Open copy](visual/alpha22/DpiReopen22.png) · [Cancel](visual/alpha22/OptCancel22.png) · [Name conflict](visual/alpha22/OptRetry22.png) |
| Review the findings | [Light](visual/alpha22/Pty22.png) · [Small window](visual/alpha22/PtyCompact22.png) · [Previous revisions](visual/alpha22/PrivacyBottom22.png) |
| Choose categories | [Select all](visual/alpha22/PrivacySelect22.png) · [Clear](visual/alpha22/PrivacyOff22.png) · [Unsupported layers](visual/alpha22/PrivacyComp22.png) |
| Clean a copy | [All four](visual/alpha22/PrivacySuccess22.png) · [Open copy](visual/alpha22/PrivacyOpen22.png) · [Inspect again](visual/alpha22/PrivacyNo22.png) |
| Keep some categories | [Attachments only](visual/alpha22/PrivacyPart22.png) · [Remaining data](visual/alpha22/CleanPartial22.png) · [Cancel](visual/alpha22/PrivateCancel22.png) · [Name conflict](visual/alpha22/PrivacyRetry22.png) |
| Unavailable actions | [Protected images](visual/alpha22/OptKey22.png) · [Protected document](visual/alpha22/PrivacyKey22.png) · [Signature field](visual/alpha22/OptSig22.png) · [Signature marker](visual/alpha22/PrivacySig22.png) |

## Extracted application

Windows UI Automation invoked the actual menu, buttons and checkboxes in the extracted portable build. These four sessions used independent settings folders. Each returned to a PDF with the original SHA-256.

| Workflow | Screenshots |
| --- | --- |
| Standard light · optimize | [Source](visual/alpha22/Shrink22-first.png) · [Menu](visual/alpha22/Shrink22-tools.png) · [Preview](visual/alpha22/Shrink22-compare.png) · [Lower right](visual/alpha22/Shrink22-corner.png) · [Upper left](visual/alpha22/Shrink22-other.png) · [Cancel](visual/alpha22/Shrink22-cancel.png) |
| Standard dark · inspect | [Source](visual/alpha22/Clean22-first.png) · [Menu](visual/alpha22/Clean22-tools.png) · [Findings](visual/alpha22/Clean22-inspect.png) · [Select all](visual/alpha22/Clean22-all.png) · [Clear](visual/alpha22/Clean22-clear.png) · [Cancel](visual/alpha22/Clean22-cancel.png) |
| Compact dark · optimize | [Source](visual/alpha22/DarkSize22-first.png) · [Menu](visual/alpha22/DarkSize22-tools.png) · [Preview](visual/alpha22/DarkSize22-compare.png) · [Lower right](visual/alpha22/DarkSize22-corner.png) · [Upper left](visual/alpha22/DarkSize22-other.png) · [Cancel](visual/alpha22/DarkSize22-cancel.png) |
| Compact light · inspect | [Source](visual/alpha22/LiteClean22-first.png) · [Menu](visual/alpha22/LiteClean22-tools.png) · [Findings](visual/alpha22/LiteClean22-inspect.png) · [Select all](visual/alpha22/LiteClean22-all.png) · [Clear](visual/alpha22/LiteClean22-clear.png) · [Cancel](visual/alpha22/LiteClean22-cancel.png) |

## Repeat the independent checks

Use a new folder on each run. The Rust integration test needs the correct PDFium library. The Python checks use Pillow, pypdf and Poppler's pdftoppm on PATH.

```powershell
$qa = (New-Item -ItemType Directory -Path (Join-Path $PWD "target/tools-$([Guid]::NewGuid())")).FullName
$env:RDF_VERIFY_OPTIMIZE_DIR = Join-Path $qa Coast22
$env:RDF_VERIFY_PRIVACY_DIR = (New-Item -ItemType Directory -Path (Join-Path $qa Inspect22)).FullName
cargo test --locked edited_pdf_reopens_and_history_restores_content
python -B scripts/verify_optimization.py $env:RDF_VERIFY_OPTIMIZE_DIR
python -B scripts/verify_privacy.py $env:RDF_VERIFY_PRIVACY_DIR
$env:RDF_VERIFY_OPTIMIZE_DIR = $null
$env:RDF_VERIFY_PRIVACY_DIR = $null
```

For packaged checks, use [verify_packaged_find.ps1](../scripts/verify_packaged_find.ps1) with the same test folder, a fresh run name and case `Optimization` or `Privacy`. To check a saved optimization, pass the new PDF as the optional second argument to [verify_optimization.py](../scripts/verify_optimization.py). The [privacy check](../scripts/verify_privacy.py) expects the full folder of generated cases.
