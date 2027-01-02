//! 同一個快照裡讀：`Reader::one_read` 開一個唯讀交易，把 `Snap` 交給閉包，裡面每一句看到的都是同一刻的資料檔。
//! 組網頁資料要的「工作以外那些表」在這裡整批讀，一張表一句，不逐件查。
//!
//! 只搬不判：存成 JSON 的欄位照原文給，型別對不對由組畫面資料那層看（壞了只空那一格，不讓整包失敗）。
//! 表的意思見 `migrations/015_stage_four.sql` 的註解。

use super::apply::conclusion;
use super::chat::{ChatLine, UNSENT};
use super::facts::{MergeFacts, Walked};
use super::read::{RUN_COLUMNS, Reader, child_busy, ids_json, run_row};
use super::said::{LineRow, TextRow};
use super::sorted::{Entry, ToLook, still_talking};
use super::wake::Judged;
use super::{
    Conclusion, HistoryRow, ItemRow, JobId, Look, Millis, OnlyYou, Read, Readable, ReportRow,
    RunRow, StoreError, Sub, SubBoard, ThroughStop, UpgradeRow, WaitOn,
};
use foreman_core::decide::{Status, Why};
use foreman_core::said::{HANDOFF, LOOK_FIRST, MOCKUP, SHOTS, look_no, look_tail};
use foreman_core::snapshot::Frozen;
use foreman_core::start::{Gate, gate};
use foreman_core::table::Table;
use rusqlite::{OptionalExtension, Row};
use std::collections::BTreeMap;

/// 交接過的一件工作（`Snap::handed_over`）：編號、標題、專案、什麼時候交接完。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandedOver {
    pub job: JobId,
    pub title: String,
    pub project: String,
    pub at: Millis,
}

/// 新面板〔收尾〕裡一件做完的結果（`Snap::results`）：交接過的那件，加上誰讓它合進去的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResultRow {
    pub done: HandedOver,
    /// `Some("you")` 是你在合併那關按的〔合併〕；`Some("auto")` 是照你勾的〔檢查過了就自己合〕或〔做到好〕自己合的；
    /// 沒有合併那步（討論、報告，或 PR 沒合）是 `None`。
    pub merged: Option<&'static str>,
    /// 合進去的才有：動到哪些把關檔、審程式的 AI 說動到什麼（`touched_of`）。都沒有是 `None`。
    pub touched: Option<Touched>,
}

/// 合進去的工作動到的把關檔（指定要本人按的檔、登記的檢查腳本、`.github/`，`prs.only_you` 的 `watched`），
/// 與最後一輪審程式答「不用：動到…」時後面那句。漏判「放鬆」時，使用者靠這行發現。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Touched {
    /// 最多 `only_you::SHOWN` 個。
    pub files: Vec<String>,
    /// 全部幾個。
    pub total: usize,
    /// 「不用：」後面那句；最後一輪不是這樣答的是 `None`。
    pub said: Option<String>,
}

/// 讀 `prs.only_you`（存的是等檢查那格判綠時算的，合併時留著，見 `apply.rs` 的 `write_pr`）與最後一句 `look_first`。
/// 讀不懂的當沒有：這行只是提醒，停不停不看它。最後一句 `look_first` 不分是哪一格答的：合進去的工作，審程式一定在審計畫之後。
fn touched_of(conn: &rusqlite::Connection, job: JobId) -> Result<Option<Touched>, StoreError> {
    let kept: Option<Option<String>> = conn
        .query_row("SELECT only_you FROM prs WHERE job_id = ?1", [job], |r| {
            r.get(0)
        })
        .optional()?;
    let kept = kept
        .flatten()
        .and_then(|t| serde_json::from_str::<OnlyYou>(&t).ok());
    let (files, total) = kept.map_or_else(Default::default, |y| (y.watched, y.watched_total));
    let last: Option<String> = conn
        .query_row(
            "SELECT value FROM lines WHERE job_id = ?1 AND name = ?2 ORDER BY run DESC LIMIT 1",
            rusqlite::params![job, LOOK_FIRST],
            |r| r.get(0),
        )
        .optional()?;
    let said = last
        .map(|v| serde_json::from_str::<String>(&v).unwrap_or(v))
        .filter(|s| look_no(s, true))
        .and_then(|s| look_tail(&s).map(str::to_string));
    Ok((!files.is_empty() || said.is_some()).then_some(Touched { files, total, said }))
}

/// 〔收尾〕的結果從什麼時候起算：升上第 73 版時補的那一列（換版那一刻往前三天，見 `migrations/073_results_start_fill.sql`）；沒有那一列是新開的資料檔，沒有更早的結果要藏，不設起點。
pub(crate) fn results_start_in(conn: &rusqlite::Connection) -> Result<Millis, StoreError> {
    let at: Option<Millis> = conn
        .query_row("SELECT at FROM results_start WHERE id = 1", [], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(at.unwrap_or(Millis::MIN))
}

/// `handed_over_in` 要不要連按過〔看完了〕的一起列。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unseen {
    /// 列〔收尾〕的結果：看過的在查詢裡就排掉，不用每件再查結論。
    Only,
    /// 〔看完了〕收不收：看過的也算在範圍裡，再送一次照樣成功。
    AlsoSeen,
}

/// 交接過、交接時間在 `since` 以後的工作；`only` 有值時只看那一件（〔看完了〕收不收問同一支）。
/// 結論還沒收掉、沒收掉就放棄的不列（`conclusion::still_open`、`never_accepted`），時間照 `conclusion::later`。
pub(crate) fn handed_over_in(
    conn: &rusqlite::Connection,
    since: Millis,
    only: Option<JobId>,
    unseen: Unseen,
) -> Result<Vec<HandedOver>, StoreError> {
    let at = conclusion::later("max(x.at)", "j");
    let mut stmt = conn.prepare(&format!(
        "SELECT j.id, j.title, j.project, {at} FROM leftover_lists x JOIN jobs j ON j.id = x.job_id \
         JOIN runs r ON r.job_id = x.job_id AND r.run = x.run \
         WHERE r.result = 'passed' AND (?2 IS NULL OR j.id = ?2) \
         AND (?3 = 0 OR NOT EXISTS (SELECT 1 FROM results_seen rs WHERE rs.job_id = j.id)) \
         GROUP BY j.id HAVING {at} >= ?1 ORDER BY 4 DESC, 1 DESC",
    ))?;
    let rows = stmt.query_map(
        rusqlite::params![since, only, unseen == Unseen::Only],
        |r| {
            Ok(HandedOver {
                job: r.get(0)?,
                title: r.get(1)?,
                project: r.get(2)?,
                at: r.get(3)?,
            })
        },
    )?;
    let mut out = Vec::new();
    for row in rows {
        let row = row?;
        if !conclusion::still_open(conn, row.job)? && !conclusion::never_accepted(conn, row.job)? {
            out.push(row);
        }
    }
    Ok(out)
}

/// 只在 `Reader::one_read` 的閉包裡拿得到；沒有公開的建構法。
pub struct Snap<'a> {
    reader: &'a Reader,
}

/// 一版示意圖；`images` 是 JSON 原文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MockupRow {
    pub n: i64,
    pub images: String,
    pub at: Millis,
    /// 整版的指紋（〔示意圖可以〕比的就是它）。
    pub sha: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrRow {
    pub number: i64,
    pub url: String,
    pub state: String,
    /// PR 現在那一版（〔合併〕比的就是它）。
    pub head: String,
    /// 你按〔合併〕時看到的那一版（`prs.approved_head`；按過就不清）。
    pub approved_head: Option<String>,
    /// 碰過衝突、先前的同意還算數（`store/grant.rs` 的 `agreed`）時，你同意的是哪一版；其他是 `None`。只給〔檢查過了就自己合〕那格用。
    pub agreed: Option<String>,
    /// 不是控制程式推的提交，JSON 原文（`prs.others`，`[{sha, title, seen, files, cut}]`，後三個沒有就不寫）。
    pub others: String,
    /// GitHub 上沒有那一版完整的檢查結果、是靠這台電腦的結果判過的（`prs.local_only`）。
    pub local_only: bool,
}

