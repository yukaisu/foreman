//! 指令入口：用法說明與子指令分派。放在程式庫而不是 `main.rs`，是因為測試用的「下一版」執行檔
//! （`tests/next_version/next.rs`）要跑同一套指令，不能抄第二份。

use crate::exit;
use std::ffi::OsString;

pub const USAGE: &str = "用法：
  foreman table check <步驟表.toml>   查一份步驟表合不合格，合格就列出每一格
  foreman table walk <步驟表.toml> [--given 名字=值]… [--set 名字=值]… [--fail 格子=次數]… [--reject 格子=次數]…
                                      用一件假工作照表從頭走到尾，印出每一步；不碰資料檔
  foreman table publish <步驟表.toml> --why <原因> [--trial]
                                      把這份登記成表的現行版；帶 --trial 登記成試用版（只給點名的新工作用）。
                                      試用版的那份不帶 --trial 再發一次＝轉正
  foreman table publish --shipped <表名>… --why <原因> [--trial]
                                      同上，內容拿這支程式自己附的那份，不用在 repo 裡；可以一次給好幾個表名
  foreman table drop-trial <表名> --why <原因>
                                      取消試用版；已經用它開的工作照它的版本走完
  foreman table list                  每張發布過的表：現行版、試用版與各自還沒結束的件數
  foreman table diff <表名> <舊版號> <新版號>
                                      兩版差在哪，與每件用舊版、還沒結束的工作照新版接著走會怎樣、可不可以
  foreman job new <步驟表.toml 或表名> [--trial] --project <專案> --title <標題> [--stream <主線>] [--sub <子專案>]
                  [--moved-from <舊線代號>] [--now] [--given 名字=值]…
                  [--after <編號>]… [--not-before <+30m、+2h、+1d 或 2026-12-10T09:00+08:00>]
                  [--under <統籌工作的編號>]
                  [--purpose <目標>] [--about <說明>] [--risk-why <風險為什麼這樣標>]
                  [--know <none|some|full>] [--depth <skip|gist|edit|deep>]
                  [--type <feature|fix|topic|measure|document>]
                  [--issue <GitHub 工作單的號碼或網址> | --no-issue] [--due <2027-01-08>]
                                      開一件工作；開出來停著，還沒決定哪週做；帶 --now 直接放本週並開始。
                                      給表名用登記的現行版，加 --trial 用試用版；表發布過之後，給檔案時內容要跟
                                      現行版或試用版一樣
                                      --after、--not-before 是開始前要等的：按過開始後等到了才真的開始
                                      --under 加在一件統籌工作底下（用 lead 表開的那種，要先開始）；專案照常自己寫，主線沒寫就跟著那件
                                      --stream 是掛在哪條主線。登記過主線（foreman mainline set）之後一定要有：沒寫就照專案帶，
                                      看不出來先不開、印出有哪些
                                      --sub 是分到哪個子專案（foreman subproject set 登記過才有）：沒寫就照標題括號裡的字分，
                                      分不出來而那個專案要自己選時先不開、印出有哪些；指揮線不收
                                      --purpose、--about 寫進每一格 AI 的題目；會跳過核准計畫的工作要給 --risk-why
                                      --know 是目前熟悉程度：none 不熟悉、some 略有了解、full 熟悉；--depth 是希望
                                      了解程度：skip 不需了解、gist 了解重點、edit 能自行修改、deep 完整掌握。都要跟 --now
                                      一起給。標 deep 的改程式工作，合併卡會附一份白話講解；不合併的工作
                                      （討論、量測、寫文件）只記下來，不會有講解。標 skip、gist 的，使用者
                                      在方向確認卡上按〔確認方向〕時一起勾上〔計畫審查通過後直接執行〕，計畫審過就往下做
                                      --type 是哪一種工作：feature 功能開發、fix 修正錯誤、topic 討論與選型、
                                      measure 量測與實驗、document 文件與視覺產出；沒給時，改程式的兩張表先看
                                      標題開頭（docs、feat、fix），看不出來才用步驟表寫的，表沒寫（量測與寫文件
                                      共用的 report）就一定要給。開好之後要改，到網頁改
                                      --issue 是對應的工作單，PR 合併後自動關；標題、目標、說明提到單號卻
                                      不用關時加 --no-issue，兩個都沒給就先不開；標題寫 Fix #12 這種會關單的字，
                                      關的又不是 --issue 那張，也不開。不會開 PR 的工作（討論、量測、寫文件）
                                      提到單號、標題寫這種字都照開，也不會關單
  foreman job start <編號> --seen <版本號>
                                      叫工作開始走（不在本週先移到本週）；版本號照 job show 印的抄
  foreman job approve <編號> --seen <版本號>
                                      在工作停著的關卡上核准；有 PR 的合併那關不收，到網頁按〔合併〕
                                      停在開著的子工作格時，底下的都結束了才收
  foreman job reject <編號> --seen <版本號> --note <原因>
                                      在關卡上退回：退到關卡寫的那一格，沒寫就取消整件
  foreman job retry <編號> --seen <版本號> [--send-back <一句話>]
                                      停在不過或沒做完時再試；停在檢查那格時再試＝你看過、這次放行
                                      帶 --send-back：停在程式格子沒做完時，把這句話帶給 AI、退回那格寫的退回那格重做
  foreman job give <編號> --seen <版本號> 名字=值
                                      停在缺資料時補上那一筆
  foreman job drop <編號> --seen <版本號> --reason <原因>
                                      放棄這件工作，一定要寫原因
  foreman job switch <編號> --seen <版本號> --to <版號> [--back-to <格子名>] --why <原因>
                                      把還沒結束的工作換到同一張表的另一版：照新版從同名的格子接著走，
                                      或帶 --back-to 退回新版那格重做；做不到的換法不收並說原因
  foreman job switch-back <編號> --seen <版本號> --why <原因>
                                      換過去之後還沒動過時，原樣換回換之前那一版
  foreman job attach <編號> --under <統籌工作編號> --seen <版本號> --why <原因>
                                      把已經開著的工作收到統籌工作底下；做到一半的照樣做下去，不會重來
  foreman job detach <編號> --seen <版本號> --why <原因>
                                      從統籌工作底下拿出來自己走；做到一半的照樣做下去，不會重來
  foreman job wait <編號> --seen <版本號> [--after <編號>]… [--not-after <編號>]… --why <原因>
                                      還沒開始的改要等誰：--after 多等哪件、--not-after 不等哪件，至少給一個，
                                      都可以給好幾次；排成互相等的不收
  foreman job hold-plan <編號> --seen <版本號> --why <原因>
                                      這件的計畫一定停下等使用者本人看過：〔計畫審查通過後直接執行〕〔做到好〕都過不了，
                                      風險低的一起改成高。只有三種該標：會把檢查或權限放鬆、
                                      超出目標或碰到說過不做的、會動到退不掉的東西
  foreman job hold-plan <編號> --seen <版本號> --off
                                      拿掉；只有使用者本人能拿掉
  foreman job edit <編號> [--purpose-file <檔>] [--about-file <檔>] [--clash-file <檔> --why <原因> --seen <版本號>]
                                      換掉目標、說明（至少給一樣，內容寫在檔裡）。不帶 --seen 只看：印改前改後、
                                      照舊目標寫好的有哪幾份、會不會被擋；帶了才寫。已經有方向、計畫這類寫好的，
                                      要用 --clash-file 附上哪裡對不上。計畫、完成條件不跟著動
  foreman job edit <編號> --stream <主線> [--why <原因> --seen <版本號>]
                                      改掛的主線，單獨下。不帶 --seen 只看改前改後；登記過主線之後只收登記過的名字
  foreman job edit <編號> --due <2027-01-08 或 無> --why <原因> --seen <版本號>
                                      改、拿掉（寫「無」）截止日，單獨下、一定要寫。已經過了的日期不收；
                                      工作本身不算有動靜，版本號不變
  foreman job conclusion-seen <編號> --n <第幾版> --said <使用者的原話>
                                      給編輯器裡的 AI 用的：停在看結論時，記下第幾版結論給使用者看過、他說了什麼。
                                      這不算收掉，也不算核准；結論重寫就要再給他看一次、再記一次
  foreman job press <編號> [<哪一顆> [--said <他打的整則> | --said-file <檔>] [--ticket <票>] [--note <補充>]]
                                      給前台編輯器分頁的 AI 用的：使用者親口說了，替他按核准、退回、合併、放棄、小修的〔開始〕。
                                      不給哪一顆列能按的；只給哪一顆是看（退回以外印現在這一版與票，放棄要帶 --note 寫原因）；
                                      帶他的話才送，控制程式核對過才按
  foreman job show <編號>             看工作放在哪、停在哪、每一步的經過、AI 被擋下過什麼
  foreman job criteria <編號> [--set <檔> --why <理由> --seen <版本號>]
                                      看完成條件現在第幾版與每一版的全文；帶 --set 附理由改成檔裡那份
                                      （一行一條）；還沒鎖時只在停在會鎖條件的關卡改得了，改的是草稿，
                                      核准時鎖成那一份。工人起的 AI 的環境裡下這個指令不收
  foreman job settle <件號> --done <怎麼做完的> | --drop <為什麼不用做> | --job <工作編號> [--said <使用者的原話>]
                                      登記一件剩下的事處理了；件號是 job show 每件最前面的數字，不是工作編號。
                                      全部登記完，停在收尾的工作自己結束
  foreman job take-back <件號> --why <理由>
                                      把登記錯、或 AI 劃錯的拿回來；原本那件已經結束就另開一件小修，停在〔開始〕
  foreman job blocks [<塊號>]         剩下的事一塊一塊看：不帶塊號列還沒談完的，帶了印那一塊每件的前因後果與建議
  foreman job split <件號>            把一件從那一塊拿出來自己一塊，之後新的剩事不會再放進來
  foreman job talk <塊號> --note <談到哪>
                                      記下這一塊談到哪，下次接著談；只留最後一次
  foreman job talk --job <編號> --note-file <檔> --seen <看過第幾份>
                                      記下這件工作在編輯器裡談到哪，下次接手先看到；每份都留。整行 job takeover 會印好
  foreman job said <編號> [--file <檔>]
                                      你對這件說過的話分成哪一種（定了、還在談、已經懂、要講透）與還沒分的；帶 --file 照那份檔分，
                                      一行一句，引的要是你說過的原話。還有還在談的，這件就不能合併
  foreman job settled <編號> [--file <檔>]
                                      你談定的事（分成定了的）各去了哪裡：寫回主線、只管這件、還沒交代；帶 --file
                                      照那份檔交代，一行一條，寫回的之後在那條主線查得到
  foreman job discuss <塊號> | --job <工作編號>
                                      給 AI 看的：怎麼帶你把那一塊剩下的事（或那件剛做完的工作）談完，接著印內容。
                                      首頁〔引導討論〕〔討論結果〕複製的就是這一句
  foreman job takeover <編號>         給編輯器裡的 AI 看的：接手一件工作要知道的全部（停在哪、怎麼帶你談、你說過的話、
                                      怎樣算做完、方向與計畫全文）。只讀，正在做的 AI 不會停
  foreman prevent list [--decided]    避免再犯：等你決定的每一筆與沒補答到的，次數多的在前；--decided 看已決定的
  foreman prevent show <筆號>         一筆的全文：這次發生了什麼與證據、以後哪裡會再犯、建議、每一次在哪裡發生
  foreman prevent discuss             給 AI 看的：怎麼帶你把整區一次審完，接著印每一筆。首頁〔帶我討論這幾筆〕複製的就是這一句
  foreman prevent add --file <檔>     把檔裡的每一筆送進來（舊看板的線收線時也走這裡）；同一份送第二次不會多，缺一樣就整份不收
  foreman prevent decide <筆號> --check [--project <專案>] [--mainline <主線>] | --rule <那一句> --at <project|all> [--project <專案>] [--mainline <主線>] | --no <理由> [--said <使用者的原話>]
                                      決定一筆：做成檢查（開一件工作）、寫成規則（一行、最多 200 字）、不要。
                                      編輯器裡的 AI 代你記的一定要附 --said；工作裡的 AI 下的一律不收
  foreman prevent back <筆號> [--said <使用者的原話>]
                                      把「不要」或每個專案都用得到的規則拿回來重新決定；還在做的，放棄那件工作就會回來
  foreman prevent merge <筆號> --into <筆號> [--said <使用者的原話>]
                                      漏併的併起來；編輯器裡的 AI 要併進已經決定過的那筆，一定要附 --said
  foreman prevent split <那一次的編號>
                                      併錯的拆開：那一次自己變成一筆；編號看 show 印的
  foreman prevent again <工作編號> | waive <工作編號> [--said <使用者的原話>]
                                      沒補答到的那件：再補答一次，或不用補
  foreman note discuss [--project <專案> | --no-project]
                                      給 AI 看的：怎麼帶你把那一組還沒開成工作的事一次看完，接著印每條的全文與出處；
                                      都不給印全部。面板每組的〔引導討論〕複製的就是這一句
  foreman note drop <號> --why <理由>  劃掉一條（網頁三天內拿得回來）
  foreman note open <號> --job <工作編號>
                                      記成開成哪件工作（剛開的或早就在做的）；只收還在清單上的
                                      工作裡的 AI 下的 drop、open 一律不收
  foreman upgrade show <改版工作編號> 看改版工作：AI 對每件舊工作的判斷與理由、換了沒、手動處理的現成指令
  foreman upgrade list                每件改版工作一行：表、換到第幾版、停在哪、各種結果幾件
  foreman upgrade pick <改版工作編號> <工作編號> <代號> --seen <改版工作的版本號>
                                      停在先看 AI 怎麼判時，替拿不準的那件選做法；核准時才照它換，核准前可以改選
  foreman upgrade undo <改版工作編號> <工作編號> --seen <那件的版本號> --why <原因>
                                      把這次改版換過的那件換回舊版、回到換之前停的那格；AI 在跑就先叫停
  foreman job list                    全部工作一件一行：去處、停在哪、專案、標題、版本號
  foreman job search <詞>… [--all] [--project <專案>]
                                      搜以前做過什麼：foreman 與舊看板的筆記、計畫、審查、對話、經過、每一步改了哪些檔
                                      與下了什麼指令、產出資料夾第一層，已結束的也搜。給好幾個詞時同一段全部都有才列；
                                      預設列最相關的 8 段、一件最多 2 段，--all 全列（含只中一部分詞的）。只讀。
                                      結束碼 0 有找到、1 沒找到、5 有來源讀不到（照樣印找到的）
  foreman job search --read <位置>    印搜到的那一份全文；位置照 job search 印的抄
  foreman stats [--weeks <幾週>] [--jobs]
                                      每週合併的工作：要你按幾次、AI 重做幾次、開始到合併多久、停下要人救幾件；只看。
                                      預設最近 4 週，--weeks 收 1～52；--jobs 每件再列一行
  foreman project set <專案> --path <repo> [--branch <主分支>] [--remote <網址> | --local]
                  [--checks <腳本> | --no-checks] [--pick <路徑,路徑>=<種類,種類>… | --no-pick]
                  [--ui-paths <路徑,路徑> | --no-ui] [--lessons <檔> | --no-lessons]
                  [--pr-title conventional | --no-pr-title] [--keep-running <路徑,路徑> | --no-keep-running]
                  [--only-you <路徑,路徑> | --no-only-you] [--merge-behind | --no-merge-behind]
                                      告訴控制程式這個專案的 repo 在哪（每個專案一次；同名的換掉）。沒給的從 repo 讀：
                                      主分支看 origin/HEAD，遠端看 origin；--local 表示不用遠端。工人起的 AI 下這個指令不收
                                      --pick web/=web：改到的都在這些路徑時只跑檢查腳本的這幾種，一個測試都沒跑到才全跑；沒登記就全跑
                                      --ui-paths web/：這些檔算畫面，改到就要拍改完的畫面；沒有畫面的專案寫 --no-ui
                                      --lessons <檔>：以前踩過的坑記在這份檔（在 repo 外面也行），寫方向、寫計畫、實作、審查的 AI 開工時拿得到一份
                                      --pr-title conventional：PR 標題由 AI 照「type(範圍): 描述」寫，程式查過才開 PR；沒登記就用工作標題
                                      --keep-running bin/：一直開著的程式放這裡，合併後更新你電腦上那份時不等它們跑完；其他 python、uv 程式照舊等
                                      --only-you 'hooks/,bin/wf*'：改到這些檔的工作一定停在合併，等你本人在網頁按；* 不跨資料夾。編輯器裡的 AI 只能加、不能減
                                      --merge-behind：按〔合併〕後主分支往前走、跟這件沒衝突時直接合，不先併主分支、不重等檢查。只收你本人下；換了 repo 會關掉
                                      --checks、--pick、--ui-paths、--lessons、--pr-title、--keep-running、--only-you、--merge-behind 沒給就沿用上次的。有檢查腳本的，登記好會自己開一件工作查它跑不跑得起來
  foreman project check <專案>        在全新的資料夾裡查一次套件裝不裝得起來、測試過不過；查過才開得了會改程式的工作
  foreman project auto-start <專案> --off
                                      程式從剩下的事自動開的小修，改回要等你按〔開始〕（沒動過的本來就要等；不收 --on）
  foreman project outputs [<專案> <資料夾> | <專案> --none]
                                      各專案新工作的產出（截圖、報告、示意圖）放哪：設了開在 <資料夾>/lines/<編號>-<短名>/，
                                      跟舊看板同一處；沒設放 run --outputs 那個資料夾底下。不帶參數列出來，--none 清掉。
                                      已經開好的產出資料夾不搬；設之前先試寫、試建硬連結，不行不收。工人起的 AI 下這個指令不收
  foreman project list [專案]         每個登記的專案一行；帶名字印那一個查到的每一項：缺什麼、怎麼補、跳過哪些測試
  foreman board show <看板資料夾> [--no-repo <專案名>] [--keep <舊代號,舊代號>]
                                      舊看板上還開著的每一條會搬成什麼、不搬的為什麼；只看，印出這張表的碼。
                                      --no-repo：沒有程式庫的工作用哪個專案名；--keep：點名的留在舊流程
  foreman board import <看板資料夾> --code <碼> [--no-repo <專案名>] [--keep <舊代號,舊代號>]
                                      照看過的那張表搬；碼對不上就不搬、重印。斷在一半再下一次會接著搬。不改舊看板
  foreman board undo [--code <碼>]    搬進來、還沒動過的整批放棄；不帶碼只印會退哪幾件
  foreman outputs show                舊的產出資料夾會搬到哪（專案設過產出位置的搬進那裡的 lines/，名字改成編號開頭）、
                                      不搬的為什麼；只看，印出這張清單的碼
  foreman outputs move --code <碼>    照看過的那張清單搬，舊位置留指到新位置的捷徑；碼對不上就不搬、重印。
                                      停在一半再下一次會接著做。工人起的 AI 下這個指令不收
  foreman outputs back <編號>         搬過的那件搬回原處（同一招反過來）。工人起的 AI 下這個指令不收
  foreman account                     每個訂閱帳號一行：5 小時與 7 天各用了幾成、幾點重算、停到幾點
  foreman account release <帳號>      放開撞額度停著的帳號（沒說幾點重算、或額度狀態沒見過的要人放開）；
                                      工人起的 AI 下這個指令不收
  foreman access accept               把這台電腦現在的登入鑰匙與開機自動執行記成你認得的，之後多了別的首頁會提醒；
                                      先列出來、等你打 yes 才記。只能在你自己的終端機下，控制程式沒開也能用
  foreman run --tables <步驟表資料夾> [--ledger <流水帳>] [--db <資料檔>] [--every <毫秒>] [--ai fake|claude]
              [--github fake|gh] [--ai-path-prepend <資料夾>] [--claude-every <毫秒>] [--web-port <埠>] [--outputs <資料夾>]
              [--github-poll-ms <毫秒>] [--gitleaks <路徑>] [--backups <資料夾>] [--digest <資料夾>]
              [--cswap <路徑>] [--board <資料夾>] [--model-rules off]
                                      在前景每秒巡一輪，有做事才印一行；Ctrl-C 做完這一輪就停
                                      --ai claude：AI 格子叫真的 Claude Code（要先登入；預設 fake 是測試用的假 AI），
                                      只用在這台機器驗過的版本，一個都沒有時網頁照開、AI 先不起，在背景驗（約 3 分半），過了自己接著做。
                                      開著時每 10 分鐘看一次版本，新版在背景驗、過了才換
                                      --ai-path-prepend：把這個資料夾排到 AI 找程式的最前面
                                      --claude-every：開著時每幾毫秒看一次版本（測試用，預設與上限都是 600000）
                                      開著時新面板在 http://127.0.0.1:7341/；--web-port 換一個埠，給 0 隨便挑空的
                                      --outputs：每件工作給你看的產出（截圖、報告、示意圖）放在這個資料夾底下，
                                      沒給放資料檔旁邊的 <資料檔名>-outputs/；起來時寫不進去就不啟動
                                      --github gh：推分支、開 PR、合併叫這台的 gh；預設 fake 是假 GitHub（遠端要是本機資料夾）
                                      --github-poll-ms：假 GitHub 每幾毫秒查一次（測試用，正式 15 秒；不能跟 --github gh 一起給）
                                      --gitleaks：推上 GitHub、開 PR 之前用這支 gitleaks（絕對路徑）查金鑰；沒給的話照開，
                                      但推送與開 PR 都會停下。換了 gitleaks 要重開控制程式
                                      --backups：資料檔每天自動備份一份到這個資料夾（完整路徑，要在另一顆硬碟才有用），留最新 30 份；
                                      沒給照開，但不會備份、首頁會提醒
                                      --digest：每天早上那份 AI 日報放在哪個資料夾（完整路徑），首頁的「每日整理」讀它、把按的反應寫回去；
                                      沒給照開，那一項寫「還沒接上」
                                      --cswap：每分鐘用這支 cswap（完整路徑）讀 7 天用量，超過每天進度時，等到條件的工作先不自己開始；
                                      沒給照開，但讀不到用量，等到條件的工作都不會自己開始，要你按
                                      --board：舊看板的資料夾（完整路徑）。工作編號（C1004 這種）接著它現在最大的號往下編，每發一號在那裡
                                      建一個同名的空資料夾佔號；資料檔在預設位置卻沒給時不編號，先用數字
                                      --model-rules off：不把控制程式自己寫的規則給 AI 的模型判斷看（只准用在測試環境的資料檔）
                                      --ledger：假的對外動作（fake-external）記在哪；沒給時走到那一格停下說要給
  foreman service install --tables <步驟表資料夾> [--db <資料檔>] [--name <名字>] [--runtime]
                          [--web-port <埠>] [--outputs <資料夾>] [--github fake|gh] [--ledger <流水帳>]
                          [--ai fake|claude] [--ai-path-prepend <資料夾>] [--gitleaks <路徑>]
                          [--backups <資料夾>] [--digest <資料夾>] [--cswap <路徑>] [--board <資料夾>]
                                      把巡查裝成使用者層的常駐服務：開機自己起，被砍掉 1 秒後系統自己起回來；
                                      --outputs 沒給時產出放 ~/workspace/foreman-outputs/
                                      --ai claude：服務叫真的 Claude Code，要給 --ai-path-prepend、這個資料檔要有驗過的版本；
                                      裝的當下終端機的 PATH 抄進服務檔（之後新裝的工具放在新資料夾要重裝一次）
                                      --github gh 要一起給 --gitleaks（推上 GitHub 前查金鑰），沒給不裝
  foreman service add-gitleaks --gitleaks <路徑> [--name <名字>] [--runtime]
                                      在這裡裝的服務檔啟動參數補上 --gitleaks（其餘原樣），重新載入但不重起；
                                      已經有了就不動。換版時由 scripts/stage.sh 在裝好新版、重起之前叫
  foreman service add-backups --backups <資料夾> [--name <名字>] [--runtime]
                                      同上，補的是 --backups（每天的備份放哪）；已經有而且不一樣就換掉，印舊的與新的
  foreman service add-digest --digest <資料夾> [--name <名字>] [--runtime]
                                      同上，補的是 --digest（每日整理放在哪）；已經有而且不一樣就換掉
  foreman service add-cswap --cswap <路徑> [--name <名字>] [--runtime]
                                      同上，補的是 --cswap（讀 7 天用量的程式）；已經有而且不一樣就換掉
  foreman service add-board --board <資料夾> [--name <名字>] [--runtime]
                                      同上，補的是 --board（舊看板的資料夾，工作編號接著它往下編）；已經有而且不一樣就換掉
  foreman service add-down-notice [--name <名字>] [--runtime]
                                      同上，補的是「停了、不會自己起來時送一則到 Google Chat」要的那份與兩行
  foreman service remove [--name <名字>] [--runtime]
                                      停掉、取消開機自己起、刪掉服務檔；還在跑的工人不受影響
  foreman notify down --db <資料檔> --name <服務名字>
                                      系統叫的，不用自己下：foreman 停了、不會再自己起來時，送一則到 Google Chat；
                                      沒貼收訊網址就什麼都不做。0 送了或不用送、2 網址用不了、75 試了三次都沒送成
  foreman web pair                    打開新首頁的按鈕、拿一組 8 位數的配對碼，在首頁頁頂輸入；碼用一次就作廢。
                                      只能在你自己的終端機下，控制程式要開著
  foreman web off                     關掉新首頁的按鈕，配過的瀏覽器一起失效
  foreman stage init --db <資料檔>    建一份帶「測試環境」記號的新資料檔：只有它在編輯器裡的 AI 也取得到配對碼；
                                      路徑上已經有檔、或是沒給 --db 時用的那份的位置，都不建
  foreman stage check --db <資料檔>   看資料檔是不是測試環境那種（是回 0，不是回 1）
  foreman mainline list [--db <資料檔>]
                                      有哪些主線：各有哪些專案、舊看板代號、幾件工作，最後列沒寫主線與寫了別的的工作
  foreman mainline settled <主線> [--db <資料檔>]
                                      這條主線現在定過的事（舊名字、舊代號也認）：每個主題的內容、哪件談定、他的原話、
                                      換掉過的，最後列現在沒有定案、以前有過的主題。沒有這條主線回 1（一條都沒登記過時不分）
  foreman mainline set <名字> [--project <專案>]… [--old <舊看板代號>=<原本的名字>]… [--db <資料檔>]
                                      登記一條主線，沒有就建、有就加。--project 之後沒寫主線的新工作就掛這條，一個專案
                                      只屬於一條；--old 之後寫舊名字或舊代號也算這條。登記第一條之後，看不出主線的
                                      工作就開不了；沒有改名與取消，打錯要拿登記前的備份換回來
  foreman subproject list [--db <資料檔>]
                                      每個專案有哪些子專案：各自怎麼分、幾件工作（不算放棄的與指揮線）
  foreman subproject set <專案> <名字> [--scope <字>]… [--project <另一個專案>]… [--rest | --rest-ask] [--db <資料檔>]
                                      登記一個子專案，沒有就建、有就加。--scope 是標題括號裡的字（結尾 * 比開頭，例 admin-*），
                                      --project 是整個別的專案都算這個，--rest 是標題都沒對到的算這個，--rest-ask 同 --rest
                                      但用指令開工作時要自己選。原本給別的子專案的改過來並印一句；沒有改名與刪除
  foreman small list [--db <資料檔>]   小事清單：AI 做完工作後順便發現、還沒清掉的小事，在哪一批或在等什麼
  foreman small drop <清單的號> --why <為什麼不用做> [--db <資料檔>]
                                      從小事清單拿掉一件；已經開成一批的不收，在那件的〔開始〕說不要
  foreman selfcheck [--db <資料檔>]   換新版之前，用這一版拿資料檔的副本試一遍改版與讀回；原本的資料檔不動
  foreman backup --to <放備份的資料夾> [--db <資料檔>] [--keep <檔>]…
                                      把資料檔備份一份到那個資料夾（完整路徑，要在另一顆硬碟才有用），控制程式開著也能做；
                                      --keep：這個檔一起放進去（換新版時給當時的執行檔與服務檔）。只留最新 20 份，更舊的刪掉。
                                      0 做好、2 參數或資料檔錯、75 沒做成；工人起的 AI 下這個指令不收
  foreman backup put-back --from <哪一份備份> [--db <資料檔>]
                                      硬碟壞掉、換回那份備份的資料檔之後，把備份裡還沒推的改動放回每件工作的資料夾；資料夾還在的不動，可以重跑。
                                      0 全部放好、1 有沒放回的（逐件印原因）、2 給錯備份或資料檔對不上、3 控制程式還開著
  foreman claude-check --candidate <claude 路徑> [--db <資料檔>] [--model <模型>] [--ai-path-prepend <資料夾>] [--if-needed]
                                      拿這一版 Claude Code 在這台機器跑固定的幾項檢查，過了控制程式才會用它
                                      --if-needed：這一版控制程式開場用得到驗過的就不驗、直接回 0（換版前用）
                                      （每項約一兩次最便宜模型的額度；0 過、1 沒過、75 沒驗成或另一個驗正在跑）
  foreman worker <執行資料夾>          照資料夾裡的派工單叫 AI 做一格，結果寫回同一個資料夾
  foreman program <執行資料夾>         照資料夾裡的派工單在背景做一格程式動作，結果寫回同一個資料夾
  foreman fake-ai [--record <檔>]      測試用的假 AI：照輸入裡 fake: 開頭的行演，可另記起落紀錄
  foreman fake-gh --state <檔> --remote <光禿 repo> --repo <owner/name> pr <list|create|edit|view|merge> …
                                      測試用的假 GitHub：照 gh 的參數演一次，狀態記在 --state 那個檔
  foreman --version
