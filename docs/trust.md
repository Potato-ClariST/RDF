# 在 Windows 離線驗證數位簽章

開啟 PDF 後按頁尾的「驗證簽章」，或選「工具 → 驗證數位簽章」。已簽署的 PDF 會以唯讀模式開啟。手寫簽名及插入的簽名圖片只是頁面上的標記。

![測試文件的簽署內容完整，但 Windows 不信任測試根憑證](visual/alpha26-trust/Warm26.png)

## 如何閱讀報告

1. 看「簽署版本」。若簽署後有人附加內容，早期簽章只能確認當時涵蓋的部分。多個簽章會按涵蓋長度排列。檔尾另有資料時，請查看後續版本。
2. 查看內容是否通過核對。若簽章無效或內容已改動，請勿依賴該簽章。
3. 核對簽署者、憑證鏈和撤銷狀態。展開詳情可讀取簽發者、有效期和 SHA-256 指紋。**內容完整仍可能來自未獲信任或已撤銷的憑證。** 缺少證據或無法離線查證時，請保留判斷。
4. 查看時間戳及驗證基準。只有符合內容、通過本機信任與撤銷檢查的簽章時間戳，才可用來核對簽署時的憑證。PDF 或簽署者自行填寫的時間不能作為時間證明。報告使用 UTC。

## 支援範圍

使用 Windows 本機憑證信任、快取及 CMS 內可用的撤銷清單。RDF 驗證時不主動下載根憑證或更新撤銷資料。支援單一簽署者的 `adbe.pkcs7.detached`、`ETSI.CAdES.detached` 和 `ETSI.RFC3161` 文件時間戳。最多檢查 64 個簽章，每份 CMS 最多 8 MiB。文件時間戳的連續驗證資料上限為 128 MiB。

未提供網上撤銷查詢、外部信任清單、PDF DSS/VRI 證據匯入、DocMDP 修改分類或完整 PAdES 長期驗證。報告只反映目前本機可驗證的資料。

實作使用 Windows 的[憑證鏈](https://learn.microsoft.com/en-us/windows/win32/api/wincrypt/nf-wincrypt-certgetcertificatechain)、[鏈政策](https://learn.microsoft.com/en-us/windows/win32/api/wincrypt/nf-wincrypt-certverifycertificatechainpolicy)、[撤銷狀態](https://learn.microsoft.com/en-us/windows/win32/api/wincrypt/nf-wincrypt-certverifyrevocation)和[時間戳驗證](https://learn.microsoft.com/en-us/windows/win32/api/wincrypt/nf-wincrypt-cryptverifytimestampsignature)介面。

## Windows 驗證

以下使用合成憑證。正式程式依賴 Windows 的信任設定。畫面顯示系統不信任測試根憑證，符合預期。自動測試另外在程序內的獨立記憶體儲存區核對已知受信的情況，並確認系統結果沒有改變。**請勿在 Windows 安裝測試根憑證。**

| 操作 | Windows 畫面 |
| --- | --- |
| 一般簽署 | [含時間戳](visual/alpha26-trust/Warm26.png) · [CAdES](visual/alpha26-trust/CaseCAdES26.png) · [已修改](visual/alpha26-trust/CaseChanged26.png) · [不支援的格式](visual/alpha26-trust/CaseUnsupported26.png) |
| 版本 | [先後兩次簽署](visual/alpha26-trust/TwoTimes26.png) · [未涵蓋的檔尾](visual/alpha26-trust/CaseAppended26.png) · [版本範圍](visual/alpha26-trust/RevisionsFold26.png) · [文件時間戳](visual/alpha26-trust/TwoRevEnd26.png) |
| 簽署者 | [簽署資料](visual/alpha26-trust/SectionExit26.png) · [憑證鏈](visual/alpha26-trust/DetailView26.png) · [逾期](visual/alpha26-trust/CaseExpired26.png) · [用途不符](visual/alpha26-trust/CaseWrongUsage26.png) · [缺少簽發者](visual/alpha26-trust/CaseMissingIssuer26.png) |
| 撤銷證據 | [已撤銷](visual/alpha26-trust/CaseRevoked26.png) · [小視窗](visual/alpha26-trust/SignedMini26.png) · [缺少證據](visual/alpha26-trust/CaseOffline26.png) · [過期清單](visual/alpha26-trust/CaseStale26.png) · [清單簽章不符](visual/alpha26-trust/CaseWrongCrl26.png) |
| 時間戳 | [第二個版本](visual/alpha26-trust/CaseArchiveStamp26.png) · [獨立時間戳](visual/alpha26-trust/CaseDocumentStamp26.png) · [資料不符](visual/alpha26-trust/CaseForeignStamp26.png) · [機構已撤銷](visual/alpha26-trust/CaseRevokedStamp26.png) |
| 時間戳機構 | [展開詳情](visual/alpha26-trust/TSChain26.png) · [核對根憑證](visual/alpha26-trust/TSBottom26.png) · [回到頂端](visual/alpha26-trust/TSTop26.png) |
| 長清單 | [首項](visual/alpha26-trust/LongStart26.png) · [向下捲動](visual/alpha26-trust/LongStep26.png) · [最後一項](visual/alpha26-trust/LongAtEnd26.png) |

pypdf 和 OpenSSL 另外核對了 16 份文件內的 18 個簽署版本，包括刻意改動內容、兩次簽署和獨立文件時間戳的範例。獨立檢查核實覆蓋範圍及簽署內容。本機信任和撤銷結果由 Windows 測試分開核對。

[產生測試文件](../scripts/prepare_trust21.py) · [獨立核對](../scripts/verify_trust21.py) · [Windows 測試](../src/signature/verification.rs)
