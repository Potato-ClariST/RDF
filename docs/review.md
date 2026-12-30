# 搜尋、批註與複製的 Windows 驗證

這組截圖來自 alpha.17 開發過程中的 Windows 視窗，使用合成 PDF 和獨立設定。操作重播會送入滑鼠與鍵盤事件，測試用檔案選擇器只會指向指定的測試目錄。截圖縮至原本一半。剪貼簿對照圖以原尺寸排列。

## 搜尋與取代

按 Ctrl+F 輸入 `Cat`。兩頁樣本混有大小寫、複數、較長單字和獨立單字。勾選條件後頁面標記與側欄同步更新。

| 比對條件 | 全文件 | 第一頁 |
| --- | ---: | ---: |
| [未勾選](visual/alpha17/search-all.png) | 9 | 6 |
| [區分大小寫](visual/alpha17/case.png) | 5 | 3 |
| [完整字詞](visual/alpha17/word.png) | 6 | 4 |
| [同時勾選](visual/alpha17/both.png) | 3 | 2 |

Ctrl+H、Tab 和 Shift+Tab 可在搜尋及取代欄之間移動。[最小視窗](visual/alpha17/minimum.png)仍可預覽。分別測試[這筆](visual/alpha17/preview-one.png)、[本頁](visual/alpha17/preview-page.png)和[全部](visual/alpha17/preview-all.png)，三份輸出由 pypdf 讀回核對。整批[套用](visual/alpha17/replaced.png)只需一次[復原](visual/alpha17/undo.png)或[重做](visual/alpha17/redo.png)。

### 搜尋多份 PDF

![跨檔搜尋結果包含檔名、頁碼及前後文](visual/alpha17/results.png)

- [選擇四份文件](visual/alpha17/choose.png)後，在[窄視窗](visual/alpha17/compact.png)仍可讀到多列，並能[捲動到最後一列](visual/alpha17/end.png)。原先清單只容得下一列，調整後正常視窗看得見五列。
- [區分大小寫](visual/alpha17/multiple-case.png)將 19 筆縮至 14 筆。[點選結果](visual/alpha17/visit.png)開啟對應 PDF、前往第三頁並標示相符文字。[清除](visual/alpha17/clear.png)會移除舊結果。
- [遺失與受保護的檔案](visual/alpha17/skips.png)各自顯示說明，其他兩份仍可查閱。另用 3,800 頁樣本分兩次驗證[進度](visual/alpha17/working.png)及[中途停止](visual/alpha17/stop.png)。停止那次保留了 86 筆結果。進度截圖屬另一輪搜尋。
- [原本的書籤](visual/alpha17/bookmarks.png)包含中英文。從 Ctrl+F 將 `Monday` 帶到[書籤](visual/alpha17/find-bookmark.png)，勾選[兩個條件](visual/alpha17/filters.png)後只剩兩項。[選擇目的地](visual/alpha17/jump.png)可前往第三頁。

## 批註與回覆

![批註與文件並排顯示](visual/alpha17/comments.png)

- 開啟[小視窗](visual/alpha17/comments-small.png)，點按[頁碼定位](visual/alpha17/comment-jump.png)。分別依[類型](visual/alpha17/kind.png)、[顏色](visual/alpha17/color.png)和[回覆作者](visual/alpha17/author.png)篩選。[搜尋列](visual/alpha17/find-comment.png)可將關鍵字轉到批註。[符合回覆文字](visual/alpha17/keyword.png)時保留對話內容，[無結果](visual/alpha17/no-match.png)時顯示空狀態。
- [回覆](visual/alpha17/reply.png)時輸入署名「小青」及「請補上紙張尺寸」，Ctrl+Enter [送出](visual/alpha17/reply-written.png)。驗證[復原](visual/alpha17/undo-reply.png)、[重做](visual/alpha17/redo-reply.png)、另存後[重新開啟](visual/alpha17/reopened.png)及[移除回覆](visual/alpha17/remove.png)。pypdf 檢查作者、回覆文字和原註解的參照，另用 Poppler 比對輸出畫面。
- 依 `approved` [匯出選定對話](visual/stable/NewReview30.png)，[重開可列印摘要](visual/alpha17/summary.png)檢查文字與排版。[同名檔案](visual/alpha17/conflict.png)不會被取代。[限制文件](visual/alpha17/restricted.png)不能匯出。

## 圖片與快照

[選取圖片](visual/alpha17/picture.png)後按 Ctrl+C 或開啟[右鍵選單](visual/alpha17/menu.png)。Ctrl+Shift+C 可[反向框選](visual/alpha17/drag.png)，按 Esc [取消](visual/alpha17/cancel.png)。禁止複製時，[圖片](visual/alpha17/no-picture.png)和[快照](visual/alpha17/no-snapshot.png)均未送出任何影像。

| 動作 | 0° | 90° | 180° | 270° |
| --- | --- | --- | --- | --- |
| 圖片 | [240 × 144](visual/alpha17/picture-0.png) | [144 × 240](visual/alpha17/picture-90.png) | [240 × 144](visual/alpha17/picture-180.png) | [144 × 240](visual/alpha17/picture-270.png) |
| 快照 | [250 × 200](visual/alpha17/snapshot-0.png) | [200 × 250](visual/alpha17/snapshot-90.png) | [250 × 200](visual/alpha17/snapshot-180.png) | [200 × 250](visual/alpha17/snapshot-270.png) |

重播時先擷取 RDF 送出的八張 RGBA 圖。圖片只包含裁切範圍內的藍、紅色塊。快照保留黑色標記，色塊邊界會有插值。核對測試圖後，再以同版本 egui-winit 寫入 Windows 系統剪貼簿，檢查 DIB 格式並由 arboard 讀回。八張圖的尺寸及每個像素均與 UI 送出的資料一致。另以 Windows Forms DataObject 在記憶體來回傳遞也得到相同像素。自動測試預設不會使用系統剪貼簿。

![Windows 系統剪貼簿貼回的圖片和快照](visual/alpha17/clipboard.png)

## 解壓版實測

從本機 ZIP 啟動 RDF.exe，使用 Windows UI Automation 開啟[批註清單](visual/alpha17/zip-list.png)、[回覆對話框](visual/alpha17/zip-reply.png)和[取消回覆](visual/alpha17/zip-cancel.png)。重新檢查[搜尋條件](visual/alpha17/zip-terms.png)、[跨檔搜尋視窗](visual/alpha17/zip-files.png)及[批次取代預覽](visual/alpha17/zip-preview.png)。

背景視窗有時在同一個畫面收到游標移動及離開事件。這次用開發版重播[懸停提示](visual/alpha17/link-hint.png)、[跨頁拖選](visual/alpha17/across-drag.png)和[儲存標記](visual/alpha17/across-saved.png)，再用[解壓版重開](visual/alpha17/zip-across.png)。另在解壓版點擊連結，驗證頁內跳轉、外部連結確認及取消。這次未用實體滑鼠確認懸停或拖選。

## 重複驗證

設定 `RDF_PDFIUM_DIR` 指向與測試架構相符的 PDFium。Windows 需安裝微軟正黑體，並備妥 Python、Pillow、pypdf 和 Poppler。使用全新的測試目錄。以 `RDF_VERIFY_COMMENTS` 指定批註樣本輸出位置，執行 `cargo test --locked`，再執行 `python scripts/verify_review.py <測試目錄>`。詳見[獨立驗證腳本](../scripts/verify_review.py)。`--ui` 及 `--images` 需要另外備妥操作重播產生的檔案。測試不會向第三方服務上傳 PDF。