job、prevent、note、upgrade、project、mainline、subproject、board、outputs、account、access 底下的指令、table publish／drop-trial／list／diff、run、web、small、stats、selfcheck 與 backup 都收 --db <資料檔>；沒給用 $XDG_DATA_HOME/foreman/foreman.db，
沒設 XDG_DATA_HOME 用 ~/.local/share/foreman/foreman.db";

/// 總覽：每個第一層指令一句。`USAGE` 多一個第一層指令時這裡也要加，漏了 `tests/cli_help.rs` 會紅。
const OVERVIEW: &[(&str, &str)] = &[
    ("table", "查步驟表、試走一遍、發布與比較版本"),
    ("job", "開工作、叫它開始、核准或退回、看它停在哪"),
    ("upgrade", "看步驟表改版時舊工作怎麼換、替拿不準的選做法"),
    ("stats", "每週合併的工作：按了幾次、重做幾次、花多久"),
    ("project", "登記專案的 repo 在哪、查它的測試跑不跑得起來"),
    ("board", "把舊看板上還開著的搬進來"),
    ("outputs", "把舊的產出資料夾搬到該放的地方、改成編號開頭"),
    ("account", "看每個訂閱帳號用了多少、放開停著的帳號"),
    ("access", "把這台電腦現在的登入鑰匙記成你認得的"),
    ("run", "在前景跑控制程式"),
    ("service", "把控制程式裝成開機自己起的服務、改設定、移除"),
    ("notify", "控制程式停了時送通知（系統叫的，不用自己下）"),
    ("web", "拿新首頁按鈕的配對碼、或把按鈕關掉"),
    ("stage", "建測試環境用的資料檔、查是不是那種"),
    ("mainline", "登記有哪些主線、哪個專案屬於哪條，查定過的事"),
    ("subproject", "登記一個專案底下有哪些子專案、怎麼分"),
    ("small", "看 AI 順便發現、還沒清掉的小事，拿掉不用做的"),
    ("prevent", "審「避免再犯」：做成檢查、寫成規則或不要"),
    ("note", "記下的事：帶你一次看完、劃掉、記成開成哪件"),
    ("selfcheck", "換新版之前，拿資料檔的副本試一遍"),
    ("backup", "備份資料檔、把備份裡的改動放回去"),
    ("claude-check", "查這一版 Claude Code 在這台機器能不能用"),
    ("worker", "叫 AI 做一格（控制程式自己叫的）"),
    ("program", "做一格程式動作（控制程式自己叫的）"),
    ("fake-ai", "測試用的假 AI"),
    ("fake-gh", "測試用的假 GitHub"),
    ("--version", "印版本"),
];

