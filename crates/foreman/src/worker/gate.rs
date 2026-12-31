//! 起 AI 工人前要過的關，與撞額度時停帳號的那幾句話。巡查（`watch.rs` 的 `try_start` 第 5.5 步）照這裡判，
//! 網頁拿同一份結果現算每件工作的 `ai.blocked`（`web/data/job.rs`）、頁頂多一則沒設擋的提醒（`web/data/mod.rs`）；
//! 指令問哪件在等什麼，指令通道（`inbox/serve.rs`）也從這份答。
//!
//! 照這個順序查，先碰到哪關沒過就寫那關的原因，後面的不查：
//! 1. 7 天那道擋（啟動時的 `--ai-path-prepend`，AI 要裝套件時新版上架不滿 7 天不准裝）有給：沒給一支 Claude Code 都不起。
//!    只查有沒有給、資料夾在不在由 `cmd_run.rs` 開場查；驗過紀錄沒記當初用哪個資料夾，換資料夾擋不到（README 寫了）。
//! 2. 手上有驗過、能用的 Claude Code：換版那一格（`watch.rs` 的 `AiProgram`）是空的就不起，`claude_keeper.rs` 挑到驗過的填上才放行。
//!    原因與怎麼修寫在頁頂那則提醒（`claude_keeper::idle_text`），列上只叫人看頁頂。
//! 3. 這次會用的帳號沒停著：資料檔有帳號停著時，讀一次現在登入的是誰（跟工人同一支指令，上限 `ACCOUNT_LIMIT`），
//!    是停著的那個、或讀不到，就不起（寧可晚跑，不冒險起 AI 撞牆）。`NO_ACCOUNT` 那一列停著時一律不起：
//!    撞額度那次讀不到是哪個帳號，不知道換了沒。沒有帳號停著就不讀（平常一輪不多花時間）。
//! 4. 這次會用的帳號沒有快用完（`near`）：做到一半撞上限被停，不如先等重算或換到別的帳號。讀不到現在登入誰就不擋：
//!    這一關只是省得白做一半，真的用完還有第 3 關接。
//! 5. 你沒在編輯器開著這一格要接回的那段對話（`editor.rs`）。不綁撞額度開關：升版檢查的對話一樣可能被人打開。
//!    登記讀不懂時照常起，頁頂亮一則提醒（`set_editor`、`editor_health`）。
//! 6. 本機保護清單讀得懂（`guard/local.rs`；只有 `foreman run --ai claude` 有這份）。讀不懂不起、修好下一輪自己接著做；
//!    檔不在照常起，頁頂亮一則提醒（`set_places_missing`、`places_health`）。
//! 7. 這一格要用的手冊段落讀得到（`handbook.rs`；只有 `foreman run --ai claude` 讀手冊）。讀不到不起、每輪再讀，修好自己接著做。
//!
//! 都過了才問電腦忙不忙（`queue.rs`），那一關連跑檢查的程式格子也要問。被上面哪一關擋下的都不占隊伍。
//!
//! 前四關只擋要叫 AI 的格子、而且派工單開著撞額度開關（`Config::quota_pause`；升版檢查關著，它本來就在驗版本）。
//! 程式格子不擋：它不叫 AI，不用額度。

use crate::digest::Digest;
use crate::store::snap::AccountRow;
use crate::store::{Changed, JobId, Millis, RunRow, StopAccount, Usage};
use crate::taipei;
use crate::worker::message::Quota;
use foreman_core::decide::Status;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// 撞額度時說的重算時間已經過了，至少停多久（毫秒）。1 分鐘：時鐘差個幾秒不會讓它一直轉，真的已經重算了也只晚一分鐘。
/// tests/watch_tick.rs 第 69 列守。
pub const MIN_STOP: Millis = 60_000;

/// 撞額度那次讀不到是哪個帳號時，停的那一列叫這個名字（`accounts.account` 不能空）。
pub const NO_ACCOUNT: &str = "（讀不到帳號）";

/// 巡查讀現在登入誰最多等多久。實測 0.04 秒；2 秒還沒好當成讀不到（有帳號停著時一律不起），過 `ACCOUNT_KEEP` 再讀。
/// 這一步在巡查那條執行緒上同步等，算在每輪的時間裡，所以比工人起 AI 前那次（`run.rs` 的 `WORKER_ACCOUNT_LIMIT`，10 秒）短。
/// 實測機器忙時常超過 2 秒、帳號停著的期間一直讀不到，再放寬（同時把 `ACCOUNT_KEEP` 拉長，讓每輪平均不變）。
pub const ACCOUNT_LIMIT: Duration = Duration::from_secs(2);

