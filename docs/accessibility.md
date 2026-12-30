# 在 Windows 上閱讀、選字與朗讀

調整文件顏色、單欄放大正文、用鍵盤逐段跨頁，或使用 Windows 本機語音朗讀。以下均為合成 PDF，圖片可點開檢視。

![開啟深色紙張，保留兩張內嵌圖片的原色](visual/alpha20/inlet-night.png)

## 只改變閱讀畫面

在「外觀」選單的「文件顏色」切換原色、深色紙張或高對比。原頁的圖像區域保留原色。整頁掃描圖即使看似白紙，也會保留整張原圖。超出處理上限或無法可靠判斷圖片範圍的複雜頁面會沿用原色。縮圖一直顯示原色。

| 操作 | Windows 截圖 |
| --- | --- |
| 切換紙張，再還原 | [選單](visual/alpha20/colors.png) · [原色](visual/alpha20/original.png) · [深色](visual/alpha20/night.png) · [高對比](visual/alpha20/high.png) · [還原](visual/alpha20/return-original.png) |
| 同頁有裁切和巢狀圖片 | [原頁](visual/alpha20/inlet.png) · [深色](visual/alpha20/inlet-night.png) · [旋轉後高對比](visual/alpha20/inlet-contrast.png) |
| 0° 圖片和露出的紙張 | [原色](visual/alpha20/photo0orig.png) · [深色](visual/alpha20/photo0night.png) · [高對比](visual/alpha20/photo0high.png) |
| 90° 圖片和露出的紙張 | [原色](visual/alpha20/photo90orig.png) · [深色](visual/alpha20/photo90night.png) · [高對比](visual/alpha20/photo90high.png) |
| 180° 圖片和露出的紙張 | [原色](visual/alpha20/photo180orig.png) · [深色](visual/alpha20/photo180night.png) · [高對比](visual/alpha20/photo180high.png) |
| 270° 圖片和露出的紙張 | [原色](visual/alpha20/photo270orig.png) · [深色](visual/alpha20/photo270night.png) · [高對比](visual/alpha20/photo270high.png) |
| 掃描整頁 | [原色](visual/alpha20/scan.png) · [高對比](visual/alpha20/scan-high.png) |
| 檢查輸出 | [在深色紙張另存](visual/alpha20/save.png) · [列印預覽](visual/alpha20/preview.png) |

四個角度的 Windows 畫面在原色、深色和高對比之間，測試圖區和縮圖區相差 0 像素。原本有兩行邊緣像素在非整數縮放時變色，改為從頁面座標直接換算，並用 333、877 和 1,492 像素寬的裁切及巢狀圖片回歸測試。PDFium 的快照測試比較記憶體中的像素，沒有寫入剪貼簿。

在深色紙張下另存三頁文件，用 pypdf 比對每頁文字及解碼後的繪圖指令。Poppler 在 120 dpi 重新渲染三頁。三項檢查都與原檔相同。

## 選字及導覽

按 F7 開啟段落閱讀。按 ↓ 或 → 讀下一段，按 ↑ 或 ← 讀上一段。第一頁最後一段讀完，再按一次 ↓ 就會讀第二頁的首段。此時按 ↑ 可回到第一頁尾。Page Down 或 Page Up 直接讀下一頁或上一頁的第一段。頁碼、縮圖和藍框會跟著目前段落更新。開啟 Windows 朗讀程式時，焦點會提供整段文字。若遇到沒有文字層的頁面，可繼續翻頁或先做 OCR。

按 Shift+F7 切換逐字模式。按住 Shift 配合方向鍵精確選字，Ctrl+← 或 Ctrl+→ 按詞移動，Home 和 End 跳到行首或行尾，Ctrl+C 複製，Esc 離開。選取限於目前頁面。不同 PDF 的分段取決於文字順序、行距及標點，多欄文件可能未依閱讀順序排列。外部網址須先確認，測試只開啟確認視窗。

以下以 v0.1.0 解壓版及 Windows UI Automation 檢查 720 × 560 和 1280 × 850 兩個視窗。從第一頁開始，連按 ↓ 讀完九段，再讀第二頁的頁首及標題。往回讀、用左右鍵跨頁和按 Page Down、Page Up，兩個視窗各 17 次均回報預期的段落文字與焦點。也測試了從縮圖返回第一頁再按 F7，當前縮圖完整可見。

