# 兩份 PDF 有哪些差異？

選「檔案 → 比較文件」，將兩份 PDF 一起拖入視窗，或分別選取「原檔」與「新檔」。左邊是原檔，右邊是新檔。次序相反時按「交換兩檔」。比較只讀取已儲存的版本。若要比較仍在編輯的內容，先另存一份。

![同一筆金額由 240 改成 245，兩邊圈出不同的數字](visual/stable/FullDiff34-text.png)

## 捲軸旁的紅綠標記

「本頁」對應頁面高度。「全文」按比較項目的次序排列。兩條色帶都用左側紅色 **−** 代表原檔，右側綠色 **+** 代表新檔。只有紅色表示刪除，只有綠色表示新增，並排則表示兩邊有差異。灰色短橫線表示內容相同但位置改變。實心菱形代表仍待覆核，確認後變成空心。外框標出目前位置。

![同一頁有三處金額改動，右側本頁色帶分別標出三個位置](visual/alpha24/MultiN24.png)

| 想做的事 | 操作 |
| --- | --- |
| 看清某一處改了甚麼 | 點「本頁」的色帶。兩份文件會一起放大到該處。再點頁面回到全頁。 |
| 檢查同一行的多處修改 | 用 ↓ 或 ↑ 逐處切換。沒有局部差異時，會切換到相鄰項目。 |
| 跳到其他頁面的變更 | 點「全文」的標記，或在比較區捲動。使用 ←、→ 或 Page Up、Page Down 逐項查看，Home 和 End 跳到首尾。 |
| 先看目標再跳轉 | 拖曳右邊的捲軸，查看項目名稱後放手。拖曳中按 Esc 或切換視窗會取消跳轉。 |
| 返回原本放大的差異 | 在「本頁」拖曳中按 Esc。放手後仍可繼續比較，再按一次 Esc 退出。 |

## 逐項核對

1. 按「開始比較」。用左右方向鍵檢查差異。點擊其中一頁，兩邊會同步放大。拖曳查看其他位置，再點一下回到全頁。
2. 「全部頁面」包括沒有變更的項目。「差異與覆核」保留有變更或配對不確定的頁面。移動可以同時伴隨修改，請對照兩邊的原始頁碼。
3. 按「找待覆核」檢查重複頁或不確定的配對。選「調整配對」，輸入相應的新檔頁碼。輸入 0 可以分開兩頁。如果另一組已經用了同一頁，調整後請再覆核這兩組。
4. 確認無誤再勾「已覆核」。需要保留覆核結果時，請在離開比較前「另存報告」。報告會列出仍需確認的配對。原來的兩份 PDF、已開啟的分頁和復原紀錄都會保留。
5. 選「開啟報告」，按 F5 用目錄跳到某個差異。按 Home 再按 Enter 可返回摘要。只有相同頁面時，報告只有一頁。

報告含兩份檔案的檔名、可搜尋的文字摘錄和頁面影像。傳送給別人前，請檢查兩邊的敏感內容。

## Windows 截圖

以下是 Windows 實際視窗的截圖，包含淺色及深色模式、一般及 620 × 470 視窗。使用合成文件重播操作。另用解壓後的應用程式驗證 Windows 開啟及另存對話框。

