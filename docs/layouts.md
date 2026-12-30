# Windows checks for reading, printing and Fill & Sign

The desktop captures below use synthetic documents and isolated settings at 200% display scaling. RDF processed replayed keyboard, pointer and gesture input. The replay build sends file choices to the fixture directory and intercepts clipboard commands. Separate checks use Windows UI Automation in the extracted Windows package.

## Facing pages and full screen

![A portrait and a landscape page side by side](visual/alpha19/pair.png)

- Open the [view menu](visual/alpha19/view.png) or its [compact version](visual/alpha19/compact.png). Try fixed pairs, the [next pair](visual/alpha19/next.png) and [continuous spreads](visual/alpha19/scrolling.png). With the [cover](visual/alpha19/cover.png) on its own, the [next row](visual/alpha19/after-cover.png) starts at page 2. Switch back to [one page](visual/alpha19/single.png).
- Select [text on the right](visual/alpha19/text.png), then follow its [link to page 3](visual/alpha19/link.png). Use Alt+← to [return to page 2](visual/alpha19/back.png) and Alt+→ to [go forward again](visual/alpha19/forward.png). The highlighted thumbnail, page field and status line should agree. The first run left an old destination in the status line. A regression test now checks both directions.
- Enter [full screen](visual/alpha19/full.png) with F11, try a [pair](visual/alpha19/full-pair.png), let the controls [hide](visual/alpha19/hidden.png) and [wake them](visual/alpha19/wake.png) with a pointer movement. Turn a page and press Esc. Confirm [editing is restored](visual/alpha19/edit-return.png). Repeat using [Ctrl+L](visual/alpha19/shortcut.png).

## Printing

| Task | Check on Windows |
| --- | --- |
| Open Ctrl+P | [Ordinary preview](visual/alpha19/ordinary.png) · [Smallest window](visual/alpha19/small.png) · [Paper choices](visual/alpha19/paper.png) |
| Place pages on a sheet | [2](visual/alpha19/two.png) · [4](visual/alpha19/four.png) · [6 in landscape without automatic rotation](visual/alpha19/six.png) · [9 right to left](visual/alpha19/nine.png) · [16](visual/alpha19/sixteen.png) · [Vertical first, right to left, second side](visual/alpha19/order.png) |
| Fold a booklet | [Cover and padded blank](visual/alpha19/booklet.png) · [Right binding, fronts](visual/alpha19/fronts.png) · [Backs, long-edge flip](visual/alpha19/backs.png) |
| Tile a poster | [150% with 5 mm overlap](visual/alpha19/poster.png) · [Current page at 170%, 8 mm overlap](visual/alpha19/tile.png) |
| Print part of a sheet | [Start selection](visual/alpha19/region.png) · [Small accidental drag](visual/alpha19/tiny.png) · [Preview the selected area](visual/alpha19/selected.png) · [Cancel](visual/alpha19/cancel-region.png) |
| Avoid changes to the document | [Esc](visual/alpha19/escape.png) · [Ctrl+wheel and F11 while the preview has focus](visual/alpha19/shield.png) |

Microsoft Print to PDF produced twelve sides using a numbered five-page fixture. [The verifier](../scripts/verify_print_layouts.py) uses independent rendering to check one ordinary side, two multiple-page sides, four booklet sides, four poster tiles and one selection. [The preview](visual/alpha19/print-preview.png) and [device output](visual/alpha19/device.png) show all twelve sides. The virtual printer rotated landscape booklet sheets to portrait. The measured overlaps were 6.26, 6.26, 6.44 and 6.44 mm. The virtual device checks order and placement. For physical output choose matching paper and duplex settings in the driver and check the first folded sheet.

## Fill & Sign

Signatures and initials here are reusable artwork. Use the separate certificate workflow if the recipient needs to verify who signed.