/// 巡查讀到的「現在登入誰」記多久（毫秒）才重讀。帳號停著的期間每輪都要問這一句，每輪（約一秒）都起一支
/// `claude auth status` 太貴（機器忙時一支要到上限 2 秒，整輪被拖住）；換帳號的工具本來就是每分鐘看一次，
/// 記 15 秒不會比每輪讀晚發現多少。撞額度當下（`watch.rs` 的 `take_quota`）不用這份，一定重讀。
/// tests/watch_tick.rs 第 67 列數讀了幾次。
pub const ACCOUNT_KEEP: crate::store::Millis = 15_000;

/// 額度用到幾成（百分比）就先不起新的 AI：（段名, 給人看的, 門檻）。只管某個模型的那幾段不看。
/// 這台電腦的換帳號工具 5 小時用到 90%、7 天用到 98% 就換；門檻要比它高，不然有帳號可換卻先停住。它改了要一起看。
pub const NEAR: [(&str, &str, i64); 2] = [("five_hour", "5 小時", 95), ("seven_day", "7 天", 99)];

/// 額度數字離上次問到多久（毫秒）算舊，要放一件出去問新的。數字只有自己的 AI 在跑時才會更新：官方提早重算、
/// 換了方案時，不重問的話一個舊的 99% 會讓全部停到 7 天後。一小時：放出去的那件可能真的撞上限、白做一半，一天最多
/// 24 次還可以接受，也遠短於 5 小時那段。額度其實回來了卻還在等，就縮短；常常放出去就撞上限，就加長。
pub const READ_OLD: Millis = 3_600_000;

/// 巡查多久沒走完一輪算停住（毫秒），首頁寫出來。2 分鐘：2026-12-19 到 24 日的紀錄扣掉整台電腦停住那次，
/// 正式版最慢一輪 16.4 秒、測試環境 51.9 秒，不會為了普通的慢亂叫。正常的一輪會超過它時再放寬。
pub const STALL_AFTER: Millis = 120_000;

/// 為什麼沒叫 AI（網頁格式 `ai.blocked.why` 的字）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// 現在登入的帳號停著。
    Quota,
    /// 有帳號停著、卻讀不到現在登入的是誰。
    QuotaUnknown,
    /// 少了 7 天那道擋。
    NoAgeGate,
    /// 沒有驗過、能用的 Claude Code。
    ClaudeUnverified,
    /// 使用者在編輯器開著這一格要接回的那段對話（`editor.rs`）。
    EditorOpen,
    /// 本機保護清單讀不懂（`guard/local.rs`）。
    BadGuard,
    /// 手冊裡「什麼時候該問」那兩段讀不到（`handbook.rs`）：每個准問的 AI 格子都要用。
    BadHandbook,
    /// 只有這一格的提示詞要用的手冊段落讀不到：別的格子照樣起。
    BadHandbookPart,
    /// 現在登入的帳號額度快用完。
    QuotaNear,
    /// 電腦忙，還沒輪到（`queue.rs`）。
    Busy,
    /// 電腦不忙，離上一件開始還不夠久（`queue.rs`）。
    Queued,
    /// 這台有別的本機檢查握著位置（`checks_queue.rs`）：編輯器裡的 AI 或別件工作在跑，跑完就換這件。
    LocalChecks,
    /// 同上，但握著位置的那條這一陣子幾乎沒用處理器，可能卡住：要人看一下。
    LocalChecksStuck,
}

