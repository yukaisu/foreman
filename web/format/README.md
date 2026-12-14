# 畫面與後端之間的資料格式（版本 3）

新首頁的畫面跟 foreman 後端之間，資料一律照這份傳。做畫面的人照它畫，做後端的人照它產資料；兩邊各做各的，接起來不用改。

這一版寫「工作」與「面板」：首頁拿到的一整包資料、一件工作有哪些欄位、按鈕能不能按、按了送什麼、回什麼，以及點開面板時向後端要什麼、回什麼；每週功能用的週與目標、早會稿、記下的事、檢討與試行各一節；左欄清單用的回報、每日整理、考題、可以上的課、過去的早會稿各一節。

| 你要做的事 | 照哪一節 |
|---|---|
| 知道首頁一次拿到什麼 | 一包首頁資料 |
| 畫一件工作的列 | 一件工作 |
| 畫規劃中、回顧中、早會稿、左欄的本週目標 | 每週功能 |
| 畫左欄點開的回報、每日整理、考題、可以上的課 | 左欄清單 |
| 判斷按了會不會被說「畫面過期」 | 版本號 |
| 決定一顆按鈕要不要畫、能不能按 | 按鈕 |
| 查一顆按鈕送哪個動作、帶什麼、退不退得掉 | 每顆按鈕的動作 |
| 送出按鈕、處理回應 | 送出與回應 |
| 點開右側面板、打開產出的檔 | 點開面板時向後端要什麼、回什麼 |
| 後端把 foreman 內部的狀態換成畫面的值 | foreman 的情況對到哪 |
| 拿假資料畫畫面 | 假資料 |
| 改這份格式 | 改這份格式時 |

名詞照 now 新版規格（《版面規格》《資料欄位清單》）：**工作**、**去處**、**狀態**、**等你**、**指揮線**、**討論線**的意思都跟那兩份一樣。按鈕用規格第 9 節的編號 B01～B69 稱呼；B68〔週規劃〕、B69〔週回顧〕是格式先編的，規格第 9 節還沒有。

## 共同寫法

- **時間**：一律是 UTC、從 1970 起算的毫秒數（整數），跟 foreman 資料檔一樣。畫面自己換成當地時間、自己算「等了 3 小時」「40 分鐘沒動」。
- **句子誰組**：後端只給原始值（時間、數字、種類代號、原文）；給人看的句子由畫面組。例外是 AI 寫的句子（它在問什麼、現在在做什麼、原本想做、做出了），後端整句給，畫面原樣顯示。
- **欄位一定在**：一件工作的每個欄位都一定出現，沒有值就寫 `null`。只有 `buttons` 例外：沒列的按鈕就不畫。
- **代號**：種類代號一律小寫英文加底線（`this_week`、`needs_you`）。畫面遇到不認得的代號不當掉：照通用的寫法畫（例如狀態不認得就放進「在做」組、按鈕原因不認得就寫「現在不能按」加代號）。
- **純文字**：所有字串都當純文字顯示，不當 HTML。

## 一包首頁資料

首頁一次向後端拿一整包（假資料裡放在 `snapshot`）：

| 欄位 | 型別 | 意思 |
|---|---|---|
| `format` | 整數 | 這份格式的版本，現在是 `3` |
| `at` | 時間 | 後端產這包資料的那一刻 |
| `boot` | 字串 | 後端這次開機的編號。跟上一包不一樣＝後端重開過，畫面要重新配對 |
| `paired` | 真假 | 這個瀏覽器配對過沒 |
| `buttons_open` | 真假 | 後端有沒有打開「網頁按鈕」（使用者從終端機起後端時才開） |
| `buttons_off_raw` | 字串或 null | 按鈕沒開的原因原文；開著時是 null |
| `mode` | 代號 | 首頁現在哪種模式：`normal` 平常、`planning` 規劃中、`review` 回顧中 |
| `last_seen_all_at` | 時間或 null | 使用者上次按〔全部看過〕（B08）的時間 |
| `buttons` | 物件 | 頁面層的按鈕（例如 B01 記下、B08 全部看過、B41 全部開始），寫法跟工作的一樣，見「按鈕」 |
| `revisions` | 陣列 | 步驟表改版報告，每筆一份，見下面；沒有就是空陣列 |
| `jobs` | 陣列 | 每件工作一筆，見下一節；不分去處，全部都在 |
| `web_version` | 字串 | 後端在送的網頁檔版本碼。跟這個頁面打開時拿到的第一包不同＝網頁檔換過，系統橫條提示重新整理 |
| `upgrade_raw` | 字串或 null | 程式改過、換新版沒換成的原因原文；沒有是 null |
| `health` | 陣列 | 系統層的提醒，每筆 `{raw, since}`：`raw` 原文、`since` 從什麼時候開始；沒有就是空陣列 |
| `week` | 物件或 null | 這週，見「週與目標」；還沒有這週的資料是 null |
| `standup` | 物件或 null | 今天這份早會稿，見「早會稿」；今天還沒寫好是 null |
| `notes` | 陣列 | 記下的事，每則一筆，見「記下的事」；沒有是空陣列 |
| `checks` | 陣列 | 檢討建議與記錄期中的試行規則，每筆一項，見「檢討與試行」；沒有是空陣列 |
| `reports` | 陣列 | 回報，每則一筆，見「回報」；後端給最近 30 天的，加上更早但還沒看的；沒有是空陣列 |
| `digest` | 物件或 null | 每日整理最新那天的日期與則數，見「每日整理」；還沒有任何一天是 null |
| `quizzes` | 陣列 | 考題，每題一筆，見「考題」；後端給還沒答完的，加上今天答完的；沒有是空陣列 |
| `courses` | 陣列 | 可以上的課，每門一筆，見「可以上的課」；沒有是空陣列 |
| `standups_past` | 陣列 | 過去每天的早會稿，每份一筆，見「過去的早會稿」；沒有是空陣列 |

**`revisions` 改版報告**：步驟表換新版、有做到一半的工作要換過去時出一份。每筆 `{id, table, from, to, summary, count, since}`：

| 欄位 | 型別 | 意思 |
|---|---|---|
| `id` | 整數 | 這份報告的編號；按鈕送出時放在 `check`，見「每顆按鈕的動作」 |
| `table` | 字串 | 哪份步驟表 |
| `from`、`to` | 整數 | 第幾版換到第幾版 |
| `summary` | 字串 | 一句改了什麼（AI 寫） |
| `count` | 整數 | 幾件做到一半的工作要換 |
| `since` | 時間 | 什麼時候出的；畫面算「等了多久」 |

控制程式第 3 關（步驟表換新版那關）做出來才有資料，欄位名先照規格的詞寫，到時以第 3 關的實作為準，對不上就照「改這份格式時」改。只在前三次改版出現（AI 逐件判斷怎麼換，先給使用者看）；之後改版只出一則看回報。每件的判斷與面板裡的按鈕是面板內容，見「點開面板時向後端要什麼、回什麼」的「改版報告面板」。

**會改東西的按鈕什麼時候能按**：連得上後端、而且 `paired` 是 true、而且 `buttons_open` 是 true、而且那顆按鈕的 `can` 是 true，四樣都要。前三樣是全域的，後端不逐顆重寫；`buttons_open` 缺了或不是 true 都當關著。

**只在畫面上動、不送後端的按鈕**：B02 重新整理、B03 輸入配對碼、B04 選單、B05 展開收起、B07 換分組、B09 全部攤開、B10 看摘要、B30 攤開收起、B36 選單、B50 關閉面板、B64 複製路徑。這幾顆不受連線、配對、按鈕開關影響；B10、B36 照樣列在工作的 `buttons` 裡（表示這件有這顆），`can` 一律是 true。其他按鈕都算會改東西的。B65 打開是讀檔、不改東西，網址與回應跟面板內容一起寫。B32（懂多少、要懂到多深）不單獨送，跟 B31 一起放在 `input` 的 `know`、`depth`。B06 的〔複製〕只在畫面上。B03 輸入配對碼只打開或收起頁頂的配對列，配對本身走「送出與回應」底下「配對」那節的網址，不走按鈕送出這條路。

**連不上**：後端整個資料檔讀不了的時候，後端回不出整包，畫面照「連不上」處理，見「送出與回應」的斷線；哪幾種錯算這種見「資料檔出錯時」。

## 一件工作

### 欄位

「版本號」欄：這個欄位變了，這件工作的 `version` 會不會加一（見「版本號」一節）。「foreman 現在拿得出嗎」欄：「有」＝現在的資料檔就有；其他寫要等哪一關補，或「還沒排」。拿不出來的欄位：可以 null 的先給 `null`；不可 null 的照下面「還拿不出來時給什麼」。