- Open the dialog from [Edit](visual/alpha19/edit.png), [Tools](visual/alpha19/tools.png) or the [narrow layout](visual/alpha19/mini.png). Check the [drawing pad](visual/alpha19/pen.png) and [small window](visual/alpha19/small-sign.png), [remove a stroke](visual/alpha19/erase-stroke.png), [clear the pad](visual/alpha19/rewrite.png), and [cancel](visual/alpha19/draw.png). Choose [initials](visual/alpha19/initials.png) and [place imported artwork](visual/alpha19/imported.png).
- Check the [placement preview](visual/alpha19/ready.png). [Move](visual/alpha19/moved.png), [resize](visual/alpha19/resized.png), [undo](visual/alpha19/undo.png), [redo](visual/alpha19/redo.png) and [reopen](visual/alpha19/reopen.png). [Confirm removal](visual/alpha19/remove.png), check the [empty sheet](visual/alpha19/removed.png), [undo removal](visual/alpha19/restore.png) and [reopen the recovered mark](visual/alpha19/reopen-restored.png).
- Apply [all five symbols](visual/alpha19/symbols.png) to [one page](visual/alpha19/five.png) and [reopen](visual/alpha19/five-open.png). [Place a signature on a scan](visual/alpha19/ocr.png) and [resize it](visual/alpha19/ocr-resize.png). Check the underlying text with another reader.
- Place a [session-only signature](visual/alpha19/session.png) and check the pad is [empty after restart](visual/alpha19/restart.png). [Opt in](visual/alpha19/saved-option.png) for one item, [confirm it](visual/alpha19/consent.png), restart, [recall](visual/alpha19/recall.png) and [reuse](visual/alpha19/reuse.png). [Request deletion](visual/alpha19/confirm-delete.png) and go [back](visual/alpha19/keep.png). Then [delete](visual/alpha19/delete.png), confirm the [local copy is absent](visual/alpha19/forgot.png) and [check the saved PDF](visual/alpha19/in-file.png). A previously filled document retains its contents.
- Try [common details](visual/alpha19/contacts.png). On the text field, [open the picker](visual/alpha19/picker.png) and try a [name](visual/alpha19/name.png), [telephone](visual/alpha19/phone.png), [email](visual/alpha19/mail.png) and [address](visual/alpha19/street.png) separately. Confirm the [pending value](visual/alpha19/pending.png) before applying. [Apply](visual/alpha19/value.png), [save and reopen](visual/alpha19/filled.png) and [check the address](visual/alpha19/address.png). Each pass uses the same text field in a fresh copy to test the user's choice independently of its label.

The [independent marks check](../scripts/verify_marks.py) reads the page streams and image masks with pypdf and renders at 144 dpi with Poppler. All 32 placements on four rotated and cropped pages kept their transparent backgrounds. Pixels outside the expected placements matched. The OCR fixture kept its original scan, second image and searchable text. Removing a mark restored the original appearance. Removing an object cannot guarantee that its underlying data is erased. Use redaction for confidential content.

Windows UI Automation ran the [extracted application](visual/alpha19/native.png) on three disposable files. The cover and spreads were checked before and after full screen. The five preview modes included stepping to the back of a booklet. Cancelling the preview and cancelling placement left the respective PDFs unchanged. Browsing signatures, initials and common details left no saved item.

## Repeat the independent tests

Use a new output folder, the verified PDFium runtime and Python with pypdf, NumPy and Pillow. Put Poppler on PATH. The printer check needs the Windows **Microsoft Print to PDF** driver. It writes files in the specified test folders.

```powershell
$qa = (New-Item -ItemType Directory -Path dist/layout-check).FullName
$env:RDF_PDFIUM_DIR = (Resolve-Path .rdf-runtime).Path
$env:RDF_VERIFY_MARKS_DIR = "$qa/marks"
$env:RDF_VERIFY_PRINT_PREVIEWS_DIR = (New-Item -ItemType Directory -Path "$qa/previews").FullName
$env:RDF_VERIFY_PRINT_LAYOUT_DIR = (New-Item -ItemType Directory -Path "$qa/sheets").FullName
cargo test --locked edited_pdf_reopens_and_history_restores_content
python -B scripts/verify_print_layouts.py "$qa/previews/Print-layout.pdf" "$qa/sheets"
python -B scripts/verify_marks.py "$qa/marks"
```

The optional `--ui` argument checks the additional synthetic outputs from the Windows editing replay. The Rust test produces the four rotated pages and the scan used by the default check.
