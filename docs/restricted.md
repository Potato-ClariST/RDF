# Windows 受限制閱覽

只想查看一份 PDF 的內容時，可先開啟 RDF，選「檔案 → 受限制閱覽…」。在這個畫面選取或拖入一份本機 PDF，再按「同意並受限制閱覽」。直接從檔案總管開啟 PDF 或把檔案拖到一般閱讀畫面，仍會使用一般閱讀模式。

![同意前顯示所選檔名及受限制閱覽的範圍](visual/stable/Guard34-ready.png)

## 操作

- 文件上限為 128 MiB。請選本機檔案的實際位置。網路磁碟、重新導向路徑和未下載的檔案不適用。
- 以「上一頁」、「下一頁」、Page Up、Page Down 或頁碼欄翻頁。可從整頁切換到 25% 至 400%，放大後捲動頁面。
- 此模式只顯示圖像。文件不加入最近清單，也不能開啟連結、擷取文字、編輯、列印或匯出。選「結束閱覽」回到原來的分頁。
- 請完整解壓縮，讓 `rdf-guard.exe` 和 `pdfium.dll` 與 `RDF.exe` 放在同一目錄。若隔離程序無法啟動，RDF 會停止開啟該文件。不要為了開啟檔案而停用系統保護。

## 隔離範圍

同意後，RDF 會為這次閱覽建立暫時的 [Windows AppContainer](https://learn.microsoft.com/en-us/windows/win32/secauthz/implementing-an-appcontainer) 設定檔。程序只取得新建目錄下閱覽程式和 PDFium 副本的讀取與執行權限。父程序讀取所選文件，經管道傳送文件資料，接收頁數和頁面圖像。閱覽程序沒有取得來源路徑或網路能力。這項限制只適用於受限制閱覽內的 PDF 處理程序。它無法判定文件是否安全，也不保護使用者在其他程式或一般閱讀模式裡開啟同一份 PDF。

## Windows 驗證

| 操作 | 實際視窗 |
| --- | --- |
| 由原文件進入及取消 | [原有分頁](visual/stable/GuardNo34-first.png) · [檔案選單](visual/stable/GuardNo34-menu.png) · [使用說明](visual/stable/GuardNo34-consent.png) · [已選檔](visual/stable/GuardNo34-ready.png) · [取消後返回](visual/stable/GuardNo34-restored.png) |
| 確認與翻頁 | [開始前](visual/stable/Guard34-consent.png) · [等待確認](visual/stable/Guard34-ready.png) · [第一頁](visual/stable/Guard34-page1.png) · [第二頁](visual/stable/Guard34-page2.png) |
| 縮放與結束 | [全部比例](visual/stable/Guard34-presets.png) · [放大到 150%](visual/stable/Guard34-zoom.png) · [下一頁](visual/stable/Guard34-page3.png) · [上一頁](visual/stable/Guard34-back.png) · [結束閱覽](visual/stable/Guard34-restored.png) |

v0.1.0 解壓版使用合成 PDF 及一次性測試目錄。確認前沒有建立閱覽程序的副本。確認後核對兩個副本的內容摘要。透過 Windows UI Automation 選擇 150%，確認選單關閉，再用 Page Down 和 Page Up 從第二頁到第三頁並返回。結束後檢查暫存目錄、[設定檔](https://learn.microsoft.com/en-us/windows/win32/api/userenv/nf-userenv-deleteappcontainerprofile)、SID 對應及儲存項目均已移除，原有程式、程式庫和 PDF 的雜湊及權限不變。獨立的圖像檢查另核對兩頁的四次算繪。

這些結果涵蓋正常退出及測試中的取消操作。若系統突然斷電或強制終止，可能殘留暫存項目。