| 欄位 | 意思 | 型別 | 可否 null | 版本號 | foreman 現在拿得出嗎 |
|---|---|---|---|---|---|
| `id` | 工作編號，從 1 起、不重用；按鈕送出都帶它 | 整數 | 否 | 不會變 | 有 |
| `version` | 這件工作的版本號，見「版本號」 | 整數 | 否 | — | 有 |
| `changed_at` | 這件最後一次有變的時間：版本號最後加一、或 `ai.running` 最後變動，取較晚那個。用來判斷「新的」 | 時間 | 否 | 跟著走 | 第 1 關往下走那件補（現在的更新時間每寫一次都變，要改成只跟版本號走）；`ai.running` 最後變動的時間由每次執行那張表來 |
| `title` | 標題 | 字串 | 否 | 會 | 有 |
| `project` | 所在的 repo | 字串 | 否 | 會 | 有 |
| `stream` | 主線名（例如「找書」） | 字串 | 可 | 會 | 有 |
| `moved_from` | 從哪條舊線搬來（舊編號） | 字串 | 可 | 不會變 | 有 |
| `kind` | `work` 一般工作、`topic` 討論線、`umbrella` 指揮線 | 代號 | 否 | 不會變 | `work` 有；另兩種還沒排 |
| `parent` | 子工作才有：誰開的 `{id, title}`，畫成麵包屑 | 物件 | 可 | 不會變 | 有 |
| `children` | 開過子工作的都有（指揮線一定有；一般工作走到開子工作那格後也有）：子工作 `{done, cancelled, total}`，做完幾件、取消幾件、共幾件；畫面寫「做完 done／共 total」 | 物件 | 可 | 跟著子工作 | 資料檔有（每件子工作記了開它的那次執行），組畫面資料那一關取最近一批算 |
| `created_at` | 開工作的時間 | 時間 | 否 | 不會變 | 有 |
| `place` | 去處，見下面「三個分類欄」 | 代號 | 否 | 會 | 有 |
| `place_since` | 什麼時候換到這個去處 | 時間 | 否 | 會 | 有 |
| `state` | 本週的哪一組，見下面「三個分類欄」；不在本週是 null | 代號 | 可 | 看原因，見「版本號」 | 一部分有，見對照表 |
| `you` | 等你的事，見下面「`you`」；沒在等你是 null | 物件 | 可 | 會 | `kind`、`blocks_ai`、`other` 一部分有，見對照表；`since`、`unreadable` 的 `detail` 有；`asks` 第 2 關叫 AI 那層補；`choose` 的選項與後果第 2 關叫 AI 那層補 |
| `waits_for` | 在等什麼：`{jobs: [{id, title}], until}`，`jobs` 只列還沒結束的（做完、取消都算結束），`until` 是還沒到的排定時間或 null；`jobs` 都結束了、而且沒有還沒到的排定時間，就整個是 null（不給空的 `jobs` 加已經過了的時間）。等的那件被取消時這件不在「在等」組，會停下等你（`you.other` 是 `after_cancelled`，見對照表），這裡照樣只列還沒結束的 | 物件 | 可 | 會 | 有 |
| `ai` | 背景 AI：`{running, last_output_at, run_started_at, doing}`，見下面「`ai`」 | 物件 | 否 | 不會 | `running`、`last_output_at` 資料檔有，組畫面資料那一關接；`run_started_at` 是每次執行那張表還沒結束那列的開始時間，同一關接；`doing` 第 2 關叫 AI 那層補 |
| `snooze` | 晚點提醒：`{until, on_news}`；沒按過是 null | 物件 | 可 | 不會 | 第 4 關網頁後端補 |
| `progress` | 進度格：`{track, at}`，見下面「`progress`」 | 物件 | 可 | 會 | 第 3 關步驟表格子標進度段後補 |
| `pr` | PR：`{number, state}`，`state` 是 `checking` 等檢查或等審、`mergeable` 可以合、`merged` 已合併、`draft` 草稿、`closed` 已關 | 物件 | 可 | 會 | 第 4 關開 PR 那件補 |
| `grants` | 授權：`{plan, merge, children_plan, children_merge}`，四個真假或 null（null＝還不知道）；後兩個只有指揮線有值，其他是 null | 物件 | 否 | 會 | 第 4 關網頁後端補；之前四個都給 null |
| `intended` | 原本想做（AI 寫，核准計畫那一刻存下） | 字串 | 可 | 會 | 第 2 關叫 AI 那層補 |
| `delivered` | 做出了（AI 寫，收尾時寫） | 字串 | 可 | 會 | 第 2 關叫 AI 那層補 |
| `dropped_reason` | 放棄的原因（使用者寫的） | 字串 | 可 | 會 | 有 |
| `seen_at` | 使用者上次看這件的時間 | 時間 | 可 | 不會 | 第 4 關網頁後端補 |
| `touches_ui` | 要不要改畫面：true、false，null＝還不知道；畫面拿來挑〔方向對…〕（B57）的字。取這件工作的資料 `ui`（開工作時給，或停下來補資料時補上），格式用規格的詞當欄位名 | 真假 | 可 | 會 | 有（步驟表宣告了 `ui` 這項資料時；沒宣告或還沒值是 null） |
| `approved_waiting_start` | 已核准、步驟表規定停一格等你按〔開始寫程式〕（B63）的工作是 true（目前是找書的工作）；這時 `state` 是 `not_started`，列右邊寫「等你按開始」。跟 foreman 的 `pending`（等前一件做完或等排定時間）不同 | 真假 | 否 | 會 | 第 3 關關卡加種類 |
| `merged_into` | 被併進哪件：`{id, title, at}`，`at` 是併進的時間；沒被併是 null。畫在放棄清單那列：「併進 → 那件（時間）」 | 物件 | 可 | 會 | 有：`id` 是這件記的被併進哪件，`title` 取被併進那件現在的標題，`at` 取被併掉這件自己的 `place_since` |
| `merged_in` | 併進來的：`[{id, title, at, original}]`，`original` 是被併那件建立時的標題與說明（原文）；沒有就是空陣列 | 陣列 | 否 | 會 | `id`、`title`、`at` 資料檔有、網頁後端組；`original` 的標題：沒改過就是現在的標題，改過取歷史第一筆 `retitled` 的 `from`；`original` 的說明資料檔沒存、還沒排 |
| `goal` | 掛到哪個目標：整包 `week.goals` 裡那個目標的 `id`；不掛是 null | 整數 | 可 | 不會 | 還沒排（週與目標的資料後端另做） |
| `review_pick` | 回顧選的去處：回顧中、或規劃中「上週沒選去處」那組，使用者選了哪個：`keep` 下週繼續（留在本週、下週照原本的進度做）、`later` 以後、`paused` 暫停、`dropped` 放棄；還沒選是 null，收工後清回 null；只有本週的工作能有值 | 代號 | 可 | 會 | 還沒排（週回顧的資料後端另做） |
| `buttons` | 這件的按鈕，見「按鈕」 | 物件 | 否 | 不會 | 第 4 關網頁後端補 |

**還拿不出來時給什麼**：不可 null 的欄位，後端還沒有來源時照這張給。後端補上來源就照真的給，畫面不靠這些預設值做判斷。

| 欄位 | 先給什麼 |
|---|---|
| `changed_at` | 資料檔裡這件現在的更新時間 |
| `grants` | 四個都給 null |
| `ai` | `{running: null, last_output_at: null, run_started_at: null, doing: null}` |
| `buttons` | `{}`（一顆都不畫） |
| `approved_waiting_start` | false |
| `merged_in` | `[]` |

**「新的」怎麼判**（整列亮底）：由畫面判。`changed_at` 晚於「`seen_at` 與整包的 `last_seen_all_at` 較晚那個」就是新的；兩個都是 null 也算新的。

### 三個分類欄

**`place` 去處**（每件都有）：`undecided` 還沒決定、`later` 以後、`this_week` 本週、`paused` 暫停、`done` 做完、`dropped` 放棄。

新開的工作：使用者明說要做的，開出來就是 `this_week` 並直接開始；其他的是 `undecided`，等他按〔開始〕。子工作開出來跟著大工作：`this_week` 並直接開始。

去處跟 foreman 的工作狀態是兩樣東西，三條規矩讓它們不打架：

- 放棄（B23）在同一筆寫入裡做完四件事：取消工作、去處寫 `dropped`、寫放棄原因、版本號加一。併進（B31）同理，原因寫「併進：那件的標題」，`merged_into` 一起寫。
- 去處寫 `done` 只在狀態是做完時，而且只由週回顧收工寫。
- 去處存在工作狀態之外（那件讀不出來時還給得出），foreman 判斷下一步時把它當輸入讀進去，不另存一份。

**`state` 本週的哪一組**（只有 `this_week` 有值，其他去處是 null；唯一例外是讀不出來，不管去處都是 `failed`）：

| 代號 | 組 | 意思 |
|---|---|---|
| `not_started` | 還沒開始 | 這次進本週後還沒按過〔開始〕，或 `approved_waiting_start` 是 true（已核准、等你按〔開始寫程式〕） |
| `working` | 在做 | AI 在做，或指揮線在等子工作 |
| `waiting` | 在等 | 等別件做完或等排定的時間，看 `waits_for`；`waits_for` 是 null 時是要等的都好了、還沒被推下一步，畫面寫「馬上接著走」（等的那件被取消時，最晚下一輪巡查就停下等你，改看 `you`） |
| `needs_you` | 等你 | 看 `you.kind` |
| `snoozed` | 晚點提醒 | 原本在等你、使用者按了〔晚點提醒〕；`you` 照樣有值 |
| `failed` | 等你組裡的失敗了、讀不出來 | 看 `you.kind` 是 `failed` 還是 `unreadable` |
| `finished` | 做完 | 做完了，週回顧收工前還留在本週 |
| `ai_gone` | 在做組，但 AI 沒在跑 | 狀態是在做，做事的 AI 已經不在；列上給〔重新開始〕 |

分組、排序由畫面做：同一組裡怎麼排、依主線分組時怎麼分，都是畫面的事。

**`you.kind` 等你的哪一類**：規格第 8 節十三類，照這個順序由上到下排，再加一個 `other`（第三欄是「沒處理 AI 就做不下去」）：

| 代號 | 類別 | 擋住 AI |
|---|---|---|
| `choose` | 選一個 | 是 |
| `confirm_direction` | 方向確認 | 是 |
| `approve_plan` | 核准計畫 | 是 |
| `missing_fact` | 補資料 | 是 |
| `mockup` | 看示意圖 | 是 |
| `first_take` | 看初步看法 | 是 |
| `child_cancelled` | 子工作被取消 | 是 |
| `failed` | 失敗了 | 是 |
| `unreadable` | 讀不出來 | 不知道 |
| `revision` | 改版報告：只用來排等你組的位置，不會出現在工作的 `you.kind`；資料放整包的 `revisions` | 否 |
| `merge` | 合併 | 否 |
| `report` | 看回報 | 否 |
| `by_hand` | 要你親手做（合併後本機沒更新也歸這類） | 否 |
| `other` | foreman 有、規格沒畫面位置的，種類寫在 `you.other` | 看情況 |

`other` 現在有兩種：`gate_unknown`、`after_cancelled`。`gate_unknown` 是關卡沒標是哪一種；`after_cancelled` 是開始前要等的工作有被取消（放棄或併進別件），這件還沒開始就停下等你：核准（現在只有指令 `job approve`）＝現在就從第一格開始（其他還在等的、時間沒到的一併不等），不然就放棄它。之後 foreman 再多出規格沒畫的停下原因，也先放這裡。畫面沒有專屬畫法時，列上寫「等你處理」加種類，給〔看摘要〕。

改版報告不是一件工作（沒有主線、進度格、〔晚點提醒〕）：畫面排等你組時，把整包 `revisions` 的每一筆插在讀不出來與合併之間。

### `you`

| 欄位 | 型別 | 意思 |
|---|---|---|
| `kind` | 代號 | 上表之一（`revision` 除外） |
| `blocks_ai` | 真假或 null | 這件事沒處理，AI 是不是做不下去；null＝不知道（讀不出來）。選一個時 AI 程式可能還在、停在那題等，所以這時 `ai.running` 可能同時是 true |
| `since` | 時間或 null | 從什麼時候開始等你；畫面算「等了多久」 |
| `asks` | 字串或 null | 它在問什麼（AI 寫）；null 時畫面寫「AI 在等你，按〔看摘要〕」 |
| `other` | 代號或 null | `kind` 是 `other` 時的種類，其他時候 null |
| `more` | 代號陣列 | 同一件還有哪幾類也在等你，照上表順序；沒有就是空陣列。列上只畫 `kind` 那一類 |
| `detail` | 物件或 null | 依類別不同，見下表 |

`you` 只在 `this_week` 有值，其他去處是 null；例外是 `unreadable`，不管去處都給。

`detail` 依類別：

