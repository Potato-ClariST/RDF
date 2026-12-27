# RDF

用 Rust 開發的離線 PDF 閱讀與編輯器。預覽版主要支援 Windows 64 位元。

到 [GitHub Releases](https://github.com/potato-clarist-lab/RDF/releases) 下載 ZIP，解壓後執行 `RDF.exe`。請讓 `pdfium.dll` 留在執行檔旁。

在右上角的「外觀」選單可選擇跟隨系統、淺色或深色。RDF 會記住選擇，PDF 頁面及縮圖維持文件原色。

## 閱讀與編輯

- 按 Ctrl+N 或在首頁、檔案選單建立空白文件。可選 A3、A4、A5、Letter、Legal 或自訂毫米尺寸，並設定方向與頁數。插入空白頁時，預設沿用目前頁面大小。
- 將 PDF 拖入視窗或按 Ctrl+O 開啟。Ctrl+Tab 切換分頁，Ctrl+W 關閉。各分頁分別保留頁碼、縮放與復原記錄。
- 在「檢視」切換單頁或連續捲動。Ctrl+滾輪或捏合可在游標位置縮放，Ctrl+0 回到全頁。PDF 頁面上的游標使用黑白雙色。
- 拖曳選取文字，雙擊選字，Ctrl+A 選取本頁文字。按 Ctrl+C 或使用右鍵選單複製。Ctrl+F 搜尋，F3 與 Shift+F3 切換上下筆結果；Ctrl+H 可預覽並取代「這筆」、「本頁」或「全部」相符文字，整批可一次復原。
- 「編輯 → 內容」可新增多行文字、選擇字級、粗體和顏色。點選頁面設定位置，按「套用」或 Ctrl+Enter 完成。雙擊支援的文字即可修改原文。
- 要改寫一段文字，雙擊段內一行並選「段落」。勾選「一併編輯相鄰的 … 行」可合併字型、顏色及行距一致的文字。調整欄寬和行距後按「預覽排版」，確認後按 Ctrl+Enter。若只想修改一行，可直接在「單行」模式按 Enter。
- 「選取物件」可拖曳移動獨立文字或圖片，用角點等比例縮放。Enter 修改文字，Delete 移除物件，Esc 結束操作。Ctrl+Z 復原，Ctrl+Y 或 Ctrl+Shift+Z 重做。Ctrl+S 儲存，Ctrl+Shift+S 另存新檔。
- 標記文字時可先選字再按「螢光筆」、「底線」或「刪除線」，也可先選工具再拖曳。右鍵選單提供相同功能。點選圖形後可以拖曳移動或拉動角點。筆跡可直接拖曳，文字註解可懸停查看、雙擊編輯。鎖定的標記會保留。
- 「編輯 → 頁面」可移動、旋轉、裁切、插入、刪除、合併、擷取、分割頁面及匯出 PNG。也可拖曳縮圖排序，或從「檔案」選單將圖片轉為 PDF。
- 在「編輯」模式打開左側「目錄」可新增書籤。書籤旁的「...」可重新命名、調整順序與層級、連結至目前頁面，或刪除書籤及其子書籤。
- 選「編輯 → 表單」，選擇欄位種類後點擊或拖曳頁面，也可按 Insert 在空白位置新增欄位。設定名稱、說明、必填與選項。每行填一個選項，單選按鈕需一次畫出整組範圍。點選頁面上的欄位或右方清單可修改設定或刪除。拖曳欄位可移動，拖曳角點可調整大小。
- 點「填寫 · F6」開始填寫。方向鍵可選擇選項，在多選清單按空白鍵勾選，再按 Enter 套用。多行文字用 Enter 換行、Ctrl+Enter 套用。
- 直接點選 AcroForm 文字欄位、核取方塊、單選按鈕、下拉選單、可輸入文字的下拉選單、單選或多選清單。F6 聚焦本頁第一個欄位，Tab 與 Shift+Tab 跨頁移動，Enter 或空白鍵操作欄位。Ctrl+P 在 Windows 選擇印表機與列印範圍。

## 文件工具

| 工具 | 用法與限制 |
| --- | --- |
| 辨識掃描文字 | 在掃描頁左下角按「辨識本頁文字 (OCR)」，或在「工具」開啟辨識功能。選擇語言、方向與頁碼範圍，再按「開始辨識」。原圖會保留，文字可搜尋、選取與複製。 |
| 建立密碼保護副本 | 使用 AES-256 保護新檔。開啟既有 PDF 時會遵守文件權限。支援的 AES 文件可保留加密儲存，無法確認轉換結果時僅供閱讀。 |
| 使用憑證簽署副本 | Windows 使用本機含有私鑰的 PFX 或 P12 憑證建立分離式數位簽章。需使用未加密且未簽署的 PDF。手寫與簽名圖片只留下外觀。 |
| 驗證數位簽章 | 分開顯示簽章完整性、涵蓋的文件版本和本機憑證信任狀態。離線檢查不涵蓋線上撤銷狀態與可信時間戳。已簽署的 PDF 以唯讀模式開啟。 |
| 永久遮蔽內容 | 拖曳框選敏感區域，逐頁核對後匯出獨立副本。所有頁面會轉成圖片，搜尋文字、連結、附件、書籤、表單與先前版本都不會保留。文件中仍看得見的內容會留在副本。 |

**處理敏感資料時請使用「永久遮蔽內容」。** 一般移除、裁切、方框與文字標記仍可能保留原始內容。輸出後請重新開啟副本逐頁確認，妥善保管來源檔。

### 使用離線 OCR

在 Windows 安裝英文 (en-US) 或繁體中文 (zh-TW) 的光學字元辨識功能。RDF 使用本機引擎。開啟辨識視窗時會檢查語言，若只安裝一種就自動選用。若兩種都已安裝，會沿用這次開啟 RDF 後上次選擇的語言。辨識時每次選一種語言，混合語言的文件可分別指定頁碼範圍。遇到已有可搜尋文字、無可辨識內容或不允許編輯與複製的文件時，RDF 會略過頁面或停用辨識。

新版會根據原圖的單字與空格寬度建立文字層，個別字元的位置仍為估算值。裁切範圍允許時，新增的底線會畫在辨識文字的下方，避免遮住掃描字跡。

若 Windows 偵測到頁面略有傾斜，RDF 會將新辨識的文字與原稿對齊，並依文字方向繪製新增的標記。既有文字層不會自動重建。若要重新辨識，請開啟沒有文字層的原始掃描檔。

辨識繁體中文時，RDF 會視需要提高小字的辨識解析度。若傾斜的大字被拆成多行，RDF 會嘗試以另一種解析度重讀，核對位置和可辨識的字元。若同時安裝英文 OCR，RDF 也會用它核對分散的數字片段。金額、標點與表格的閱讀順序仍可能有誤，請對照原圖。

預設自動判斷橫向文字的方向。掃描不清楚、文字稀少或頁面角度特殊時可能誤判。請先搜尋或複製文字核對，必要時按 Ctrl+Z 復原，改選「照原方向」、「左轉 90°」、「右轉 90°」或「轉 180°」再試。方向只影響辨識，不會旋轉原頁。按 Ctrl+Shift+S 另存副本，重新開啟後即可繼續搜尋。

## 預覽版限制

段落功能支援連續且左側對齊的同樣式文字，最多 128 行。不同字型、複雜分欄或跨頁文字請分段處理。預覽會檢查頁面範圍，以及文字是否會遮住其他文字、圖片、連結或表單。請額外核對裝飾線和背景圖案。遇到原字型缺字時，可勾選「改用本機字型」。新增中英文混排文字需要可嵌入的本機字型。無法精確回讀、含複雜裁切路徑或與隱藏 OCR 文字重疊的掃描圖片等情形會限制編輯。大型文件的編輯快照限制為 128 MiB，最多保留 16 次復原。

表單設計支援八種標準 AcroForm 欄位。RDF 建立的欄位可編輯選項，修改前請先更換將移除的已選值。匯入的簡單欄位可移動、重新命名及修改說明和必填設定，保留原有尺寸及匯出值。XFA、具有動作、巢狀結構或保護設定的欄位不支援修改設計。必填標示供填表時參考，未填完仍可儲存。移除表單欄位不能用來清除敏感資料。

詳見[開發計畫](task_plan.md)、[Windows 操作截圖](docs/visual-validation.md)、[效能量測](docs/performance.md)和[驗證記錄](progress.md)。

## 本機開發

需要 Rust stable、Python 3.11 或更新版本。Windows 的 Rust MSVC target 需要 Visual Studio Build Tools 和 Windows SDK。

```powershell
python scripts/fetch_pdfium.py
$env:RDF_PDFIUM_DIR = (Resolve-Path .rdf-runtime).Path
cargo test --locked
cargo run --locked -- --example
```

Linux 可使用同一個 PDFium 下載腳本並設定 `RDF_PDFIUM_DIR="$PWD/.rdf-runtime"`。執行桌面程式時需要可用的 X11 或 Wayland 環境、OpenGL、檔案選擇 portal 及 Noto Sans CJK 字型。

Windows 本機 OCR 驗證另需兩種 OCR 語言、微軟正黑體、Segoe UI、Pillow、reportlab、pypdf 和 Poppler 的 `pdftoppm`。執行 `python scripts/verify_windows_ocr.py` 會產生測試用掃描檔，驗證讀寫與搜尋，比對存檔前後的頁面像素，並檢查另存副本的底線有沒有壓到字。

在 Windows 桌面使用 PowerShell 7，可執行 `python scripts/verify_windows_ocr.py --package "解壓縮資料夾\RDF.exe"`。這個測試會透過 Windows 輔助功能操作發行版，檢查單頁辨識、傾斜掃描件的小字與金額、切換語言、復原、重做與整份文件辨識，再用獨立工具核對儲存後的文字及原圖。測試只處理暫存資料夾中的合成文件。

[Windows 畫面與操作驗證](https://github.com/potato-clarist-lab/RDF/blob/v0.1.0-alpha.14/docs/visual-validation.md) · [效能與檔案大小測試](https://github.com/potato-clarist-lab/RDF/blob/v0.1.0-alpha.14/docs/performance.md)

## GitHub Actions

| 工作 | 內容 | 組織自架 runner 標籤 |
| --- | --- | --- |
| Linux / light | 用 Git 檢查 diff 的空白錯誤及合併衝突標記 | `[self-hosted, Linux, ARM64, light]` |
| Linux / heavy | Rustfmt、Clippy、PDF 開啟與存檔回讀測試、release build | `[self-hosted, Linux, ARM64, heavy]` |

CI 使用 `potato-clarist-lab` 分享給 RDF 的 Linux ARM64 runner。外部 fork 的 PR 跳過這兩個工作。Light 使用現有的 Git。Heavy 需要 Rustup、Python 3.11 或更新版本、C 編譯工具、Git，以及 HTTPS 存取 Rust、GitHub 和 crates.io。

`v*` tag 使用 GitHub-hosted Windows runner 編譯及打包 Windows x64 版本，並發佈 GitHub Release。tag 需要與 Cargo package 版本一致。預發行 tag 會發佈為 prerelease，並附上 ZIP 和 SHA-256 檔案。