/// 一格授權（`grants` 表）；`head` 是勾 merge、做到好自己過合併那關時 PR 那一版。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrantRow {
    pub what: String,
    pub given: bool,
    pub head: Option<String>,
    pub at: Millis,
}

/// 收尾連不上、正在重試的一件（`Snap::tidies_failing`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TidyFailing {
    pub job: JobId,
    pub title: String,
    /// 正在重派的那一下（`running`）。
    pub running: bool,
    /// 收尾程式寫的那句原文。
    pub detail: Option<String>,
    pub tries: i64,
    pub since: Option<Millis>,
    pub next_at: Option<Millis>,
}

/// 查停下原因的這一套自己連續沒查成（`Snap::checkups_failing`）：最近那次是哪件、原因，連續那幾次裡最早停下的時間。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckupFailing {
    pub job: JobId,
    pub title: String,
    pub why: Option<String>,
    /// 連續那幾次裡最早那次停下的時間：那幾次不變它就不變，畫面不會每次重抓都當成有變。
    pub since: Millis,
}

/// 查的這一套自己連續幾次沒查成才提醒、往回看幾天。12-21～12-29 九天停下 15 次，一天不到兩次：
/// 3 次大約一兩天內會碰到，不至於一次偶然失敗就響；最早那次滿 7 天就不算，免得一週前兩次加今天一次就響。
/// 什麼時候放寬：頁頂這則常出現、點進去看是查的 AI 老實說沒查出來而不是壞了，才加到 4 次或縮短天數；
/// 真的壞了卻一直沒響（停下很少，7 天湊不到 3 次），才拉長天數。
pub const CHECKUP_FAILING_RUNS: usize = 3;
pub const CHECKUP_FAILING_DAYS: Millis = 7;

impl TidyFailing {
    /// 網頁頁頂那則：「放棄的工作 #N「標題」收尾還沒收完（從 HH:MM 起試了 N 次，下次 HH:MM）：<收尾程式那句>」；
    /// 正在重派那一下括號寫「正在試第 N+1 次」，那則照樣留著，不會先消失又冒出來。句子整句由後端給（`health` 只有原文）。
    pub fn raw(&self, now: Millis) -> String {
        let since = self
            .since
            .map_or_else(|| "之前".to_string(), |at| crate::taipei::clock(now, at));
        let next = if self.running {
            format!("正在試第 {} 次", self.tries + 1)
        } else {
            match self.next_at {
                Some(at) => format!("下次 {}", crate::taipei::clock(now, at)),
                None => "下次時間不明".to_string(),
            }
        };
        let detail = self.detail.as_deref().unwrap_or("沒寫原因");
        format!(
            "放棄的工作 #{}「{}」收尾還沒收完（從 {since} 起試了 {} 次，{next}）：{detail}",
            self.job, self.title, self.tries
        )
    }
}

impl CheckupFailing {
    /// 網頁頁頂那則：寫要看是哪一種（不咬定它壞了：它老實說沒查出來也算），接最近一次是哪件、原因原文。
    pub fn raw(&self) -> String {
        let why = self.why.as_deref().unwrap_or("沒寫原因");
        format!(
            "查停下原因的 AI 連續 {CHECKUP_FAILING_RUNS} 次沒查出來，要看是它自己壞了（例如 Claude Code 換版後只准讀檔那組設定起不來）\
             還是給它的紀錄不夠；最近一次是工作 #{}「{}」：{why}",
            self.job, self.title
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnoozeRow {
    pub until: Option<Millis>,
    pub on_news: bool,
    pub pressed_at: Millis,
}

/// 一筆還沒結束、等 10 秒才送出的選擇（`held` 表）；`press` 是當初送來的整份 JSON 原文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldRow {
    pub id: i64,
    pub job: Option<JobId>,
    pub slot: String,
    pub press: String,
    pub at: Millis,
    pub due_at: Millis,
}

/// 這次執行問的、還沒答的一題（之前執行留下的畫面不給，也就不讀）；`options` 是 JSON 原文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionRow {
    pub id: i64,
    pub question: String,
    pub context: Option<String>,
    pub options: Option<String>,
    pub default_answer: String,
    pub undoable: bool,
    pub due_at: Option<Millis>,
    pub asked_at: Millis,
}

/// 最近一次檢查；三個清單是 JSON 原文。`skipped_before` 是同一個地方（本機或 GitHub）再上一次**全套**跳過幾個
/// （挑一部分那次跳過的本來就少，跟它比會誤報；共 0 個的是腳本沒交出結果，也不拿來比）。後面五欄是第 17 版加的，之前寫的列是空的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRow {
    pub run: i64,
    /// `local` 或 `ci`。
    pub place: String,
    pub total: i64,
    pub red: String,
    pub skipped: String,
    pub flaky: String,
    pub skipped_before: Option<i64>,
    pub at: Millis,
    pub head: Option<String>,
    pub full: Option<bool>,
    pub script_changed: Option<bool>,
    pub first_red: Option<String>,
    /// `passed`、`failed`、`stopped`。
    pub outcome: Option<String>,
    /// 留給 GitHub 跑的關名（JSON 字串陣列）；空的是舊資料與合併那格的重跑。
    pub left_to: Option<String>,
}

/// 讀最近一次檢查的查詢（`filter` 接在 `job_id` 後面）：本機與 GitHub 各取執行編號最大那列，
/// 兩邊都有時照執行、寫入時間排，呼叫的一方留最後一列。`Snap` 一次讀好幾件、`Reader::latest_checks` 讀一件，共用這一份。
pub(super) fn checks_sql(filter: &str) -> String {
    format!(
        "SELECT c.job_id, c.run, c.place, c.total, c.red, c.skipped, c.flaky, c.at, \
         (SELECT json_array_length(p.skipped) FROM checks p WHERE p.job_id = c.job_id \
          AND p.place = c.place AND p.run < c.run AND coalesce(p.full, 1) = 1 AND p.total > 0 ORDER BY p.run DESC LIMIT 1), \
         c.head, c.full, c.script_changed, c.first_red, c.outcome, c.left_to \
         FROM (SELECT job_id, place, max(run) AS run, total, red, skipped, flaky, at, \
               head, full, script_changed, first_red, outcome, left_to \
               FROM checks WHERE job_id {filter} GROUP BY job_id, place) c \
         ORDER BY c.job_id, c.run, c.at"
    )
}

/// `checks_sql` 讀回的一列（第一欄是工作編號，不放進去）。
pub(super) fn check_row(r: &rusqlite::Row) -> rusqlite::Result<CheckRow> {
    Ok(CheckRow {
        run: r.get(1)?,
        place: r.get(2)?,
        total: r.get(3)?,
        red: r.get(4)?,
        skipped: r.get(5)?,
        flaky: r.get(6)?,
        at: r.get(7)?,
        skipped_before: r.get(8)?,
        head: r.get(9)?,
        full: r.get(10)?,
        script_changed: r.get(11)?,
        first_red: r.get(12)?,
        outcome: r.get(13)?,
        left_to: r.get(14)?,
    })
}

