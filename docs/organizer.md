# Windows page organizer checks

Open **整理頁面** beside the reading and editing controls. Try moving a group first. The document stays open during a move, so Ctrl+Z can return it to its starting order. Merge and Split instead make new files and leave the working tab intact.

![Reordering a group by dragging the selected thumbnails](visual/alpha18/move.png)

## Windows workflows

The captures use synthetic PDFs at 200% Windows scaling. Coordinates and gestures were replayed through the Windows application with an isolated profile for each case. Test file pickers returned paths inside the fixture folder. The screenshots are reduced to logical size. The separate packaged checks use Windows UI Automation.

| Task | What to check | Windows captures |
| --- | --- | --- |
| Find the organizer on first open | Both reading and editing workspaces have a direct way in. The compact toolbar keeps Search available. | [Read](visual/alpha18/entry.png) · [Small window](visual/alpha18/compact.png) · [Search](visual/alpha18/compact-find.png) · [Edit](visual/alpha18/edit.png) · [Small editor](visual/alpha18/small-edit.png) · [Merge directly](visual/alpha18/edit-merge.png) |
| Choose pages | Ctrl toggles individual thumbnails. Shift adds a range. Double-click goes back to the chosen page. | [Grid](visual/alpha18/organizer.png) · [Small grid](visual/alpha18/small-grid.png) · [Ctrl](visual/alpha18/multi.png) · [Shift](visual/alpha18/range.png) · [Return to page](visual/alpha18/open-page.png) |
| Adjust preview size | Use the slider, buttons, pinch, Ctrl+wheel or Ctrl with plus and minus. Ctrl+0 resets the thumbnail scale. The document's own zoom is independent. | [Slider](visual/alpha18/slider.png) · [Button](visual/alpha18/plus.png) · [Pinch](visual/alpha18/pinch.png) · [Wheel](visual/alpha18/wheel.png) · [Keyboard](visual/alpha18/keys.png) · [Reset](visual/alpha18/reset.png) |
| Reorder | Move A2 and A3 past A7. Try a drag and Alt+End. Exit and reopen the organizer, then undo and redo. Drag near the lower edge of a 1,600-page grid. | [Drag](visual/alpha18/move.png) · [Drop](visual/alpha18/drop.png) · [Keyboard](visual/alpha18/key-move.png) · [Return](visual/alpha18/return.png) · [Undo](visual/alpha18/restore.png) · [Redo](visual/alpha18/redo.png) · [Edge scroll](visual/alpha18/edge.png) |
| Merge | Drop PDFs, edit each row's range, drag the second row above the first and inspect the final thumbnails. Choose a new name, merge and reopen. | [Drop](visual/alpha18/file-drop.png) · [Compact](visual/alpha18/small-merge.png) · [Ranges](visual/stable/NewMerge30.png) · [Order](visual/stable/Order30.png) · [Output](visual/stable/Join30.png) · [Reopen](visual/stable/JoinReopen32.png) |
| Catch an invalid merge | Existing names, duplicate pages in one source, protected inputs and restricted access must prevent the operation. | [Name](visual/stable/CollisionJoin30.png) · [Duplicate](visual/alpha18/bad-range.png) · [Protected input](visual/alpha18/restricted.png) · [Restricted tab](visual/alpha18/blocked.png) |
| Cut between pages | Insert cuts after A2 and A4. The + stays visible even when there is only room for one column. | [Cuts](visual/stable/NewSplit30.png) · [One column](visual/alpha18/small-split.png) · [Output](visual/stable/Cuts30.png) |
| Split into sets of three | Check the final single page. Change the interval after export and confirm the next proposed destination is different. | [Preview](visual/stable/Triples30.png) · [Output](visual/stable/Parts30.png) · [Changed](visual/stable/PartsNext30.png) · [Reopen](visual/alpha18/split-open.png) |
| Split specific ranges | Enter `2-3,5,7`, use the prefix 筆記 and verify the preview reports three skipped pages. Reject a range beyond the document. | [Names](visual/stable/Names30.png) · [Output](visual/stable/NamesDone30.png) · [Invalid](visual/alpha18/bad-split.png) |
| Cancel | Stop an export of 1,600 pages. The destination must contain no partial files or staging folder. | [After cancellation](visual/alpha18/cancel.png) |
| Use the editing sidebar | Extract pages 2–4. Try the same filename again. Cancel another extraction. Split after page 1 with 快速分兩份. | [Range](visual/stable/Range32.png) · [Output](visual/stable/Extract32.png) · [Reopen](visual/stable/ExtractReopen32.png) · [Collision](visual/alpha18/no-overwrite.png) · [Cancel](visual/alpha18/escape.png) · [Quick split control](visual/stable/Preview32.png) |