/// 說明全文裡的一段：第一層、第二層指令名（沒有第二層是空的）與原文那幾行。
struct Entry {
    one: &'static str,
    two: &'static str,
    lines: Vec<&'static str>,
}

/// 把 `USAGE` 切成一段一段；另外回最後講資料檔放哪的那幾行。
fn entries() -> (Vec<Entry>, String) {
    let (mut all, mut db) = (Vec::<Entry>::new(), Vec::new());
    for line in USAGE.lines().skip(1) {
        if let Some(rest) = line.strip_prefix("  foreman ") {
            let mut words = rest.split_whitespace();
            let one = words.next().unwrap_or_default();
            let two = (words.next())
                .filter(|w| w.starts_with(|c: char| c.is_ascii_lowercase()))
                .unwrap_or_default();
            let lines = vec![line];
            all.push(Entry { one, two, lines });
        } else if let (true, Some(last)) = (line.starts_with(' '), all.last_mut()) {
            last.lines.push(line);
        } else {
            db.push(line);
        }
    }
    (all, db.join("\n"))
}

/// 一段說明的第一句。說明接在指令後面（隔兩格以上，太擠時只隔一格），或從下一行縮 38 格的地方開始。
fn first_sentence(lines: &[&str]) -> String {
    let more = lines[1..].iter().filter(|l| l.starts_with(&" ".repeat(38)));
    let more: String = more.map(|l| l.trim()).collect();
    let line = lines[0].trim();
    let text = match line.rsplit_once("  ") {
        Some((_, text)) => format!("{text}{more}"),
        None if more.is_empty() => line.rsplit_once("> ").map_or(line, |(_, t)| t).to_string(),
        None => more,
    };
    // 括號裡的標點不算句尾。
    let mut depth = 0;
    let end = text.find(|c| {
        depth += i32::from(c == '（') - i32::from(c == '）');
        depth == 0 && matches!(c, '。' | '；')
    });
    text[..end.unwrap_or(text.len())].to_string()
}