/// 最近一批子工作裡的一件。`done` 含停在收尾的（程式已經合併，跟上一層算它結束了同一句，`read.rs` 的 `child_busy`）。狀態讀不出來時 `done`、`cancelled` 都是 false（算還沒結束）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildRow {
    pub id: JobId,
    pub title: String,
    pub done: bool,
    pub cancelled: bool,
    /// 取消的那件：什麼時候、誰取消的、原因（放棄寫的，沒有就取關卡退回寫的）。
    pub place_since: Millis,
    pub by: Option<String>,
    pub reason: Option<String>,
}

/// 併進來的一件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergedRow {
    pub id: JobId,
    pub title: String,
    pub at: Millis,
    /// 第一次改標題之前叫什麼；沒改過是 `None`。
    pub first_title: Option<String>,
    pub about: Option<String>,
}

/// 這件在等什麼，與條件到了卻還沒開始是被什麼擋著。給網頁的 `card.wait`、按鈕〔不再等待〕。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitNow {
    pub on: WaitOn,
    /// 有 `waits` 那一列（放著等）。沒有的是開工時就排了日期或等別件、條件到了卻被擋著的。
    pub parked: bool,
    pub picked: Option<String>,
    pub since: Millis,
    pub met_at: Option<Millis>,
    /// `pace.rs` 的 `Held` 代號；沒被擋是 `None`。
    pub held_by: Option<&'static str>,
}

/// 一件工作附帶的東西，都是最新那份。沒有的空著。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Side {
    pub risk_why: Option<String>,
    /// 照步驟表清單一次開出來的子工作（`read.rs` 的 `listed_child`）：不給〔做到好〕。
    pub listed: bool,
    pub lines: Vec<LineRow>,
    pub mockup: Option<MockupRow>,
    /// 最近一次拍的改完的畫面。
    pub shots: Option<MockupRow>,
    pub pr: Option<PrRow>,
    pub grants: Vec<GrantRow>,
    /// 統籌工作的〔子線計畫審過就直接做〕管得到這件的計畫（`grant.rs` 的 `lead_plan`）：審過就由程式過，除非標了要使用者本人看。
    pub lead_plan: bool,
    pub snooze: Option<SnoozeRow>,
    /// 標優先的時間；沒標是 `None`。
    pub priority: Option<Millis>,
    pub seen_at: Option<Millis>,
    /// 截止日（台北日期 `YYYY-MM-DD`），`dues` 最新那列；沒填、拿掉了是 `None`（`store/due.rs`）。
    pub due: Option<String>,
    /// 還沒結束、已經排進來的工作裡，有幾件在等這件（`job_waits` 與 `waits` 的等另一件，同一件只算一次；見 `BEHIND`）。
    pub behind: u32,
    pub output_dir: Option<String>,
    pub questions: Vec<QuestionRow>,
    pub check: Option<CheckRow>,
    /// 還沒結束的那次執行，與它現在在做什麼。
    pub open_run: Option<RunRow>,
    pub doing: Option<String>,
    /// 還沒結束的那次執行裡，背景程式重試時寫的「卡在哪」原文（`runs.retry`）；沒在重試是 `None`。
    pub retry: Option<String>,
    /// 這件所有執行裡最晚的 AI 輸出時間；最後一次執行的編號。
    pub last_output_at: Option<Millis>,
    pub last_run: Option<i64>,
    /// 最後一次逐條判完的結果（JSON 原文）、那次執行結束的時間、那次執行的編號（跟 `last_run` 一樣才是這次停下的）。
    pub judged: Option<(String, Millis, i64)>,
    /// 你最後一次回應它（核准、退回、再試、補資料）的時間。
    pub answered_at: Option<Millis>,
    /// 最後一次有關卡被核准（人按的、程式照授權過的都算）是歷史第幾筆；看板說明過期沒靠它。
    pub approved: Option<i64>,
    /// 被條件跳過的格子（第幾格, 歷史第幾筆）。跟問句同一次寫入，時間一樣，所以比筆數不比時間。
    pub skipped: Vec<(usize, i64)>,
    /// 每次執行開始那筆歷史是第幾筆（執行編號 → 第幾筆）。
    pub entered: BTreeMap<i64, i64>,
    /// 最近一次執行開的那批子工作，照編號排；沒開過是空的。
    pub children: Vec<ChildRow>,
    pub merged_in: Vec<MergedRow>,
    /// 網頁看得到的每種文字的指紋（種類 → 指紋）：核准、方向對這類按鈕的比對值。
    pub shown: BTreeMap<String, String>,
    /// 還沒結束的等 10 秒選擇，照編號排。
    pub held: Vec<HeldRow>,
    /// 計畫標成要使用者本人看：誰標的、拿掉會怎樣（`store/look.rs`）；沒標、步驟表讀不出來是 `None`。
    pub look: Option<Look>,
    /// 停在方向確認、按〔方向對〕會照標籤一起勾上〔計畫審過就直接做〕的：標籤（`skip`、`gist`，`look.rs` 的 `label_pass`）。
    /// 卡上照它畫那行字、按下去多送記號。其他是 `None`。
    pub label_pass: Option<&'static str>,
    /// 合併之前要你看過的話，照編號：還沒有 AI 照做的（`store/chat.rs` 的 `UNSENT`），與 AI 讀過、沒有人分過的
    /// （`store/sorted.rs` 的 `unsorted_read`；PR 還沒合的才算，其他時候卡上不列）。
    pub words: Vec<ToLook>,
    /// 你說過、還沒談定的事（`store/sorted.rs`）。
    pub talking: Vec<Entry>,
    /// 已經結束、而且是能重新開啟的那種（`store/reopen.rs` 的 `offered`）。
    pub reopen: bool,
    pub wait: Option<WaitNow>,
    /// 按過開始、要等的都到了、還在等開始的：條件到的那刻（`start_due_at`）。面板從這刻起算它停了多久；其他是 `None`。
    pub start_due: Option<Millis>,
    /// 停在關卡、交過結論的：現在是第幾版、給你看過沒有（`store/conclusion.rs`）。
    pub conclusion: Option<Conclusion>,
    /// 分到的子專案（挑過的照挑的）；指揮線（做完的也是）、沒登記子專案的專案是 `None`（`store/subproject.rs`）。
    pub sub: Option<Sub>,
    /// 改回照標題算會分到的子專案名；給〔改子專案〕的「自動（照標題：X）」，分不到、指揮線是 `None`。
    pub sub_auto: Option<String>,
    /// 這件的專案（或它整個歸到的專案）登記了子專案：〔改子專案〕只在這種工作出。
    pub subs_here: bool,
}

impl Side {
    /// 放著等的那一筆；開工時就寫好要等什麼的不算。
    pub fn parked(&self) -> Option<&WaitNow> {
        self.wait.as_ref().filter(|w| w.parked)
    }
}

/// 別件工作的標題與編號，與它結束了沒（做完、取消都算；狀態讀不出來算沒有）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Head {
    pub title: String,
    pub open: bool,
    pub code: Option<String>,
}

/// 一則開著的系統提醒。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlertRow {
    pub kind: String,
    pub raw: String,
    pub since: Millis,
}

/// 一個訂閱帳號；`stopped` 是（從什麼時候、到什麼時候、原文），`usage` 是（哪一段, 用了幾成, 幾點重算）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountRow {
    pub account: String,
    pub stopped: Option<(Millis, Option<Millis>, String)>,
    pub read_at: Option<Millis>,
    pub usage: Vec<(String, i64, Option<Millis>)>,
}

/// 這句 SQL 只看這幾件工作：`?1` 是編號的 JSON 陣列。
const THESE: &str = "IN (SELECT value FROM json_each(?1))";

