# Office 轉換與 Windows 驗證

RDF alpha.23 可以在本機把 Word、Excel 或 PowerPoint 文件另存成 PDF，也能把 PDF 的文字、簡單表格及圖片匯出成可編輯的 Office 文件。轉換不需要安裝 Microsoft Office。請先看預覽提示，另存後再用目標軟件核對排版。舊版 DOC、XLS 和 PPT 請先轉成新格式。

## 建立 PDF

1. 在首頁或「檔案」選「從 Office 建立 PDF」，或直接將 DOCX、XLSX 或 PPTX 拖入視窗。
2. 用左右方向鍵或頁碼切換頁面。檢查方向、圖片裁切、欄寬和換行。畫面會列出略過或簡化的內容。
3. 選「另存 PDF」，使用新檔名，再按「開啟副本」。可以選字和搜尋。取消不會改動原有 PDF 分頁。

| 輸入 | 預期效果 | 應核對的地方 |
| --- | --- | --- |
| DOCX | 以段落和表格排版，保留可讀取的圖片及分頁 | 字型、文字換行、欄位、頁首頁尾及浮動物件 |
| XLSX | 依可見工作表和儲存格建立頁面，可讀取公式已儲存的結果 | 快取值可能過時。缺少結果時可能顯示公式文字。隱藏資料不會自動展開 |
| PPTX | 一張投影片一頁，支援文字框、簡單表格、圖片及圖片裁切 | 佈景、母片及動畫效果可能不完整。請核對文字框縮放和裁切範圍 |

RDF 不會執行巨集、重算公式或跟隨外部連結下載圖片。含巨集、ActiveX 或加密保護的檔案不支援。匯入限制包括原檔 48 MiB、展開後 96 MiB、每個項目 20 MiB、4,096 個項目和 500 頁。大型工作表也受 100 萬字、50,000 個儲存格和 256 張圖片的上限約束。

## 匯出可編輯內容

選「工具 → 匯出至 Office」，選格式和頁碼，再按「建立預覽」。可選目前頁面、全部或自訂範圍。例如 `4,1-2` 會依序輸出原本的第 4、1、2 頁。每次最多 200 頁。預覽會列出可編輯段落、表格儲存格和圖片數目，以及只能保留影像的頁面。換格式或改範圍後須再建立預覽。

- Word 每頁各自分節。字型、分段、頁面大小和換行可能影響實際頁數。
- Excel 每頁各有一張工作表。公式外觀的內容和連結存為文字。沒有儲存格和圖片的空白工作表可能不會列印。
- PowerPoint 每頁一張投影片。不同尺寸的頁面會按比例置中。
- 純圖片或掃描、複雜圖層、遮蓋文字、批註及表單有機會轉成整頁影像。互動行為和隱藏 OCR 文字不會變成可編輯物件。這個工具不會執行 OCR。
- 已簽署、受保護、限制複製或待遮蔽的文件不能匯出。轉換不能代替永久遮蔽。若要分享敏感文件，請先完成遮蔽，核對後再處理副本。

## Windows 介面

以下均為合成資料。Windows 事件重播涵蓋淺色、深色、一般及 620 × 470 視窗。拖放使用應用程式接收到的檔案事件。重播會把檔案選擇限制在本機測試目錄。另有解壓版的原生對話框測試。