impl Why {
    /// 這個原因是不是「一支 AI 都起不來」：通知靠它認 AI 停著（`Gate::ai_halted`）。
    /// 額度與排隊時間到了自己接著做，編輯器只擋那一件、手冊的一段壞了只擋用到它的，都不算。不寫 `_`：多一種時這裡編不過。
    pub fn stops_all(self) -> bool {
        match self {
            Why::NoAgeGate | Why::ClaudeUnverified | Why::BadGuard | Why::BadHandbook => true,
            Why::Quota
            | Why::QuotaUnknown
            | Why::QuotaNear
            | Why::EditorOpen
            | Why::BadHandbookPart
            | Why::Busy
            | Why::Queued
            | Why::LocalChecks
            | Why::LocalChecksStuck => false,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Why::Quota => "quota",
            Why::QuotaUnknown => "quota_unknown",
            Why::NoAgeGate => "no_age_gate",
            Why::ClaudeUnverified => "claude_unverified",
            Why::EditorOpen => "editor_open",
            Why::BadGuard => "bad_guard",
            Why::BadHandbook => "bad_handbook",
            Why::BadHandbookPart => "bad_handbook_part",
            Why::QuotaNear => "quota_near",
            Why::Busy => "busy",
            Why::Queued => "queued",
            Why::LocalChecks => "local_checks",
            Why::LocalChecksStuck => "local_checks_stuck",
        }
    }

    /// 網頁列上的標籤字，`job list`、`job show` 印同一個。畫面那份是 `web/js/text.js` 的 `BLOCKED_LABEL`，
    /// tests/cli_job_inbox.rs 比兩邊。
    pub fn label(self) -> &'static str {
        match self {
            Why::Quota | Why::QuotaUnknown | Why::QuotaNear => "等額度",
            Why::Busy => "等電腦",
            Why::Queued => "等前一件",
            Why::LocalChecks | Why::LocalChecksStuck => "等這台的檢查",
            Why::EditorOpen => "等你關對話",
            Why::NoAgeGate
            | Why::ClaudeUnverified
            | Why::BadGuard
            | Why::BadHandbook
            | Why::BadHandbookPart => "沒起 AI",
        }
    }
}

/// 一件工作這一輪為什麼還沒起：沒叫 AI，或跑檢查那格還在排（`queue.rs`）。原因、最快幾點會再試（不知道是空的）、給人看的一句。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocked {
    pub why: Why,
    pub until: Option<Millis>,
    pub raw: String,
}

/// 被擋的原因對這件現在算不算數，網頁與指令共用：只對「在跑、還沒交給工人」的成立。清單一輪才換一次，
/// 這中間工人起了就不算。`running` 是 `store::read::ai_of` 算的；程式格子一律算在跑，排隊中的那種另外認：
/// 這次執行（`open`）還沒借出。拿掉後面那段 tests/web_data.rs 排隊那支與 tests/cli_job_inbox.rs 會紅。
pub fn holds(status: &Status, running: Option<bool>, open: Option<&RunRow>) -> bool {
    matches!(status, Status::Running { .. })
        && (running != Some(true) || open.is_some_and(|o| o.worker.is_none()))
}

/// 沒設擋時那一句（每件被擋的工作、頁頂提醒都用）。
pub const NO_AGE_GATE_ROW: &str =
    "少了「新版套件滿 7 天才准裝」那道保護，AI 一支都不起；設好那道擋、重開控制程式就接著做";
/// 沒有驗過的版本時，那件工作列上那一句。原因每種不同、會變，只放頁頂那則。
pub const NO_CLAUDE_ROW: &str =
    "沒有驗過、能用的 Claude Code，AI 先不起；好了自己接著做，原因看頁頂";
/// 編輯器開著那段對話時，那件工作列上那一句。
pub const EDITOR_OPEN_ROW: &str = "你開著這段對話，打 /exit 或關掉那個視窗就接著做";
/// 登記讀不懂時頁頂那一句的開頭（後面接哪一筆、怎麼讀不懂）。
pub const EDITOR_UNREADABLE: &str =
    "編輯器偵測讀不懂登記，現在不會擋（你開著的對話，控制程式也可能接著寫）";
pub const NO_AGE_GATE_HEALTH: &str = "少了「新版套件滿 7 天才准裝」那道保護，AI 一支都不起。補法：啟動時加 --ai-path-prepend <放那道擋的資料夾>";
/// 沒給 gitleaks 時頁頂那一句（`outbound`：推送與開 PR 前查金鑰）。
pub const NO_GITLEAKS_HEALTH: &str =
    "少了推上 GitHub 前查金鑰，推送與開 PR 都會停下。補法：啟動時加 --gitleaks <路徑>";

/// 巡查、網頁與指令通道共用的那一份：7 天那道擋有沒有給、最近一輪每件被擋的工作。複本共用同一份（`Arc`）。
/// 巡查每輪結尾換成這一輪的（`publish`），跟上一輪不一樣時 `version` 加一、跟訂閱的說一聲（`subscribe`）：
/// 被擋的原因不寫進資料檔，沒有寫入就不會有通知，網頁要靠這一聲才知道要重拿首頁。
#[derive(Debug, Clone)]
pub struct Gate(Arc<Mutex<Shared>>);