/// 每件有幾件在等它（卡片的「後面 N 件在等它」）。兩種等法：開工作時寫的「要等誰」（`job_waits`），與面板、回答 AI 的題目時
/// 選的「等另一件」（`waits` 的 `job`）。`UNION` 把同一對去掉重複，同一件兩種都設只算一次。
/// - 結束沒結束看 `status`，不看去處：做完的工作去處照樣留在本週。
/// - `job_waits` 只算還沒開始的（`pending`）：開始跑了就不再是在等。`waits` 沒結束都算：AI 停下問題目、他選了等另一件的，
///   狀態是在跑，但真的在等；條件已經到了（`met_at` 有值）的不算。
/// - 還沒排進來的（還沒決定、以後再做）不算：數字會變大但不急。暫停的照樣算。
///
/// 拿掉任何一條，`tests/store_due.rs` 的「後面幾件」會紅。
const BEHIND: &str = "SELECT on_id, count(*) FROM (\
     SELECT w.waits_for AS on_id, w.job_id FROM job_waits w JOIN jobs k ON k.id = w.job_id \
     WHERE k.status = 'pending' AND k.place IN ('this_week', 'paused') \
     UNION \
     SELECT x.on_job, x.job_id FROM waits x JOIN jobs k ON k.id = x.job_id \
     WHERE x.kind = 'job' AND x.met_at IS NULL AND k.status NOT IN ('done', 'cancelled') \
     AND k.place IN ('this_week', 'paused')\
     ) WHERE on_id {THESE} GROUP BY on_id";