| `kind` | `detail` |
|---|---|
| `choose` | `{questions: [{id, text, options: [{key, text, outcome, recommended}], due}]}`；`outcome` 是選了會怎樣（AI 寫，沒有是 null）、`recommended` 真假；`due` 是 `{at, default, undoable}` 或 null：`at` 時間前不回，`undoable` 為 true 就照 `default`（選項的 `key`）做，false 只提醒、等到使用者回為止 |
| `failed` | `{how, raw, pr_draft}`；`how` 是 `not_passed`（這一格不過、沒得退）或 `not_finished`（這一格沒做完：逾時、出錯）；`raw` 是原文；`pr_draft` 是 PR 草稿號或 null |
| `unreadable` | `{raw}`：讀到的錯誤原文 |
| `missing_fact` | `{fact, type, why}`：`fact` 是缺的資料名；`type` 是值的種類 `bool`、`int`、`string`（取步驟表那項資料的種類，字跟 foreman 的一樣）；`why` 是為什麼要問（AI 寫），null 時畫面只寫「要你補一項：<fact>」。問句本身照舊放 `you.asks` |
| `child_cancelled` | `{count}`：幾件子工作被取消 |
| `by_hand` | `{items: [{n, text, done}], local_update}`：`items` 是要他做的清單，單件就一筆；`local_update` 是合併後本機沒更新時的 `{repo, raw}`（哪個 repo、更新被擋的錯誤原文），這時 `items` 是空陣列，其他時候是 null |
| `confirm_direction` | null：列上用 `you.asks`；〔方向對…〕（B57）的字看這件工作的 `touches_ui` 挑 |
| 其他 | null |

### `ai`

`{running, last_output_at, run_started_at, doing}`：`running` 是 true＝做事的 AI 程式還在、false＝不在（停著等你、還沒開始、做完，或該在卻不在＝`ai_gone`）、null＝不知道（後端還沒查到，或這件讀不出來）。在跑的是程式格子時 `running` 是 true（控制程式自己在做，不看 AI）；AI 格子看工人：借出去、期限還沒到是 true，期限過了或確認不在是 false，還沒派出去是 null；`last_output_at` 是背景 AI 最後一次有輸出的時間（這件所有執行裡最晚的那次，重新開始後新一輪還沒輸出時是上一輪的）；`run_started_at` 是這一輪什麼時候開始（還沒結束那次執行的開始時間，沒有在跑的執行是 null）；畫面拿這兩個取比較晚的那個算「40 分鐘沒動」，剛按〔開始寫程式〕或〔重新開始〕時寫「0 分鐘沒動」，不會拿上一輪的時間寫成「8 小時沒動」；`doing` 是一句現在在做什麼（AI 寫），null 時畫面寫標題。

### `snooze`

`{until, on_news}`：`until` 是跳回來的時間；`on_news` 為 true 時是「有新動靜再說」，這時 `until` 是 null。擋住 AI 的類別只會有時間。

### `progress`

`{track, at}`：`track` 是 `work`（一般工作五格：計畫・核准・實作・審查・合併）或 `topic`（討論線三格：查資料・初步看法・定結論）；`at` 是走到第幾格，從 0 算。目前那格的顏色由畫面依 `state` 上色。

### 例子

```json
{ "id": 412, "version": 7, "changed_at": 1796773200000,
  "title": "搜尋結果加上庫存", "project": "findmybook", "stream": "找書",
  "moved_from": null, "kind": "work", "parent": null, "children": null, "created_at": 1796515200000,
  "place": "this_week", "place_since": 1796688000000, "state": "needs_you",
  "you": { "kind": "approve_plan", "blocks_ai": true, "since": 1796770800000,
           "asks": "計畫寫好了：庫存從門市系統每小時抓一次，要核准嗎？",
           "other": null, "more": [], "detail": null },
  "waits_for": null,
  "ai": { "running": false, "last_output_at": 1796770700000, "run_started_at": null, "doing": null },
  "snooze": null, "progress": { "track": "work", "at": 1 }, "pr": null,
  "grants": { "plan": false, "merge": false, "children_plan": null, "children_merge": null },
  "intended": null, "delivered": null, "dropped_reason": null, "seen_at": null,
  "touches_ui": false, "approved_waiting_start": false, "merged_into": null, "merged_in": [],
  "buttons": { "B10": { "can": true }, "B11": { "can": true },
               "B14": { "can": true, "check": { "plan": "9f2c41d0", "review": "a01b77e3" } } } }
```

## 每週功能

規劃中、回顧中、早會稿、左欄的本週目標與件數用的資料，放在整包的 `week`、`standup`、`notes`、`checks` 四欄；每件工作另有 `goal`（掛到哪個目標）、`review_pick`（回顧選的去處）兩欄，見「一件工作」。這幾樣的按鈕放在哪，見「按鈕」那節的「按鈕放在哪」。

後端還沒產這四欄時：`week`、`standup` 給 null，`notes`、`checks` 給空陣列；畫面照「沒有資料」畫（例如早會稿寫「今天的還沒寫好」）。

### 週與目標

`week` 是這週：

| 欄位 | 型別 | 意思 |
|---|---|---|
| `start` | 時間 | 這週第一天 00:00（台北時間）；畫面寫成「12/7～12/11」 |
| `end` | 時間 | 這週最後一天 00:00（台北時間） |
| `goals` | 陣列 | 本週目標，照順序，每個 `{id, text}`：`id` 是整數編號（工作的 `goal` 指到它）、`text` 是目標那句；沒有是空陣列 |
| `done_before` | 陣列 | 過去幾週每週做完幾件（整數），新的在前，最多 3 筆；畫面算平均。沒有是空陣列 |
| `summary` | 字串或 null | 本週摘要：系統先寫好，使用者改過就是改過的；回顧中以外可以是 null |
| `leftover` | 陣列 | 上週沒做回顧、規劃中要補選去處的工作編號（整數），都是本週的工作；選了的照樣留在清單裡（選了什麼看那件的 `review_pick`）；沒有是空陣列。規劃中畫成「上週沒選去處」那組 |
| `nudge` | 代號或 null | 今天該亮哪個入口：`plan` 週規劃、`review` 週回顧；都不用是 null |

### 早會稿

`standup` 是今天這份早會稿（AI 每天早上寫一份）：

| 欄位 | 型別 | 意思 |
|---|---|---|
| `id` | 整數 | 這份稿的編號 |
| `at` | 時間 | 寫好的時候 |
| `lines` | 陣列 | 每句一筆 `{n, stream, part, job, text, dropped}`，照稿裡的順序：`n` 是這份稿裡第幾句（從 1 起，按鈕送出時放在 `input.line`）、`stream` 是主線名（字串，沒有主線寫專案名）、`part` 是哪一段：`done` 昨天做完、`doing` 現在在做、`you` 今天等我處理；`job` 是講的那件工作的編號（整數或 null）、`text` 是這句（AI 寫，使用者改過就是改過的）、`dropped` 是真假：按過〔不放〕就是 true |

畫面依 `stream` 分段（照第一次出現的順序），段內照 `done`、`doing`、`you` 三小段排，`dropped` 是 true 的不畫、也不進〔複製〕出來的字。

### 記下的事

`notes` 每則一筆：頁頂〔記下〕存的一句、你說過還沒說定的話、主線底下記著還沒開成工作的事。

| 欄位 | 型別 | 意思 |
|---|---|---|
| `id` | 整數 | 編號；按鈕送出時放在 `input.note`（〔就照現在這樣〕放在 `input.said`） |
| `source` | 代號 | 從哪來：`mine` 你按〔記下〕記的、`said` 你說過還沒說定的話、`stream` 主線底下記著還沒開成工作的事 |
| `text` | 字串 | 那一句（原文） |
| `at` | 時間 | 記下的時間 |
| `stream` | 字串或 null | 屬於哪條主線；不知道是 null |
| `guess` | 物件或 null | AI 猜這則要併進哪件 `{id, title}`；沒猜是 null |
| `buttons` | 物件 | 這則的按鈕（B48、B53），寫法見「按鈕」 |

### 檢討與試行

`checks` 每筆一項：每週檢討整理出的流程改進建議，或記錄期中的新擋下試行（系統新加一條擋住某種動作的規則，先只記錄、不真的擋的那段期間）。

| 欄位 | 型別 | 意思 |
|---|---|---|
| `id` | 整數 | 編號；按鈕送出時檢討建議放在 `input.item`、試行規則放在 `input.rule` |
| `kind` | 代號 | 哪種：`suggestion` 檢討建議、`rule` 新擋下試行 |
| `title` | 字串 | 一句標題（AI 寫） |
| `text` | 字串 | 說明（AI 寫） |
| `since` | 時間 | 什麼時候出的 |
| `until` | 時間或 null | 試行記錄到哪天；檢討建議是 null |
| `actions` | 代號陣列 | 試行規則現在能做的 B47 動作名（動作表裡的名字），畫面照這個順序各畫一顆；檢討建議是空陣列 |
| `buttons` | 物件 | 這筆的按鈕（B27、B47、B54），寫法見「按鈕」；有 B47 時 `actions` 不能是空的 |

## 左欄清單

左欄回報、每日整理、考題、可以上的課四項，以及回報底下「每天的早會稿」那頁用的資料，放在整包的 `reports`、`digest`、`quizzes`、`courses`、`standups_past` 五欄。左欄的件數是點開後第一個分頁的列數，畫面照這幾欄自己數；每日整理一天上百則，內文不放整包，點開才向後端要（見「點開面板時向後端要什麼、回什麼」）。

後端還沒產這五欄時：`digest` 給 null，其他給空陣列。整包連那一欄都沒有時，畫面左欄那一項不寫數、按了寫「還沒接上」。

### 回報

`reports` 每則一筆：背景工作寫給你的回報，以及系統通知（例如「背景被拒 2 件」）。

| 欄位 | 型別 | 意思 |
|---|---|---|
| `id` | 整數 | 編號；〔看完了〕的 `check.report` 放它（後端放好，畫面原樣送回）；點開全文用 `api/panel?report=<編號>` |
| `job` | 物件或 null | 哪件工作寫的 `{id, title}`；系統通知是 null |
| `stream` | 字串或 null | 屬於哪條主線；系統通知或不知道是 null |
| `title` | 字串 | 一句標題（AI 寫） |
| `gist` | 字串或 null | 一句重點（AI 寫）；沒寫是 null |
| `at` | 時間 | 寫好的時候 |
| `seen` | 真假 | 按過〔看完了〕沒 |
| `buttons` | 物件 | 這則的〔看完了〕（B27）：有所屬工作的送 `report_seen`、系統通知送 `notice_seen`；看過的不列；寫法見「按鈕」 |

清單分頁：「還沒看」是 `seen` 是 false 的，「看過的」是其餘的，第三頁「每天的早會稿」見「過去的早會稿」。等你組「看回報」那件身上的〔看完了〕（那件的 `buttons.B27`）指到同一則：它的 `check.report` 要是這份 `reports` 裡某則的 `id`，那則的 `job.id` 是這件、`seen` 是 false。

### 每日整理

`digest` 只帶最新那天：

