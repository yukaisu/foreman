//! 看 AI 有沒有卡住的 AI：一支 AI 還在跑時，把那次執行到某一刻為止的紀錄整理成一包檔（`gather_live`），
//! 派一個只准讀檔的 AI 去看（`checkup::order_with` 帶 `NOTE`），讀回「卡住了／沒卡住／看不出來」與查到的、建議
//! （`checkup::answer_with` 帶 `Look::ALL`）。說明在 `stall.md`。
//!
//! 什麼時候響（`rings`、`repeat_rings`、`long_words`）也在這裡；排進去、派它、收答案在 `worker/watch/stall_round.rs`，考試在 `tests/claude_real.rs` 的 `stall_exam`。
//!
//! 規矩：
//! - 整理 AI 格子那幾份、遮字、讀不到寫原因，跟查停下原因的那份（`checkup.rs`）共用，照它的規矩。
//! - 那次執行的結果、停下原因、結束時刻不放進包：要看的是「那一刻」它在做什麼，不是後來怎麼了。
//! - 給了 `upto` 只放那一刻以前的紀錄（考試用跑完的執行，不能讓它看到後來的事）。

use super::checkup::{Pack, ai_parts, job_text, lines, text_of, when};
use super::message::{STEPS_FILE, run_dir, step_at};
use super::repeat::Repeat;
use crate::store::read::Reader;
use crate::store::stall::Ring;
use crate::store::{JobId, Millis};
use std::path::Path;

/// 給 AI 的說明；有哪些檔由 `checkup::order_with` 接在後面。改了要重考（`stall_exam`），測試釘了指紋。
pub const NOTE: &str = include_str!("stall.md");

/// 看完的判斷。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// 照紀錄它不會自己往前走。
    Stuck,
    /// 照紀錄它在往前走。
    Fine,
    /// 紀錄不夠判斷。
    Unsure,
}

impl Look {
    /// 判斷字的正本；`stall.md` 裡寫的是給 AI 看的第二份，測試核兩邊一致。
    pub const ALL: [(Look, &'static str); 3] = [
        (Look::Stuck, "卡住了"),
        (Look::Fine, "沒卡住"),
        (Look::Unsure, "看不出來"),
    ];
}

/// 給人看的判斷字（`Look::ALL` 那一份）。
pub fn look_word(look: Look) -> &'static str {
    Look::ALL
        .iter()
        .find(|(l, _)| *l == look)
        .map_or("", |(_, w)| w)
}

/// 存進資料檔用的代號。
pub fn look_code(look: Look) -> &'static str {
    match look {
        Look::Stuck => "stuck",
        Look::Fine => "fine",
        Look::Unsure => "unsure",
    }
}

/// 為什麼叫它來看：叫的人寫，原樣帶給查的 AI。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Why {
    /// 一句白話，例如「15 分鐘沒有新動作」。訊號種類的正本在叫的人那側，這裡只把話帶過去。
    pub ring: String,
    /// 那個訊號從幾點算起。
    pub since: Millis,
    /// 這一格交給工人的時刻。
    pub handed_at: Millis,
    /// 現在幾點（考試時等於 `upto`）。
    pub now: Millis,
    /// 這次執行前幾次看過的結果，一列一行。
    pub before: Vec<String>,
}