| 操作 | 截圖 |
| --- | --- |
| 首頁與檔案選單 | [首頁](visual/alpha23/Front23.png) · [最小視窗](visual/alpha23/FrontS23.png) · [檔案選單](visual/alpha23/Menu23.png) · [開啟 Word](visual/alpha23/FromMenu23.png) |
| 從首頁開啟 DOCX | [第一頁](visual/alpha23/HomeWord23.png) · [下一頁](visual/alpha23/FromHome23.png) |
| 拖入 XLSX | [第一張工作表](visual/alpha23/SheetA23.png) · [第二張工作表](visual/alpha23/DropSheet23.png) · [再次拖入](visual/alpha23/DropAgain23.png) · [取消後保留原分頁](visual/alpha23/CancelIn23.png) |
| 從啟動參數開啟 PPTX | [第一張投影片](visual/alpha23/SlideA23.png) · [第二張投影片](visual/alpha23/ArgSlides23.png) |
| 設定 Office 匯出 | [工具選單](visual/alpha23/MenuT23.png) · [設定格式及頁碼](visual/alpha23/Card23.png) · [最小視窗](visual/alpha23/CardS23.png) · [目前頁面](visual/alpha23/ThisPage23.png) · [全部](visual/alpha23/AllPage23.png) · [取消](visual/alpha23/CancelOut23.png) |
| Word 預覽 | [原始方向](visual/alpha23/Stable23A.png) · [旋轉 90°](visual/alpha23/Stable23B.png) · [旋轉 180°](visual/alpha23/Stable23C.png) · [旋轉 270°](visual/alpha23/Stable23D.png) |
| 影像及空白頁 | [掃描頁](visual/alpha23/Stable23E.png) · [遮蓋內容](visual/alpha23/Stable23F.png) · [空白頁](visual/alpha23/Stable23G.png) |
| Excel 最小視窗 | [表格](visual/alpha23/Small23A.png) · [掃描頁](visual/alpha23/Small23E.png) · [空白工作表](visual/alpha23/Small23G.png) |
| 自訂 PowerPoint 順序 | [輸入 4,1 2](visual/alpha23/Order23.png) · [第 4 頁](visual/alpha23/SeriesA23.png) · [第 1 頁](visual/alpha23/SeriesB23.png) · [第 2 頁](visual/alpha23/Series23.png) · [已另存](visual/alpha23/RangeMade23.png) |
| 保留來源及現有副本 | [PDF 已存在](visual/alpha23/Chosen23.png) · [Word 已存在](visual/alpha23/Occupied23.png) · [副檔名不符](visual/alpha23/BadExtension23.png) |
| 不支援的輸入 | [格式錯誤](visual/alpha23/InvalidIn23.png) · [超過匯入上限](visual/alpha23/Limit23.png) · [巨集標記](visual/alpha23/Macro23.png) · [簽署標記](visual/alpha23/Signed23.png) |
| 匯出頁數 | [頁碼超出範圍](visual/alpha23/Wrong23.png) · [整份 1,600 頁超過上限](visual/alpha23/BigAtlas23.png) |

切換文字、掃描、遮蓋與空白頁時，「另存副本」按鈕曾經移位。固定預覽區域後，七張一般視窗截圖上按鈕左上角同在 (884, 621.5)，最小視窗抽查第 1、5、7 頁都在 (502, 397)。座標均為視窗內的邏輯像素。

## 獨立檢查

- DOCX、XLSX、PPTX 各匯入兩頁。PDFium 和 pypdf 可讀取指定中英文字，輸出有 Unicode 對照表。Poppler 檢查六頁方向、內容、透明圖片及裁切。另有長表格跨頁、重複標題、取消、保留未存編輯及拒絕過期預覽的測試。
- 七頁 PDF 樣本包含四個旋轉角度、越出裁切範圍的文字、隱藏 OCR、被遮住的文字及空白頁。三份匯出檔均未包含指定的隱藏字串。每份有六張圖片。與 Poppler 核對的 14,812 個色彩樣本，每色通道相差均不超過 3 級，色階範圍為 0 至 255。
- python-docx 核對七個分節、段落和四個原生表格。openpyxl 核對七張工作表和 36 個表格儲存格。python-pptx 核對七張投影片、文字框和四個原生表格。另存的三頁簡報依序讀出 04、01、02，每頁都有一張圖片及可編輯表格。
- 廠商軟件實測使用本機 Microsoft Word、Excel 和 PowerPoint 16.0，以唯讀方式開啟三份已核對的匯出檔。Word、PowerPoint 各輸出七頁。Excel 有七張工作表，列印時跳過最後一張空表。預覽已加提示。[四欄對照圖](visual/alpha23/OfficePrint.png) 來自原始 PDF 及三個程式輸出的 PDF，由 Poppler 產生。這項檢查只涵蓋指定樣本。
- 兩次嘗試使用已存在檔名均保留原內容。兩次取消、無效輸入、錯誤副檔名、超大輸入和巨集標記共六個案例均未建立輸出。

## Windows 解壓版

在獨立設定目錄用 Windows UI Automation 啟動 ZIP 內的 RDF.exe。逐一走過三種來源、三種匯出格式、最佳化圖片和隱私清理。每次另存均先核對專用視窗、資料夾、建議檔名和目的檔不存在。三份匯出的檔案跟用 Microsoft Office 檢查的樣本逐位元組相同。兩份 PDF 工具副本亦通過獨立核對。