| 欄位 | 型別 | 意思 |
|---|---|---|
| `date` | 字串 | 那天的日期（台北時間，寫成 `2026-12-09`）；點開用 `api/panel?digest=<日期>` |
| `count` | 整數 | 那天幾則 |
| `seen` | 真假 | 那天的整理點開看過沒；false 時左欄加黃點 |

每則的內容與反應按鈕在面板裡，見「每日整理那天」。

### 考題

`quizzes` 每題一筆：工作收尾時附的理解題，用自己的話答，AI 判對錯。

| 欄位 | 型別 | 意思 |
|---|---|---|
| `id` | 整數 | 編號；考題按鈕的 `check.quiz` 放它 |
| `job` | 物件 | 哪件工作附的 `{id, title}`；題目一定屬於某件工作 |
| `question` | 字串 | 題目（AI 寫） |
| `at` | 時間 | 出題的時候 |
| `state` | 代號 | 到哪一步：`open` 還沒答、`judging` 答了在等 AI 判、`retry` 判了沒全對要再答、`done` 答完（答對、看了答案或先不考都算） |
| `tries` | 陣列 | 答過的每一次，舊的在前，每次 `{answer, verdict, note}`：`answer` 是你寫的；`verdict` 是 `right` 對、`wrong` 錯、`partly` 對一半；`note` 是 AI 判的一句（字串或 null） |
| `hint` | 字串或 null | 沒全對時 AI 給的提示 |
| `answer` | 字串或 null | 參考答案：按過〔不會，看答案〕或答對之後才有 |
| `buttons` | 物件 | 這題的〔送出〕〔不會，看答案〕〔先不考〕（B28）；答完的不列；寫法見「按鈕」 |

清單分頁：「還沒答」是 `state` 不是 `done` 的，「答完的」是其餘的。工作身上的考題按鈕（那件的 `buttons.B28`）指到同一題：它的 `check.quiz` 要是這份 `quizzes` 裡某題的 `id`，那題的 `job.id` 是這件、`state` 不是 `done`。

### 可以上的課

`courses` 每門一筆（一個專案一門）：

| 欄位 | 型別 | 意思 |
|---|---|---|
| `id` | 整數 | 編號 |
| `name` | 字串 | 課名（專案名） |
| `state` | 代號 | 哪一種：`none` 還沒開課、`incomplete` 第一次還沒做完、`error` 進度讀不到、`ok` 上課中 |
| `done` | 整數或 null | 上完幾課；`ok` 以外是 null |
| `total` | 整數或 null | 共幾課；`ok` 以外是 null |
| `next` | 物件或 null | 下一課 `{no, title}`：`no` 第幾課；都上完或 `ok` 以外是 null |
| `due` | 整數或 null | 今天要複考幾題；`ok` 以外是 null |
| `missing` | 整數或 null | 第一次還缺幾項；`incomplete` 以外是 null |
| `why` | 字串或 null | 讀不到的原因原文；`error` 以外是 null |
| `cmd` | 字串 | 上課指令：貼到新的 Claude 分頁就開始上課 |
| `notes` | 字串 | 這門課的筆記放在哪（路徑原文） |
| `notes_exists` | 真假 | 筆記資料夾在不在；不在時畫面不畫〔複製筆記位置〕 |

〔複製上課指令〕〔複製筆記位置〕只在畫面上把字放進剪貼簿，不送後端。

### 過去的早會稿

`standups_past` 每份一筆，最近 14 天、不含今天，新的在前：

| 欄位 | 型別 | 意思 |
|---|---|---|
| `id` | 整數 | 那份稿的編號；點開全文用 `api/panel?standup=<編號>` |
| `date` | 字串 | 那天的日期（台北時間，寫成 `2026-12-08`） |
| `count` | 整數 | 那份幾句（不算拿掉的） |

## 版本號

`version` 就是 foreman 資料檔裡這件工作的版本號。按會改東西的按鈕時要把它送回去；後端發現跟現在的不一樣，就回「畫面過期」，不照做。這樣畫面上看到的跟後端真正的狀態不一樣時，按下去不會做錯事。

**會讓它加一的**：工作的狀態變了（foreman 往下走一格、停下等你、做完）、去處變了、授權變了、AI 問了一題或一題被答掉、標題或主線改了、回顧選的去處（`review_pick`）改了。回顧選的去處算在內，是因為〔收工〕（B45）靠每件的版本號發現別的分頁改過選擇。

**不讓它加一的六個欄位**：

| 欄位 | 為什麼 |
|---|---|
| `ai.last_output_at` | AI 每輸出一次就變，跟著加一的話畫面永遠過期 |
| `ai.doing` | 同上，每做完一輪就重寫 |
| `ai.running` | AI 不在了不該讓〔重新開始〕被擋成畫面過期 |
| `snooze` | 使用者自己的提醒，不影響工作 |
| `seen_at` | 使用者看過哪些，不影響工作；整包的 `last_seen_all_at` 也一樣 |
| `goal` | 掛到哪個目標不影響工作怎麼走 |

`ai.run_started_at` 不在這張表：它只在新一輪開始時變，那時工作的狀態也跟著變，版本號本來就會加一。

後端要把這六樣存在版本號管不到的地方，改它們不走加版本號的那條寫入。`state` 每次產資料時現算：AI 不在了 `state` 變成 `ai_gone`，但版本號不變。

代價：在跑的工作每走一格版本號就加一，剛好那一刻按的人會看到「畫面過期」，重新整理再按。

## 按鈕

`buttons` 是物件，鍵是規格編號（`"B14"`）：

| 寫法 | 畫面 |
|---|---|
| 沒列 | 不畫 |
| `{"can": true}` | 畫成能按 |
| `{"can": true, "check": {…}}` | 能按；送出時把 `check` 原樣送回 |
| `{"can": false, "why": "…"}` | 畫成停用，旁邊用 `why` 組一句為什麼 |

`check` 是後端放的比對值（計畫指紋、PR 號、題目與選項原文、示意圖版號這類），畫面不解讀、不改、原樣送回；後端收到時比對，對不上回「畫面過期」。

`why` 第一版：

| 代號 | 意思 |
|---|---|
| `not_now` | 這件現在的狀態不收這個動作 |
| `finished` | 這件已經做完或放棄 |
| `in_progress` | 這件有別的動作還在做 |
| `needs_pick` | 還有沒選去處的（頁面層的 B41 全部開始、B45 收工） |
| `checks_running` | 檢查還沒跑完（例如合併） |

不認得的 `why`：寫「現在不能按」加代號。

**按鈕放在哪**：整包的 `buttons` 放頁面層的（B01、B06、B08、B40～B43、B45、B46、B68、B69）；每件工作的 `buttons` 放那件的（B35、B44 這類）；記下的事每則的 `buttons` 放 B48、B53；檢討與試行每筆的 `buttons` 放 B27（檢討建議）、B47、B54；回報每則的 `buttons` 放 B27；考題每題的 `buttons` 放 B28；每日整理每則（面板裡的 `items`）的 `buttons` 放 B49、B54。記下的事、檢討與試行、系統通知那種回報、每日整理送出時 `job`、`version` 是 null，跟頁面層一樣；有所屬工作的回報與考題送出時帶那件的 `job`、`version`（動作表版本號寫「加一」），畫面到整包的 `jobs` 找那件，找不到就送 null，後端回畫面過期。

**哪幾件有選去處的 B44**：回顧中本週還沒做完的每件、規劃中 `week.leftover` 的每件，`buttons` 都要有 B44（能不能按照常寫）；其他工作（平常模式的每件、回顧中做完的、規劃中不在 `leftover` 的）都不列 B44。畫面看有沒有 B44 決定要不要畫〔下週繼續〕〔以後〕〔暫停〕〔放棄〕那排，「還有 N 件沒選」也照同一個範圍數。

每顆按鈕的動作名、`check` 放什麼、`input` 收什麼、退不退得掉，見下一節「每顆按鈕的動作」。

## 每顆按鈕的動作

會改東西的按鈕，每按一下送一個**動作**。動作名是後端與之後的指令列認的名字，畫面送出時放在 `action`；要改名照「改這份格式時」的規矩升版本。一列是一顆按鈕的一個動作：一顆按鈕上有好幾個選擇的（例如新工作那排〔本週做〕〔以後〕〔併進…〕〔放棄〕都是 B31），每個選擇一列；同一個動作也可以被好幾顆按鈕用（〔本週做〕〔回本週〕〔→ 本週〕都是 `place_this_week`），每顆各一列。後端照動作名做事，並查這個動作是不是那顆按鈕的。

「退」「兩次」照《版面規格》第 9 節（2026-12-09 版）抄，動作照《資料欄位清單》第 3 節；規格沒說用哪顆還原的寫「規格沒寫」，「退」不是三級之一、或規格沒有這一列的寫「規格沒定」。同一顆再操作一次就回得去的（再改一次字、再選一次）直接寫。

| 欄 | 寫什麼 |
|---|---|
| 按鈕 | 編號加規格上的字；規格沒編號的動作寫在它旁邊那顆的編號下，註明「規格沒編號」 |
| 動作 | 動作名 |
| 退 | 可＝有另一顆能還原；難＝沒有還原鈕、或會派出背景 AI、送出訊息；不可＝合併、收線；—＝不動工作；規格沒定 |
| 兩次 | 是＝要按兩次確認；否；規格沒定 |
| 還原與備註 | 「可」用哪顆還原，或「規格沒寫」；規格括號裡的條件 |
| 版本號 | 成功後這件的 `version`：加一、不變（括號寫為什麼）、看情況、—（頁面層，`job` 是 null） |
| check | 後端放在這顆按鈕 `check` 裡的欄名，畫面原樣送回；— 是沒有（送 null） |
| input | 畫面送出時 `input` 帶的欄名；— 是沒有（送 null） |
| 範例 | 「有」＝假資料裡有按了成功的例子；「等…」＝那類資料還不在這份格式，等它進來再補 |