/// 把第 `job` 件第 `run` 次執行到現在（給了 `upto` 就到那一刻）為止的紀錄整理成一包，放進還不存在的資料夾 `into`；
/// 回檔名，照名字排。`db`、`runs` 只讀。不看那次結束了沒：考題取自跑完的執行。
pub fn gather_live(
    db: &Path,
    runs: &Path,
    (job, run): (JobId, u64),
    why: &Why,
    upto: Option<Millis>,
    into: &Path,
) -> Result<Vec<String>, String> {
    let reader = Reader::open(db).map_err(|e| e.to_string())?;
    let all = reader.runs(job).map_err(|e| e.to_string())?;
    let this = (all.iter().find(|r| r.run == run))
        .ok_or_else(|| format!("第 {job} 件沒有第 {run} 次執行"))?;
    std::fs::create_dir(into).map_err(|e| format!("{} 建不起來：{e}", into.display()))?;
    let mut pack = Pack {
        into,
        names: Vec::new(),
    };
    let (about, step) = job_text(&reader, this);
    // 叫的人給的時刻前後顛倒時寫 0 分鐘，不寫負的。
    let minutes = (why.now - why.handed_at).max(0).div_euclid(60_000);
    let called = format!(
        "{about}\n\n在{step}，{} 交給 AI 做，現在 {}（做了 {minutes} 分鐘）\n為什麼叫你來：{}（從 {} 起）\n",
        when(Some(why.handed_at)),
        when(Some(why.now)),
        why.ring,
        when(Some(why.since)),
    );
    pack.put("為什麼叫你來.md", Ok(called))?;
    let until = upto.unwrap_or(why.now);
    let said = reader.chat_of(job).map(|chat| {
        let yours = chat.iter().filter(|c| c.who == "you" && c.at <= until);
        lines(yours.map(|c| format!("{}：{}", when(Some(c.at)), c.text)))
    });
    pack.put("使用者說過的話.md", said.map_err(|e| e.to_string()))?;
    let dir = run_dir(runs, job, run);
    // 回的做過的動作是給停下那份數「變了的檔」用的，這裡用不到。
    let _asks = ai_parts(&mut pack, &dir, upto)?;
    pack.put(
        "工人步驟.md",
        text_of(&dir, STEPS_FILE).map(|t| steps(&t, upto)),
    )?;
    let before = if why.before.is_empty() {
        "這次執行還沒看過".to_string()
    } else {
        why.before.join("\n")
    };
    pack.put("這次之前看過的.md", Ok(before))?;
    pack.names.sort();
    Ok(pack.names)
}

/// 工人步驟每行的時刻換成看得懂的；給了 `upto` 只留那一刻以前的，拆不出時刻的丟掉（不知道在不在那一刻以前），
/// 沒給時拆不出時刻的照原樣留。
fn steps(text: &str, upto: Option<Millis>) -> String {
    lines(text.lines().filter_map(|l| match (step_at(l), upto) {
        (Some((at, what)), _) if upto.is_none_or(|u| at <= u) => {
            Some(format!("{} {what}", when(Some(at))))
        }
        (None, None) => Some(l.to_string()),
        _ => None,
    }))
}

/// 滿幾分鐘沒有新動作就派人去看。使用者 2026-12-31 定；2026-12-19～12-29 共 214 次 AI 執行，兩個動作之間最久 10.1 分鐘，
/// 照那些紀錄回推一次都不會響。什麼時候調：判成「沒卡住」的同一種累積多了、使用者說要改時。
pub const QUIET_MIN: i64 = 15;

/// 一格每做滿幾分鐘派人去看一次，從交給工人那刻算。使用者 2026-12-31 定，取代「AI 格子沒寫時限就做滿 120 分鐘停下」
/// （`engine/mod.rs` 的 `ai_limit`）；2026-12-19～12-29 共 214 次 AI 執行最久 117 分鐘，照那些紀錄回推約 2 次會響、都做完了。
/// 什麼時候調：判成「沒卡住」的這種累積多了、使用者說要改時。
pub const LONG_MIN: i64 = 90;

/// 同一次執行，每做滿 `LONG_MIN` 分鐘那種連續幾回都沒派出去（排了太久沒派出去、查的 AI 自己撞額度），就停下等你。
/// 2026-12-31 定：派不出去等於看不出來，看不出來就停下等你（使用者定的）；不設的話擋多久，卡住的 AI 就跑多久。
/// 3 回約 4.5 小時，沒有量過（那時這張表還沒上線）。什麼時候調：正常做很久的常因這條停下、又查得到是額度擋太久時。
pub const UNSEEN_MAX: usize = 3;

