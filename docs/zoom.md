# Percentage zoom on Windows

In the document toolbar, choose a scale from the arrow next to the percentage or enter a value such as `137.5%`. Press Enter or Tab to apply it. Escape discards the edit. For out-of-range input, Enter keeps the previous scale, selects the invalid value and shows the range.

- Ctrl+0 fits the full page. Ctrl+1 sets 100%. Ctrl+2 fits the width. The fit commands can produce values outside the 10–800% range allowed for fixed scales.
- An inch in the PDF (72 points) spans 96 logical pixels at 100%. Windows display scaling determines the device pixels used. Physical dimensions on the screen still depend on the monitor. The display rounds to a tenth of a percent.
- Fixed scales survive sidebar changes. A zoom command keeps the top of the sheet if visible. Farther down, it keeps the line a quarter of the way down the viewport. A pinch or Ctrl+wheel uses the pointer instead, subject to the document edges.

## Portable Windows build

The Windows app ran against private copies of [schedule.pdf](../tests/fixtures/schedule.pdf), at 200% display scaling. The table links to the client area of each test window at logical size. Light uses 1280 × 850 with continuous scrolling. Dark uses 720 × 560 and a single page. Both launches start in a fresh profile. Only the test window receives commands.

| Action | Light | Dark |
| --- | --- | --- |
| Open the document | [Light](visual/alpha16/light-first.png) | [Dark](visual/alpha16/compact-first.png) |
| Show the 14 presets from 10% to 800% | [Light](visual/alpha16/light-presets.png) | [Dark](visual/alpha16/compact-presets.png) |
| Choose 125% | [Light](visual/alpha16/light-preset.png) | [Dark](visual/alpha16/compact-preset.png) |
| Press + for 156.3% | [Light](visual/alpha16/light-plus.png) | [Dark](visual/alpha16/compact-plus.png) |
| Press − for 125% | [Light](visual/alpha16/light-minus.png) | [Dark](visual/alpha16/compact-minus.png) |
| Type 137.5% and press Enter | [Light](visual/alpha16/light-custom.png) | [Dark](visual/alpha16/compact-custom.png) |
| Type 250 and press Escape | [Light](visual/alpha16/light-cancel.png) | [Dark](visual/alpha16/compact-cancel.png) |
| Type 900 and press Enter | [Light](visual/alpha16/light-invalid.png) | [Dark](visual/alpha16/compact-invalid.png) |
| Replace invalid input with 100 | [Light](visual/alpha16/light-corrected.png) | [Dark](visual/alpha16/compact-corrected.png) |
| Fit the page width | [Light](visual/alpha16/light-width.png) | [Dark](visual/alpha16/compact-width.png) |
| Return to the starting full-page view | [Light](visual/alpha16/light-page.png) | [Dark](visual/alpha16/compact-page.png) |
| Type 125 and press Tab | [Light](visual/alpha16/light-tab.png) | [Dark](visual/alpha16/compact-tab.png) |
| Navigate to sheet 2 | [Light](visual/alpha16/light-next.png) | [Dark](visual/alpha16/compact-next.png) |
| Collapse the sidebar | [Light](visual/alpha16/light-wide.png) | [Dark](visual/alpha16/compact-wide.png) |
| Restore the sidebar | [Light](visual/alpha16/light-restored.png) | [Dark](visual/alpha16/compact-restored.png) |
| Restart and select the recent file | [Light](visual/alpha16/light-reopen.png) | [Dark](visual/alpha16/compact-reopen.png) |

The test reads the zoom value through Windows UI Automation. A separate pixel check measures the blue 28 × 5 pt mark on the PDF against the requested scale. It also checks paper alignment, compares document regions after cancelling, correcting, changing the sidebar and restarting, and checks that the PDF bytes are unchanged.

## Gesture and small-window checks

These Windows captures use the same viewer with a development input replay hook. The hook limits events to RDF and supplies a minimum-size launch. The gesture checks exercise application handling. They cannot test the trackpad driver. Physical pinch and scrolling were separately confirmed on the earlier alpha.10 preview.

| Input | Result |
| --- | --- |
| Pointer over the document | [Ctrl+wheel](visual/alpha16/normal-wheel.png) and [pinch](visual/alpha16/normal-pinch.png) update the toolbar |
| Compact single page | [Click the field and type 137.5%](visual/alpha16/press-zoom.png) |
| Minimum 620 × 470 | [Default](visual/alpha16/min-default.png), [preset menu](visual/alpha16/at-mini-presets.png), [Ctrl+0](visual/alpha16/min-full.png), [Ctrl+1](visual/alpha16/min-fixed.png) and [Ctrl+2](visual/alpha16/min-width.png) |
| Multiple pages at 10% | [Start on page 1](visual/alpha16/at-overview.png) and [pinch over page 3](visual/alpha16/at-multi.png). The indicator, thumbnail and view all switch to page 3. |
| Upper endpoint | [800%](visual/alpha16/at-max.png). The top and left margins stay visible. Most text on this sheet is below the viewport at that scale. |

The same 240-pixel scroll at 100% puts the first blue section heading inside the viewport. The table gives the difference between its measured centre after zooming to 137.5% and the position predicted by the quarter-height anchor. Values are in logical pixels and include raster rounding.

| Window | 100% | 137.5% | Absolute difference |
| --- | --- | --- | ---: |
| Standard | [Before](visual/alpha16/at-line-long.png) | [After](visual/alpha16/at-larger-long.png) | 0.53 |
| Compact | [Before](visual/alpha16/at-line-short.png) | [After](visual/alpha16/at-larger-short.png) | 0.22 |
| Minimum | [Before](visual/alpha16/at-line-mini.png) | [After](visual/alpha16/at-larger-mini.png) | 0.41 |

## Reading history

- Opening separate copies of a new 125% history entry in [alpha.15](visual/alpha16/old-page.png) and [alpha.16](visual/alpha16/new-page.png) keeps page 2. The [old recent list](visual/alpha16/old-recent.png) remains readable. Alpha.15 uses Fit Page and drops the saved percentage when it rewrites the profile.
- A legacy manual value of 1.85 meant 1.85 times Fit Page. [Alpha.15](visual/alpha16/old-legacy.png) shows 185% and [alpha.16](visual/alpha16/new-legacy.png) shows 104.6% in the standard window. The page regions match pixel for pixel. Zooming again switches to the new fixed scale.

## Repeat the package checks

Run under PowerShell 7 in a Windows desktop session with Python and Pillow installed. Use an unused test folder and keep the DLL next to the EXE.

```powershell
$exe = (Resolve-Path 'dist/RDF-v0.1.0-alpha.16-windows-x64/RDF.exe').Path
$folder = (New-Item -ItemType Directory -Path (Join-Path $env:TEMP ([guid]::NewGuid()))).FullName
$verify = './scripts/verify_packaged_find.ps1'
& $verify -Executable $exe -TestFolder $folder -Case Zoom -RunName ZoomRead -Theme light
& $verify -Executable $exe -TestFolder $folder -Case Resume -RunName ZoomResume -ProfileName ZoomRead -Theme light
& $verify -Executable $exe -TestFolder $folder -Case Zoom -RunName ZoomShort -Theme dark -Compact
& $verify -Executable $exe -TestFolder $folder -Case Resume -RunName ZoomReturn -ProfileName ZoomShort -Theme dark -Compact
python -B scripts/verify_zoom.py $folder Zoom
```