#[derive(Debug, Default)]
struct Shared {
    age_gate: bool,
    /// 沒給 7 天那道擋時，控制程式從幾點開始這樣跑（頁頂提醒的「從什麼時候開始」）。
    since: Option<Millis>,
    blocked: BTreeMap<JobId, Blocked>,
    /// 沒給 `--gitleaks`：控制程式從幾點開始這樣跑（頁頂提醒）。有給、或不是 `foreman run` 建的是空的。
    no_gitleaks: Option<Millis>,
    /// 編輯器登記讀不懂：（給人看的一句, 從幾點開始）；讀得懂了清掉。
    editor: Option<(String, Millis)>,
    /// 沒有本機保護清單：（給人看的一句, 從幾點開始）；放好了清掉。
    places: Option<(String, Millis)>,
    /// 登記的教訓檔讀不到：（給人看的一句, 從幾點開始）；讀得到了清掉。
    lessons: Option<(String, Millis)>,
    /// 每天的備份那則提醒寫不進資料檔：（原文, 從幾點開始），要收掉的原文是空字串；寫進去了清掉。
    backup: Option<(String, Millis)>,
    /// 巡查上一輪走完的時間；沒有巡查在記的（測試、`claude-check`）是空的。
    round_at: Option<Millis>,
    /// 巡查同一件事一直做不成：（那個錯的原文, 第一次出現的時間）；好了是空的。
    trouble: Option<(String, Millis)>,
    /// 每日整理放在哪（`--digest`）；沒給是空的。
    digest: Option<Digest>,
    /// 巡查交過第一輪清單了沒。
    published: bool,
    version: u64,
    subscribers: Vec<Sender<Changed>>,
}

impl Shared {
    /// 記一次變動、跟訂閱的說一聲。
    fn changed(&mut self) {
        self.version = self.version.wrapping_add(1);
        self.subscribers.retain(|tx| tx.send(Changed::Page).is_ok());
    }
}

fn stalled(round_at: Option<Millis>, now: Millis) -> Option<Millis> {
    round_at.filter(|at| now.saturating_sub(*at) >= STALL_AFTER)
}

impl Gate {
    /// `age_gate`：啟動時給了 7 天那道擋。
    pub fn new(age_gate: bool) -> Gate {
        Gate(Arc::new(Mutex::new(Shared {
            age_gate,
            ..Shared::default()
        })))
    }

    /// 沒給 7 天那道擋，`since` 是控制程式開始跑的時間。
    pub fn without_age_gate(since: Millis) -> Gate {
        let gate = Gate::new(false);
        gate.lock().since = Some(since);
        gate
    }

    /// 沒給 `--gitleaks`（`cmd_run.rs` 開場叫），`since` 是控制程式開始跑的時間。
    pub fn without_gitleaks(&self, since: Millis) {
        self.lock().no_gitleaks = Some(since);
    }

    /// 沒給 gitleaks 時的頁頂提醒：（原文, 從幾點開始）；有給是空的。
    pub fn gitleaks_health(&self) -> Option<(&'static str, Millis)> {
        self.lock()
            .no_gitleaks
            .map(|since| (NO_GITLEAKS_HEALTH, since))
    }

    /// 每日整理放在哪（`cmd_run.rs` 開場叫）。放這裡是因為組整包、面板、按鈕本來就共用這一份。
    pub fn with_digest(&self, digest: Option<Digest>) {
        self.lock().digest = digest;
    }

    pub fn digest(&self) -> Option<Digest> {
        self.lock().digest.clone()
    }

    pub fn age_gate(&self) -> bool {
        self.lock().age_gate
    }

    /// 沒給 7 天那道擋時的頁頂提醒：（原文, 從幾點開始）；有給是空的。
    pub fn health(&self) -> Option<(&'static str, Option<Millis>)> {
        let g = self.lock();
        (!g.age_gate).then_some((NO_AGE_GATE_HEALTH, g.since))
    }

    /// 編輯器登記讀不懂時的頁頂提醒：（原文, 從幾點開始）；讀得懂是空的。
    pub fn editor_health(&self) -> Option<(String, Millis)> {
        self.lock().editor.clone()
    }

