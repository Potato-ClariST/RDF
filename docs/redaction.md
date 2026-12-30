# 永久遮蔽內容

使用「工具 → 永久遮蔽內容」另存一份刪去指定區域的 PDF。一般批註、裁切和不透明方框仍可能保留底下的文字或圖片。

1. 在每一頁完整框選要移除的內容，包括重複出現的資料和任何可見註解。可反覆復原和重做。此時仍在預覽，原檔沒有改動。
2. 選「匯出遮蔽副本」或按 Ctrl+S。選擇輸出方式，按「另存遮蔽副本」，使用新檔名。
3. 選「開啟副本」，逐頁檢查位置和邊界，搜尋原來的敏感詞，並核對應保留的資料。影像沒有文字層，必須查看畫面。確認無誤後只分享副本，妥善保管原檔。

![重新開啟的副本可搜尋未遮蔽的文字](visual/alpha26-redaction/FindLayer26.png)

| 方式 | 匯出結果 |
| --- | --- |
| 整份文件轉成圖片（預設） | 每頁都轉為已套用遮蔽的圖片。無可搜尋文字。 |
| 保留可驗證的文字與圖形 | 在已遮蔽的畫面上重建可獨立核對的文字、直線和矩形。複雜內容保留為圖片。若整份文件都無法保留文字或圖形，或核對失敗，會停止匯出。可返回預覽自行改選圖片模式。 |

兩種方式都會建立新文件，移除來源的中繼資料、附件、舊版本、連結、書籤、表單和圖層結構。**遮蔽範圍外仍看得見的資料會留下來**，包括圖片、批註及欄位外觀。請先檢查遮蔽位置和文件內其他頁面。已簽署、受保護或欠缺所需權限的文件無法使用這項匯出。

選擇保留文字時，每頁會重新開啟，在驗證解析度下比對像素。上限為 216 dpi、最長邊 4200 像素。其他閱讀器可能有不同的字型替代或邊緣平滑效果。此模式最多 256 頁、2048 處標記、200 萬個非空白字元、10 萬個圖形，輸出上限 192 MiB。

## Windows 驗證

五頁合成文件有六處標記，包括旋轉文字、繁體中文、同一張圖片的兩次放置和一頁掃描圖。保留文字的版本有四頁重建內容、一頁圖片，摘要列出 118 個字和 6 個向量圖形。兩種成品均已在 Windows 重開。

| 操作 | Windows 畫面 |
| --- | --- |
| 選取範圍 | [原頁](visual/alpha26-redaction/MaskStart26.png) · [部份文字](visual/alpha26-redaction/MaskFirst26.png) · [相同圖片其中一處](visual/alpha26-redaction/MaskTwo26.png) · [復原](visual/alpha26-redaction/LessOne26.png) · [重做](visual/alpha26-redaction/TwoAgain26.png) |
| 檢查其他頁 | [旋轉頁](visual/alpha26-redaction/SheetNext26.png) · [標記旋轉文字](visual/alpha26-redaction/TwoMore26.png) · [繁體中文](visual/alpha26-redaction/Page326.png) · [未遮蔽頁](visual/alpha26-redaction/CleanFour26.png) · [掃描頁](visual/alpha26-redaction/SelectedAll26.png) |
| 小視窗 | [第二頁](visual/alpha26-redaction/CompactP226.png) · [第六處](visual/alpha26-redaction/AllTiny26.png) · [預設轉成圖片](visual/alpha26-redaction/AllAsk26.png) · [改為保留文字](visual/alpha26-redaction/AllText26.png) |
| 返回預覽 | [取消提示](visual/alpha26-redaction/Abandon26.png) · [保留標記](visual/alpha26-redaction/PlanBack26.png) |
| 整頁圖片 | [預設模式](visual/alpha26-redaction/Mode26.png) · [另存完成](visual/alpha26-redaction/ImageResult26.png) · [開啟成品](visual/alpha26-redaction/ImageResultA26.png) |
| 保留文字和簡單圖形 | [確認匯出](visual/alpha26-redaction/RedConfirm26.png) · [匯出摘要](visual/alpha26-redaction/FinalLayer26.png) · [開啟成品](visual/alpha26-redaction/FinalLayerA26.png) · [搜尋公開文字](visual/alpha26-redaction/FindLayer26.png) |

另以 pypdf 和 Poppler 共檢查 16 頁重建內容、5 頁整頁圖片及 19 處遮蔽，涵蓋裁切、旋轉、隱藏物件、壓縮物件和增量儲存。另一次在實際視窗框選頁首、復原、重做、另存並重開兩頁文件。獨立檢查核對解碼後的底圖與渲染結果，兩頁公開文字可取回，舊版本、附件和測試私密標記已移除，原件完整。

## 快速拖曳和中途離開視窗

Windows 解壓版測試向獨立視窗重播焦點和拖曳事件。第一次只拖到一半便送出最後一次移動與放手，並檢查遮蔽框的四角。第二次在另一段文字上拖曳時模擬失焦。原來的框保留，未完成的框取消。正反方向另存的兩份 PDF 逐位元組相同。

| 方向 | 預覽及輸出 |
| --- | --- |
| 淺色，從左上到右下 | [原頁](visual/stable/CancelBox33Forward-preview.png) · [放手](visual/stable/CancelBox33Forward-marked.png) · [第二個框失焦](visual/stable/CancelBox33Forward-interrupted.png) · [復原](visual/stable/CancelBox33Forward-undo.png) · [重做](visual/stable/CancelBox33Forward-redo.png) · [匯出選項](visual/stable/CancelBox33Forward-options.png) · [保留文字](visual/stable/CancelBox33Forward-selective.png) · [重開](visual/stable/CancelBox33Forward-reopened.png) · [第二頁](visual/stable/CancelBox33Forward-retained.png) |
| 深色，從右下到左上 | [原頁](visual/stable/CancelBox33Reverse-preview.png) · [放手](visual/stable/CancelBox33Reverse-marked.png) · [第二個框失焦](visual/stable/CancelBox33Reverse-interrupted.png) · [復原](visual/stable/CancelBox33Reverse-undo.png) · [重做](visual/stable/CancelBox33Reverse-redo.png) · [匯出選項](visual/stable/CancelBox33Reverse-options.png) · [保留文字](visual/stable/CancelBox33Reverse-selective.png) · [重開](visual/stable/CancelBox33Reverse-reopened.png) · [第二頁](visual/stable/CancelBox33Reverse-retained.png) |

[獨立檢查](../scripts/verify_selective.py) · [視窗另存結果檢查](../scripts/verify_native_redaction.py)