/// 參數裡第一層、第二層指令名所在的那幾個字：跳過旗標與它的值（`job --note show reject 3` 是 reject）。
fn names<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let (mut out, mut value) = (Vec::new(), false);
    for arg in args {
        if !arg.starts_with('-') && !value {
            out.push(*arg);
        }
        let switch = *arg == "--help" || crate::cmd_job::args::SWITCHES.contains(arg);
        value = arg.starts_with("--") && !switch && !arg.contains('=');
    }
    out
}

/// 這串參數該看哪一段用法；指令名打錯時另外回錯在哪。
fn usage_for(args: &[&str]) -> (String, Option<String>) {
    let (all, db) = entries();
    let page = |lines: &[String]| format!("用法：\n{}\n{db}", lines.join("\n"));
    let full = |some: &[&Entry]| {
        let lines = some.iter().flat_map(|e| &e.lines);
        page(&lines.map(ToString::to_string).collect::<Vec<_>>())
    };
    let names = names(args);
    let one = names.first().copied().unwrap_or("help");
    let group: Vec<&Entry> = all.iter().filter(|e| e.one == one).collect();
    if group.is_empty() {
        let mut lines: Vec<String> = (OVERVIEW.iter())
            .map(|(name, what)| format!("  foreman {name:<12}  {what}"))
            .collect();
        lines.push("一個指令的用法打 foreman <指令> --help".to_string());
        let why = match names.as_slice() {
            [] | ["help"] => None,
            ["help", ..] => Some("help 後面不接別的".to_string()),
            _ => Some(format!("沒有「{one}」這個指令")),
        };
        return (page(&lines), why);
    }
    let two = (names.get(1)).filter(|_| group.iter().any(|e| !e.two.is_empty()));
    let picked: Vec<&Entry> = (group.iter().copied())
        .filter(|e| two == Some(&e.two))
        .collect();
    if !picked.is_empty() {
        return (full(&picked), None);
    }
    let why = two.map(|two| format!("{one} 底下沒有「{two}」這個指令"));
    // 單獨打第一層就能用的（`run`、`backup`、`account`）整組印完整的。
    if group.iter().any(|e| e.two.is_empty()) {
        return (full(&group), why);
    }
    let mut lines: Vec<String> = Vec::new();
    for (i, e) in group.iter().enumerate() {
        // 同一個指令有兩段寫法時只列一次。
        if group[..i].iter().all(|before| before.two != e.two) {
            let what = first_sentence(&e.lines);
            lines.push(format!("  foreman {one} {:<15}  {what}", e.two));
        }
    }
    lines.push(format!("完整用法打 foreman {one} {} --help", group[0].two));
    (page(&lines), why)
}