## Check the resulting PDFs

The fixture labels a seven-page coastal survey A1–A7 and a four-page mountain survey B1–B4. Pages include a bookmark, a form value, a note and a link to another sheet. Some pages are landscape. Compare a saved result against its source sequence with [verify_organizer.py](../scripts/verify_organizer.py).

```powershell
python -B scripts/verify_organizer.py dist/organizer-check --prepare
# In RDF create Combined.pdf using the two PDF files in that folder.
python -B scripts/verify_organizer.py dist/organizer-check --verify dist/organizer-check/Combined.pdf --expect B3,B4,A2,A3
```

pypdf checked the saved order, editable field values, notes, bookmark targets and surviving links. Poppler rendered at 120 dpi. Each page matched the source text and pixels. The SHA-256 digests of both input PDFs stayed the same.

| Operation | Expected output | Files | Pages |
| --- | --- | ---: | ---: |
| Drag and keyboard | A1, A4, A5, A6, A7, A2, A3 in both files | 2 | 14 |
| Merge | B3, B4, A2, A3 | 1 | 4 |
| Manual cuts | A1–2 / A3–4 / A5–7 | 3 | 7 |
| Every three pages | A1–3 / A4–6 / A7 | 3 | 7 |
| Ranges | A2–3 / A5 / A7 | 3 | 4 |
| Sidebar extract | A2–4 | 1 | 3 |
| Quick split | A1 / A2–7 | 2 | 7 |

The two split files and the extract kept ten bookmarks, ten fields, ten notes and seven local links. Links pointing outside a resulting PDF were removed. Pressing Esc created no file. A repeated export to the first filename left its earlier contents intact.

## Packaged Windows application

Windows UI Automation opened the [grid](visual/alpha18/native-grid.png), [merge list](visual/alpha18/native-small-merge.png) and [split preview](visual/alpha18/native-small-split.png) in the extracted ZIP. In a 1280 × 850 light window and a 720 × 560 dark window, move A1 to the [last position](visual/alpha18/native-moved.png), leave the organizer and reopen it. [Undo](visual/alpha18/native-small-undo.png), [redo](visual/alpha18/native-redo.png) and [save](visual/alpha18/native-save.png) must work across the change of view. Both files reopened independently with A2–A7 followed by A1, seven working local links, seven bookmark destinations, seven notes and seven editable fields each. These two files bring the table above to 17 outputs and 60 checked pages.

## Large splits

[Cancel](visual/alpha18/large-cancel.png) a 1,600-file export and inspect the destination. RDF left no staged or partial files. Completing the split produced 1,600 one-page files. The first fixture repeats a page, so a second [atlas](visual/alpha18/atlas.png) uses a different numbered drawing on every sheet, including landscape pages. [Preview the 1,600 outputs](visual/stable/AtlasParts33.png) before choosing 分割 PDF.

```powershell
python -B scripts/verify_organizer.py dist/organizer-check --prepare-stress
# Split Atlas.pdf every page in RDF. Choose dist/organizer-check as the parent.
python -B scripts/verify_organizer.py dist/organizer-check --verify-stress "dist/organizer-check/Atlas-分割"
$env:RDF_BENCH_SPLIT = (Resolve-Path dist/organizer-check/Atlas.pdf).Path
cargo test --locked --release measure_split_workflow -- --ignored --nocapture
```

The [completed atlas](visual/stable/Big33.png) had 1,600 distinct sheets in sequence. Every decoded drawing stream, text label, page box and rotation matched its source. Twelve samples matched pixel for pixel at 120 dpi. The benchmark measures PDF generation in memory. It excludes the file picker, writing to disk and screen updates.

## Limits

- A merge accepts up to 64 inputs. The external PDF limit is 128 MiB per file and the combined source budget is 256 MiB. A file added to the list is a snapshot. Remove and add it again to pick up later changes.
- Signed or protected files and dynamic XFA forms cannot be merged or split. Some optional-content configurations and unresolved references stop export. The worker checks PDFium can reopen every output page before committing it.
- The new PDF can lose root attachments, document actions, tags, metadata and other catalog entries. Retained resources may still contain supporting information. Use a redaction workflow for confidential information.