| 步驟 | 畫面 |
| --- | --- |
| 中止本頁拖曳 | [第一處](visual/alpha24-navigation/DragStart27.png) · [拖到第三處](visual/alpha24-navigation/Dragging27.png) · [Esc 回到第一處](visual/alpha24-navigation/CancelDrag27.png) |
| 拖曳期間切換視窗 | [預覽第五項](visual/alpha24-navigation/DragActive27.png) · [中止未跳頁](visual/alpha24-navigation/LostDrag27.png) · [再拖一次才跳頁](visual/alpha24-navigation/FocusLost27.png) |
| 保留導覽焦點 | [選擇新增頁面](visual/alpha24-navigation/GreenAgain27.png) · [Page Down](visual/alpha24-navigation/NextAgain27.png) · [Page Up](visual/alpha24-navigation/PageReturn27.png) |
| 進入比較工具 | [檔案選單](visual/alpha24/MenuDesk24.png) · [窄視窗](visual/alpha24/MenuTiny24.png) · [未開啟文件](visual/alpha24/HomeMenu24.png) |
| 比對結果 | [移動](visual/alpha24/ShiftA24.png) · [數字修改](visual/alpha24/ShiftB24.png) · [插頁](visual/alpha24/ShiftC24.png) · [重複頁](visual/alpha24/ShiftD24.png) · [刪頁](visual/alpha24/ShiftE24.png) · [掃描圖像](visual/alpha24/ShiftF24.png) · [另一個重複頁](visual/alpha24/ShiftG24.png) |
| 最小視窗 | [移動](visual/alpha24/ShiftSA24.png) · [文字](visual/alpha24/ShiftSB24.png) · [重複頁](visual/alpha24/DupeS24.png) |
| 全文標記 | [只增不刪](visual/alpha24/MapPlusN24.png) · [只刪不增](visual/alpha24/MapMinusN24.png) · [修改](visual/alpha24/MapAmountN24.png) · [掃描影像](visual/alpha24/MapScanN24.png) · [懸停提示](visual/alpha24/NavTipN24.png) |
| 深色窄視窗 | [增頁](visual/alpha24/MicroPlusN24.png) · [刪頁](visual/alpha24/MicroMinusN24.png) · [修改](visual/alpha24/MicroAmountN24.png) · [放大](visual/alpha24/MicroZoomN24.png) · [掃描影像](visual/alpha24/MicroScanN24.png) |
| 拖曳與返回 | [預覽第 5 項](visual/alpha24/ScrubGoN24.png) · [放手跳到刪頁](visual/alpha24/ScrubDropN24.png) · [跳到末項](visual/alpha24/MapEndN24.png) · [回到首項](visual/alpha24/ScrubEndN24.png) · [窄視窗預覽](visual/alpha24/TinyScrubN24.png) · [取消](visual/alpha24/ScrubCancelN24.png) |
| 同頁三處修改 | [全頁](visual/alpha24/MultiN24.png) · [第一處](visual/alpha24/JumpAN24.png) · [第二處](visual/alpha24/JumpBN24.png) · [第三處](visual/alpha24/JumpCN24.png) |
| 深色模式點選 | [上方](visual/alpha24/TapTopN24.png) · [下方](visual/alpha24/TapLowN24.png) · [中間](visual/alpha24/TapMiddleN24.png) · [回到全頁](visual/alpha24/MapTapN24.png) |
| 同一行兩處修改 | [並列](visual/alpha24/AlignedN24.png) · [左方數值](visual/alpha24/AlignedOneN24.png) · [右方數值](visual/alpha24/AlignedTwoN24.png) |
| 本頁與全文切換 | [窄視窗](visual/alpha24/BenchMiniN24.png) · [放大第一處](visual/alpha24/TapSmallN24.png) · [跳到另一頁](visual/alpha24/TinyVisualN24.png) · [放大末項](visual/alpha24/MapPictureN24.png) |
| 覆核重複頁 | [下個待覆核項目](visual/alpha24/NextDupe24.png) · [核對完成](visual/alpha24/DupeDone24.png) · [儲存狀態](visual/alpha24/DupeSaved24.png) · [已儲存報告](visual/alpha24/AfterReviewSaved24.png) · [報告內的覆核狀態](visual/alpha24/AfterReview24.png) |
| 調整錯配 | [改配第 8 頁](visual/alpha24/MapEight24.png) · [調整後](visual/alpha24/PairedEight24.png) · [另一配對](visual/alpha24/OtherDupe24.png) · [重新覆核](visual/alpha24/Reshuffle24.png) |
| 解除及重配 | [輸入 0](visual/alpha24/BeforeBreak24.png) · [分開](visual/alpha24/Apart24.png) · [輸入第 5 頁](visual/alpha24/Restoring24.png) · [重新配對](visual/alpha24/BreakUp24.png) |
| 同步檢視 | [放大](visual/alpha24/ZoomIn24.png) · [拖曳](visual/alpha24/Panned24.png) · [平移](visual/alpha24/PanRight24.png) |
| 切換項目 | [全部九項](visual/alpha24/AllNine24.png) · [相同頁面](visual/alpha24/SamePage24.png) · [差異與覆核](visual/alpha24/ReviewOnly24.png) · [循環跳轉](visual/alpha24/Wrap24.png) · [更換文件](visual/alpha24/More24.png) |
| 畫面未變 | [隱藏文字改動](visual/alpha24/Layered24.png) · [方向改動](visual/alpha24/NoInk24.png) |
| 相同文件 | [無差異](visual/alpha24/NoDiff24.png) · [另存摘要](visual/alpha24/SummarySent24.png) · [開啟摘要](visual/alpha24/SameShown24.png) · [摘要目錄](visual/alpha24/OnlyBook24.png) |
| 保留已開啟分頁 | [選取](visual/alpha24/SelectHere24.png) · [未儲存的標示](visual/alpha24/MarkHere24.png) · [檔案選單](visual/alpha24/TryDirty24.png) · [編輯中](visual/alpha24/MarkedBefore24.png) · [只讀已儲存版本](visual/alpha24/ReadyDirty24.png) · [檢視結果](visual/alpha24/CompareDirty24.png) · [保留編輯](visual/alpha24/StillDirty24.png) · [復原](visual/alpha24/DirtyUndo24.png) |
| 中途取消與寫入失敗 | [處理中](visual/alpha24/BusyJob24.png) · [已取消](visual/alpha24/Stopped24.png) · [拒絕覆寫](visual/alpha24/Blocked24.png) |
| 不支援的文件 | [簽章標記](visual/alpha24/SignedEnd24.png) · [受保護](visual/alpha24/LockedEnd24.png) · [頁數超限](visual/alpha24/ManyEnd24.png) · [檔案不存在](visual/alpha24/Lost24.png) · [交換來源](visual/alpha24/Switch24.png) · [提示原檔問題](visual/alpha24/LeftSigned24.png) |
| 報告與目錄 | [一般視窗另存](visual/alpha24/UIOut24.png) · [窄視窗另存](visual/alpha24/ProofReport24.png) · [報告首頁](visual/alpha24/ShowReport24.png) · [書籤及頁碼](visual/alpha24/BookLinks24.png) · [鍵盤前往明細](visual/alpha24/MarkGuide24.png) · [窄視窗目錄](visual/alpha24/SmallLinks24.png) · [切換明細](visual/alpha24/MinGuide24.png) |
| 核對書籤目的地 | [覆核紀錄](visual/alpha24/ReviewedLink24.png) · [查看已覆核頁](visual/alpha24/MarkedOne24.png) · [跳到掃描差異](visual/alpha24/ScanJump24.png) · [返回摘要](visual/alpha24/ReturnedTop24.png) |
| 解壓版深色視窗 | [數字](visual/alpha24/Win24B-text.png) · [掃描](visual/alpha24/Win24B-scan.png) · [定位修改](visual/alpha24/Win24B-first-change.png) · [核對重複頁](visual/alpha24/Win24B-checked.png) · [重新配對](visual/alpha24/Win24B-adjust.png) |
| 解壓版淺色視窗 | [交換兩檔](visual/alpha24/Tiny24B-swapped.png) · [首項](visual/alpha24/Tiny24B-home.png) · [向後](visual/alpha24/Tiny24B-next-page.png) · [放大](visual/alpha24/Tiny24B-first-change.png) · [向前](visual/alpha24/Tiny24B-previous-page.png) · [末項](visual/alpha24/Tiny24B-end.png) |
| 解壓版報告 | [另存](visual/alpha24/Tiny24B-exported.png) · [摘要](visual/alpha24/Tiny24B-summary.png) · [目錄](visual/alpha24/Tiny24B-outline.png) · [跳到第 7 頁](visual/alpha24/Tiny24B-scan-link.png) · [返回第 1 頁](visual/alpha24/Tiny24B-summary-link.png) |