    /// 巡查每查一次編輯器那關就報一次：`bad` 是讀不懂的那句（讀得懂是空的）。變了（出現、換字、消失）才通知網頁；
    /// 同一句一直讀不懂時開始時間不動。
    pub fn set_editor(&self, bad: Option<String>, now: Millis) {
        self.note(|g| &mut g.editor, bad, now);
    }

    /// 沒有本機保護清單時的頁頂提醒：（原文, 從幾點開始）；有是空的。
    pub fn places_health(&self) -> Option<(String, Millis)> {
        self.lock().places.clone()
    }

    /// 巡查每輪報一次：`file` 是該有卻不在的那個檔（在就是空的）。變了才通知網頁。
    pub fn set_places_missing(&self, file: Option<&Path>, now: Millis) {
        let raw = file.map(|f| {
            format!(
                "沒有本機保護清單（{}），現在只保護程式裡那幾處；補法見 README",
                f.display()
            )
        });
        self.note(|g| &mut g.places, raw, now);
    }

    /// 登記的教訓檔讀不到時的頁頂提醒：（原文, 從幾點開始）；都讀得到是空的。跟起 AI 前那幾關無關（照常起），
    /// 放這裡是因為巡查與網頁本來就共用這一份。
    pub fn lessons_health(&self) -> Option<(String, Millis)> {
        self.lock().lessons.clone()
    }

    /// 巡查每輪報一次（`lessons::unreadable`）。變了才通知網頁。
    pub fn set_lessons(&self, bad: Option<String>, now: Millis) {
        self.note(|g| &mut g.lessons, bad, now);
    }

    /// 還沒寫進資料檔的那次備份提醒：（原文, 從幾點開始），要收掉的原文是空字串；都寫進去了是空的。
    /// 有的話，資料檔裡那則是舊的。
    pub fn backup_health(&self) -> Option<(String, Millis)> {
        self.lock().backup.clone()
    }

    /// 巡查交備份提醒（`cmd_run.rs`）：`write` 寫進資料檔，沒寫成就先放這裡、寫成了就收掉，回 `write` 的結果。
    /// 資料檔壞的剛好是放提醒的那張表時，首頁靠這份才看得到「先不要關控制程式」。跟起 AI 前那幾關無關，
    /// 放這裡是因為巡查與網頁本來就共用這一份。
    pub fn backup_alert(
        &self,
        open: Option<String>,
        now: Millis,
        write: impl FnOnce(Option<String>) -> Result<(), String>,
    ) -> Result<(), String> {
        let done = write(open.clone());
        let unwritten = done.is_err().then(|| open.unwrap_or_default());
        self.note(|g| &mut g.backup, unwritten, now);
        done
    }

    /// 巡查走完一輪。**只准巡查那條執行緒叫**（`cmd_run.rs` 的 `patrol`）：由別處定時更新的話，巡查死了它還會說平安
    /// （那樣改的話 tests/cli_run.rs「卡住期間時間不變」會紅）。平常不通知網頁，不然每秒重抓整頁；停過、剛恢復才通知。
    pub fn round_done(&self, now: Millis) {
        let mut g = self.lock();
        let was_stalled = stalled(g.round_at, now).is_some();
        g.round_at = Some(now);
        if was_stalled {
            g.changed();
        }
    }

    /// 巡查停住了：從幾點起沒動（上一輪走完的時間，停住期間不變）。沒停、或沒有巡查在記是空的。
    pub fn stalled_since(&self, now: Millis) -> Option<Millis> {
        stalled(self.lock().round_at, now)
    }

    /// 巡查每輪報一次同一件事是不是一直做不成。變了才通知網頁。開始時間由巡查給，不用 `note`：它會設成現在。
    pub fn set_trouble(&self, trouble: Option<(String, Millis)>) {
        let mut g = self.lock();
        if g.trouble != trouble {
            g.trouble = trouble;
            g.changed();
        }
    }

    pub fn trouble(&self) -> Option<(String, Millis)> {
        self.lock().trouble.clone()
    }