| 驗證 | Windows 截圖 |
| --- | --- |
| 窄窗選取與連結 | [頁首](visual/alpha25-reading/Walk27L-first-block.png) · [標題](visual/alpha25-reading/Walk27L-heading.png) · [內文](visual/alpha25-reading/Walk27L-paragraph.png) · [上一段](visual/alpha25-reading/Walk27L-previous-block.png) · [精確選字](visual/alpha25-reading/Walk27L-range.png) · [連結](visual/alpha25-reading/Walk27L-focus-link.png) · [跳到第三頁](visual/alpha25-reading/Walk27L-destination.png) · [縮圖焦點](visual/alpha25-reading/Walk27L-thumb.png) · [鍵盤選頁](visual/alpha25-reading/Walk27L-sheet.png) |
| 窄窗連續閱讀 | [開始逐段](visual/alpha25-reading/Walk27L-down-heading.png) · [第一頁尾](visual/stable/Walk33L-last-p1.png) · [第二頁首](visual/stable/Walk33L-first-p2.png) · [下一段](visual/stable/Walk33L-second-p2.png) · [向上跨頁](visual/stable/Walk33L-back-p1.png) · [向右跨頁](visual/alpha25-reading/Walk27L-right-p2.png) · [向左返回](visual/alpha25-reading/Walk27L-left-p1.png) · [下頁第一段](visual/alpha25-reading/Walk27L-page-down.png) · [上頁第一段](visual/alpha25-reading/Walk27L-page-up.png) |
| 深色選取與連結 | [頁首](visual/alpha25-reading/Walk27D-first-block.png) · [標題](visual/alpha25-reading/Walk27D-heading.png) · [內文](visual/alpha25-reading/Walk27D-paragraph.png) · [上一段](visual/alpha25-reading/Walk27D-previous-block.png) · [精確選字](visual/alpha25-reading/Walk27D-range.png) · [連結](visual/alpha25-reading/Walk27D-focus-link.png) · [跳到第三頁](visual/alpha25-reading/Walk27D-destination.png) · [縮圖焦點](visual/alpha25-reading/Walk27D-thumb.png) · [鍵盤選頁](visual/alpha25-reading/Walk27D-sheet.png) |
| 深色連續閱讀 | [開始逐段](visual/alpha25-reading/Walk27D-down-heading.png) · [第一頁尾](visual/stable/Walk33D-last-p1.png) · [第二頁首](visual/stable/Walk33D-first-p2.png) · [下一段](visual/stable/Walk33D-second-p2.png) · [向上跨頁](visual/stable/Walk33D-back-p1.png) · [向右跨頁](visual/alpha25-reading/Walk27D-right-p2.png) · [向左返回](visual/alpha25-reading/Walk27D-left-p1.png) · [下頁第一段](visual/alpha25-reading/Walk27D-page-down.png) · [上頁第一段](visual/alpha25-reading/Walk27D-page-up.png) |

以下保留較早版本的單頁選取、書籤和分頁操作。

| 操作 | Windows 截圖 |
| --- | --- |
| 從檢視選單開始 | [一般](visual/alpha20/view.png) · [小視窗](visual/alpha20/view-compact.png) |
| F7 → Shift+End → Ctrl+C → Esc | [游標](visual/alpha20/caret.png) · [首行](visual/alpha20/select.png) · [離開](visual/alpha20/exit.png) |
| Tab → Enter → Alt+← | [連結焦點](visual/alpha20/focus-link.png) · [第3頁](visual/alpha20/open-link.png) · [返回](visual/alpha20/back-link.png) · [外部連結](visual/alpha20/confirm.png) |
| F4 縮圖清單，用方向鍵或 Home、End 選擇，Enter 跳轉 | [選取](visual/alpha20/thumb.png) · [第2頁](visual/alpha20/go-thumb.png) |
| F5 目錄清單 | [選擇書籤](visual/alpha20/bookmark.png) · [跳轉](visual/alpha20/bookmark-go.png) · [收起](visual/alpha20/return.png) · [沒有目錄](visual/alpha20/outline-empty.png) |
| Ctrl+G 輸入頁碼 | [Enter前往](visual/alpha20/go.png) · [Esc取消](visual/alpha20/escape.png) |
| Ctrl+End 和 Ctrl+Home | [尾頁](visual/alpha20/end.png) · [首頁](visual/alpha20/home.png) |
| Ctrl+F 搜尋後按 ↓ 進入結果，Enter 跳轉 | [選取](visual/alpha20/result.png) · [前往](visual/alpha20/result-go.png) · [回搜尋欄](visual/alpha20/query.png) |
| Ctrl+Shift+Tab 和 Ctrl+Tab | [開啟多份文件](visual/alpha20/tabs.png) · [上一個分頁](visual/alpha20/previous-tab.png) · [下一個分頁](visual/alpha20/next-tab.png) |
| 不允許選取時 | [沒有文字](visual/alpha20/no-text.png) · [禁止擷取](visual/alpha20/no-copy.png) |

## 單欄閱讀

按 Ctrl+Shift+R 切換到文字層。Ctrl 加上加號或減號可調整字級，Ctrl+0 重設。按 Page Up、Page Down 翻頁。Esc 返回原頁。單欄依照 PDF 的文字順序顯示，表格、插圖及有多欄排版的文件請搭配原頁查閱。