| 按鈕 | 動作 | 退 | 兩次 | 還原與備註 | 版本號 | check | input | 範例 |
|---|---|---|---|---|---|---|---|---|
| B01 記下 | `note_add` | 可 | 否 | B48 刪掉 | — | — | `{text}` | 有 |
| B06 改 | `standup_edit` | 可 | 否 | 再改一次 | — | — | `{line, text}` | 有 |
| B06 不放 | `standup_drop_line` | 可 | 否 | 規格沒寫 | — | — | `{line}` | 有 |
| B08 全部看過 | `seen_all` | — | 否 | 不動工作 | — | — | — | 有 |
| B11 晚點提醒 | `snooze_set` | 可 | 否 | 規格沒寫用哪顆（《資料欄位清單》有「拿回來」，見下一列） | 不變（`snooze` 不讓版本號加一） | — | `{until, on_news}` | 有 |
| B11 旁「拿回來」（規格沒編號） | `snooze_clear` | 規格沒定 | 規格沒定 | 規格沒寫 | 不變（同上） | — | — | 有 |
| B12 選項 | `question_answer` | 難 | 否 | — | 加一 | `{question, text}` | `{key}` | 有 |
| B13 再討論 | `question_rediscuss` | 可 | 否 | 規格沒寫用哪顆（《資料欄位清單》有取消的動作，這裡送 `on: false`） | 不變（題目沒被答掉） | `{question}` | `{on}` | 有 |
| B14 核准 | `plan_approve` | 難 | 是 | — | 加一 | `{plan, review}` | — | 有 |
| B15 計畫審過就直接做 | `plan_pass` | 可 | 否 | 同一顆取消勾 | 加一 | — | `{on}` | 有 |
| B16 子線計畫審過就直接做 | `children_plan_pass` | 可 | 否 | 同一顆取消勾 | 加一 | — | `{on}` | 有 |
| B17 示意圖可以 | `mockup_accept` | 難 | 否 | — | 加一 | `{mockup}` | — | 有 |
| B18 送意見 | `mockup_comment` | 難 | 否 | — | 加一 | `{mockup}` | `{text}` | 有 |
| B19 確定同意 | `take_accept` | 不可 | 是 | — | 加一 | `{take}` | — | 有 |
| B20 提意見 | `take_comment` | 難 | 否 | — | 加一 | `{take}` | `{text}` | 有 |
| B21 重試 | `job_retry` | 難 | 否 | — | 加一 | — | — | 有 |
| B22 暫停 | `place_pause` | 可 | 否 | B38 回本週 | 加一 | — | — | 有 |
| B23 放棄 | `place_drop` | 難 | 是 | 兩次：預設，可改；子工作被取消面板的〔放棄整件〕也是它 | 加一 | — | `{reason}` | 有 |
| B24 合併 | `pr_merge` | 不可 | 是 | 〔不等它，照樣合併〕規格沒編號，這次不寫 | 加一 | `{pr, head}` | — | 有 |
| B25 先同意合併 | `pr_merge_agree` | 可 | 否 | 同一顆取消勾；已合的收不回 | 加一 | `{pr}` | `{on}` | 有 |
| B26 退回去修 | `pr_return` | 難 | 是 | — | 加一 | `{pr}` | `{reason}` | 有 |
| B27 看完了（看回報） | `report_seen` | 難 | 否 | — | 加一 | `{report}` | — | 有 |
| B27 看完了（檢討建議） | `suggestion_seen` | 難 | 否 | — | — | — | `{item}` | 有 |
| B27 看完了（系統通知） | `notice_seen` | 難 | 否 | 回報沒有所屬工作的那種 | — | `{report}` | — | 有 |
| B28 送出 | `quiz_answer` | 難 | 否 | — | 加一 | `{quiz}` | `{answer}` | 有 |
| B28 不會，看答案 | `quiz_reveal` | 難 | 否 | — | 加一 | `{quiz}` | — | 有 |
| B28 先不考 | `quiz_skip` | 難 | 否 | — | 加一 | `{quiz}` | — | 有 |
| B29 做好了 | `by_hand_done` | 難 | 否 | 單件、清單的一件（`n`）、合併後本機沒更新（`n` 是 null：後端重跑更新，失敗回做不了）都是它 | 加一 | — | `{n}` | 有 |
| B31 本週做 | `place_this_week` | 可 | 否 | 規格沒寫 | 加一 | — | `{know, depth}` | 有 |
| B31 以後 | `place_later` | 可 | 否 | 規格沒寫 | 加一 | — | `{know, depth}` | 有 |
| B31 併進… | `job_merge_into` | 可 | 否 | 10 秒內用 B66 復原；之後難 | 加一 | — | `{into, know, depth}` | 有 |
| B31 放棄 | `place_drop` | 難 | 否 | 規格這列寫否、B23 寫是，兩處寫的不一樣 | 加一 | — | `{reason, know, depth}` | 有 |
| B33 開始 | `job_start` | 難 | 否 | 按了各狀態會怎樣見表下 | 加一 | — | — | 有 |
| B34 重新開始 | `job_restart` | 難 | 否 | — | 不變（只有 `ai.running` 變了） | — | — | 有 |
| B35 掛到哪個目標 | `goal_assign` | 可 | 否 | 再選一次 | 不變（`goal` 不讓版本號加一） | — | `{goal}` | 有 |
| B37 送出 | `chat_send` | 難 | 否 | — | 看情況（AI 停著時送出會叫醒它、狀態變；在跑時不變） | — | `{text}` | 有 |
| B38 回本週 | `place_this_week` | 可 | 否 | 規格沒寫（B22 暫停只在失敗了面板與回顧中） | 加一 | — | — | 有 |
| B39 → 本週 | `place_this_week` | 可 | 否 | 規格沒寫 | 加一 | — | — | 有 |
| B40 先存著 | `week_plan_save` | 可 | 否 | 規格沒寫（〔週規劃〕沒編號） | — | — | — | 有 |
| B41 全部開始 | `week_start_all` | 難 | 否 | 規格寫「還沒開始組全部開工」；已核准、等你按〔開始寫程式〕的也在這組，也算；`check` 見表下 | — | `{jobs}` | — | 有 |
| B42 排好，先不開工 | `week_plan_done` | 可 | 否 | 規格沒寫 | — | — | — | 有 |
| B43 加上 | `goal_add` | 可 | 否 | B43 刪掉 | — | — | `{text}` | 有 |
| B43 刪掉 | `goal_remove` | 可 | 否 | 規格沒寫（加回來是新目標，原本掛的工作回不來） | — | — | `{goal}` | 有 |
| B43 改目標 | `goal_edit` | 可 | 否 | 再改一次 | — | — | `{goal, text}` | 有 |
| B44 下週繼續／以後／暫停 | `review_pick` | 可 | 否 | 收工前同一排改選 | 加一 | — | `{to}` | 有 |
| B44 放棄 | `review_pick` | 可 | 是 | 收工前同一排改選；原因同 B23 | 加一 | — | `{to, reason}` | 有 |
| B45 收工 | `week_review_close` | 難 | 否 | `check` 見表下；收工會把每件的 `review_pick` 清回 null，那幾件的版本號跟著加一 | — | `{jobs}` | — | 等「都選完了」的回顧資料（回顧那份的收工是停用的） |
| B46 本週摘要 | `week_summary_edit` | 可 | 否 | 再改一次 | — | — | `{text}` | 有 |
| B47 打開，開始擋 | `rule_enforce` | 規格沒定 | 否 | 規格沒寫 | — | — | `{rule}` | 有 |
| B47 再記錄 | `rule_observe_more` | 規格沒定 | 否 | 規格沒寫 | — | — | `{rule}` | 有 |
| B47 停掉 | `rule_retire` | 規格沒定 | 否 | 規格沒寫 | — | — | `{rule}` | 有 |
| B47 知道了 | `rule_ack` | 規格沒定 | 否 | 規格沒寫 | — | — | `{rule}` | 等試行規則 |
| B47 留著 | `rule_keep` | 規格沒定 | 否 | 規格沒寫 | — | — | `{rule}` | 等試行規則 |
| B47 恢復，照擋 | `rule_reenforce` | 規格沒定 | 否 | 規格沒寫 | — | — | `{rule}` | 等試行規則 |
| B47 開一條線改判法 | `rule_fix_line` | 規格沒定 | 否 | 規格沒寫 | — | — | `{rule}` | 等試行規則 |
| B48 變成工作 | `note_to_job` | 可 | 否 | 規格沒寫 | — | — | `{note}` | 有 |
| B48 併進… | `note_merge_into` | 可 | 否 | 規格沒寫 | — | — | `{note, into}` | 有 |
| B48 以後 | `note_later` | 可 | 否 | 規格沒寫 | — | — | `{note}` | 有 |
| B48 刪掉 | `note_delete` | 難 | 否 | — | — | — | `{note}` | 有 |
| B49 反應鈕 | `digest_react` | 規格沒定 | 否 | 規格寫「追加紀錄」；`reaction` 是按的那顆：`now` 現在就想試、`later` 有空再看、`useless` 沒用（三選一）、`fun` 有趣、`known` 早就知道了；同一顆再按一次是取消 | — | — | `{item, reaction}` | 有 |
| B51 併回 main | `main_merge_agree` | 不可 | 是 | 開跑前撤得掉，規格沒寫用哪顆（《資料欄位清單》有撤銷的動作，這裡送 `on: false`）；開跑後收不回 | 加一 | `{head}` | `{on}` | 有 |
| B52 自動併回開關 | `auto_main_merge` | 可 | 否 | 同一顆關掉；已合的收不回 | — | — | `{on}` | 等開關的值進格式 |
| B53 就照現在這樣 | `said_confirm` | 難 | 否 | — | — | — | `{said}` | 有 |
| B54 變成工作（檢討建議） | `suggestion_to_job` | 難 | 否 | — | — | — | `{item}` | 有 |
| B54 變成工作（每日整理） | `digest_to_job` | 難 | 否 | — | — | — | `{item}` | 有 |
| B55 子線審過就自己合 | `children_merge_pass` | 可 | 否 | 同一顆取消勾 | 加一 | — | `{on}` | 有 |
| B56 補模型 | `model_set` | 難 | 否 | — | 不變（工作沒有模型欄） | — | `{model}` | 有 |
| B57 方向對… | `direction_ok` | 難 | 否 | — | 加一 | `{direction}` | — | 有 |
| B58 改方向 | `direction_change` | 難 | 否 | — | 加一 | `{direction}` | `{text}` | 有 |
| B59 補資料 | `fact_give` | 難 | 否 | 數字格只收整數，不合回做不了 | 加一 | `{fact}` | `{value}` | 有 |
| B60 照樣做完剩下的 | `children_go_on` | 難 | 否 | — | 加一 | — | — | 有 |
| B61 判錯了，退回 | `upgrade_keep_old` | 難 | 否 | — | — | `{revision}` | `{job}` | 等改版報告每件內容 |
| B62 照這樣換 | `upgrade_apply` | 難 | 否 | — | — | `{revision}` | — | 等改版報告每件內容 |
| B63 開始寫程式 | `job_start` | 難 | 否 | — | 加一 | — | — | 有 |
| B66 復原（併進） | `job_merge_undo` | 可 | 否 | 規格沒寫；只在併進後 10 秒內有 | 加一 | — | — | 有 |
| B67 拿不準時的做法 | `upgrade_pick` | 可 | 否 | 〔照這樣換〕之前同一排改選 | — | `{revision}` | `{job, choice}` | 等改版報告每件內容 |
| B68 週規劃（規格沒編號，格式先編） | `week_plan_open` | 可 | 否 | B40 先存著 | — | — | — | 有 |
| B69 週回顧（規格沒編號，格式先編） | `week_review_open` | 規格沒定 | 否 | 回顧中只有〔收工〕離得開 | — | — | — | 有 |

