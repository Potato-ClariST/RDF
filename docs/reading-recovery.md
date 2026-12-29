# Reading and recovery on Windows · alpha.15

[Windows checks for earlier previews](visual-validation.md) · [Test results](../progress.md) · [Development plan](../task_plan.md)

These screenshots show RDF on Windows at 1,280 × 850 and 720 × 560 logical pixels. They use a [sample schedule](../tests/fixtures/schedule.pdf) and [generated PDFs](../src/pdf/reading_verification.rs). Select a link in the tables to inspect a step.

We used Windows UI Automation and messages sent to the packaged app for highlighting, links, navigation, scrolling and interrupted recovery. A Windows development build also replayed pointer and keyboard input for the other cases. It captured outgoing clipboard text and browser requests before delivery so these tests could verify the exact content without touching the system clipboard or visiting a website.

## Select and mark across pages

![One green drag covers the last line of page one and the heading of page two](visual/alpha15/drag.png)

| Check | Windows screenshots |
| --- | --- |
| Start in continuous view and scroll with the wheel | [Standard](visual/alpha15/scroll.png) · [Compact](visual/alpha15/compact-scroll.png) |
| Keep selecting when the pointer reaches an edge | [Bottom](visual/alpha15/edge-down.png) · [Top](visual/alpha15/edge-up.png) |
| Copy the same three lines in document order with Ctrl+C | [Forward](visual/alpha15/copy-forward.png) · [Reverse](visual/alpha15/copy-reverse.png) · [Across a blank page](visual/alpha15/copy-blank.png) |
| Drag over a link without following it. Respect a PDF's copy permission | [Link text](visual/alpha15/copy-link.png) · [Copy refused](visual/alpha15/copy-restricted.png) |
| Choose a colour for a selection | [Context menu](visual/alpha15/markup-menu.png) · [Highlight](visual/alpha15/highlight.png) · [Underline](visual/alpha15/underline.png) · [Strikeout](visual/alpha15/strike.png) |
| Drag with the green highlighter. One undo removes both marks | [Applied](visual/alpha15/applied.png) · [Undo](visual/alpha15/undo.png) · [Redo](visual/alpha15/redo.png) · [Save](visual/alpha15/saved.png) |
| Reopen the three saved PDFs | [Highlight](visual/alpha15/highlight-reopen.png) · [Underline](visual/alpha15/underline-reopen.png) · [Strikeout](visual/alpha15/strike-reopen.png) |

The copied text matched the sample exactly for both drag directions and the intervening blank page. The restricted file emitted no copy command. Independent checks compared annotation type, colour, line coordinates, page size, rotation, text and link destinations. Poppler rendered all pages at 120 dpi. Only the selected lines and their rounded mark ends changed.

## Navigation and reading position

| Check | Windows screenshots |
| --- | --- |
| Hover over a link and follow internal page destinations | [Page hint](visual/alpha15/link-hover.png) · [Page 3](visual/alpha15/link-jump.png) · [Page 2 at the requested height](visual/alpha15/link-section.png) · [Compact](visual/alpha15/link-compact.png) |
| Check the origin and full URL before leaving RDF | [Confirmation](visual/alpha15/link-confirm.png) · [Cancel](visual/alpha15/link-cancel.png) · [Confirm in replay](visual/alpha15/link-confirmed.png) · [Local file link refused](visual/alpha15/link-unsupported.png) |
| Fit width with Ctrl+2 and adjust the sidebar | [Continuous](visual/alpha15/width.png) · [Single page](visual/alpha15/width-single.png) · [Sidebar closed](visual/alpha15/width-resize.png) · [Compact](visual/alpha15/width-compact.png) |
| Go back and forward independently in each tab | [Back](visual/alpha15/back.png) · [Forward](visual/alpha15/forward.png) · [Compact menu](visual/alpha15/history-menu.png) · [Two tabs](visual/alpha15/history-tabs.png) |
| Zoom in, jump, then use Alt+Left and Alt+Right | [185% zoom](visual/alpha15/zoom-start.png) · [Previous view](visual/alpha15/zoom-back.png) · [Next view](visual/alpha15/history-forward.png) |
| Reopen at the remembered position | [Before closing](visual/alpha15/resume-before.png) · [New process](visual/alpha15/resume-again.png) · [Page 3](visual/alpha15/shorter-before.png) · [File shortened to one page](visual/alpha15/shorter-after.png) |

The link test used a reserved `example.invalid` address. Cancel sent no request. Confirm handed the exact URL to the test recorder. RDF supports page jumps, fit-page and fit-width destinations. For XYZ destinations it honors the page and vertical position while keeping the current magnification.

## Recent documents

| Check | Windows screenshots |
| --- | --- |
| Open a recent file after restarting the packaged app | [Home](visual/alpha15/recent-home.png) · [Page 2 at the saved width](visual/alpha15/resumed.png) · [Compact home](visual/alpha15/recent-compact.png) |
| Find recent files from an open document | [File menu](visual/alpha15/file-menu.png) · [List](visual/alpha15/recent-menu.png) · [Reopen page 3](visual/alpha15/recent-picked.png) |
| Manage up to 12 records and handle moved files | [Manage](visual/alpha15/recent-manage.png) · [Missing file](visual/alpha15/recent-missing.png) · [Remove one](visual/alpha15/recent-remove.png) |
| Clear records while keeping the feature enabled | [Confirm](visual/alpha15/recent-clear.png) · [Empty list](visual/alpha15/recent-empty.png) |
| Stop recording paths and reading positions | [Confirm](visual/alpha15/recent-disable.png) · [Turned off](visual/alpha15/recent-off.png) · [After restarting](visual/alpha15/home-off.png) |