| 操作 | Windows 截圖 |
| --- | --- |
| 調整閱讀空間 | [小視窗](visual/alpha20/column-minimum.png) · [深色](visual/alpha20/dark-column.png) · [下一頁](visual/alpha20/next-page.png) |
| 調整字級與重設 | [放大](visual/alpha20/enlarge.png) · [最小](visual/alpha20/minimum.png) · [捲動](visual/alpha20/scroll.png) · [重設](visual/alpha20/reset.png) · [頁寬](visual/alpha20/width.png) |
| 搜尋與無法取用文字的情況 | [搜尋](visual/alpha20/find.png) · [無文字](visual/alpha20/column-empty.png) · [權限限制](visual/alpha20/restricted.png) |
| 切換全螢幕和原本的對頁模式 | [全螢幕](visual/alpha20/fullscreen.png) · [翻頁](visual/alpha20/fullscreen-turn.png) · [還原](visual/alpha20/restore-spread.png) |

## 朗讀

Ctrl+F8 開關控制列。F8 開始、暫停或繼續，Shift+F8 停止。開啟控制列後，用 Tab 移到語音或語速，再用 ↑、↓ 切換。支援本機已安裝的 Windows 語音。沒有文字層的頁面須先做 OCR。

| 操作 | Windows 截圖 |
| --- | --- |
| 選擇朗讀範圍 | [控制列](visual/alpha20/voice-bar.png) · [所選文字](visual/alpha20/speak-selection.png) · [從本頁開始](visual/alpha20/continuous.png) · [沒有文字](visual/alpha20/empty.png) |
| 檢視清單和調整語速 | [語音](visual/alpha20/voices.png) · [香港語音](visual/alpha20/chinese-hk.png) · [語速](visual/alpha20/rates.png) · [加速](visual/alpha20/fast.png) |
| 鍵盤連續操作 | [Ctrl+F8](visual/alpha20/controls.png) · [選語音](visual/alpha20/voice-key.png) · [調至125%](visual/alpha20/rate-key.png) · [播放](visual/alpha20/play-key.png) · [停止及關閉](visual/alpha20/close-key.png) |
| 小視窗及播放控制 | [小視窗](visual/alpha20/voice-pause.png) · [語速清單](visual/alpha20/compact-rates.png) · [暫停](visual/alpha20/pause.png) · [繼續](visual/alpha20/resume.png) · [停止](visual/alpha20/stop.png) |
| 切換工作 | [全螢幕](visual/alpha20/full-voice.png) · [整理頁面](visual/alpha20/organizer.png) · [列印預覽](visual/alpha20/print.png) |

## 用解壓後的應用程式複查

上方操作以 Windows 測試版在應用程式內重播指標和按鍵，讀取複製文字時將輸出導向測試檔。下表使用解壓後的 Windows x64 應用程式，透過 Windows UI Automation 讀取控制項、操作選單及擷取視窗。設定和合成 PDF 放在獨立目錄。

| 檢查 | Windows 截圖 |
| --- | --- |
| 讀取 PDF 文字和選取範圍 | [文件焦點](visual/alpha20/win-access-caret.png) · [選取標題](visual/alpha20/win-access-range.png) · [連結](visual/alpha20/win-access-focus-link.png) |
| 進入第 3 頁，返回後使用縮圖 | [目的地](visual/alpha20/win-access-destination.png) · [縮圖](visual/alpha20/win-access-thumb.png) · [第2頁](visual/alpha20/win-access-sheet.png) |
| 深色介面中改紙張及字級 | [深色](visual/alpha20/win-display-night.png) · [高對比](visual/alpha20/win-display-contrast.png) · [字級24](visual/alpha20/win-display-column.png) · [翻頁](visual/alpha20/win-display-page2.png) · [回原頁](visual/alpha20/win-display-back.png) |
| 重啟後改用淺色介面和小視窗 | [保留高對比](visual/alpha20/win-reopen-first.png) · [還原紙張](visual/alpha20/win-reopen-original.png) · [保留字級](visual/alpha20/win-reopen-column.png) · [重設後翻頁](visual/alpha20/win-reopen-page2.png) · [原版面](visual/alpha20/win-reopen-back.png) |
| 離線語音及控制項焦點 | [控制列](visual/alpha20/win-talk-controls.png) · [產生音訊](visual/alpha20/win-talk-wave.png) · [暫停](visual/alpha20/win-talk-paused.png) · [調速](visual/alpha20/win-talk-speed.png) · [停止](visual/alpha20/win-talk-stopped.png) · [關閉](visual/alpha20/win-talk-closed.png) |

第一頁透過 TextPattern 讀到 245 個字元。移動文字範圍後，Windows 回報標題的畫面位置。選取「A walk by the water」再讀回選區，兩者相同。內部連結以 Hyperlink 顯示。單欄正文也能讀到相同標題。

語音自動測試使用記憶體中的 WAV 檢查訊號、語速焦點、暫停和停止。使用者在 Windows 上確認 F8 經揚聲器連貫朗讀句子，並確認 Windows 朗讀程式配合 F7 能讀出整段。其後的跨頁修正另以原生視窗和 UI Automation 確認段落、焦點及頁碼。

[受限制閱覽](restricted.md)只顯示頁面圖像，不能使用上述文字操作。

## 書籤

在左側「目錄」選取書籤，按旁邊的選單可改名、調整順序、移入或移出上一層、連結至目前頁面或刪除分支。[查看階層和操作選單](visual/stable/outline-region.png)。