「版本號」寫「加一」的，都是「版本號」那節會讓它加一的改動之一（狀態、去處、授權、問一題或答掉一題、標題或主線、回顧選的去處）；「看情況」的，畫面照回來的 `job` 換掉那列就好，不要自己算。`check` 的值畫面不解讀；B61、B62、B67 的 `revision` 是整包 `revisions` 那份報告的 `id`。B31 的 `know`、`depth` 送哪些值還沒定，假資料裡的值是舉例（示意圖上的選項字）。

**規格有、還沒編號也還沒動作的按鈕**：〔⋯〕選單裡的改去處。它會改資料，但規格沒給編號、《資料欄位清單》也沒有動作，所以這裡不編動作名；畫面先不畫會送出的版本。左欄的〔週規劃〕〔週回顧〕格式先編成 B68、B69（見動作表）：平常模式整包的 `buttons` 列這兩顆；已經在規劃中、回顧中時不列（左欄把現在那個模式框起來，按了不送）。這條形狀檢查還沒守，後端照這句給。

**一次動很多件的頁面層按鈕**（B41 全部開始、B45 收工）：頁面層送出時 `job`、`version` 是 null，畫面舊了也會照做，可能動到使用者沒看到的新工作。所以這兩顆的 `check` 放 `{jobs: [{id, version}, …]}`：B41 是「還沒開始」組（`state` 是 `not_started`）的每一件，B45 是本週（`place` 是 `this_week`）的每一件。後端任何一件版本號對不上、或多了少了一件，就回畫面過期（`current_version` 是 null）。按鈕停用時照「按鈕」那節不帶 `check`。

**〔開始〕（B33）按了各狀態會怎樣**：「還沒開始」組裡的工作，foreman 內部可能停在不同地方。畫面看得到的結果：

| 按之前 foreman 內部停在哪 | 按了之後畫面看到 |
|---|---|
| 從沒開始過 | 在做（`working`） |
| 從沒開始過，要等的還沒做完或排定時間還沒到 | 在等（`waiting`）；都好了巡查自己推，進在做 |
| 從沒開始過，要等的有被取消 | 先在等（`waiting`），最晚下一輪巡查停下等你（`other`＋`after_cancelled`） |
| 移出本週前停在等你 | 回到等你組，`you` 照原本的；只記「按過開始」 |
| 移出本週時正在跑、被停掉 | 在做，從被打斷那一格重做 |
| 正在判斷下一格 | 在做 |

這六列在 foreman 內部依序是：`pending`（要等的都好了才送開始並往下走；還要等或有被取消的只記按過開始，交給巡查）、`waiting_you` 與 `waiting_children`（只記按過開始，狀態不動）、`halted`（從那一格重做，第幾次進這一格不變）、`ready`（往下走）。

foreman 內部怎麼做，以控制程式那邊的定案為準；定案跟這張表不同時改這張表。

## 送出與回應

按下會改東西的按鈕，送：

```json
{ "format": 3, "button": "B14", "action": "plan_approve", "job": 412, "version": 7,
  "check": { "plan": "9f2c41d0", "review": "a01b77e3" }, "input": null }
```

`action` 是「每顆按鈕的動作」表裡的動作名，要是那顆按鈕的動作之一；沒帶或對不上，回做不了、`reason` 是 `failed`，`raw` 寫哪顆按鈕送了哪個動作。`job`、`version` 是那件工作的；頁面層的按鈕兩個都是 null。`check` 照 `buttons` 給的原樣送；沒給就是 null。`input` 是使用者填的東西（選的選項、寫的原因），沒有就是 null。不要加時間戳之類每次不一樣的欄位，否則防連按失效。

**防連按**：兩邊各擋一層。畫面：按下後到收到回應前，那顆按鈕停用。後端：送出內容一模一樣（同一顆按鈕、同一個動作、同一件、同一個版本號、同樣的 `check` 與 `input`）而且上一次還在做，等它做完回同一個結果；上一次成功了，從回應那刻起 5 秒內再收到一模一樣的，也回同一個成功，不再做一次。失敗的不記，馬上可以重按。過了 5 秒照常處理。這 5 秒內同一件工作有任何別的寫入（頁面層按鈕：任何一件有寫入），就清掉那筆記錄，再來的照常處理：例如〔晚點提醒〕選了又拿回來、5 秒內再選同一個時間，這是真的再選一次，不能被吞掉。

為什麼要記 5 秒：寫入一筆只要幾毫秒，連按第二下到的時候第一下早就做完了；只擋「還在做」的話，第二下會被當成新的一次，使用者先看到「完成」又看到「畫面過期」，不帶版本號的頁面層按鈕（例如 B01 記下）還會真的記兩筆。兩個分頁 5 秒內送一模一樣的內容也算同一次，這是刻意的。

回應五種，外加斷線：

| 情況 | 回應 | 畫面 |
|---|---|---|
| 成功 | `{format, ok: true, job}`；`job` 是這件工作的新樣子，頁面層按鈕是 null | 按鈕旁寫「完成」，用新的 `job` 換掉那一列；頁面層按鈕重抓整包 |
| 畫面過期 | `{format, ok: false, error: "stale", current_version}` | 「沒成功：畫面過期，重新整理再按」。版本號或 `check` 對不上都是這個；`current_version` 是現在的版本號，頁面層按鈕是 null |
| 沒配對 | `{format, ok: false, error: "not_paired"}` | 「沒成功：這個瀏覽器的配對失效了，在頁頂輸入配對碼後再按」。清掉這次送出時帶的那把鑰匙（存著的已經換成別把就不清），打開頁頂的配對列，會改東西的按鈕全停用；見「配對」那節。清完先重抓一次整包：存著的是別的分頁剛配好的新鑰匙、重抓回來已配對，就不開配對列，那顆改寫「沒成功：這次沒送出，配對剛換過，再按一次」 |
| 做不了 | `{format, ok: false, error: "refused", reason, raw}` | 「沒成功：」加 `reason` 組的一句；`raw` 是原文，失敗了的時候一起顯示 |
| 後端出錯 | `{format, ok: false, error: "server", raw}` | 「沒成功：後端出錯」加原文。寫入本身失敗時回這個 |
| 斷線 | 沒有回應（連不上或逾時） | 「沒成功：連不上，這次可能沒送到」；不自動重送 |

### 配對

使用者在頁頂的配對列輸入後端起來時印在終端機的 8 位數字，換一把鑰匙存在這個瀏覽器；之後送按鈕、讀整包都帶著它，後端才收會改東西的按鈕。配對碼只給使用者自己的瀏覽器用（終端機印碼時寫「不要貼給 Claude」），擋的是 session 自己打開網頁替使用者按核准、合併。做法照 now：鑰匙存在瀏覽器、後端重開就要重配、一組碼只配一個瀏覽器、猜錯太多次關閉。

送 `POST api/pair`，內容 `{ "code": "12345678" }`：

| 結果 | 回應 | 畫面寫什麼 |
|---|---|---|
| 配好了 | `{format, ok: true, key, boot}`；`key` 是鑰匙，`boot` 是後端這次開機的編號 | 鑰匙與開機編號存進瀏覽器（localStorage），重抓整包；配對列收掉，頁頂右邊寫「已配對」 |
| 碼不對 | `{format, ok: false, error: "bad_code"}` | 「沒成功：配對碼不對，看打開網頁那個終端機印的 8 位數」 |
| 這組用過了 | `{format, ok: false, error: "code_used"}` | 「沒成功：這組配對碼已經配過別的瀏覽器，要再配就重開後端換一組」 |
| 猜錯太多次 | `{format, ok: false, error: "locked"}` | 「沒成功：配對碼猜錯太多次，配對已關閉，重開後端會換一組」 |
| 斷線 | 沒有回應 | 「沒成功：連不上，這次可能沒送到」 |

```json
{ "format": 3, "ok": true, "key": "k-3f9a…", "boot": "b-20261214-01" }
```

- 配好之後送按鈕（`api/press`）與讀整包都帶標頭 `X-Now-Key: <鑰匙>`。
- 整包的 `boot` 跟瀏覽器存的開機編號不一樣，就把存的鑰匙丟掉（後端重開過，舊鑰匙沒用了），回到沒配對。
- 送按鈕收到 `not_paired` 時，只清這次送出時帶的那把；存著的已經換成別把（另一個分頁剛配好）就不清。
- `buttons_open` 是 false 時畫面不出輸入格，照舊寫「網頁按鈕沒開」：按鈕沒開，配了也按不動。
- 配對列預設打開；頁頂的 B03 切換打開或收起（字跟著變〔輸入配對碼〕〔收起配對碼〕）。

### 做不了

`reason` 五種：

| `reason` | 意思 |
|---|---|
| `not_now` | 這件現在的狀態不收這個動作 |
| `finished` | 這件已經做完或放棄 |
| `in_progress` | 這件有別的動作還在做 |
| `buttons_off` | 後端的網頁按鈕沒開 |
| `failed` | foreman 照步驟表算出來做不了，原因在 `raw` |

foreman 拒絕一個動作時的原因怎麼對（資料檔本身的錯見下一節）：

| foreman 拒絕的原因 | 回應 |
|---|---|
| `Finished`（已經做完或取消） | `refused`，`reason` 是 `finished` |
| `NotNow`（現在的狀態不收） | `refused`，`reason` 是 `not_now` |
| `StaleRun`（帶的執行編號跟現在的不一樣） | `stale`。網頁不帶執行編號，只會在後端內部轉換時遇到，照畫面過期回 |
| `WrongFact`（補的資料不是缺的那個或型別不對） | `refused`，`reason` 是 `failed`，`raw` 寫原文 |
| `BadGiven`（開工作時給的資料跟表不合） | `refused`，`reason` 是 `failed`，`raw` 寫原文 |
| `TableBroken`（表跟工作對不上） | `refused`，`reason` 是 `failed`，`raw` 寫原文 |

### 資料檔出錯時

foreman 讀寫資料檔的錯，每一種對到畫面收到什麼：