impl<'a> Snap<'a> {
    pub(super) fn new(reader: &'a Reader) -> Snap<'a> {
        Snap { reader }
    }

    pub fn jobs(&self) -> Result<Vec<Read>, StoreError> {
        self.reader.jobs()
    }

    pub fn job(&self, id: JobId) -> Result<Option<Read>, StoreError> {
        self.reader.job(id)
    }

    pub fn history(&self, id: JobId) -> Result<Vec<HistoryRow>, StoreError> {
        self.reader.history(id)
    }

    /// 一件工作每次執行的每一列，照編號排。
    pub fn runs(&self, id: JobId) -> Result<Vec<super::RunRow>, StoreError> {
        self.reader.runs(id)
    }

    /// 「避免再犯」每一筆（一種事一筆），決定過的也在。
    pub fn prevent_items(&self) -> Result<Vec<super::prevent_rows::ItemRow>, StoreError> {
        self.reader.prevent_items()
    }

    /// 結束了、補答也沒補到的工作（「沒補答到」那框）。
    pub fn prevent_failed(&self) -> Result<Vec<super::prevent_rows::OwedRow>, StoreError> {
        self.reader.prevent_failed()
    }

    /// 等使用者決定的有幾筆、最久那筆從什麼時候開始等。
    pub fn prevent_waiting(&self) -> Result<(i64, Option<Millis>), StoreError> {
        self.reader.prevent_waiting()
    }

    /// 一件工作剩下的事，處理過的也在。
    pub fn leftovers(&self, id: JobId) -> Result<Vec<super::LeftoverRow>, StoreError> {
        self.reader.leftovers(id)
    }

    /// 全部登記的專案，照名字排。
    pub fn projects(&self) -> Result<Vec<super::Project>, StoreError> {
        self.reader.projects()
    }

    pub fn frozen(&self, fingerprint: &str) -> Result<Frozen, StoreError> {
        self.reader.frozen(fingerprint)
    }

    /// 這張表第 `version` 版的指紋；沒登記是 `None`。
    pub fn fingerprint_of(&self, name: &str, version: i64) -> Result<Option<String>, StoreError> {
        self.reader.fingerprint_of(name, version)
    }

    /// 全部改版工作，照編號排。
    pub fn upgrades(&self) -> Result<Vec<UpgradeRow>, StoreError> {
        self.reader.upgrades()
    }

    /// 一件改版工作；不是改版工作回 `None`。
    pub fn upgrade(&self, job: JobId) -> Result<Option<UpgradeRow>, StoreError> {
        self.reader.upgrade(job)
    }

    /// 改版工作列出的每件，照工作編號排。
    pub fn upgrade_items(&self, job: JobId) -> Result<Vec<ItemRow>, StoreError> {
        self.reader.upgrade_items(job)
    }

    /// 改版工作裡拿不準、還沒選做法的件數（規則見 `read::undecided`）。
    pub fn undecided(&self, job: JobId) -> Result<i64, StoreError> {
        self.reader.undecided(job)
    }

    /// 回報：`since` 之後寫的，加上更早但還沒看的，新的在前。
    pub fn reports(&self, since: Millis) -> Result<Vec<ReportRow>, StoreError> {
        self.reader.reports(since)
    }

    /// 一則回報；沒有回 `None`。
    pub fn report(&self, id: i64) -> Result<Option<ReportRow>, StoreError> {
        self.reader.report(id)
    }

    /// 做到好停在合併是因為什麼（規則正本是 `store::through_stop`）；步驟表讀不出來是 `None`。
    pub fn through_stop(&self, r: &Readable) -> Result<Option<ThroughStop>, StoreError> {
        let Some(table) = r.table.as_ref() else {
            return Ok(None);
        };
        super::through_stop(&self.reader.conn, r.row.id, table, &r.row.job)
    }

    /// 一件工作每種能給人看的文字最後一份。
    pub fn texts(&self, id: JobId) -> Result<Vec<TextRow>, StoreError> {
        Ok(self
            .reader
            .texts_shown(&[id])?
            .remove(&id)
            .unwrap_or_default())
    }

    /// 歷史走一遍記下的（`merge_facts` 與挑哪一份審查共用）；歷史讀不回來是 `None`：面板照開，只空這兩格。
    pub fn walked(&self, r: &Readable) -> Result<Option<Walked>, StoreError> {
        match self.reader.walked(&r.row) {
            Err(StoreError::BadState { .. }) => Ok(None),
            other => other.map(Some),
        }
    }

    /// 停在審查不過時，接手審的 AI 換過幾個；別種停下、不換人的格子不讀歷史，一律 0。
    pub fn swaps_at_stop(&self, r: &Readable) -> Result<u32, StoreError> {
        let Status::WaitingYou {
            step,
            why: Why::Failed { .. },
            ..
        } = &r.row.job.status
        else {
            return Ok(0);
        };
        let step = r.table.as_ref().and_then(|t| t.steps.get(*step));
        let Some(step) = step.filter(|s| s.fresh_after().is_some()) else {
            return Ok(0);
        };
        Ok((self.walked(r)?).map_or(0, |w| w.turn(&step.id).reviewed()))
    }

    /// 另一個 AI 查這次停下的原因（`Reader::checkup_at_stop`）；`pr` 是 `Side.pr` 的狀態，同網頁那顆〔合併〕的判法。
    pub fn checkup_at_stop(
        &self,
        r: &Readable,
        pr: Option<&str>,
    ) -> Result<Option<super::checkup::AtStop>, StoreError> {
        (self.reader).checkup_at_stop(r.row.id, &r.row.job.status, r.table.as_ref(), pr)
    }

    /// 面板認格子用的步驟表。做完的工作平常不帶（`Readable::table`），這裡另讀：不讀的話，審查全文與那一句在合併之後就不見了。
    /// 讀不出來是 `None`。
    pub fn panel_table(&self, r: &Readable) -> Result<Option<Table>, StoreError> {
        match &r.table {
            Some(t) => Ok(Some(t.clone())),
            None => self.reader.table_or_none(&r.row.fingerprint),
        }
    }

    /// 合併卡「控制程式量到的」那一塊；步驟表（`panel_table`）或歷史讀不出來是 `None`。
    pub fn merge_facts(
        &self,
        r: &Readable,
        table: Option<&Table>,
        walked: Option<&Walked>,
    ) -> Result<Option<MergeFacts>, StoreError> {
        (table.zip(walked))
            .map(|(t, w)| self.reader.merge_facts(&r.row, t, w))
            .transpose()
    }

    /// 寫程式的 AI 說刪掉的測試（測試名, 理由），照說的先後。別的格子填的不給：那一塊寫的是「寫程式的 AI 說的」，
    /// 而且它們的改動不留。步驟表讀不出來、那一格換版後認不出來時分不出是誰說的，照給。
    pub fn deleted_tests(
        &self,
        id: JobId,
        table: Option<&Table>,
    ) -> Result<Vec<(String, String)>, StoreError> {
        let coders = table.map(super::apply::grant::changes_code);
        self.reader.deleted_tests(id, coders.as_deref())
    }

    /// 統籌工作的 AI 最近一次的判斷（`wake.rs`）。
    pub fn judged(&self, now: Millis, r: &Readable) -> Result<Option<Judged>, StoreError> {
        self.reader.judged(now, &r.row)
    }

    /// 一件工作的整段對話（你說的與 AI 說的），照寫入先後。
    pub fn chat(&self, id: JobId) -> Result<Vec<super::chat::ChatRow>, StoreError> {
        self.reader.chat_of(id)
    }

    /// 網頁摘要「另一個 AI」那列（`stall::panel`）：只在工作正在做時讀現在那次執行；其他狀態是 `None`。
    pub fn stall_panel(&self, r: &Readable) -> Result<Option<serde_json::Value>, StoreError> {
        let foreman_core::decide::Status::Running { run, .. } = r.row.job.status else {
            return Ok(None);
        };
        Ok(super::stall::panel(
            &self.reader.stall_checks(r.row.id, run)?,
        ))
    }

    /// 一件工作裡 AI 共被擋下幾次，與最近 `limit` 筆，新的在前。
    pub fn denials_recent(
        &self,
        id: JobId,
        limit: u32,
    ) -> Result<(u64, Vec<super::denials::DeniedRow>), StoreError> {
        self.reader.denials_recent(id, limit)
    }

    /// 一件工作第 `n` 版的圖（示意圖與改完的畫面共用版號）。
    pub fn mockup(&self, id: JobId, n: i64) -> Result<Option<MockupRow>, StoreError> {
        let sql = "SELECT job_id, n, images, at, sha FROM mockups WHERE job_id = ?1 AND n = ?2";
        let conn = &self.reader.conn;
        Ok(conn.query_row(sql, [id, n], mockup_row).optional()?)
    }

    pub fn output_dir(&self, id: JobId) -> Result<Option<String>, StoreError> {
        self.reader.output_dir(id)
    }

    /// 這幾件工作的標題與還要不要等它（停在收尾的不用等）。
    pub fn heads(&self, ids: &[JobId]) -> Result<BTreeMap<JobId, Head>, StoreError> {
        let open = super::read::child_busy("jobs");
        let mut out = BTreeMap::new();
        self.each(
            &format!("SELECT id, title, {open}, (SELECT letter || num FROM job_codes WHERE job_id = jobs.id) \
                 FROM jobs WHERE id {THESE}"),
            ids,
            |r| {
                let head = Head {
                    title: r.get(1)?,
                    open: r.get(2)?,
                    code: r.get(3)?,
                };
                out.insert(r.get(0)?, head);
                Ok(())
            },
        )?;
        Ok(out)
    }

    /// 開著的系統提醒，舊的在前。
    pub fn alerts(&self) -> Result<Vec<AlertRow>, StoreError> {
        let mut stmt = self.reader.conn.prepare(
            "SELECT kind, raw, since FROM alerts WHERE cleared_at IS NULL ORDER BY since, id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(AlertRow {
                kind: r.get(0)?,
                raw: r.get(1)?,
                since: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 每日整理的一則開成的那件（規則在 `store/digest.rs`）。
    pub fn digest_taken(
        &self,
        date: &str,
        key: &str,
        url: &str,
    ) -> Result<Option<(JobId, String)>, StoreError> {
        super::apply::digest::taken(&self.reader.conn, date, key, url)
    }

    pub fn switch_on(&self, name: &str) -> Result<bool, StoreError> {
        self.reader.switch_on(name)
    }

    pub fn pace(&self) -> Result<Option<super::PaceRow>, StoreError> {
        self.reader.pace()
    }

    /// 〔新增工作〕能選什麼（規則在 `store/lane.rs`）。
    pub fn new_job(&self) -> Result<Option<super::LaneChoices>, StoreError> {
        super::apply::lane::choices(&self.reader.conn)
    }

    /// 放棄後的收尾連不上、正在每隔一段時間重試的那幾件（`retry` 或重派途中的 `running`，次數大於 0），照工作編號排。
    pub fn tidies_failing(&self) -> Result<Vec<TidyFailing>, StoreError> {
        let mut stmt = self.reader.conn.prepare(
            "SELECT t.job_id, j.title, t.state = 'running', t.detail, t.tries, t.failing_since, t.next_at \
             FROM tidies t JOIN jobs j ON j.id = t.job_id \
             WHERE t.state IN ('retry', 'running') AND t.tries > 0 ORDER BY t.job_id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(TidyFailing {
                job: r.get(0)?,
                title: r.get(1)?,
                running: r.get(2)?,
                detail: r.get(3)?,
                tries: r.get(4)?,
                since: r.get(5)?,
                next_at: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// 查停下原因的這一套自己連續 `CHECKUP_FAILING_RUNS` 次沒查成（`CHECKUP_FAILING_DAYS` 天內）：最近那幾列查完的
    /// 與算它自己的沒查出來（`fault = 'own'`）都是沒查出來才回。外面的原因與第 63 版之前記的（`fault` 是空的）
    /// 被查詢濾掉：跳過、不打斷連續，所以斷線一小時期間停 3 件不會響。拿掉 `fault` 那個條件或 7 天 tests/checkup_flow.rs 紅。
    pub fn checkups_failing(&self, now: Millis) -> Result<Option<CheckupFailing>, StoreError> {
        let from = now.saturating_sub(CHECKUP_FAILING_DAYS * 86_400_000);
        let mut stmt = self.reader.conn.prepare(
            "SELECT c.job_id, j.title, c.state = 'gave_up', c.why, c.at \
             FROM checkups c JOIN jobs j ON j.id = c.job_id \
             WHERE (c.state = 'done' OR (c.state = 'gave_up' AND c.fault = 'own')) AND c.at >= ?1 \
             ORDER BY c.at DESC, c.job_id DESC, c.run DESC LIMIT ?2",
        )?;
        let limit = i64::try_from(CHECKUP_FAILING_RUNS).unwrap_or(i64::MAX);
        let rows = stmt.query_map(rusqlite::params![from, limit], |r| {
            Ok((
                r.get::<_, JobId>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, bool>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Millis>(4)?,
            ))
        })?;
        let rows: Vec<_> = rows.collect::<Result<_, _>>()?;
        if rows.len() < CHECKUP_FAILING_RUNS || rows.iter().any(|(_, _, failed, _, _)| !failed) {
            return Ok(None);
        }
        let since = rows.iter().map(|(.., at)| *at).min().unwrap_or(now);
        Ok(rows
            .into_iter()
            .next()
            .map(|(job, title, _, why, _)| CheckupFailing {
                job,
                title,
                why,
                since,
            }))
    }

    /// 還沒談完的塊，每塊帶裡面的每一件。
    pub fn blocks(&self) -> Result<Vec<super::BlockRow>, StoreError> {
        self.reader.blocks(None)
    }

    /// `since` 之後人關掉的剩事（劃掉的、記成做好了的），〔拿回來〕用。
    pub fn leftovers_closed(&self, since: Millis) -> Result<Vec<super::LeftoverRow>, StoreError> {
        self.reader.leftovers_closed(since)
    }

    /// 記下的事還在清單上的（規則在 `store/notes.rs`）。
    pub fn notes(&self) -> Result<Vec<super::notes::NoteRow>, StoreError> {
        self.reader.notes()
    }

    /// 記下的事三天內劃掉、還拿得回來的。
    pub fn notes_dropped(&self, now: Millis) -> Result<Vec<super::notes::NoteRow>, StoreError> {
        self.reader.notes_dropped(now)
    }

    /// 小事清單上還沒清掉的，與每件在哪一批、或在等什麼。
    pub fn chores(&self, now: Millis) -> Result<Vec<super::ChoreRow>, StoreError> {
        self.reader.chores(now)
    }

    /// 新面板〔收尾〕的做完的結果：起點（`results_start_in`）以後交接的，扣掉按過〔看完了〕的（`results_seen`）。
    /// 誰讓它合進去照合併那格的 `Side::merge_by`，跟說明裡「合併是誰同意的」同一支。
    pub fn results(&self, now: Millis) -> Result<Vec<ResultRow>, StoreError> {
        let conn = &self.reader.conn;
        let start = results_start_in(conn)?;
        let left = handed_over_in(conn, start, None, Unseen::Only)?;
        let ids: Vec<JobId> = left.iter().map(|d| d.job).collect();
        let sides = self.sides(&ids, now)?;
        left.into_iter()
            .map(|done| {
                let side = sides.get(&done.job);
                let merged = side.filter(|s| s.pr.as_ref().is_some_and(|p| p.state == "merged"));
                let merged = merged.and_then(Side::merge_by).map(|by| match by {
                    "pr_merge" => "you",
                    _ => "auto",
                });
                Ok(ResultRow {
                    touched: match merged {
                        Some(_) => touched_of(conn, done.job)?,
                        None => None,
                    },
                    done,
                    merged,
                })
            })
            .collect()
    }

    /// 每個訂閱帳號，照名字排；用量照段名排（5 小時在 7 天前面）。
    pub fn accounts(&self) -> Result<Vec<AccountRow>, StoreError> {
        let conn = &self.reader.conn;
        let mut stmt = conn.prepare(
            "SELECT account, stopped_at, stopped_until, stopped_raw, read_at FROM accounts ORDER BY account",
        )?;
        let mut out = stmt
            .query_map([], |r| {
                let (at, raw): (Option<Millis>, Option<String>) = (r.get(1)?, r.get(3)?);
                let until = r.get(2)?;
                Ok(AccountRow {
                    account: r.get(0)?,
                    stopped: at.zip(raw).map(|(at, raw)| (at, until, raw)),
                    read_at: r.get(4)?,
                    usage: Vec::new(),
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut stmt = conn.prepare(
            "SELECT span, used, resets_at FROM account_usage WHERE account = ?1 ORDER BY span",
        )?;
        for a in &mut out {
            a.usage = stmt
                .query_map([&a.account], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<Result<_, _>>()?;
        }
        Ok(out)
    }

    /// 最近 `days` 天（含今天，台北日期字串照字典序比）網頁按鈕按了幾次、幾次回畫面過期。
    pub fn press_days(&self, since_day: &str) -> Result<(i64, i64), StoreError> {
        let sql = "SELECT coalesce(sum(total), 0), coalesce(sum(stale), 0) FROM press_days WHERE day >= ?1";
        Ok(self
            .reader
            .conn
            .query_row(sql, [since_day], |r| Ok((r.get(0)?, r.get(1)?)))?)
    }

    /// 登記過子專案的專案與它們的子專案，照登記先後（網頁整包頂層的 `subprojects`）。
    pub fn subprojects(&self) -> Result<Vec<SubBoard>, StoreError> {
        super::apply::subproject::board(&self.reader.conn)
    }

    /// 你上次按〔全部看過〕的時間。
    pub fn seen_all_at(&self) -> Result<Option<Millis>, StoreError> {
        let sql = "SELECT seen_all_at FROM web_state WHERE id = 1";
        let at: Option<Option<Millis>> = self
            .reader
            .conn
            .query_row(sql, [], |r| r.get(0))
            .optional()?;
        Ok(at.flatten())
    }

    /// 這幾件工作附帶的東西，每件一份（什麼都沒有的也有一份空的）。
    /// `now` 給 `wait` 用：條件到了的現在能不能自己開始，跟寫入那筆交易問同一支（`pace.rs` 的 `may_start`）。
    #[expect(
        clippy::too_many_lines,
        reason = "工作附帶的每一樣東西一句查詢，全在同一次讀取裡，不會前後對不起來"
    )]
    pub fn sides(&self, ids: &[JobId], now: Millis) -> Result<BTreeMap<JobId, Side>, StoreError> {
        let mut all: BTreeMap<JobId, Side> = ids.iter().map(|id| (*id, Side::default())).collect();
        for (id, lines) in self.reader.lines_shown(ids)? {
            all.entry(id).or_default().lines = lines;
        }
        for (id, shown) in super::read::shown_shas(&self.reader.conn, ids)? {
            all.entry(id).or_default().shown = shown;
        }
        let rows = std::cell::RefCell::new(Vec::new());
        self.each(
            &format!("SELECT id, project, title, sub, fingerprint FROM jobs WHERE id {THESE}"),
            ids,
            |r| {
                let row = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?);
                rows.borrow_mut().push(row);
                Ok(())
            },
        )?;
        for (id, p) in super::apply::subproject::placed(&self.reader.conn, rows.into_inner())? {
            let side = all.entry(id).or_default();
            (side.sub, side.sub_auto, side.subs_here) = (p.sub, p.auto, p.here);
        }
        // 每句的第一欄都是工作編號。
        let mut put = |sql: &str, f: &dyn Fn(&mut Side, &Row) -> rusqlite::Result<()>| {
            self.each(sql, ids, |r| f(all.entry(r.get(0)?).or_default(), r))
        };
        // 一件最多一列的那幾張表併成一句；接不到的每一欄都是空的，用一定有值的那欄認有沒有。
        put(
            &format!(
                "SELECT j.id, j.risk_why, s.at, o.dir, p.number, p.url, p.state, \
                 z.pressed_at, z.until, z.on_news, p.head, p.approved_head, p.others, \
                 p.local_only, {}, y.at FROM jobs j \
                 LEFT JOIN seen s ON s.job_id = j.id LEFT JOIN outputs o ON o.job_id = j.id \
                 LEFT JOIN prs p ON p.job_id = j.id LEFT JOIN snoozes z ON z.job_id = j.id \
                 LEFT JOIN priority y ON y.job_id = j.id \
                 WHERE j.id {THESE}",
                super::read::listed_child("j")
            ),
            &|s, r| {
                s.risk_why = r.get(1)?;
                s.listed = r.get(14)?;
                s.priority = r.get(15)?;
                s.seen_at = r.get(2)?;
                s.output_dir = r.get(3)?;
                if let Some(number) = r.get(4)? {
                    s.pr = Some(PrRow {
                        number,
                        url: r.get(5)?,
                        state: r.get(6)?,
                        head: r.get(10)?,
                        approved_head: r.get(11)?,
                        agreed: None,
                        others: r.get(12)?,
                        local_only: r.get(13)?,
                    });
                }
                if let Some(pressed_at) = r.get(7)? {
                    s.snooze = Some(SnoozeRow {
                        until: r.get(8)?,
                        on_news: r.get(9)?,
                        pressed_at,
                    });
                }
                Ok(())
            },
        )?;
        put(
            &format!(
                "SELECT d.job_id, d.due FROM dues d WHERE d.id = \
                 (SELECT max(id) FROM dues WHERE job_id = d.job_id) AND d.job_id {THESE}"
            ),
            &|s, r| {
                s.due = r.get(1)?;
                Ok(())
            },
        )?;
        put(&BEHIND.replace("{THESE}", THESE), &|s, r| {
            s.behind = r.get(1)?;
            Ok(())
        })?;
        // 碰過衝突的很少，才逐件問同意還算不算數。
        let hit = std::cell::RefCell::new(Vec::new());
        self.each(
            &format!("SELECT job_id FROM prs WHERE agreed_hit = 1 AND job_id {THESE}"),
            ids,
            |r| {
                hit.borrow_mut().push(r.get(0)?);
                Ok(())
            },
        )?;
        // 標了的很少，才逐件讀回步驟表與狀態來算。
        let marks = std::cell::RefCell::new(Vec::new());
        self.each(
            &format!("SELECT job_id FROM plan_looks WHERE job_id {THESE}"),
            ids,
            |r| {
                marks.borrow_mut().push(r.get(0)?);
                Ok(())
            },
        )?;
        for id in marks.into_inner() {
            if let Some(Read::Ok(r)) = self.reader.job(id)?
                && r.table.is_some()
            {
                let frozen = self.reader.frozen(&r.row.fingerprint)?;
                all.entry(id).or_default().look =
                    super::apply::look::look_of(&self.reader.conn, id, &frozen, &r.row.job)?;
            }
        }
        // 統籌工作勾著的也很少，它底下還沒結束的才逐件看管不管得到。
        let kids = std::cell::RefCell::new(Vec::new());
        self.each(
            &format!(
                "SELECT c.id FROM jobs c JOIN grants g ON g.job_id = c.parent_job AND g.what = 'children_plan' \
                 WHERE g.given = 1 AND c.status NOT IN ('done', 'cancelled') AND c.id {THESE}"
            ),
            ids,
            |r| {
                kids.borrow_mut().push(r.get(0)?);
                Ok(())
            },
        )?;
        for id in kids.into_inner() {
            if let Some(Read::Ok(r)) = self.reader.job(id)?
                && r.table.is_some()
            {
                let frozen = self.reader.frozen(&r.row.fingerprint)?;
                all.entry(id).or_default().lead_plan = self.reader.lead_plan(id, &frozen)?;
            }
        }
        for id in hit.into_inner() {
            if let Some(pr) = all.entry(id).or_default().pr.as_mut() {
                pr.agreed = super::apply::grant::agreed(&self.reader.conn, id, false)?;
            }
        }
        // 停著等你、標了「不用管」「抓重點」的很少，才逐件讀回步驟表與狀態來算。
        let labeled = std::cell::RefCell::new(Vec::new());
        self.each(
            &format!(
                "SELECT id FROM jobs WHERE status = 'waiting_you' AND depth IN ('skip', 'gist') AND id {THESE}"
            ),
            ids,
            |r| {
                labeled.borrow_mut().push(r.get(0)?);
                Ok(())
            },
        )?;
        for id in labeled.into_inner() {
            if let Some(Read::Ok(r)) = self.reader.job(id)?
                && r.table.is_some()
            {
                let frozen = self.reader.frozen(&r.row.fingerprint)?;
                all.entry(id).or_default().label_pass =
                    super::apply::look::label_pass(&self.reader.conn, id, &frozen, &r.row.job)?;
            }
        }
        // 停著等你的才問；停的是不是看結論那關由畫面那邊看。
        let stopped = std::cell::RefCell::new(Vec::new());
        self.each(
            &format!("SELECT id FROM jobs WHERE status = 'waiting_you' AND id {THESE}"),
            ids,
            |r| {
                stopped.borrow_mut().push(r.get(0)?);
                Ok(())
            },
        )?;
        for id in stopped.into_inner() {
            let side = all.entry(id).or_default();
            if side.shown.contains_key(HANDOFF) {
                side.conclusion = self.reader.conclusion(id)?;
            }
        }
        for id in super::apply::reopen::offered(&self.reader.conn, ids)? {
            all.entry(id).or_default().reopen = true;
        }
        let mut put = |sql: &str, f: &dyn Fn(&mut Side, &Row) -> rusqlite::Result<()>| {
            self.each(sql, ids, |r| f(all.entry(r.get(0)?).or_default(), r))
        };
        put(
            &format!(
                "SELECT job_id, max(n), images, at, sha, kind FROM mockups WHERE job_id {THESE} GROUP BY job_id, kind"
            ),
            &|s, r| {
                let row = Some(mockup_row(r)?);
                match r.get::<_, String>(5)?.as_str() {
                    MOCKUP => s.mockup = row,
                    SHOTS => s.shots = row,
                    _ => {}
                }
                Ok(())
            },
        )?;
        put(
            &format!("SELECT job_id, what, given, head, at FROM grants WHERE job_id {THESE}"),
            &|s, r| {
                s.grants.push(GrantRow {
                    what: r.get(1)?,
                    given: r.get(2)?,
                    head: r.get(3)?,
                    at: r.get(4)?,
                });
                Ok(())
            },
        )?;
        put(
            &format!(
                "SELECT q.job_id, q.id, q.question, q.context, q.options, q.default_answer, q.undoable, q.due_at, q.asked_at \
                 FROM questions q JOIN jobs j ON j.id = q.job_id AND j.run = q.run \
                 WHERE q.answer IS NULL AND q.job_id {THESE} ORDER BY q.id"
            ),
            &|s, r| {
                s.questions.push(QuestionRow {
                    id: r.get(1)?,
                    question: r.get(2)?,
                    context: r.get(3)?,
                    options: r.get(4)?,
                    default_answer: r.get(5)?,
                    undoable: r.get(6)?,
                    due_at: r.get(7)?,
                    asked_at: r.get(8)?,
                });
                Ok(())
            },
        )?;
        // 本機與 GitHub 各取執行編號最大那列，兩邊都有時取比較晚的執行、同一次執行取比較晚寫的。
        put(&checks_sql(THESE), &|s, r| {
            s.check = Some(check_row(r)?);
            Ok(())
        })?;
        put(
            &format!(
                "SELECT {RUN_COLUMNS} FROM runs WHERE ended_at IS NULL AND job_id {THESE} ORDER BY job_id, run"
            ),
            &|s, r| {
                s.open_run = Some(run_row(r)?);
                Ok(())
            },
        )?;
        put(
            &format!(
                "SELECT job_id, max(last_output_at), max(run), \
                 max(CASE WHEN ended_at IS NULL THEN doing END), \
                 max(CASE WHEN ended_at IS NULL THEN retry END) \
                 FROM runs WHERE job_id {THESE} GROUP BY job_id"
            ),
            &|s, r| {
                s.last_output_at = r.get(1)?;
                s.last_run = r.get(2)?;
                s.doing = r.get(3)?;
                s.retry = r.get(4)?;
                Ok(())
            },
        )?;
        put(
            &format!(
                "SELECT job_id, max(run), returned -> '$.judged', coalesce(ended_at, started_at) \
                 FROM runs WHERE json_type(returned, '$.judged') IS NOT NULL AND job_id {THESE} GROUP BY job_id"
            ),
            &|s, r| {
                s.judged = Some((r.get(2)?, r.get(3)?, r.get(1)?));
                Ok(())
            },
        )?;
        put(
            &format!(
                "SELECT job_id, max(at) FROM history \
                 WHERE kind IN ('approved', 'rejected', 'retried', 'fact_given') AND job_id {THESE} GROUP BY job_id"
            ),
            &|s, r| {
                s.answered_at = r.get(1)?;
                Ok(())
            },
        )?;
        put(
            &format!(
                "SELECT job_id, max(seq) FROM history WHERE kind = 'approved' AND job_id {THESE} GROUP BY job_id"
            ),
            &|s, r| {
                s.approved = r.get(1)?;
                Ok(())
            },
        )?;
        put(
            &format!(
                "SELECT job_id, json_extract(note, '$.step'), seq FROM history \
                 WHERE kind = 'skipped' AND json_type(note, '$.step') = 'integer' AND job_id {THESE}"
            ),
            &|s, r| {
                // 負的格子只會是手改的資料，不當成哪一格。
                if let Ok(step) = usize::try_from(r.get::<_, i64>(1)?) {
                    s.skipped.push((step, r.get(2)?));
                }
                Ok(())
            },
        )?;
        put(
            &format!(
                "SELECT job_id, json_extract(note, '$.run'), seq FROM history \
                 WHERE kind = 'entered' AND json_type(note, '$.run') = 'integer' AND job_id {THESE}"
            ),
            &|s, r| {
                s.entered.insert(r.get(1)?, r.get(2)?);
                Ok(())
            },
        )?;
        let busy = child_busy("c");
        put(
            &format!(
                "SELECT c.parent_job, c.id, c.title, \
                 (NOT {busy} AND c.status IS NOT 'cancelled'), \
                 coalesce(c.status = 'cancelled', 0), c.place_since, \
                 (SELECT h.actor FROM history h WHERE h.job_id = c.id AND h.kind = 'cancelled' \
                  ORDER BY h.seq DESC LIMIT 1), \
                 coalesce(c.dropped_reason, (SELECT CAST(json_extract(h.note, '$.note') AS TEXT) FROM history h \
                  WHERE h.job_id = c.id AND h.kind = 'rejected' ORDER BY h.seq DESC LIMIT 1)) \
                 FROM jobs c JOIN (SELECT parent_job, max(parent_run) AS run FROM jobs \
                  WHERE parent_job {THESE} GROUP BY parent_job) b \
                 ON c.parent_job = b.parent_job AND c.parent_run = b.run ORDER BY c.id"
            ),
            &|s, r| {
                s.children.push(ChildRow {
                    id: r.get(1)?,
                    title: r.get(2)?,
                    done: r.get(3)?,
                    cancelled: r.get(4)?,
                    place_since: r.get(5)?,
                    by: r.get(6)?,
                    reason: r.get(7)?,
                });
                Ok(())
            },
        )?;
        put(
            &format!(
                "SELECT m.merged_into, m.id, m.title, m.place_since, {}, \
                 (SELECT CAST(json_extract(h.note, '$.from') AS TEXT) FROM history h WHERE h.job_id = m.id \
                  AND h.kind = 'retitled' ORDER BY h.seq LIMIT 1) \
                 FROM jobs m WHERE m.merged_into {THESE} ORDER BY m.place_since, m.id",
                super::apply::brief::first_sql("about", "m")
            ),
            &|s, r| {
                s.merged_in.push(MergedRow {
                    id: r.get(1)?,
                    title: r.get(2)?,
                    at: r.get(3)?,
                    about: r.get(4)?,
                    first_title: r.get(5)?,
                });
                Ok(())
            },
        )?;
        put(
            &format!(
                "SELECT job_id, id, slot, press, at, due_at FROM held \
                 WHERE ended IS NULL AND job_id {THESE} ORDER BY id"
            ),
            &|s, r| {
                s.held.push(held_row(r)?);
                Ok(())
            },
        )?;
        put(
            &format!(
                "SELECT job_id, id, text, at FROM chat WHERE {UNSENT} AND job_id {THESE} ORDER BY id"
            ),
            &|s, r| {
                let line = ChatLine {
                    id: r.get(1)?,
                    text: r.get(2)?,
                    at: r.get(3)?,
                };
                s.words.push(ToLook { line, read: false });
                Ok(())
            },
        )?;
        let read = std::cell::RefCell::new(Vec::new());
        self.each(
            &format!(
                "SELECT DISTINCT c.job_id FROM chat c JOIN prs p ON p.job_id = c.job_id AND p.state <> 'merged' \
                 WHERE c.who = 'you' AND c.must_sort = 1 AND c.delivered_at IS NOT NULL \
                 AND c.settled_at IS NULL AND c.job_id {THESE}"
            ),
            ids,
            |r| {
                read.borrow_mut().push(r.get(0)?);
                Ok(())
            },
        )?;
        for id in read.into_inner() {
            let words = self.reader.to_look_at(id)?;
            all.entry(id).or_default().words = words;
        }
        let talks = std::cell::RefCell::new(Vec::new());
        self.each(
            &format!(
                "SELECT DISTINCT job_id FROM said_sorted WHERE kind = 'talking' AND job_id {THESE}"
            ),
            ids,
            |r| {
                talks.borrow_mut().push(r.get(0)?);
                Ok(())
            },
        )?;
        for id in talks.into_inner() {
            let left = still_talking(self.reader.conn(), id)?;
            all.entry(id).or_default().talking = left.map(|l| l.list).unwrap_or_default();
        }
        let held = self
            .reader
            .may_start(now)?
            .err()
            .map(super::apply::pace::Held::code);
        let waiting = std::cell::RefCell::new(Vec::new());
        self.each(
            &format!("SELECT job_id FROM waits WHERE job_id {THESE}"),
            ids,
            |r| {
                waiting.borrow_mut().push(r.get(0)?);
                Ok(())
            },
        )?;
        for id in waiting.into_inner() {
            all.entry(id).or_default().wait = self.reader.wait_of(id)?.map(|w| WaitNow {
                on: w.on,
                parked: true,
                picked: w.picked,
                since: w.at,
                met_at: w.met_at,
                held_by: held.filter(|_| w.met_at.is_some()),
            });
        }
        // 按過開始、條件都到了卻還沒開始的：記下條件到的那刻（面板照它判停了多久）。
        // 開工時就寫好要等什麼的沒有那一列；條件到了又被擋著時才有得說，平常由 `waits_for` 寫。
        for c in self.reader.start_candidates()? {
            let Some(side) = all.get_mut(&c.job) else {
                continue;
            };
            if gate(&c.waits, c.not_before, now) != Gate::Go {
                continue;
            }
            side.start_due = Some(self.reader.start_due_at(c.job)?);
            if held.is_some() {
                // 沒有要等的了、卻還沒開始：AI 拿掉最後一件要等的（使用者拿掉的當場就開始）。照樣寫出被什麼擋、按得到〔不再等待〕。
                let last = self.reader.last_met(c.job)?;
                side.wait = last
                    .or(Some((WaitOn::Date(now), now)))
                    .map(|(on, at)| WaitNow {
                        on,
                        parked: false,
                        picked: None,
                        since: at,
                        met_at: Some(at),
                        held_by: held,
                    });
            }
        }
        Ok(all)
    }

    /// 一句 SQL 收這幾件的編號（`?1`），每列叫一次 `f`。
    fn each(
        &self,
        sql: &str,
        ids: &[JobId],
        mut f: impl FnMut(&Row) -> rusqlite::Result<()>,
    ) -> Result<(), StoreError> {
        let mut stmt = self.reader.conn.prepare(sql)?;
        let mut rows = stmt.query([ids_json(ids)])?;
        while let Some(r) = rows.next()? {
            f(r)?;
        }
        Ok(())
    }
}

/// 欄位順序：工作, 編號, slot, 送來的內容, 按下時間, 到時時間。
pub(super) fn held_row(r: &Row) -> rusqlite::Result<HeldRow> {
    Ok(HeldRow {
        job: r.get(0)?,
        id: r.get(1)?,
        slot: r.get(2)?,
        press: r.get(3)?,
        at: r.get(4)?,
        due_at: r.get(5)?,
    })
}

/// 欄位順序：工作, 第幾版, 圖, 時間, 指紋。
fn mockup_row(r: &Row) -> rusqlite::Result<MockupRow> {
    Ok(MockupRow {
        n: r.get(1)?,
        images: r.get(2)?,
        at: r.get(3)?,
        sha: r.get(4)?,
    })
}