/// 分派不出去的那幾種錯在哪。
fn wrong(args: &[&str]) -> String {
    match args {
        [] => "foreman 後面要接一個指令".to_string(),
        [one @ ("help" | "--version" | "-V"), ..] => format!("{one} 後面不接別的"),
        ["table"] => "table 後面要接一個指令".to_string(),
        ["table", "check", ..] => "table check 後面要接一份步驟表，只接一份".to_string(),
        ["table", two, ..] => format!("table 底下沒有「{two}」這個指令"),
        [one @ ("worker" | "program"), ..] => format!("{one} 後面要接一個執行資料夾，只接一個"),
        [one, ..] => format!("沒有「{one}」這個指令"),
    }
}

// 子指令還很少，參數自己讀，不為了它加一個套件；指令變多時再換。
/// 跑一次指令，回結束碼。`raw` 是去掉程式名之後的參數。
pub fn main(raw: Vec<OsString>) -> u8 {
    // 子指令用轉成文字的那份比對，檔名用原本的那份傳下去（檔名不一定是 UTF-8）。
    let args: Vec<String> = raw
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (usage, bad_name) = usage_for(&args);
    // 帶了 `--help` 就到這裡為止：在分派之前回，才不會真的做事。
    if args == ["help"] || args.contains(&"--help") {
        let Some(why) = bad_name else {
            crate::cmd_table::say(&usage);
            return exit::OK;
        };
        eprintln!("{why}\n{usage}");
        return exit::BAD_INPUT;
    }
    match args.as_slice() {
        ["--version"] | ["-V"] => {
            crate::cmd_table::say(concat!("foreman ", env!("CARGO_PKG_VERSION")));
            exit::OK
        }
        ["table", "check", _] => crate::cmd_table::run_check(raw[2].as_ref()),
        ["table", "walk", ..] => crate::cmd_walk::main(&raw[2..], &usage),
        ["table", "publish" | "drop-trial" | "list" | "diff", ..] => {
            crate::cmd_versions::main(&raw[1..], &usage)
        }
        ["job", ..] => crate::cmd_job::run(&raw[1..], &usage),
        ["prevent", ..] => crate::cmd_prevent::main(&raw[1..], &usage),
        ["note", ..] => crate::cmd_note::main(&raw[1..], &usage),
        ["upgrade", ..] => crate::cmd_upgrade::main(&raw[1..], &usage),
        ["run", ..] => crate::cmd_run::main(&raw[1..], &usage),
        ["service", ..] => crate::cmd_service::main(&raw[1..], &usage),
        ["notify", ..] => crate::cmd_notify::main(&raw[1..], &usage),
        ["web", ..] => crate::cmd_web::main(&raw[1..], &usage),
        ["stage", ..] => crate::cmd_stage::main(&raw[1..], &usage),
        ["selfcheck", ..] => crate::cmd_selfcheck::main(&raw[1..], &usage),
        ["backup", ..] => crate::cmd_backup::main(&raw[1..], &usage),
        ["claude-check", ..] => crate::cmd_claude_check::main(&raw[1..], &usage),
        ["project", ..] => crate::cmd_project::main(&raw[1..], &usage),
        ["board", ..] => crate::cmd_board::main(&raw[1..], &usage),
        ["outputs", ..] => crate::cmd_outputs_move::main(&raw[1..], &usage),
        ["access", ..] => crate::cmd_access::main(&raw[1..], &usage),
        ["account", ..] => crate::cmd_account::main(&raw[1..], &usage),
        ["mainline", ..] => crate::cmd_mainline::main(&raw[1..], &usage),
        ["subproject", ..] => crate::cmd_subproject::main(&raw[1..], &usage),
        ["small", ..] => crate::cmd_small::main(&raw[1..], &usage),
        ["stats", ..] => crate::cmd_stats::main(&raw[1..], &usage),
        ["worker", _] => crate::worker::run::main(raw[1].as_ref()),
        ["program", _] => crate::cmd_program::main(raw[1].as_ref()),
        ["fake-ai", ..] => crate::worker::fake_ai::main(&raw[1..]),
        ["fake-gh", ..] => crate::github::fake::main(&raw[1..]),
        _ => {
            eprintln!("{}\n{usage}", wrong(&args));
            exit::BAD_INPUT
        }
    }
}