### 解壓版的鍵盤操作

在「全文差異」取得鍵盤焦點後，依序按下表的五個按鍵。兩次測試從最後一項回到第一項，再進入發票頁、放大修改的數字、回到第一項，最後跳到第七項。Windows UI Automation 在每次換頁或放大後都確認焦點仍在「全文差異」。兩份報告各有八頁，書籤均指向相應頁面。另從兩組實際視窗截圖核對本頁和全文標記的顏色及位置。

| 視窗 | 鍵盤操作與畫面 |
| --- | --- |
| 窄視窗 | [Home](visual/stable/ResDiff34-home.png) · [Page Down](visual/stable/ResDiff34-next-page.png) · [↓ 放大修改](visual/stable/ResDiff34-first-change.png) · [Page Up](visual/stable/ResDiff34-previous-page.png) · [End](visual/stable/ResDiff34-end.png) |
| 深色 | [Home](visual/stable/FullDiff34-home.png) · [Page Down](visual/stable/FullDiff34-next-page.png) · [↓ 放大修改](visual/stable/FullDiff34-first-change.png) · [Page Up](visual/stable/FullDiff34-previous-page.png) · [End](visual/stable/FullDiff34-end.png) |

## 判讀結果

兩份測試文件各有八頁。第八頁移到最前，發票金額從 240 改為 245，新稿加了一頁，舊稿刪了一頁，第六頁的掃描圖另加了色塊。另有兩組內容重複，需要人手覆核。預設會看到七個項目，連同相同頁面共有九個。匯出的報告包含摘要和七頁明細。