## Recover after an interruption

![RDF offers to recover a draft, postpone the decision or discard it](visual/alpha15/offer.png)

The test waited for RDF to finish writing a green highlight to a local recovery PDF and opened a second RDF process with the same settings. We stopped only the editing process and restarted RDF. We then postponed recovery, returned through the recovery list, opened the copy and saved it under a separate name in the test folder. The source was byte-for-byte unchanged. The recovered PDF kept its mark. A successful save removed the draft.

| Check | Windows screenshots |
| --- | --- |
| Keep a live session private from the other process | [Saved draft](visual/alpha15/autosave.png) · [Second window](visual/alpha15/live.png) |
| Defer the decision, reopen the list and save a separate file | [Later](visual/alpha15/later.png) · [Restored copy](visual/alpha15/recovered.png) · [Saved copy](visual/alpha15/copy-saved.png) |
| Include a new untitled document and a background tab | [Untitled](visual/alpha15/blank.png) · [Restored](visual/alpha15/blank-restored.png) · [Inactive tab](visual/alpha15/inactive.png) · [Offered on restart](visual/alpha15/inactive-recovery.png) |
| Remove obsolete recovery copies | [Undo to original](visual/alpha15/clean.png) · [Restart](visual/alpha15/clean-reopen.png) · [Confirm discard](visual/alpha15/discard.png) · [Empty recovery list](visual/alpha15/discarded.png) |
| Warn about changes to the source and offer the draft separately | [Source missing](visual/alpha15/missing.png) · [Saved elsewhere](visual/alpha15/missing-restored.png) · [Source changed](visual/alpha15/changed.png) · [Recovered](visual/alpha15/changed-restored.png) |
| Report failures and keep work available for another attempt | [Damaged draft](visual/alpha15/corrupt.png) · [Save failed](visual/alpha15/failed-save.png) · [Draft storage unavailable](visual/alpha15/failed-draft.png) |
| Require the password for a protected draft | [New text](visual/alpha15/password-edit.png) · [Offer](visual/alpha15/password-home.png) · [Ask](visual/alpha15/password.png) · [Wrong password](visual/alpha15/password-retry.png) |
| Verify the saved copy remains protected | [Restored](visual/alpha15/password-restored.png) · [Saved](visual/alpha15/password-saved.png) · [Reopened](visual/alpha15/password-reopened.png) |

Recovery covers committed edits. A checkpoint is scheduled after 1.5 seconds of inactivity or 8 seconds of continuous changes. A busy worker or a failed write can delay it. Until RDF reports a successful checkpoint, save important changes manually.

## Font and distribution checks

[Saved Chinese text](visual/alpha15/font.png) · [Unavailable glyph](visual/alpha15/glyph.png) · [Protected copy](visual/alpha15/password-reopened.png)

We extracted the embedded Microsoft JhengHei subset from two PDFs with the text 已核對 15. Both preserved the original name and OS/2 tables, the editable flag and a valid checksum. The error screenshot uses an unsupported character. [Rust tests](../src/placed_text/embedding.rs) check embedding restrictions separately with controlled font flags.

The [package verifier](../scripts/check_licenses.py) checks the dependency inventory, license texts and actual ZIP. The Windows packaging test also exercised nine rejected archives, covering a missing or altered project license, missing and unexpected files, modified notices, an altered DLL and an altered EXE.

## Repeat the packaged Windows checks

Use PowerShell 7 on a Windows desktop with room for a 1,280 × 850 window and a fresh, local test folder. Start from the project root with the [development prerequisites](../README.md), pypdf with AES support, Pillow and Poppler's `pdftoppm` on PATH. Set `$exe` to the full path of the unzipped RDF.exe. The interrupt test stops its own disposable process after a checkpoint. The restore test uses the native file picker and checks the destination before saving.

```powershell
$ErrorActionPreference = 'Stop'
$qa = (New-Item -ItemType Directory -Path "dist/check-$([guid]::NewGuid())").FullName
$env:RDF_VERIFY_READING = $qa
$env:RDF_PDFIUM_DIR = (Resolve-Path .rdf-runtime).Path
cargo test --locked edited_pdf_reopens_and_history_restores_content
if ($LASTEXITCODE) { throw 'Cannot build the test PDFs' }

$test = @{ Executable = $exe; TestFolder = $qa }
./scripts/verify_packaged_find.ps1 @test -Case Interrupt -RunName TestDraft -Theme dark
./scripts/verify_packaged_find.ps1 @test -Case Restore -RunName TestRecovered -ProfileName TestDraft
./scripts/verify_packaged_find.ps1 @test -Case Navigate -RunName TestNav
./scripts/verify_packaged_find.ps1 @test -Case Resume -RunName TestAgain -ProfileName TestNav -Theme dark
./scripts/verify_packaged_find.ps1 @test -Case Links -RunName TestLinks
./scripts/verify_packaged_find.ps1 @test -Case Across -RunName TestAcross -Theme dark
python -B scripts/verify_reading.py $qa --packaged-prefix Test --renders "$qa/poppler"
if ($LASTEXITCODE) { throw 'Independent PDF checks failed' }
```

Inspect the captures in `$qa` alongside the rendered pages. The separate `--replay` option requires the development run's additional input traces and captured output.