| 資料檔的錯 | 什麼時候 | 畫面收到 |
|---|---|---|
| `Locked` | 後端起來時，已經有另一支程式在寫這個資料檔 | 後端起不來，畫面照「連不上」 |
| `TooNew`、`NotCurrent` | 資料檔的結構跟後端程式的版本對不上 | 回不出整包，畫面照「連不上」 |
| `BadSnapshot`、`NoSuchSnapshot`、`BadState` | 某一件工作讀不回來 | 產整包時：那一件的 `you.kind` 是 `unreadable`，其他工作照常（見對照表第一列）；按鈕寫入時遇到：`refused`，`reason` 是 `failed`，`raw` 寫原文 |
| `BadGiven`、`NoSuchJob`、`EmptyProject` | 開新工作時給的東西不對（資料不合表、要等的工作不存在、專案空白），或按鈕指到的工作不存在（〔併進…〕選的那件不存在也是這一種，編號是那件的） | `refused`，`reason` 是 `failed`，`raw` 寫原文 |
| `BadMergeTarget` | 〔併進…〕選的那件不能併：是自己，或那件已經放棄 | `refused`，`reason` 是 `failed`，`raw` 寫原文 |
| `NotPublished` | 開新工作用的步驟表不是登記的現行版或試用版（表發布過之後，開工作用的那份要等於其中一版） | `refused`，`reason` 是 `failed`，`raw` 寫原文 |
| `Table` | 發布步驟表、取消試用不收（還沒有現行版就發試用版、試用版跟現行版一樣、沒有試用版可取消） | 畫面收不到：發布步驟表現在只有指令，網頁要等接上控制程式那一關 |
| `Stale` | 按鈕帶來的版本號跟現在的不一樣 | `stale`，`current_version` 用錯誤裡帶的現在版本號 |
| `Refused` | foreman 照步驟表算，這個動作現在不收 | 依裡面的拒絕原因，照「做不了」那節的表回 |
| `NoSuchEffect` | 巡查要把一筆要做的事標成做完，那一筆不在（只有繞過程式刪了資料才會） | 畫面收不到：只在巡查裡出現，巡查記下來、不再理那一筆 |
| `Closed` | 寫入的執行緒已經結束 | `server` |
| `Db`、`Io` | 資料庫或讀寫檔出錯 | 產整包時遇到：回不出整包，畫面照「連不上」；按鈕寫入時遇到：`server` |
| `NoReply`、`Inbox` | 指令拿不到寫入權、改從通道交給控制程式寫時：送出後沒等到回覆，或控制程式不收 | 畫面收不到：網頁後端在控制程式裡，直接交給寫入的執行緒，不走通道 |

## 點開面板時向後端要什麼、回什麼

首頁那一包只放列上畫得出來的東西；按〔看摘要〕（B10）打開右側面板時，畫面再向後端要這件的面板內容（改版報告那列的〔看摘要〕要的是那份報告的面板），按產出裡的〔打開〕（B65）再要那個檔。讀面板與讀檔都不改東西，不用配對、不看 `buttons_open`；連不上時畫面不去要，面板直接寫連不上。

| 要什麼 | 網址 | 成功回 |
|---|---|---|
| 一件工作的面板 | `GET api/panel?job=<編號>` | `{format, ok: true, panel}`，`panel` 見「面板的欄位」 |
| 一份改版報告的面板 | `GET api/panel?revision=<編號>` | `{format, ok: true, revision_panel}`，見「改版報告面板」 |
| 一則回報的全文 | `GET api/panel?report=<編號>` | `{format, ok: true, report_panel}`，見「回報全文」 |
| 某天的每日整理 | `GET api/panel?digest=<日期>` | `{format, ok: true, digest_panel}`，見「每日整理那天」 |
| 過去某天的早會稿 | `GET api/panel?standup=<編號>` | `{format, ok: true, standup}`，形狀跟整包的 `standup` 一樣（見「早會稿」） |
| 產出資料夾裡的一個檔 | `GET api/file?job=<編號>&name=<檔名>` | 見「讀產出的檔」 |

`job`、`revision`、`report`、`digest`、`standup` 只給一個；給了好幾個照這個順序取第一個。找不到那件、那份或那個檔回 `{format, ok: false, error: "not_found", raw}`；後端出錯照「送出與回應」的 `server`。畫面收到這兩種都在面板裡寫「拿不到這件的內容：」接原因，旁邊給〔再試一次〕；不自動重試。

### 面板的欄位

一件工作的 `panel`：每個欄位一定在，沒有值寫 `null`（不省略）。面板的分頁照值畫：摘要一定有，其他只在值不是 `null` 時出現（`chat` 是空陣列也出現，表示還沒講過話）。

| 欄位 | 型別 | 意思 |
|---|---|---|
| `summary` | 物件 | 摘要分頁要的、首頁那包沒有的句子，見「面板的摘要」 |
| `plan` | 物件或 null | 計畫全文 `{text, sha}`：`text` 原文、`sha` 那一版的指紋 |
| `review` | 物件或 null | 審查全文 `{text, sha}` |
| `mockup` | 物件或 null | 示意圖 `{n, images}`：`n` 第幾版，`images` 每張 `{name, url, w, h}`（`url` 見下面「圖的網址」） |
| `outputs` | 物件或 null | 產出資料夾 `{dir, files}`：`dir` 資料夾路徑原文，`files` 每個檔 `{name, kind, size, rows, modified_at}`；`kind` 是 `text`、`table`、`image`、`other`，`size` 位元組數，`rows` 表格的列數（不是表格是 null），`modified_at` 時間 |
| `chat` | 陣列或 null | 對話 `[{who, at, text}]`：`who` 是 `ai` 或 `you`，`at` 時間，舊的在上；這件沒有對話可看是 null |

長文（計畫、審查、回報、檔案內容）都是原文，畫面照原樣顯示、不排版。

**圖的網址**（示意圖的 `url`、讀檔回的圖）：同站的相對網址，不帶開頭的 `/`、不帶 `..`，由後端自己在 `api/` 底下給圖（例如 `api/file?job=416&name=圖.png&raw=1`，網址怎麼排由後端定）。畫面只收 `api/` 開頭的網址，開發用的假資料另收 `fixtures/` 開頭；其他網址那張圖不畫，寫「這張圖的網址不對」。

### 面板的摘要

`summary` 的欄位一定都在，沒有就寫 `null`。字串都是 AI 寫的句子，畫面原樣顯示。在問什麼、原本想做、做出了、錯誤原文已經在首頁那包的 `you.asks`、`intended`、`delivered`、`you.detail`，這裡不重給。

| 欄位 | 型別 | 意思 |
|---|---|---|
| `want` | 字串或 null | 你要的：方向確認時 AI 讀到的需求；核准計畫時 `intended` 還是 null，畫面拿它當「原本想做」 |
| `how` | 陣列或 null | 怎麼做（或打算怎麼做），一步一個字串 |
| `not_doing` | 字串或 null | 不做什麼 |
| `review_note` | 字串或 null | 審查一句：審了幾輪、還剩什麼 |
| `outcome` | 字串或 null | 做完你會看到什麼 |
| `changes` | 字串或 null | 改了什麼（合併前） |
| `checks` | 字串或 null | 檢查跑了什麼、結果（合併前） |
| `context` | 字串或 null | 選一個的背景 |
| `take` | 字串或 null | 初步看法全文 |
| `report` | 字串或 null | 回報全文 |
| `cancelled` | 陣列或 null | 被取消的子工作 `[{id, title, at, by, reason}]`：`by` 是 `you` 你放棄的或 `ai` 失敗後停掉的，`reason` 原因原文 |
| `others` | 物件或 null | 其他子工作 `{done, total}`：做完幾件、共幾件 |
| `steps` | 陣列或 null | 合併後本機沒更新時你要做的，一步一個字串 |

### 改版報告面板

`revision_panel` 是 `{items, cells, buttons}`。`items` 每件做到一半、要換到新版的工作一筆；`cells` 是新舊兩版的格子 `{old: [{name, mark}], new: [{name, mark}]}`，`mark` 是 `changed` 改了、`added` 新加、`removed` 拿掉或 `null`；`buttons` 放整份的〔照這樣換〕（B62），寫法跟工作的 `buttons` 一樣。

| 欄位 | 型別 | 意思 |
|---|---|---|
| `job` | 整數 | 哪件工作 |
| `title` | 字串 | 那件的標題 |
| `state` | 代號 | 那件現在的 `state`（畫圖示用） |
| `old_cell` | 字串 | 舊版停在哪一格 |
| `new_cell` | 字串 | 換到新版是哪一格；`move_back` 時是退到哪格 |
| `ai` | 字串 | AI 怎麼判的一句 |
| `verdict` | 代號 | `keep_old` 照舊做完、`move_on` 換新版接著走、`move_back` 換新版退回某格重做、`unsure` 拿不準 |
| `choices` | 陣列 | 拿不準時 AI 列的做法 `[{key, text}]`；其他時候空陣列 |
| `picked` | 字串或 null | 拿不準時你選了哪個 `key` |
| `settled` | 真假 | 已在舊版走完或合併，不用換 |
| `kept_old` | 真假 | 你已經按〔判錯了，退回〕，留在舊版走完 |
| `buttons` | 物件 | 這件的〔判錯了，退回〕（B61）、拿不準時的做法（B67） |

### 回報全文

`report_panel` 是 `{text}`：回報全文原文，畫面照原樣顯示。

### 每日整理那天

`digest_panel` 是 `{date, days, items}`：`date` 是這天的日期；`days` 是有整理的日期（新的在前，最多 7 天，含這天），畫面畫成分頁；`items` 是這天的每一則：

| 欄位 | 型別 | 意思 |
|---|---|---|
| `id` | 整數 | 編號；按鈕送出時放在 `input.item` |
| `title` | 字串 | 標題 |
| `source` | 字串 | 從哪來（網站或類別名原文） |
| `text` | 字串 | 一句重點（AI 寫） |
| `url` | 字串或 null | 原文網址；畫面只當字顯示，不做成連結 |
| `reaction` | 代號或 null | 你按的時機：`now` 現在就想試、`later` 有空再看、`useless` 沒用；沒按是 null |
| `fun` | 真假 | 按了〔有趣〕 |
| `known` | 真假 | 按了〔早就知道了〕 |
| `taken` | 物件或 null | 按〔變成工作〕開出的那件 `{id, title}`；沒有是 null |
| `buttons` | 物件 | 這則的反應鈕（B49）與〔變成工作〕（B54）；寫法見「按鈕」 |

### 讀產出的檔