另一份合成文件的數值有三處改動。依 Poppler 渲染的畫面，三處位於頁高約 24.7%、51.5% 和 78.2%。一般及窄視窗中的「本頁」標記中心與這些位置相差不足 0.2 個百分點。另用同一行兩個數值的例子，確認上下鍵可以分別跳到兩處。

另一次測試刻意保留相同畫面，只更改第一頁的隱藏 OCR 數字和第二頁空白方頁的方向。Poppler 渲染兩個版本的畫面逐像素相同。RDF 仍能根據文字及旋轉角度找出這兩項變更。

- 掃描頁依影像比較。已有文字層的頁面也會比較文字。比較時會合併多餘空白，不會另行執行 OCR。
- 圖像差異以預覽解析度檢查，每邊最多合併為 24 個提示區域。極細的改動、頁外內容、部分隱藏資訊及互動行為可能沒有顯示。請回到原件核實重要細節。
- 每份檔案最多 64 MiB、200 頁、每頁 10 萬字、全檔 200 萬字。已簽署及受保護文件不可用。報告最大 96 MiB。若找不到可嵌入的合適字型，會改用英文標籤，部分檔名和摘錄字符可能被替代，頁面影像仍顯示原文。

## 重現檢查

準備 PDFium、pypdf、Pillow 和 Poppler 的 pdftoppm。將 `RDF_PDFIUM_DIR` 指向本機 PDFium 資料夾。以下 PowerShell 指令使用新的測試資料夾。驗證程式會核對八頁內容、八個書籤目的地、十二張來源影像、六個標記及單頁摘要。

```powershell
$qa = Join-Path $PWD ("target/qa-" + [guid]::NewGuid())
$env:RDF_VERIFY_COMPARE_DIR = Join-Path $qa "Compare"
try {
    cargo test --locked pdf::tests::edited_pdf_reopens_and_history_restores_content
    python -B scripts/verify_compare.py $env:RDF_VERIFY_COMPARE_DIR
} finally {
    Remove-Item Env:RDF_VERIFY_COMPARE_DIR
}
```

要檢查實際另存的報告，可對同一測試資料夾執行 `scripts/verify_packaged_find.ps1 -Case Compare`。每次使用新的 `-RunName`。將儲存的 PDF 路徑作為第二個參數傳給 `scripts/verify_compare.py`，再加上 `--prefix` 和該次的名稱。 加上 `--guides` 會同時檢查六個比較畫面的兩組紅綠標記，涵蓋移動、文字改動、增加或刪除整頁、掃描圖像改動和重複頁。
