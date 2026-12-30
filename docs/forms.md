# 進階表單

將一般 PDF 上的橫線、方框和標籤變成可填欄位。預覽的編號同時代表填寫次序。

![勾選建議後檢查欄位位置及填寫次序](visual/alpha25/AllHarbour25.png)

## 設計及填寫

1. 開啟可編輯、可複製、未受保護及未簽署的文件。選「工具 → 進階表單…」，或從表單設計進入「辨識與設定欄位…」。
2. 對照左邊的位置和右邊的清單。建議預設不勾選。小視窗可按「位置預覽」。純圖片頁面請改用「編輯 → 表單」手動放置。
3. 勾選需要的項目，輸入互不重複的名稱。設定必填，以「上移」和「下移」調整 Tab 次序，按「套用欄位」。
4. 按 F6 開始填寫，Tab 前進，Shift+Tab 返回。查看[鍵盤焦點與選單](visual/stable/focus-region.png)。按「檢查本頁」可查找漏填的必填欄。空白範本也可儲存。

## 計算例子

將 Price 和 Fee 的數值範圍設為 0 至 1000。範圍包括兩端。選擇 Total，把規則改為加總，勾選 Price 和 Fee。同樣為 Average 設定平均。視窗較小時，欄位與計算來源各有自己的捲軸。把滑鼠移到來源清單上捲動，可保留目前選取的欄位。

| Price | Fee | Total | Average |
| ---: | ---: | ---: | ---: |
| 41.25 | 留空 | 留空 | 留空 |
| 41.25 | 0.75 | 42 | 21 |
| 47.25 | 0.75 | 48 | 24 |

輸入超出界限或格式錯誤時，焦點留在輸入欄。修正後套用。欄位內的 Ctrl+Z 只復原該欄的輸入。套用並退出後按 Ctrl+Z 可一併復原該次修改和計算結果。

## 從其他閱讀器返回

欄位、必填與唯讀設定、儲存值和外觀使用 PDF AcroForm。範圍和計算採用 RDFRule，重新計算需要 RDF。其他閱讀器可能改變 Tab 次序、移除規則或將表單轉成圖像。RDF 只會核對仍有規則的欄位，不會根據同名欄位重建失效的參照。

若其他程式改過 Price，開啟後按「核對並重算…」比較新舊值，再按「重新計算」。若多個來源錯誤，要先全部修正。**提示仍在時，顯示的舊結果不能當成目前總數。**

![確認重新計算總數與平均值](visual/alpha25/Recount25.png)

支援同頁加總、平均、最小值和最大值。每個結果使用一個由 RDF 管理的單行文字欄，最多 32 個沒有計算規則的可用來源。來源必須全部填妥。十進位數值最多 12 位整數、6 位小數，平均四捨五入至最多 6 位小數。不支援串接計算、任意公式、XFA 或 PDF JavaScript。

每頁最多管理 128 個欄位，當中可有最多 64 個建議。複雜欄位可能略過。自動核對受 128 MiB 編輯限制及 128 個規則頁面上限約束，其他頁面請逐頁檢查。

## 小視窗的計算來源

在 620 × 470 的視窗選取 Total。來源清單捲到頂或底時會預留完整行高。移到最後一個來源按空白鍵，選取狀態會改變。返回第一項後可用 Tab 到下一個來源，選中的結果欄位仍為 Total。這份合成表單有 15 個可選來源，顯示的數字代表填寫順序，另有一個核取方塊不參與計算。

| Windows v0.1.0 解壓版 | 首尾與鍵盤焦點 | 返回清單頂部 |
| --- | --- | --- |
| 淺色 | [開啟](visual/stable/Row37light-top.png) · [最後一項](visual/stable/Row37light-bottom.png) · [空白鍵勾選](visual/stable/Row37light-marked.png) | [Tab 移動](visual/stable/Row37light-returned.png) · [取消第二項](visual/stable/Row37light-toggled.png) |
| 深色 | [開啟](visual/stable/Row37dark-top.png) · [最後一項](visual/stable/Row37dark-bottom.png) · [空白鍵勾選](visual/stable/Row37dark-marked.png) | [Tab 移動](visual/stable/Row37dark-returned.png) · [取消第二項](visual/stable/Row37dark-toggled.png) |

Windows UI Automation 確認焦點及勾選結果，取消後原檔沒有改動。捲動測試另在兩種主題、五組視窗尺寸下分別載入系統及內建字型，檢查清單首尾和鍵盤返回時完整的文字邊界。

## Windows 驗證

合成表單的外部修改由 pypdf 寫入。重新開啟、確認重算及另存後，pypdf 檢查欄位、外觀、順序和規則，Poppler 比較三頁的像素。只有總數和平均兩個結果區改變。位置差異最多約 0.00002 PDF 點。另一個樣本把 Fee 從 −1 改成 2，Price 仍為 1001，畫面保留提示和舊值。把 Price 改成 7 後，總數為 9，平均為 4.5。