`GET api/file?job=<編號>&name=<檔名>` 只讀那件工作自己的產出資料夾：`name` 要是那件 `outputs.files` 列出的某個檔名原字（產出資料夾裡直接的一個檔），其他一律回 `not_found`（含 `/`、`\`、`..`、空字串）。

- 文字與表格：`{format, ok: true, kind: "text", text, cut}`：只給前 204,800 位元組（截在完整的字之後，不切壞一個字），`cut` 是有沒有截掉。
- 圖：`{format, ok: true, kind: "image", url}`：`url` 見「圖的網址」，畫面放進 `<img>`。
- 其他：`not_found`，`raw` 寫「這種檔不在網頁上開」。

### 面板的假資料

`web/fixtures/panels/<情境>.json` 一份情境一個檔：`{format, scenario, jobs, revisions, files, reports, digests, standups}`。`jobs` 鍵是工作編號、值是 `panel`；`revisions` 鍵是改版報告編號、值是 `revision_panel`；`files` 鍵是「編號/檔名」、值是讀檔的回應；`reports` 鍵是回報編號、值是 `report_panel`；`digests` 鍵是日期、值是 `digest_panel`；`standups` 鍵是早會稿編號、值是 `standup`。那份情境裡有〔看摘要〕的工作每件一筆，整包 `reports` 每則、`standups_past` 每份一筆，`digest` 那天與它的 `days` 每天一筆。`offline`（連不上）與 `many`（件數接近真實）不放：前者畫面不去要，後者演「拿不到這件的內容」。示意圖與產出的圖放 `web/fixtures/panels/img/`。

每份面板假資料的欄位照上面幾張表，由 `web/tests/panels.test.mjs` 讀這份說明檢查；寫成 `{a, b}` 的巢狀寫法是那支測試裡抄的第二份，這裡改了寫法那支測試也要跟著改。

## foreman 的情況對到哪

後端把 foreman 內部的狀態換成畫面的 `place`、`state`、`you`，照這張表。左欄是 foreman 內部的名字與條件（`Status` 八種、`Why` 五種、資料檔讀不回來的錯）。

怎麼讀：

- **由上往下取第一列對得上的**，所以順序就是優先序。
- 一格一個值；`*`＝照這件原本的值（什麼都對得上）；`—`＝沒有值（`you` 是 null，或那格不適用）。
- 「擋 AI」是 `you.blocks_ai`：是＝true、否＝false、null＝不知道。
- 「現在拿得出嗎」：「有」＝現在的資料檔就分得出這種情況；其他寫要等哪一關補。
- 「情境」是哪一份假資料裡有這種工作（見「假資料」）。
- 同一件有好幾類在等你（例如之後看回報有了來源，一件停在核准計畫的工作同時有一份回報沒看）：取上面第一列（這例是核准計畫），其他類放進 `you.more`（這例是 `["report"]`）。停下等你時 foreman 會換一個新的執行編號，之前執行問的題不算「這次執行」，所以停在關卡時不會同時有選一個。

| foreman 內部 | place | state | you.kind | other | 擋 AI | 現在拿得出嗎 | 情境 |
|---|---|---|---|---|---|---|---|
| 讀不回來：`BadSnapshot`、`NoSuchSnapshot`、`BadState` | * | failed | unreadable | — | null | 有 | trouble |
| `cancelled` | dropped | — | — | — | — | 有 | normal |
| 還沒有來源：合併後本機沒更新（不管狀態是不是做完） | this_week | needs_you | by_hand | — | 否 | 還沒排 | trouble |
| `done`，週回顧收工後 | done | — | — | — | — | 每週規劃回顧那段 | review |
| 不在本週（任何狀態） | * | — | — | — | — | 有 | normal |
| 本週、這次進本週後沒按過開始（任何狀態；做到一半被移出本週的 `halted` 一定在這列或上一列） | this_week | not_started | — | — | — | 有 | normal |
| 任一種等你＋晚點提醒 | this_week | snoozed | * | * | * | 第 4 關網頁後端 | normal |
| `running`＋這次執行有沒答的題（題目記的執行編號等於狀態裡現在的編號） | this_week | needs_you | choose | — | 是 | 有題目；選項第 2 關叫 AI 那層補 | normal |
| `waiting_you`＋`gate`，關卡標核准計畫 | this_week | needs_you | approve_plan | — | 是 | 第 3 關關卡加種類 | normal |
| `waiting_you`＋`gate`，關卡標看示意圖 | this_week | needs_you | mockup | — | 是 | 第 3 關關卡加種類 | normal |
| `waiting_you`＋`gate`，關卡標看初步看法 | this_week | needs_you | first_take | — | 是 | 第 3 關關卡加種類 | review |
| `waiting_you`＋`gate`，關卡標合併 | this_week | needs_you | merge | — | 否 | 第 3 關關卡加種類 | normal |
| `waiting_you`＋`gate`，關卡標等你按開始（`approved_waiting_start` 是 true） | this_week | not_started | — | — | — | 第 3 關關卡加種類 | normal |
| `waiting_you`＋`gate`，關卡標方向確認 | this_week | needs_you | confirm_direction | — | 是 | 第 3 關關卡加種類 | trouble |
| `waiting_you`＋`gate`，關卡沒標種類 | this_week | needs_you | other | gate_unknown | 是 | 有 | trouble |
| `waiting_you`＋`failed` | this_week | failed | failed | — | 是 | 有 | trouble |
| `waiting_you`＋`broken` | this_week | failed | failed | — | 是 | 有 | trouble |
| `waiting_you`＋`missing_fact` | this_week | needs_you | missing_fact | — | 是 | 有 | trouble |
| `waiting_you`＋`child_cancelled` | this_week | needs_you | child_cancelled | — | 是 | 有 | trouble |
| `waiting_you`＋`after_cancelled`（開始前要等的工作被取消） | this_week | needs_you | other | after_cancelled | 是 | 有 | trouble |
| `running`，做事的 AI 已經不在 | this_week | ai_gone | — | — | — | 資料檔有，組畫面資料那一關接 | trouble |
| `ready`、`running`（AI 在） | this_week | working | — | — | — | 有 | normal |
| `waiting_children` | this_week | working | — | — | — | 有 | normal |
| `pending`，按過開始、還沒輪到（要等的還沒結束、時間還沒到，或已經可以走但還沒被推下一步） | this_week | waiting | — | — | — | 有 | normal |
| `done`，週回顧還沒收工 | this_week | finished | — | — | — | 有（收工前去處是本週，收工後才寫做完） | normal |
| 還沒有來源：看回報 | this_week | needs_you | report | — | 否 | 還沒排 | normal |
| 還沒有來源：要你親手做 | this_week | needs_you | by_hand | — | 否 | 還沒排 | normal |

補充：

- `failed` 的 `detail.how`：`failed` 那列是 `not_passed`，`broken` 那列是 `not_finished`。
- 讀不回來是「`state` 只在本週有值」的唯一例外，一律 `failed`；這時後端只給直接存在資料檔表上的欄位（編號、版本號、標題、專案、去處這類），要從工作狀態算的（`progress`、`waits_for`、`ai` 裡的值）給 null。做完、取消的工作不讀回步驟表（它們不會再等你、也不收任何回應），所以凍結的步驟表壞了或不見時照樣讀得出來；只有存的狀態本身壞了才讀不回來。
- 「還沒有來源」那三列是規格有、foreman 還沒有對應情況的；先在假資料裡有，畫面照畫。合併後本機沒更新那列放在 `done` 兩列前面：那件可能已經做完，放在後面會先被 `done` 那列對走。
- 改版報告不是工作，不在這張表；見「一包首頁資料」的 `revisions`。
- 「合併後本機沒更新」的工作，由偵測到這件事的程式另做一筆專用寫入把去處改回本週（帶版本號比對、版本號加一；做完的工作也改，不走一般的換去處，那條不收做完的工作），所以讀的時候存的去處就是本週，畫面上的去處跟存的不會兩樣。加偵測來源的改動要補一支測試守這條。

## 假資料

`web/fixtures/` 每種情境一份，畫面先拿它們畫，截圖才穩定。每份最外層：

| 欄位 | 意思 |
|---|---|
| `format` | `3` |
| `scenario` | 情境名，跟檔名一樣 |
| `about` | 一句這份在演什麼 |
| `now` | 假的「現在」時間，畫面算「等了多久」用它，不用真的時鐘 |
| `transport` | `up` 連得上、`down` 連不上 |
| `snapshot` | 一包首頁資料，見「一包首頁資料」 |
| `replies` | 按鈕送出與回應的例子：`[{button, job, sent, reply}]`，`sent` 是送出內容；沒有就是空陣列。「每顆按鈕的動作」表「範例」寫「有」的動作，成功的例子放在那件工作所在的那份 |

| 情境 | 演什麼 |
|---|---|
| `normal` | 平常的一天：對照表標 normal 的每一種各一件，加上還沒決定、以後、暫停、放棄幾件 |
| `planning` | 規劃中：多幾件還沒決定與以後等著拉進本週、記下的事、上週沒選去處的還有一件沒選（所以〔全部開始〕停用） |
| `planning-ready` | 規劃中、上週沒選去處的都選完了：〔全部開始〕能按 |
| `review` | 回顧中：做完與沒做完各幾件（含一件指揮線底下的子工作）、一件討論線在等你看初步看法、有沒選去處的（所以〔收工〕停用）、檢討建議與試行規則各一筆 |
| `trouble` | 出問題：對照表標 trouble 的每一種各一件，加一件 PR 還在檢查，加上換版沒換成與一筆系統提醒 |
| `act-replies` | 按了按鈕會收到的每種回應各一筆，做不了的每種原因各一筆；各動作按了成功的例子在其他情境檔 |
| `unpaired` | 這個瀏覽器還沒配對：`paired` 是 false，會改東西的按鈕都畫成停用 |
| `offline` | 連不上後端：`transport` 是 `down`，手上那包停在 3 分鐘前 |
| `many` | 件數接近真實：做完、以後各上百件，加上本週每一種情況，試捲動與分組（件數只寫在產生程式裡） |

假資料裡的編號、標題、時間都是編的。
`many` 是程式造的，不要手改：改了造法照「改這份格式時」最後一條重產。

每份假資料的每個欄位、型別、代號，以及這份說明明寫的連帶規則（例如 `state` 只在本週有值、停用的按鈕要寫原因），由 `crates/foreman/tests/web_fixtures_shape.rs` 照這份說明逐件檢查。

## 改這份格式時

- 加欄位、加代號：直接加，`format` 不動；畫面遇到不認得的照「共同寫法」的通用寫法畫。
- 改名、拿掉欄位、改意思：`format` 加一，兩邊一起改。這條沒有程式能判斷「意思變了」，靠審查看。
- 版本紀錄：
  - 2：等你改成十三類（方向確認、補資料、子工作被取消從 `other` 改成自己的代號）；加改版報告 `revisions` 與 `touches_ui`、`approved_waiting_start`、`merged_into`、`merged_in` 四個工作欄位；防連按、`children`、`waits_for` 改了意思。
  - 3：送出多帶 `action`（見「每顆按鈕的動作」）；防連按多比動作；`revisions` 的 `id` 定成放在 `check`。
- foreman 多一種狀態、停下原因、拒絕原因或資料檔的錯：`crates/foreman/tests/web_format.rs` 會紅，回來補對照表與「做不了」那節。
- 改了假資料或對照表：同一支測試會查對照表每一列在它寫的情境檔裡，至少有一件工作的 place、state、you.kind、other、擋 AI 五格對得上。第一欄的內部條件測試看不到，所以結果五格一樣的幾組（`failed` 與 `broken`、`ready` 與 `waiting_children`、收工後與不在本週、核准後等你按開始與本週沒按過開始、合併後本機沒更新與還沒有來源的要你親手做）測試分不出來，要靠審查；其中新加的兩組另由 `fixtures_show_every_new_row` 查假資料裡有那種工作。
- 加欄位、加代號、改句子的寫法：`crates/foreman/tests/web_fixtures_shape.rs` 從這份說明讀欄位表、代號與按鈕清單來查假資料，假資料沒跟上就紅；寫成句子的巢狀物件（`{a, b}` 那種）是測試裡抄的第二份，說明改了寫法那支測試也會紅，回來跟著改。
- `web/fixtures/many.json` 是程式造的：改了造法、件數或格式，跑 `FOREMAN_WRITE_FIXTURES=1 cargo test --locked -p foreman --test web_fixtures_many` 重寫它，再一起提交。