/// 同一個動作得到同樣結果出現滿幾次就派人去看（怎麼算同一種見 `repeat.rs`）。使用者 2026-12-31 定；
/// 2026-12-19～12-29 共 214 次 AI 執行最多 4 次，照那些紀錄回推一次都不會響。
/// 什麼時候調：判成「沒卡住」的這種累積多了、使用者說要改時。
pub const REPEAT_MIN: u32 = 6;

/// 同一次執行最多真的看完幾次，再響記 `capped`、不派（起不來、沒看成、不用看了都不算）。使用者 2026-12-31 定：
/// 看了 3 次還在卡，該由人決定，不是再派一次。什麼時候調：記 `capped` 的多、使用者看了覺得第 4 次還看得出新東西時。
pub const LOOKS_MAX: usize = 3;

/// 一支在跑、已經交給工人的 AI（判訊號用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Live {
    pub job: JobId,
    pub run: u64,
    /// 交給工人的時刻。
    pub handed_at: Millis,
    /// 最後一次有動作（工人回報的最後輸出）；還沒有過是 `None`。
    pub last_output_at: Option<Millis>,
}

/// 這一輪該排的：每支在跑的 AI 看有沒有安靜太久、做滿幾個 `LONG_MIN` 分鐘，回（工作, 執行, 訊號, 第幾回）。
/// 純函式，不讀檔、不看系統，測試直接餵時刻。
///
/// 安靜從「最後一次有動作，沒有過用交給工人的時刻」算；但最早只算到 `back_at`（控制程式停過、剛起來那一刻）：
/// 停著的時間工人的回報沒人讀，不算成 AI 沒動作。第幾回用安靜開始的時刻，不含 `back_at`：同一段安靜重開後還是同一列。
///
/// 做滿幾分鐘從交給工人那刻算，不看 `back_at`、不扣電腦擠（算早了只是早一點看一眼）；第幾回是做滿了幾個 `LONG_MIN`，
/// 只回現在這一回：控制程式停了一陣子才回來，中間錯過的不補。
pub fn rings(now: Millis, back_at: Millis, live: &[Live]) -> Vec<(JobId, u64, Ring, Millis)> {
    let quiet = QUIET_MIN * 60_000;
    let mut out = Vec::new();
    for l in live {
        let since = l.last_output_at.unwrap_or(l.handed_at).max(l.handed_at);
        if now.saturating_sub(since.max(back_at)) >= quiet {
            out.push((l.job, l.run, Ring::Quiet, since));
        }
        let k = now.saturating_sub(l.handed_at) / (LONG_MIN * 60_000);
        if k >= 1 {
            out.push((l.job, l.run, Ring::Long, k));
        }
    }
    out
}

/// 做滿第 `k` 回那一列存的細節，帶給查的 AI、停下原因與 `job show` 用（存下來，之後改了 `LONG_MIN` 舊紀錄照樣對）。
/// 跟考查的 AI 時的題目同字（`stall_exam` 的「這一格做滿 90 分鐘」），改了寫法要重考。
pub fn long_words(k: Millis) -> String {
    format!("這一格做滿 {} 分鐘", k.saturating_mul(LONG_MIN))
}

/// 一支在跑的 AI 回報的重複裡，每一種滿 `REPEAT_MIN` 次的各回一筆（工作, 執行, 訊號, 第幾回）。純函式。
/// 第幾回用那一種第一次回來的時刻：同一種一直不變，所以到 7、8 次、控制程式重開後都還是同一列，只排一次。
/// 兩種不同的重複在同一毫秒第一次回來（同一行裡平行叫的兩個工具）會撞成同一列，後到的那種不再排：
/// 同一次執行最多也只看 `LOOKS_MAX` 次，少排一種不影響。
pub fn repeat_rings(job: JobId, run: u64, repeats: &[Repeat]) -> Vec<(JobId, u64, Ring, Millis)> {
    repeats
        .iter()
        .filter(|r| r.times >= REPEAT_MIN)
        .map(|r| (job, run, Ring::Repeat, r.first_at))
        .collect()
}