| 操作 | Windows 畫面 |
| --- | --- |
| 辨識位置 | [七個候選](visual/alpha25/NewHarbour25.png) · [全部勾選](visual/alpha25/AllHarbour25.png) · [深色預覽](visual/alpha25/EmptyFull25.png) · [現有欄位](visual/alpha25/Badges25.png) · [重複名稱](visual/alpha25/NameCollision25.png) |
| 小視窗 | [範圍](visual/alpha25/FieldMini25.png) · [位置預覽](visual/alpha25/ListMin25.png) · [淺色來源](visual/alpha25/Sources31light.png) · [淺色勾選](visual/alpha25/Toggle31light.png) · [深色來源](visual/alpha25/Sources31dark.png) · [深色勾選](visual/alpha25/Toggle31dark.png) |
| 620 × 470 長清單 | [淺色頂部](visual/stable/Top31light.png) · [捲到底部](visual/stable/End31light.png) · [勾選最後一項](visual/stable/HitEnd31light.png) · [深色頂部](visual/stable/Top31dark.png) · [捲到底部](visual/stable/End31dark.png) · [勾選最後一項](visual/stable/HitEnd31dark.png) |
| 規則 | [選擇規則](visual/alpha25/Choices25.png) · [界限](visual/alpha25/PriceRange25.png) · [上下限倒置](visual/alpha25/UpperLess25.png) · [尚未選來源](visual/alpha25/SumSetup25.png) · [選定來源](visual/alpha25/OneSource25.png) · [無效來源](visual/alpha25/BlankTotal25.png) |
| 套用 | [新增欄位](visual/alpha25/FirstSetup25.png) · [重開範本](visual/alpha25/CheckTemplate25.png) · [只填單價](visual/alpha25/OnlyPrice25.png) · [填妥](visual/alpha25/BothEntered25.png) · [復原](visual/alpha25/FirstAgain25.png) · [重做](visual/alpha25/BothAgain25.png) |
| 極值 | [最小值](visual/alpha25/MinLabels27.png) · [最大值](visual/alpha25/MaxLabels27.png) · [另存](visual/alpha25/MinSource27.png) · [重開成品](visual/alpha25/MaxSaved25.png) · [核對設定](visual/alpha25/RestoredMax25.png) |
| 輸入檢查 | [超出上限](visual/alpha25/HighAgain25.png) · [低於下限](visual/alpha25/LowAgain25.png) · [格式錯誤](visual/alpha25/NoNumber25.png) · [修正](visual/alpha25/FixedEntry25.png) |
| 更新計算 | [計算結果](visual/alpha25/AutoTotal25.png) · [復原](visual/alpha25/WasTotal25.png) · [重做](visual/alpha25/RedoTotal25.png) · [另存](visual/alpha25/SavedPrice25.png) · [重開](visual/alpha25/PriceSaved25.png) · [平均設定](visual/alpha25/RestoredAverage25.png) |
| 外部改值 | [過期提示](visual/alpha25/FormAlert25.png) · [核對差異](visual/alpha25/Recount25.png) · [取消](visual/alpha25/CancelledRule25.png) · [重算](visual/alpha25/FixedTotal25.png) · [復原](visual/alpha25/BackStale25.png) · [重做](visual/alpha25/RecalcTotal25.png) · [另存](visual/alpha25/SaveCorrect25.png) |
| Tab 順序 | [單價移前](visual/alpha25/PriceFirst25.png) · [另存](visual/alpha25/WithOrder25.png) · [首欄](visual/alpha25/FirstTab25.png) · [下一欄](visual/alpha25/SecondTab25.png) · [上一欄](visual/alpha25/Prior25.png) |
| 圖像頁 | [原圖](visual/alpha25/ImageScan25.png) · [手動設計提示](visual/alpha25/CheckScan25.png) |
| 旋轉頁 | [辨識](visual/alpha25/Holder325.png) · [新增](visual/alpha25/AddedVisitor25.png) · [復原](visual/alpha25/NoVisitor25.png) · [重做](visual/alpha25/VisitorAgain25.png) · [填寫](visual/alpha25/KaraApplied25.png) · [另存](visual/alpha25/RotateAdded25.png) · [重開欄位](visual/alpha25/KaraReady25.png) |
| 兩個無效金額 | [異常值](visual/alpha25/InitialInvalid27.png) · [提示](visual/alpha25/InvalidHint27.png) · [只修正一項](visual/alpha25/PartialFix27.png) · [兩項均修正](visual/alpha25/BothFix27.png) · [復原](visual/alpha25/UndoFix27.png) · [重做](visual/alpha25/RedoFix27.png) · [重開](visual/alpha25/ReopenedSum27.png) · [核對規則](visual/alpha25/ReOpenPair27.png) |
| 欄位識別 | [相近長名稱](visual/alpha25/ChoiceBox27.png) · [失效引用](visual/alpha25/BrokenInvalid27.png) · [拒絕套用](visual/alpha25/BrokenConfirm27.png) |
| 分開復原紀錄 | [單價輸入](visual/alpha25/CancelledEditor27.png) · [切換欄位](visual/alpha25/FreshEntry27.png) · [復原後](visual/alpha25/NoCross27.png) · [修改名稱](visual/alpha25/PriceName27.png) · [改選其他欄](visual/alpha25/FeeName27.png) · [重開設計](visual/alpha25/NameAgain27.png) |

[表單檢查程式](../scripts/verify_forms.py) · [Windows 操作測試](../scripts/verify_packaged_find.ps1)