    /// 換掉一則頁頂提醒：`raw` 跟現在的一樣就不動（開始時間照舊），變了才通知網頁。
    fn note(
        &self,
        slot: fn(&mut Shared) -> &mut Option<(String, Millis)>,
        raw: Option<String>,
        now: Millis,
    ) {
        let mut g = self.lock();
        let held = slot(&mut g);
        let same = match (&raw, &*held) {
            (Some(new), Some((old, _))) => new == old,
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        *held = raw.map(|raw| (raw, now));
        g.changed();
    }

    /// 被擋的工作變了就收到一則 `Changed::Page`。收的一方丟掉了就不再送。
    pub fn subscribe(&self) -> Receiver<Changed> {
        let (tx, rx) = channel();
        self.lock().subscribers.push(tx);
        rx
    }

    /// 這件工作最近一輪被擋的原因；沒被擋是空的。
    pub fn blocked(&self, job: JobId) -> Option<Blocked> {
        self.lock().blocked.get(&job).cloned()
    }

    /// 有工作在等 AI、而 AI 全停著（最近一輪的結果）；巡查還沒交過第一輪是空的：不知道，不能當成沒停。
    pub fn ai_halted(&self) -> Option<bool> {
        let g = self.lock();
        g.published
            .then(|| g.blocked.values().any(|b| b.why.stops_all()))
    }

    /// 變過幾次（網頁拿來判斷要不要重送）。
    pub fn version(&self) -> u64 {
        self.lock().version
    }

    /// 換成這一輪的；跟上一輪不一樣才加 `version`。
    pub fn publish(&self, blocked: BTreeMap<JobId, Blocked>) {
        let mut g = self.lock();
        g.published = true;
        if g.blocked != blocked {
            g.blocked = blocked;
            g.changed();
        }
    }

    /// 鎖被弄壞（拿著鎖的執行緒 panic）照樣拿：裡面只是一份清單。
    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// 停著的帳號，每個是（帳號, 停到幾點）；停到幾點不知道是空的。
pub type Stopped = Vec<(String, Option<Millis>)>;

/// 停著的帳號：（帳號, 停到幾點）。停到的時間已經過了的不算（到期放開那筆寫入要等這一輪結尾，這裡先當放開了）。
pub fn stopped(accounts: &[AccountRow], now: Millis) -> Stopped {
    (accounts.iter())
        .filter_map(|a| (a.stopped.as_ref()).map(|(_, until, _)| (a.account.clone(), *until)))
        .filter(|(_, until)| until.is_none_or(|u| u > now))
        .collect()
}

/// 額度到門檻、還沒重算的一個帳號；兩段都到時是比較晚重算的那段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Near {
    pub account: String,
    pub span: &'static str,
    pub used: i64,
    pub resets_at: Millis,
    /// 數字太舊（`READ_OLD`）：不擋，放一件出去問新的。
    pub old: bool,
}

/// 額度快用完的帳號。`heard` 是每個帳號最近一次有 AI 問到額度的時間（只在記憶體）：問到同樣的數字不寫資料檔，
/// 光看 `read_at` 會以為沒問過。停著的不看（第 3 關管）。沒有 `read_at` 的也不看、不拿 `heard` 補：人工放開帳號時
/// 會清掉它（`store/writer.rs`），清掉就是「別管那個數字，照常叫」。
pub fn near(accounts: &[AccountRow], heard: &BTreeMap<String, Millis>, now: Millis) -> Vec<Near> {
    let mut out = Vec::new();
    let held = stopped(accounts, now);
    for a in accounts {
        if held.iter().any(|(name, _)| *name == a.account) {
            continue;
        }
        let Some(read_at) = a.read_at else { continue };
        let at = heard.get(&a.account).map_or(read_at, |h| read_at.max(*h));
        let hit = (a.usage.iter())
            .filter_map(|(span, used, resets_at)| {
                let (_, name, full) = NEAR.iter().find(|(s, _, _)| s == span)?;
                let resets_at = resets_at.filter(|r| *r > now)?;
                (used >= full).then_some((resets_at, *name, *used))
            })
            .max();
        if let Some((resets_at, span, used)) = hit {
            out.push(Near {
                account: a.account.clone(),
                span,
                used,
                resets_at,
                old: now.saturating_sub(at) >= READ_OLD,
            });
        }
    }
    out
}

/// 額度快用完那一關：現在登入的（`current`）是數字還新的那幾個之一就擋。
pub fn judge_near(now: Millis, near: &[Near], current: &str) -> Option<Blocked> {
    let hit = near.iter().find(|n| !n.old && n.account == current)?;
    Some(Blocked {
        why: Why::QuotaNear,
        until: Some(hit.resets_at),
        raw: format!(
            "帳號 {} 的 {}額度用了 {}%，{} 重算後自己接著做",
            hit.account,
            hit.span,
            hit.used,
            taipei::clock(now, hit.resets_at)
        ),
    })
}

/// 帳號那一關：`stopped` 是停著的帳號，`current` 是現在登入的（讀不到是原因）。過了回空的。
/// `NO_ACCOUNT` 停著時不管現在是誰一律不過；讀不到現在是誰而且有帳號停著也不過。
pub fn judge(
    now: Millis,
    stopped: &[(String, Option<Millis>)],
    current: &Result<String, String>,
    db_note: &str,
) -> Option<Blocked> {
    if stopped.is_empty() {
        return None;
    }
    let hit: Vec<&(String, Option<Millis>)> = match current {
        Ok(me) => stopped
            .iter()
            .filter(|(a, _)| a == me || a == NO_ACCOUNT)
            .collect(),
        Err(_) => stopped.iter().collect(),
    };
    if hit.is_empty() {
        return None;
    }
    let until = hit.iter().filter_map(|(_, u)| *u).min();
    let mut lines: Vec<String> = hit
        .iter()
        .map(|(a, u)| row_text(now, a, *u, db_note))
        .collect();
    let why = match current {
        Ok(_) => Why::Quota,
        Err(e) => {
            lines.insert(
                0,
                format!("讀不到現在登入的帳號（{e}），有帳號停著就先不起 AI"),
            );
            Why::QuotaUnknown
        }
    };
    Some(Blocked {
        why,
        until,
        raw: lines.join("；"),
    })
}

/// 工作那一列的第二行：停到幾點就寫幾點自己接著做；不知道幾點的寫怎麼放開（`db_note` 見 `watch.rs` 的 `Config`）。
fn row_text(now: Millis, account: &str, until: Option<Millis>, db_note: &str) -> String {
    match until {
        Some(u) => format!(
            "帳號 {account} 的額度用完了，{} 重算後自己接著做，不用你按",
            taipei::clock(now, u)
        ),
        None => format!(
            "帳號 {account} 停著、不知道幾點放開；看過後在終端機跑 foreman account release {account}{db_note} 放開"
        ),
    }
}

/// 一份額度換成要存的用量（每一段一筆）。
pub fn usage_of(q: &Quota) -> Vec<Usage> {
    q.windows
        .iter()
        .map(|(span, w)| Usage {
            span: span.clone(),
            used: w.used,
            resets_at: w.resets_at,
        })
        .collect()
}

/// 撞額度時停帳號那一筆：停到幾點（`Quota::stop_until`）、原文、頁頂那句（`db_note` 同 `row_text`）。
pub fn stop_of(now: Millis, account: &str, q: &Quota, db_note: &str) -> StopAccount {
    // 說的重算時間已經過了（或就是現在）：至少停 `MIN_STOP`。不然下一輪就放開重派，撞額度又不計次，可以一直轉。
    let until = q
        .stop_until()
        .map(|u| if u <= now { now + MIN_STOP } else { u });
    let alert = match until {
        Some(u) => format!(
            "帳號 {account} 的{}額度用完，{} 重算後自己接著跑",
            span_name(q),
            taipei::clock(now, u)
        ),
        None if q.status == "rejected" => format!(
            "帳號 {account} 的額度用完，但沒說幾點重算，先停下；看過後在終端機跑 foreman account release {account}{db_note} 放開"
        ),
        None => format!(
            "帳號 {account} 回了沒見過的額度狀態「{}」，先停下；看過後在終端機跑 foreman account release {account}{db_note} 放開",
            q.status
        ),
    };
    StopAccount {
        until,
        raw: q.raw.clone(),
        alert,
    }
}

/// 頁頂那句裡是哪一段額度：「 5 小時」「 7 天」（前面帶一個空白接在「的」後面）；說不出來是空的。
fn span_name(q: &Quota) -> String {
    let rejected = q
        .windows
        .iter()
        .find(|(_, w)| w.status.as_deref() == Some("rejected"))
        .map(|(name, _)| name.as_str());
    match q.limit.as_deref().or(rejected) {
        Some("five_hour") => " 5 小時".to_string(),
        Some("seven_day") => " 7 天".to_string(),
        Some(other) => format!(" {other} "),
        None => String::new(),
    }
}