| 操作 | 截圖 |
| --- | --- |
| Word 轉 PDF | [第一頁](visual/alpha23/Win23Doc-first.png) · [第二頁](visual/alpha23/Win23Doc-second.png) · [返回第一頁](visual/alpha23/Win23Doc-back.png) · [另存新檔](visual/alpha23/Win23Doc-converted.png) · [開啟副本](visual/alpha23/Win23Doc-reopened.png) · [再翻頁](visual/alpha23/Win23Doc-page2.png) |
| Excel 轉 PDF | [第一頁](visual/alpha23/Win23Sheet-first.png) · [第二頁](visual/alpha23/Win23Sheet-second.png) · [返回第一頁](visual/alpha23/Win23Sheet-back.png) · [另存新檔](visual/alpha23/Win23Sheet-converted.png) · [開啟副本](visual/alpha23/Win23Sheet-reopened.png) · [再翻頁](visual/alpha23/Win23Sheet-page2.png) |
| PowerPoint 轉 PDF | [第一頁](visual/alpha23/Win23Slides-first.png) · [第二頁](visual/alpha23/Win23Slides-second.png) · [返回第一頁](visual/alpha23/Win23Slides-back.png) · [另存新檔](visual/alpha23/Win23Slides-converted.png) · [開啟副本](visual/alpha23/Win23Slides-reopened.png) · [再翻頁](visual/alpha23/Win23Slides-page2.png) |
| 從 PDF 匯出 | [原檔](visual/alpha23/Win23Bay-first.png) · [選擇工具](visual/alpha23/Win23Bay-tools.png) · [完成後返回原檔](visual/alpha23/Win23Bay-done.png) |
| 匯出 Word | [選格式](visual/alpha23/Win23Bay-docx-format.png) · [預覽](visual/alpha23/Win23Bay-docx-preview.png) · [第二頁](visual/alpha23/Win23Bay-docx-rotated.png) · [已寫入](visual/alpha23/Win23Bay-docx-saved.png) |
| 匯出 Excel | [選格式](visual/alpha23/Win23Bay-xlsx-format.png) · [預覽](visual/alpha23/Win23Bay-xlsx-preview.png) · [第二頁](visual/alpha23/Win23Bay-xlsx-rotated.png) · [已寫入](visual/alpha23/Win23Bay-xlsx-saved.png) |
| 匯出 PowerPoint | [選格式](visual/alpha23/Win23Bay-pptx-format.png) · [預覽](visual/alpha23/Win23Bay-pptx-preview.png) · [第二頁](visual/alpha23/Win23Bay-pptx-rotated.png) · [已寫入](visual/alpha23/Win23Bay-pptx-saved.png) |
| 最佳化圖片 | [原檔](visual/alpha23/Win23Opt-first.png) · [設定](visual/alpha23/Win23Opt-ready.png) · [已儲存](visual/alpha23/Win23Opt-saved-copy.png) · [開啟副本](visual/alpha23/Win23Opt-reopened.png) |
| 檢查隱私 | [原檔](visual/alpha23/Win23Clean-first.png) · [設定](visual/alpha23/Win23Clean-ready.png) · [已儲存](visual/alpha23/Win23Clean-saved-copy.png) · [開啟副本](visual/alpha23/Win23Clean-reopened.png) |

## 雙擊選字回歸

在同一份合成行程表點空白處，再迅速雙擊第一個 Monday。修正前，底層介面有時會把前一次點擊也計入，畫面仍然沒有選取文字。現在 RDF 會核對兩次點擊所在的分頁、頁面、工具、時間、畫面位置和頁內位置。移動畫面後點擊另一個字不會觸發編輯。

| Windows 實測 | 截圖 |
| --- | --- |
| 修正前 | [未選到 Monday](visual/alpha23/ClickEarlier.png) |
| 修正後，深色 | [第一次](visual/alpha23/Packed23D-selection0.png) · [第十二次](visual/alpha23/Packed23D-selection11.png) |
| 修正後，淺色 | [第一次](visual/alpha23/Packed23L-selection0.png) · [第十二次](visual/alpha23/Packed23L-selection11.png) |

兩種外觀各連續測試 12 次。Windows UI Automation 每次均偵測到「複製所選文字」，點空白後選取消失。首尾四張截圖中的選字區域均相同，變化只在首個 Monday 的 96 × 30 像素範圍內。這組測試沒有操作系統剪貼簿。

## 重現合成檔檢查

使用新的測試目錄、可供測試的 PDFium、含繁中文字型的 Windows 和 PATH 中的 `pdftoppm`。Python 需要 Pillow、pypdf、python-docx、openpyxl 和 python-pptx。以下指令不會啟動 Microsoft Office。

```powershell
$work = Join-Path (Get-Location) ("dist/office-proof-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $work | Out-Null
$env:RDF_VERIFY_OFFICE_IMPORT_DIR = Join-Path $work 'input'
$env:RDF_VERIFY_OFFICE_EXPORT_DIR = Join-Path $work 'output'
try {
    python -B scripts/verify_office_import.py make $env:RDF_VERIFY_OFFICE_IMPORT_DIR
    cargo test --locked pdf::tests::edited_pdf_reopens_and_history_restores_content
    python -B scripts/verify_office_import.py check $env:RDF_VERIFY_OFFICE_IMPORT_DIR
    python -B scripts/verify_office.py $env:RDF_VERIFY_OFFICE_EXPORT_DIR
} finally {
    Remove-Item Env:RDF_VERIFY_OFFICE_IMPORT_DIR, Env:RDF_VERIFY_OFFICE_EXPORT_DIR
}
```
