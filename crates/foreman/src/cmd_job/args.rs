//! 讀 `foreman job …` 的參數。不用現成的參數套件：它的錯誤訊息是英文、改不成中文。
//!
//! 規矩：旗標放在哪個位置都可以；除了 `--now`、`--trial`、`--no-issue`，每個旗標後面接一個值（`--seen 3`）；
//! 這三個不接值，寫成 `--now=…` 算打錯；`--given`、`--after` 可以給好幾次，其他旗標給兩次算打錯。
//! 打錯回一句中文，由呼叫的一方印用法、結束碼 2。
//! `--not-before` 只在這裡認格式；「+2h」從現在算幾點，由開工作那一段用它的時鐘算。

use super::edit::EditCmd;
use crate::engine::program::github::issue;
use crate::store::codes::{self, Code};
use crate::store::{BlockWrite, JobId, Millis, SettleHow, Words};
use foreman_core::card::WORK_TYPES;
use foreman_core::said::{DEPTH, DEPTH_NAMES, KNOW, KNOW_NAMES};
use std::ffi::OsString;
use std::path::PathBuf;

/// 讀好的一個指令。`db` 是使用者用 `--db` 指定的資料檔，沒給是 `None`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cmd {
    New {
        /// 裝箱：欄位多，不裝的話每個指令都跟著占這麼大。
        cmd: Box<NewCmd>,
        db: Option<PathBuf>,
    },
    Start {
        job: JobId,
        seen: i64,
        db: Option<PathBuf>,
    },
    Drop {
        job: JobId,
        seen: i64,
        /// 還沒擋空白（交給 `Words`）。
        reason: String,
        db: Option<PathBuf>,
    },
    Show {
        job: JobId,
        db: Option<PathBuf>,
    },
    /// 編輯器裡的 AI 接手一件工作要讀的全部內容。
    Takeover {
        job: JobId,
        db: Option<PathBuf>,
    },
    List {
        db: Option<PathBuf>,
    },
    Approve {
        job: JobId,
        seen: i64,
        db: Option<PathBuf>,
    },
    Reject {
        job: JobId,
        seen: i64,
        /// 退回原因，前後空白拿掉後至少一個字。
        note: Words,
        db: Option<PathBuf>,
    },
    /// `send_back` 有值是送回去修（停在程式格子沒做完時，帶這句話退回那格表裡寫的退回那格）。
    Retry {
        job: JobId,
        seen: i64,
        send_back: Option<Words>,
        db: Option<PathBuf>,
    },
    /// 換到同一張表的第 `to` 版；`back_to` 有值是退回新版那格重做。
    Switch {
        job: JobId,
        seen: i64,
        to: i64,
        back_to: Option<String>,
        why: Words,
        db: Option<PathBuf>,
    },
    SwitchBack {
        job: JobId,
        seen: i64,
        why: Words,
        db: Option<PathBuf>,
    },
    /// 收到統籌工作 `under` 底下。
    Attach {
        job: JobId,
        under: JobId,
        seen: i64,
        why: Words,
        db: Option<PathBuf>,
    },
    /// 從統籌工作底下拿出來。
    Detach {
        job: JobId,
        seen: i64,
        why: Words,
        db: Option<PathBuf>,
    },
    /// 還沒開始的改要等誰。
    Wait {
        job: JobId,
        seen: i64,
        after: Vec<JobId>,
        not_after: Vec<JobId>,
        why: Words,
        db: Option<PathBuf>,
    },
    /// 計畫要使用者本人看：標上（`why` 有值）、拿掉（`None`）。
    HoldPlan {
        job: JobId,
        seen: i64,
        why: Option<Words>,
        db: Option<PathBuf>,
    },
    /// 第 `n` 版結論在編輯器裡給使用者看過了；`said` 還沒擋空白，收不收由資料檔那層判斷。
    ConclusionSeen {
        job: JobId,
        n: i64,
        said: String,
        db: Option<PathBuf>,
    },
    /// 換掉目標、說明；沒給 `--seen` 只看。
    Edit {
        job: JobId,
        cmd: EditCmd,
        db: Option<PathBuf>,
    },
    Give {
        job: JobId,
        seen: i64,
        /// 補哪一筆資料（名字不空白，有沒有宣告由照表那段判斷）。
        fact: String,
        /// 值還沒照表轉型別。
        raw: String,
        db: Option<PathBuf>,
    },
    /// 登記一件剩下的事處理了。`item` 是那件的編號，不是工作編號。
    Settle {
        item: i64,
        how: SettleHow,
        said: Option<Words>,
        db: Option<PathBuf>,
    },
    TakeBack {
        item: i64,
        why: Words,
        db: Option<PathBuf>,
    },
    /// 把一件剩下的事拿出來，或記下一塊談到哪。
    Block {
        write: BlockWrite,
        db: Option<PathBuf>,
    },
    /// 存一件工作在編輯器裡談到哪。
    JobTalk {
        job: JobId,
        /// 還沒讀。
        file: PathBuf,
        /// 看過第幾份；還沒有人存過是 0。
        seen: i64,
        db: Option<PathBuf>,
    },
    /// 使用者對這件說過的話：看分好的與還沒分的；`file` 有值是照那份檔分類。
    Said {
        job: JobId,
        /// 還沒讀。
        file: Option<PathBuf>,
        db: Option<PathBuf>,
    },
    /// 替使用者按（`press.rs`）：沒給 `action` 列能替他按哪幾顆；給了沒給他的話是「看」；給了他的話是送。
    Press {
        job: JobId,
        action: Option<String>,
        /// 他打的整則：`--said` 的字，或 `--said-file` 的檔（還沒讀）。
        said: Option<SaidFrom>,
        ticket: Option<String>,
        note: Option<String>,
        db: Option<PathBuf>,
    },
    /// 拿程式到編輯器改（`loan.rs`）；`switch`：已經在別的分頁手上時，使用者說好了要換到這個分頁（`--move`）。
    TakeCode {
        job: JobId,
        switch: bool,
        db: Option<PathBuf>,
    },
    /// 改完交還；`note_file` 寫改了什麼、為什麼（還沒讀）。
    HandBack {
        job: JobId,
        note_file: PathBuf,
        db: Option<PathBuf>,
    },
    /// 不改了；`list` 只列會丟掉哪些檔。
    DropCode {
        job: JobId,
        list: bool,
        db: Option<PathBuf>,
    },
    /// 這件談定的事各去了哪裡；`file` 有值是照那份檔交代。
    Settled {
        job: JobId,
        /// 還沒讀。
        file: Option<PathBuf>,
        db: Option<PathBuf>,
    },
    /// 首頁〔帶我討論〕〔討論結果〕複製的那句。
    Discuss {
        about: About,
        db: Option<PathBuf>,
    },
    /// 搜以前做過什麼，或印搜到的一份全文（`search.rs`）。
    Search {
        ask: super::search::Ask,
        db: Option<PathBuf>,
    },
    /// 看還沒談完的塊；`one` 有值是只看那一塊的每一件。
    Blocks {
        one: Option<i64>,
        db: Option<PathBuf>,
    },
    /// 看完成條件各版；`set` 有值是附理由改成檔裡那份。
    Criteria {
        job: JobId,
        set: Option<SetCriteria>,
        db: Option<PathBuf>,
    },
}

/// `job discuss` 談哪個：一塊剩下的事，或一件剛做完的工作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum About {
    Block(i64),
    Job(JobId),
}

/// `job criteria --set <檔> --why <理由> --seen <版本號>` 讀好的參數。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetCriteria {
    /// 一行一條的檔；還沒讀。
    pub file: PathBuf,
    /// 還沒擋空白（交給照表那段，跟條目一起回不收的原因）。
    pub why: String,
    pub seen: i64,
}

/// `job new` 讀好的參數。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewCmd {
    /// 步驟表檔的路徑，或發布過的表名（只有小寫英文、數字、`-` 的當表名，見 `new::table_name`）。
    pub table: PathBuf,
    /// 有給 `--trial`：用表名的試用版開（只配表名）。
    pub trial: bool,
    pub project: String,
    pub title: String,
    /// `--given 名字=值`，照給的順序；值還沒照表轉型別。
    pub given: Vec<(String, String)>,
    /// `--stream <主線>`；還沒擋空白（交給開工作那一層的 `Words`）。
    pub stream: Option<String>,
    /// `--sub <子專案>`：挑的子專案；在不在名單上由開工作那一層查。
    pub sub: Option<String>,
    /// `--moved-from <舊線代號>`；還沒擋空白（同 `stream`）。
    pub moved_from: Option<String>,
    /// 有給 `--now`：開好直接放本週並開始。
    pub now: bool,
    /// `--after <編號>`，照給的順序；存不存在由開工作那一層查。
    pub after: Vec<JobId>,
    /// `--under <編號>`：加在哪件統籌工作底下；收不收由開工作那一層查。
    pub under: Option<JobId>,
    /// `--not-before <時間>`。
    pub not_before: Option<NotBefore>,
    /// `--purpose`、`--about`、`--risk-why`：目標、說明、風險的理由；還沒擋空白（同 `stream`）。
    pub purpose: Option<String>,
    pub about: Option<String>,
    pub risk_why: Option<String>,
    /// `--know`、`--depth`：只會是 `said::KNOW`、`said::DEPTH` 裡的字，而且只跟 `--now` 一起給。
    pub know: Option<String>,
    pub depth: Option<String>,
    /// `--type`：只會是 `card::WORK_TYPES` 裡的字。
    pub work_type: Option<String>,
    pub issue: IssueSaid,
    /// `--due <2027-01-08>`：截止日；日期認不認、過了沒由開工作那一層查（`store/due.rs`），不對整件不開。
    pub due: Option<String>,
}

/// `job press` 他那句話從哪裡來。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaidFrom {
    Text(String),
    File(PathBuf),
}

/// 開工作時講的對應工作單。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IssueSaid {
    /// 兩個選項都沒給：文字裡提到單號就先不開，問清楚。
    Unsaid,
    /// `--no-issue`：只是提到，不要關。
    No,
    /// `--issue`：合併後關這張；給網址時是不是這個專案的，由 `new.rs` 對。
    Close(issue::Given),
}

/// `--not-before` 的兩種寫法。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotBefore {
    /// `+30m`、`+2h`、`+1d`：從現在起再過這麼多毫秒。
    In(Millis),
    /// 帶時差的時間（`2026-12-10T09:00+08:00`），換算成 UTC 毫秒。
    At(Millis),
}

/// 讀到的旗標與位置參數，還沒分是哪個指令。
#[derive(Default)]
struct Raw {
    positional: Vec<OsString>,
    db: Option<OsString>,
    project: Option<String>,
    title: Option<String>,
    seen: Option<String>,
    stream: Option<String>,
    sub: Option<String>,
    /// `--sub-auto` 給了沒（不接值）。
    sub_auto: Option<()>,
    reason: Option<String>,
    note: Option<String>,
    moved_from: Option<String>,
    /// `--now` 給了沒（不接值）。
    now: Option<()>,
    /// `--trial` 給了沒（不接值）。
    trial: Option<()>,
    not_before: Option<String>,
    to: Option<String>,
    back_to: Option<String>,
    why: Option<String>,
    purpose: Option<String>,
    about: Option<String>,
    risk_why: Option<String>,
    know: Option<String>,
    depth: Option<String>,
    work_type: Option<String>,
    issue: Option<String>,
    due: Option<String>,
    /// `--no-issue` 給了沒（不接值）。
    no_issue: Option<()>,
    off: Option<()>,
    /// `--all` 給了沒（不接值）。
    all: Option<()>,
    /// `--move`、`--list` 給了沒（不接值）。
    move_tab: Option<()>,
    list: Option<()>,
    read: Option<String>,
    send_back: Option<String>,
    done: Option<String>,
    drop: Option<String>,
    job: Option<String>,
    said: Option<String>,
    ticket: Option<String>,
    n: Option<String>,
    /// `--set`、`--note-file`、`--file` 的檔路徑，原樣留著（不一定是 UTF-8）。
    set: Option<OsString>,
    note_file: Option<OsString>,
    file: Option<OsString>,
    said_file: Option<OsString>,
    purpose_file: Option<OsString>,
    about_file: Option<OsString>,
    clash_file: Option<OsString>,
    under: Option<String>,
    given: Vec<String>,
    after: Vec<String>,
    not_after: Vec<String>,
    /// 給了哪些旗標，照順序；拿來查這個指令收不收。
    flags: Vec<String>,
}

/// 不接值的旗標。
pub const SWITCHES: [&str; 8] = [
    "--now",
    "--sub-auto",
    "--trial",
    "--no-issue",
    "--off",
    "--all",
    "--move",
    "--list",
];

/// 後面接一個值的旗標。
const FLAGS: [&str; 40] = [
    "--db",
    "--read",
    "--project",
    "--title",
    "--seen",
    "--given",
    "--stream",
    "--sub",
    "--reason",
    "--note",
    "--note-file",
    "--file",
    "--purpose-file",
    "--about-file",
    "--clash-file",
    "--moved-from",
    "--after",
    "--not-after",
    "--not-before",
    "--to",
    "--back-to",
    "--why",
    "--set",
    "--purpose",
    "--about",
    "--risk-why",
    "--know",
    "--depth",
    "--type",
    "--issue",
    "--send-back",
    "--done",
    "--drop",
    "--job",
    "--said",
    "--said-file",
    "--ticket",
    "--n",
    "--under",
    "--due",
];

/// `args` 是 `job` 後面的參數（不含 `job` 本身）。
#[expect(
    clippy::too_many_lines,
    reason = "每個子指令一段，收哪些旗標、怎麼轉成要求寫在一起才對得上"
)]
pub fn parse(args: &[OsString]) -> Result<Cmd, String> {
    let mut raw = read_flags(args)?;
    if raw.positional.is_empty() {
        return Err("job 後面要接一個指令，見下面的用法".to_string());
    }
    let sub = raw.positional.remove(0).to_string_lossy().into_owned();
    // 多給的旗標當打錯：默默丟掉的話，帶錯旗標的人以為生效了。
    let takes: &[&str] = match sub.as_str() {
        "new" => &[
            "--db",
            "--project",
            "--title",
            "--given",
            "--stream",
            "--sub",
            "--moved-from",
            "--now",
            "--trial",
            "--after",
            "--under",
            "--not-before",
            "--purpose",
            "--about",
            "--risk-why",
            "--know",
            "--depth",
            "--type",
            "--issue",
            "--no-issue",
            "--due",
        ],
        "start" | "approve" | "give" => &["--db", "--seen"],
        "retry" => &["--db", "--seen", "--send-back"],
        "reject" => &["--db", "--seen", "--note"],
        "drop" => &["--db", "--seen", "--reason"],
        "show" | "takeover" | "list" | "split" | "blocks" => &["--db"],
        "talk" => &["--db", "--note", "--job", "--note-file", "--seen"],
        "said" | "settled" => &["--db", "--file"],
        "press" => &["--db", "--said", "--said-file", "--ticket", "--note"],
        "take-code" => &["--db", "--move"],
        "hand-back" => &["--db", "--note-file"],
        "drop-code" => &["--db", "--list"],
        "discuss" => &["--db", "--job"],
        "search" => &["--db", "--all", "--project", "--read"],
        "switch" => &["--db", "--seen", "--to", "--back-to", "--why"],
        "switch-back" | "detach" => &["--db", "--seen", "--why"],
        "attach" => &["--db", "--under", "--seen", "--why"],
        "wait" => &["--db", "--seen", "--after", "--not-after", "--why"],
        "hold-plan" => &["--db", "--seen", "--why", "--off"],
        "edit" => &[
            "--db",
            "--purpose-file",
            "--about-file",
            "--clash-file",
            "--stream",
            "--sub",
            "--sub-auto",
            "--due",
            "--why",
            "--seen",
        ],
        "conclusion-seen" => &["--db", "--n", "--said"],
        "criteria" => &["--db", "--set", "--why", "--seen"],
        "settle" => &["--db", "--done", "--drop", "--job", "--said"],
        "take-back" => &["--db", "--why"],
        other => return Err(format!("job 底下沒有「{other}」這個指令")),
    };
    if let Some(extra) = raw.flags.iter().find(|f| !takes.contains(&f.as_str())) {
        return Err(format!("job {sub} 不收 {extra}"));
    }
    match sub.as_str() {
        "new" => {
            let [table] = take(raw.positional, "job new 後面要接一份步驟表的路徑或表名")?;
            let mut seen_names: Vec<&str> = Vec::new();
            let mut given = Vec::new();
            for item in &raw.given {
                let Some((name, value)) = item.split_once('=') else {
                    return Err(format!("--given 要寫成 名字=值，收到「{item}」"));
                };
                if seen_names.contains(&name) {
                    return Err(format!("--given {name} 給了兩次"));
                }
                seen_names.push(name);
                given.push((name.to_string(), value.to_string()));
            }
            let after = numbers("--after", &raw.after)?;
            let under = (raw.under.as_deref())
                .map(|u| number("--under", u))
                .transpose()?;
            let not_before = raw.not_before.as_deref().map(not_before).transpose()?;
            let issue = match (raw.issue.as_deref(), raw.no_issue) {
                (Some(_), Some(())) => {
                    return Err("--issue 與 --no-issue 只能給一個".to_string());
                }
                (Some(text), None) => IssueSaid::Close(issue::parse(text)?),
                (None, Some(())) => IssueSaid::No,
                (None, None) => IssueSaid::Unsaid,
            };
            one_of("--know", raw.know.as_deref(), KNOW, KNOW_NAMES)?;
            one_of("--depth", raw.depth.as_deref(), DEPTH, DEPTH_NAMES)?;
            let (types, names): (Vec<&str>, Vec<&str>) = WORK_TYPES.iter().copied().unzip();
            one_of("--type", raw.work_type.as_deref(), &types, &names)?;
            // 沒帶 `--now` 的停在首頁等人決定，那裡的按鈕一定連這兩格一起送、會蓋掉這裡標的。
            if raw.now.is_none() && (raw.know.is_some() || raw.depth.is_some()) {
                return Err(GRASP_NEEDS_NOW.to_string());
            }
            Ok(Cmd::New {
                cmd: Box::new(NewCmd {
                    table: PathBuf::from(table),
                    trial: raw.trial.is_some(),
                    project: raw.project.ok_or("job new 要給 --project <專案>")?,
                    title: raw.title.ok_or("job new 要給 --title <標題>")?,
                    given,
                    stream: raw.stream,
                    sub: raw.sub,
                    moved_from: raw.moved_from,
                    now: raw.now.is_some(),
                    after,
                    under,
                    not_before,
                    purpose: raw.purpose,
                    about: raw.about,
                    risk_why: raw.risk_why,
                    know: raw.know,
                    depth: raw.depth,
                    work_type: raw.work_type,
                    issue,
                    due: raw.due.map(|d| d.trim().to_string()),
                }),
                db: raw.db.map(PathBuf::from),
            })
        }
        "start" => {
            let [job] = take(raw.positional, "job start 後面要接工作編號")?;
            Ok(Cmd::Start {
                job: job_id(&job)?,
                seen: seen(raw.seen, "job start")?,
                db: raw.db.map(PathBuf::from),
            })
        }
        "drop" => {
            let [job] = take(raw.positional, "job drop 後面要接工作編號")?;
            Ok(Cmd::Drop {
                job: job_id(&job)?,
                seen: seen(raw.seen, "job drop")?,
                reason: raw.reason.ok_or("job drop 要給 --reason <為什麼不做了>")?,
                db: raw.db.map(PathBuf::from),
            })
        }
        "approve" => {
            let [job] = take(raw.positional, "job approve 後面要接工作編號")?;
            Ok(Cmd::Approve {
                job: job_id(&job)?,
                seen: seen(raw.seen, "job approve")?,
                db: raw.db.map(PathBuf::from),
            })
        }
        "reject" => {
            let [job] = take(raw.positional, "job reject 後面要接工作編號")?;
            Ok(Cmd::Reject {
                job: job_id(&job)?,
                seen: seen(raw.seen, "job reject")?,
                note: raw
                    .note
                    .as_deref()
                    .and_then(Words::new)
                    .ok_or("job reject 要給 --note <退回原因>，不能是空白")?,
                db: raw.db.map(PathBuf::from),
            })
        }
        "retry" => {
            let [job] = take(raw.positional, "job retry 後面要接工作編號")?;
            let send_back = match raw.send_back.as_deref() {
                None => None,
                Some(text) => Some(
                    Words::new(text)
                        .ok_or("job retry 的 --send-back 要接一句給 AI 的話，不能是空白")?,
                ),
            };
            Ok(Cmd::Retry {
                job: job_id(&job)?,
                seen: seen(raw.seen, "job retry")?,
                send_back,
                db: raw.db.map(PathBuf::from),
            })
        }
        "give" => {
            let n = raw.positional.len();
            let Ok([job, item]) = <[OsString; 2]>::try_from(raw.positional) else {
                return Err(match n {
                    0 => "job give 後面要接工作編號和 名字=值".to_string(),
                    1 => "job give 工作編號後面要接 名字=值".to_string(),
                    _ => format!("多給了參數：只要工作編號和一個 名字=值，收到 {n} 個"),
                });
            };
            let item = item.to_string_lossy();
            // 照第一個 `=` 切：值裡可以有 `=`，也可以是空的（文字資料）。
            let Some((fact, value)) = item.split_once('=') else {
                return Err(format!("job give 的資料要寫成 名字=值，收到「{item}」"));
            };
            if fact.trim().is_empty() {
                return Err(format!("job give 的資料名字不能是空白，收到「{item}」"));
            }
            Ok(Cmd::Give {
                job: job_id(&job)?,
                seen: seen(raw.seen, "job give")?,
                fact: fact.to_string(),
                raw: value.to_string(),
                db: raw.db.map(PathBuf::from),
            })
        }
        "hold-plan" => {
            let [job] = take(raw.positional, "job hold-plan 後面要接工作編號")?;
            let why = (raw.why.as_deref())
                .map(|w| Words::new(w).ok_or("--why 不能是空的"))
                .transpose()?;
            if raw.off.is_some() == why.is_some() {
                return Err(
                    "job hold-plan 要標就給 --why \"為什麼要使用者本人看\"，要拿掉就給 --off，給一個就好"
                        .to_string(),
                );
            }
            Ok(Cmd::HoldPlan {
                job: job_id(&job)?,
                seen: seen(raw.seen, "job hold-plan")?,
                why,
                db: raw.db.map(PathBuf::from),
            })
        }
        "conclusion-seen" => {
            let [job] = take(raw.positional, "job conclusion-seen 後面要接工作編號")?;
            let n = (raw.n).ok_or("job conclusion-seen 要給 --n <給他看的是第幾版>")?;
            let said = (raw.said).ok_or("job conclusion-seen 要給 --said <他看完說的那句>")?;
            let nth = n.parse::<i64>().ok().filter(|n| *n > 0);
            Ok(Cmd::ConclusionSeen {
                job: job_id(&job)?,
                n: nth.ok_or(format!("--n 要是正整數（第幾版），收到「{n}」"))?,
                said,
                db: raw.db.map(PathBuf::from),
            })
        }
        "edit" => {
            let [job] = take(raw.positional, "job edit 後面要接工作編號")?;
            if let Some(due) = raw.due {
                let files = [&raw.purpose_file, &raw.about_file, &raw.clash_file];
                let alone = files.iter().all(|f| f.is_none())
                    && raw.stream.is_none()
                    && raw.sub.is_none()
                    && raw.sub_auto.is_none();
                let db = raw.db.map(PathBuf::from);
                return due_edit(&job, &due, alone, raw.seen, raw.why.as_deref(), db);
            }
            let files = [&raw.purpose_file, &raw.about_file, &raw.clash_file];
            if raw.sub.is_some() || raw.sub_auto.is_some() {
                let alone = files.iter().all(|f| f.is_none()) && raw.stream.is_none();
                let said = SubSaid {
                    name: raw.sub.as_deref(),
                    auto: raw.sub_auto.is_some(),
                    alone,
                };
                let db = raw.db.map(PathBuf::from);
                return sub_edit(&job, said, raw.seen, raw.why.as_deref(), db);
            }
            let stream = match raw.stream.as_deref() {
                // 一起給時一樣改了、一樣被擋，會變成改了一半。
                Some(_) if files.iter().any(|f| f.is_some()) => {
                    return Err(
                        "job edit 的 --stream 要單獨下，不跟 --purpose-file、--about-file、--clash-file 一起給"
                            .to_string(),
                    );
                }
                // 登記過主線之後本來就不能改成空的；沒登記時也沒有要拿掉的理由。
                Some(said) => Some(Words::new(said).ok_or("job edit 的 --stream 不能是空白")?),
                None if raw.purpose_file.is_none() && raw.about_file.is_none() => {
                    return Err(
                        "job edit 要給 --purpose-file <寫著新目標的檔> 或 --about-file <寫著新說明的檔>，至少一個；改主線給 --stream <主線>"
                            .to_string(),
                    );
                }
                None => None,
            };
            let write = match raw.seen {
                // 只看時多給的當打錯：帶的人以為改了。
                None if raw.why.is_some() || raw.clash_file.is_some() => {
                    return Err(
                        "job edit 要改才給 --why、--clash-file，而且要跟 --seen <你看到的版本號> 一起給"
                            .to_string(),
                    );
                }
                None => None,
                Some(n) => {
                    let why = (raw.why.as_deref().and_then(Words::new))
                        .ok_or("job edit 給了 --seen 就要給 --why <他為什麼要改>，不能是空白")?;
                    Some((seen(Some(n), "job edit")?, why))
                }
            };
            Ok(Cmd::Edit {
                job: job_id(&job)?,
                cmd: EditCmd {
                    purpose: raw.purpose_file.map(PathBuf::from),
                    about: raw.about_file.map(PathBuf::from),
                    clash: raw.clash_file.map(PathBuf::from),
                    stream,
                    write,
                    due: None,
                    sub: None,
                },
                db: raw.db.map(PathBuf::from),
            })
        }
        "switch" | "switch-back" | "attach" | "detach" | "wait" => {
            let what = format!("job {sub}");
            let [job] = take(raw.positional, &format!("{what} 後面要接工作編號"))?;
            let why = raw
                .why
                .as_deref()
                .and_then(Words::new)
                .ok_or(format!("{what} 要給 --why <原因>，不能是空白"))?;
            let (job, seen, db) = (
                job_id(&job)?,
                seen(raw.seen, &what)?,
                raw.db.map(PathBuf::from),
            );
            if sub == "switch-back" {
                return Ok(Cmd::SwitchBack { job, seen, why, db });
            }
            if sub == "attach" {
                let under = (raw.under)
                    .ok_or("job attach 要給 --under <收到哪件統籌工作底下>".to_string())
                    .and_then(|u| number("--under", &u))?;
                return Ok(Cmd::Attach {
                    job,
                    under,
                    seen,
                    why,
                    db,
                });
            }
            if sub == "detach" {
                return Ok(Cmd::Detach { job, seen, why, db });
            }
            if sub == "wait" {
                let after = numbers("--after", &raw.after)?;
                let not_after = numbers("--not-after", &raw.not_after)?;
                if after.is_empty() && not_after.is_empty() {
                    return Err(
                        "job wait 至少要給一個 --after <多等哪件> 或 --not-after <不等哪件>"
                            .to_string(),
                    );
                }
                return Ok(Cmd::Wait {
                    job,
                    seen,
                    after,
                    not_after,
                    why,
                    db,
                });
            }
            let to = raw.to.ok_or("job switch 要給 --to <版號>")?;
            let to = to
                .parse::<i64>()
                .ok()
                .filter(|n| *n >= 1)
                .ok_or(format!("--to 要接版號（1 以上的整數），收到「{to}」"))?;
            Ok(Cmd::Switch {
                job,
                seen,
                to,
                back_to: raw.back_to,
                why,
                db,
            })
        }
        "settle" => {
            let [item] = take(raw.positional, "job settle 後面要接剩下的事的件號")?;
            // 給了卻是空白的當打錯：登記下來要看得懂。
            let words = |flag: &str, text: Option<String>| {
                text.map(|t| Words::new(&t).ok_or(format!("{flag} 不能是空白")))
                    .transpose()
            };
            let done = words("--done", raw.done)?.map(|how| SettleHow::Done { how });
            let drop = words("--drop", raw.drop)?.map(|why| SettleHow::Dropped { why });
            let job = (raw.job.map(OsString::from))
                .map(|j| job_id(&j).map(|id| SettleHow::Job { id }))
                .transpose()?;
            let mut given = [done, drop, job].into_iter().flatten();
            let (Some(how), None) = (given.next(), given.next()) else {
                return Err("job settle 要給 --done <怎麼做完的>、--drop <為什麼不用做>、--job <工作編號> 其中一個"
                    .to_string());
            };
            Ok(Cmd::Settle {
                item: item_id(&item)?,
                how,
                said: words("--said", raw.said)?,
                db: raw.db.map(PathBuf::from),
            })
        }
        "take-back" => {
            let [item] = take(raw.positional, "job take-back 後面要接剩下的事的件號")?;
            Ok(Cmd::TakeBack {
                item: item_id(&item)?,
                why: (raw.why.as_deref().and_then(Words::new))
                    .ok_or("job take-back 要給 --why <理由>，不能是空白")?,
                db: raw.db.map(PathBuf::from),
            })
        }
        "split" => {
            let [item] = take(raw.positional, "job split 後面要接剩下的事的件號")?;
            Ok(Cmd::Block {
                write: BlockWrite::Split {
                    item: item_id(&item)?,
                },
                db: raw.db.map(PathBuf::from),
            })
        }
        "talk" if raw.job.is_some() => job_talk(raw),
        "talk" => {
            let [block] = take(raw.positional, "job talk 後面要接塊號，或 --job <工作編號>")?;
            if raw.note_file.is_some() || raw.seen.is_some() {
                return Err("--note-file、--seen 要跟 --job <工作編號> 一起給".to_string());
            }
            Ok(Cmd::Block {
                write: BlockWrite::Talk {
                    block: block_id(&block)?,
                    note: (raw.note.as_deref().and_then(Words::new))
                        .ok_or("job talk 要給 --note <談到哪>，不能是空白")?,
                },
                db: raw.db.map(PathBuf::from),
            })
        }
        "discuss" => {
            let about = match (raw.positional.as_slice(), raw.job) {
                ([block], None) => About::Block(block_id(block)?),
                ([], Some(job)) => About::Job(job_id(&job.into())?),
                _ => {
                    return Err("job discuss 要接一個塊號，或 --job <工作編號>，兩個選一個".into());
                }
            };
            Ok(Cmd::Discuss {
                about,
                db: raw.db.map(PathBuf::from),
            })
        }
        "blocks" => {
            let one = match raw.positional.as_slice() {
                [] => None,
                [one] => Some(block_id(one)?),
                _ => return Err("job blocks 最多接一個塊號".to_string()),
            };
            Ok(Cmd::Blocks {
                one,
                db: raw.db.map(PathBuf::from),
            })
        }
        "criteria" => {
            let [job] = take(raw.positional, "job criteria 後面要接工作編號")?;
            let set = match raw.set {
                Some(file) => Some(SetCriteria {
                    file: PathBuf::from(file),
                    why: raw.why.ok_or("job criteria --set 要給 --why <為什麼改>")?,
                    seen: seen(raw.seen, "job criteria --set")?,
                }),
                // 只看不改時多給 --why、--seen 當打錯：帶的人以為改了。
                None if raw.why.is_some() || raw.seen.is_some() => {
                    return Err(
                        "job criteria 要改才給 --why、--seen，而且要跟 --set <檔> 一起給"
                            .to_string(),
                    );
                }
                None => None,
            };
            Ok(Cmd::Criteria {
                job: job_id(&job)?,
                set,
                db: raw.db.map(PathBuf::from),
            })
        }
        "search" => search(raw),
        "list" => {
            if let Some(extra) = raw.positional.first() {
                let extra = extra.to_string_lossy();
                return Err(format!("job list 不收參數，收到「{extra}」"));
            }
            Ok(Cmd::List {
                db: raw.db.map(PathBuf::from),
            })
        }
        "show" => {
            let [job] = take(raw.positional, "job show 後面要接工作編號")?;
            Ok(Cmd::Show {
                job: job_id(&job)?,
                db: raw.db.map(PathBuf::from),
            })
        }
        "said" => {
            let [job] = take(raw.positional, "job said 後面要接工作編號")?;
            Ok(Cmd::Said {
                job: job_id(&job)?,
                file: raw.file.map(PathBuf::from),
                db: raw.db.map(PathBuf::from),
            })
        }
        "settled" => {
            let [job] = take(raw.positional, "job settled 後面要接工作編號")?;
            Ok(Cmd::Settled {
                job: job_id(&job)?,
                file: raw.file.map(PathBuf::from),
                db: raw.db.map(PathBuf::from),
            })
        }
        "press" => {
            let mut rest = raw.positional.into_iter();
            let job = rest.next().ok_or("job press 後面要接工作編號")?;
            let action = rest.next().map(|a| a.to_string_lossy().into_owned());
            if rest.next().is_some() {
                return Err("job press 只收工作編號與按哪一顆".to_string());
            }
            let said = match (raw.said, raw.said_file) {
                (Some(_), Some(_)) => return Err("--said 與 --said-file 只能給一個".to_string()),
                (Some(text), None) => Some(SaidFrom::Text(text)),
                (None, Some(file)) => Some(SaidFrom::File(PathBuf::from(file))),
                (None, None) => None,
            };
            if action.is_none() && (said.is_some() || raw.ticket.is_some() || raw.note.is_some()) {
                return Err("job press 沒給按哪一顆，不收他的話與票".to_string());
            }
            Ok(Cmd::Press {
                job: job_id(&job)?,
                action,
                said,
                ticket: raw.ticket,
                note: raw.note,
                db: raw.db.map(PathBuf::from),
            })
        }
        "take-code" => {
            let [job] = take(raw.positional, "job take-code 後面要接工作編號")?;
            Ok(Cmd::TakeCode {
                job: job_id(&job)?,
                switch: raw.move_tab.is_some(),
                db: raw.db.map(PathBuf::from),
            })
        }
        "hand-back" => {
            let [job] = take(raw.positional, "job hand-back 後面要接工作編號")?;
            let note_file = raw
                .note_file
                .map(PathBuf::from)
                .ok_or("job hand-back 要帶 --note-file <檔>：改了什麼、為什麼")?;
            Ok(Cmd::HandBack {
                job: job_id(&job)?,
                note_file,
                db: raw.db.map(PathBuf::from),
            })
        }
        "drop-code" => {
            let [job] = take(raw.positional, "job drop-code 後面要接工作編號")?;
            Ok(Cmd::DropCode {
                job: job_id(&job)?,
                list: raw.list.is_some(),
                db: raw.db.map(PathBuf::from),
            })
        }
        "takeover" => {
            let [job] = take(raw.positional, "job takeover 後面要接工作編號")?;
            Ok(Cmd::Takeover {
                job: job_id(&job)?,
                db: raw.db.map(PathBuf::from),
            })
        }
        other => Err(format!("job 底下沒有「{other}」這個指令")),
    }
}

/// `job talk --job <編號> --note-file <檔> --seen <看過第幾份>`。
fn job_talk(raw: Raw) -> Result<Cmd, String> {
    if !raw.positional.is_empty() || raw.note.is_some() {
        return Err("job talk 的 <塊號> --note 與 --job --note-file 是兩種寫法，選一種".into());
    }
    let need = "job talk --job 要給 --seen <看過第幾份>（job takeover 印的那行填好了，沒存過是 0）";
    let seen = raw.seen.ok_or(need)?;
    let ok = seen.parse::<i64>().ok().filter(|n| *n >= 0);
    Ok(Cmd::JobTalk {
        job: job_id(&raw.job.unwrap_or_default().into())?,
        file: (raw.note_file.map(PathBuf::from))
            .ok_or("job talk --job 要給 --note-file <寫著談到哪的檔>")?,
        seen: ok.ok_or(format!("--seen 要是 0 或正整數，收到「{seen}」"))?,
        db: raw.db.map(PathBuf::from),
    })
}

/// `job search <詞>… [--all] [--project <專案>]` 或 `job search --read <位置>`，兩種選一種。
fn search(raw: Raw) -> Result<Cmd, String> {
    let terms: Vec<String> = (raw.positional.iter())
        .map(|t| t.to_string_lossy().trim().to_string())
        .collect();
    let db = raw.db.map(PathBuf::from);
    if let Some(place) = raw.read {
        if !terms.is_empty() || raw.all.is_some() || raw.project.is_some() {
            return Err("job search --read 只接一個位置，不跟詞、--all、--project 一起給".into());
        }
        let ask = super::search::Ask::Read(place.trim().to_string());
        return Ok(Cmd::Search { ask, db });
    }
    if terms.is_empty() {
        return Err("job search 後面要接至少一個詞，或 --read <位置>".into());
    }
    if let Some(t) = terms.iter().find(|t| t.is_empty()) {
        return Err(format!("job search 的詞不能是空白，收到「{t}」"));
    }
    if raw.project.as_deref().is_some_and(|p| p.trim().is_empty()) {
        return Err("--project 不能是空白".into());
    }
    let ask = super::search::Ask::Find {
        terms,
        all: raw.all.is_some(),
        project: raw.project,
    };
    Ok(Cmd::Search { ask, db })
}

/// 第一個參數不是工作編號的指令：後面不接東西，或接的是步驟表、件號、塊號，長得像編號也不換。
const NOT_JOBS: [&str; 9] = [
    "new",
    "search",
    "list",
    "settle",
    "take-back",
    "split",
    "talk",
    "discuss",
    "blocks",
];

/// 參數裡哪幾個位置要的是工作編號、給的又是 `C1004` 這種：（第幾個, 拆好的編號），與 `--db` 給的資料檔。
/// 只看收工作編號的位置，標題、理由裡寫的編號不動。寫錯的參數這裡不管，由 `parse` 說。
pub fn code_spots(args: &[OsString]) -> (Vec<(usize, Code)>, Option<PathBuf>) {
    // 跟 `read_flags` 一樣，第一個不是旗標、也不是旗標的值的字才是子指令：旗標可以寫在它前面。
    let (mut spots, mut db, mut positional) = (Vec::new(), None, 0);
    let (mut at, mut job_first) = (0, false);
    while let Some(arg) = args.get(at) {
        let text = arg.to_string_lossy();
        // 要的是編號的那個值在哪一格；其他旗標的值跳過。
        let spot = if FLAGS.contains(&text.as_ref()) {
            at += 1;
            if text == "--db" {
                db = args.get(at).map(PathBuf::from);
            }
            ["--after", "--not-after", "--under", "--job"].contains(&text.as_ref())
        } else if text.starts_with("--") {
            false
        } else {
            positional += 1;
            if positional == 1 {
                job_first = !NOT_JOBS.contains(&text.as_ref());
            }
            job_first && positional == 2
        };
        let code = (args.get(at).filter(|_| spot)).and_then(|v| codes::parse(v.to_str()?));
        spots.extend(code.map(|c| (at, c)));
        at += 1;
    }
    (spots, db)
}

fn read_flags(args: &[OsString]) -> Result<Raw, String> {
    let mut raw = Raw::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let text = arg.to_string_lossy();
        if !text.starts_with("--") {
            raw.positional.push(arg.clone());
            continue;
        }
        let flag = text.into_owned();
        // 不接值的旗標先認：它不在 FLAGS 裡，放後面會被說成不認得。
        if SWITCHES.contains(&flag.as_str()) {
            raw.flags.push(flag.clone());
            let slot = match flag.as_str() {
                "--now" => &mut raw.now,
                "--sub-auto" => &mut raw.sub_auto,
                "--trial" => &mut raw.trial,
                "--no-issue" => &mut raw.no_issue,
                "--all" => &mut raw.all,
                "--move" => &mut raw.move_tab,
                "--list" => &mut raw.list,
                _ => &mut raw.off,
            };
            once(slot, ()).ok_or_else(|| format!("{flag} 給了兩次"))?;
            continue;
        }
        // 先認旗標名、再吃值：不然 `--help` 會被說成「後面要接一個值」，指錯方向。
        if !FLAGS.contains(&flag.as_str()) {
            return Err(match flag.split_once('=') {
                Some((name, _)) if SWITCHES.contains(&name) => {
                    format!("{name} 不接值，只寫 {name}")
                }
                Some((name, value)) if FLAGS.contains(&name) => {
                    let value = super::shell_word(value);
                    format!("{flag}：旗標跟值之間用空白隔開，寫成 {name} {value}")
                }
                _ => format!("不認得 {flag}"),
            });
        }
        raw.flags.push(flag.clone());
        let value = it
            .next()
            .ok_or(format!("{flag} 後面要接一個值"))?
            .to_os_string();
        // 值剛好是另一個旗標名（`--moved-from --now`）多半是漏給值：照收的話，後面那個旗標會被悄悄吞掉。
        if let Some(name) = value
            .to_str()
            .filter(|v| FLAGS.contains(v) || SWITCHES.contains(v))
        {
            return Err(format!("{flag} 後面要接一個值，收到的 {name} 是旗標"));
        }
        let lossy = || value.to_string_lossy().into_owned();
        let twice = || format!("{flag} 給了兩次");
        match flag.as_str() {
            // 資料檔路徑不一定是 UTF-8，原樣留著。
            "--db" => once(&mut raw.db, value.clone()).ok_or_else(twice)?,
            "--project" => once(&mut raw.project, lossy()).ok_or_else(twice)?,
            "--title" => once(&mut raw.title, lossy()).ok_or_else(twice)?,
            "--seen" => once(&mut raw.seen, lossy()).ok_or_else(twice)?,
            "--stream" => once(&mut raw.stream, lossy()).ok_or_else(twice)?,
            "--sub" => once(&mut raw.sub, lossy()).ok_or_else(twice)?,
            "--reason" => once(&mut raw.reason, lossy()).ok_or_else(twice)?,
            "--note" => once(&mut raw.note, lossy()).ok_or_else(twice)?,
            "--moved-from" => once(&mut raw.moved_from, lossy()).ok_or_else(twice)?,
            "--not-before" => once(&mut raw.not_before, lossy()).ok_or_else(twice)?,
            "--to" => once(&mut raw.to, lossy()).ok_or_else(twice)?,
            "--back-to" => once(&mut raw.back_to, lossy()).ok_or_else(twice)?,
            "--why" => once(&mut raw.why, lossy()).ok_or_else(twice)?,
            "--purpose" => once(&mut raw.purpose, lossy()).ok_or_else(twice)?,
            "--about" => once(&mut raw.about, lossy()).ok_or_else(twice)?,
            "--risk-why" => once(&mut raw.risk_why, lossy()).ok_or_else(twice)?,
            "--know" => once(&mut raw.know, lossy()).ok_or_else(twice)?,
            "--depth" => once(&mut raw.depth, lossy()).ok_or_else(twice)?,
            "--type" => once(&mut raw.work_type, lossy()).ok_or_else(twice)?,
            "--issue" => once(&mut raw.issue, lossy()).ok_or_else(twice)?,
            "--due" => once(&mut raw.due, lossy()).ok_or_else(twice)?,
            "--send-back" => once(&mut raw.send_back, lossy()).ok_or_else(twice)?,
            "--done" => once(&mut raw.done, lossy()).ok_or_else(twice)?,
            "--drop" => once(&mut raw.drop, lossy()).ok_or_else(twice)?,
            "--job" => once(&mut raw.job, lossy()).ok_or_else(twice)?,
            "--said" => once(&mut raw.said, lossy()).ok_or_else(twice)?,
            "--ticket" => once(&mut raw.ticket, lossy()).ok_or_else(twice)?,
            "--said-file" => once(&mut raw.said_file, value.clone()).ok_or_else(twice)?,
            "--n" => once(&mut raw.n, lossy()).ok_or_else(twice)?,
            "--set" => once(&mut raw.set, value.clone()).ok_or_else(twice)?,
            "--file" => once(&mut raw.file, value.clone()).ok_or_else(twice)?,
            "--note-file" => once(&mut raw.note_file, value.clone()).ok_or_else(twice)?,
            "--purpose-file" => once(&mut raw.purpose_file, value.clone()).ok_or_else(twice)?,
            "--about-file" => once(&mut raw.about_file, value.clone()).ok_or_else(twice)?,
            "--clash-file" => once(&mut raw.clash_file, value.clone()).ok_or_else(twice)?,
            "--given" => raw.given.push(lossy()),
            "--after" => raw.after.push(lossy()),
            "--not-after" => raw.not_after.push(lossy()),
            "--under" => once(&mut raw.under, lossy()).ok_or_else(twice)?,
            "--read" => once(&mut raw.read, lossy()).ok_or_else(twice)?,
            _ => return Err(format!("不認得 {flag}")),
        }
    }
    Ok(raw)
}

/// `job edit <編號> --due <日期|無> --why <原因> --seen <版本號>`：改截止日這一種，一定要寫，不做只看。
fn due_edit(
    job: &OsString,
    due: &str,
    alone: bool,
    seen_at: Option<String>,
    why: Option<&str>,
    db: Option<PathBuf>,
) -> Result<Cmd, String> {
    if !alone {
        return Err(
            "job edit 的 --due 要單獨下，不跟 --purpose-file、--about-file、--clash-file、--stream、--sub、--sub-auto 一起給"
                .to_string(),
        );
    }
    let (Some(n), Some(why)) = (seen_at, why.and_then(Words::new)) else {
        return Err(
            "job edit 改截止日要給 --why <他為什麼要改> 與 --seen <你看到的版本號>，不能是空白"
                .to_string(),
        );
    };
    let day = due.trim();
    let to = (day != NO_DUE).then(|| day.to_string());
    Ok(Cmd::Edit {
        job: job_id(job)?,
        cmd: EditCmd {
            purpose: None,
            about: None,
            clash: None,
            stream: None,
            write: Some((seen(Some(n), "job edit")?, why)),
            due: Some(to),
            sub: None,
        },
        db,
    })
}

/// `job edit` 改子專案那幾個旗標：`--sub <名字>`、`--sub-auto`，與有沒有跟別的改動一起給。
struct SubSaid<'a> {
    name: Option<&'a str>,
    auto: bool,
    alone: bool,
}

/// `job edit <編號> --sub <名字>|--sub-auto [--seen <版本號> --why <原因>]`：改挑的子專案；不帶 `--seen` 只看。
fn sub_edit(
    job: &OsString,
    said: SubSaid,
    seen_at: Option<String>,
    why: Option<&str>,
    db: Option<PathBuf>,
) -> Result<Cmd, String> {
    // 一起給時一樣改了、一樣被擋，會變成改了一半。
    if !said.alone {
        return Err(
            "job edit 的 --sub、--sub-auto 要單獨下，不跟 --stream、--purpose-file、--about-file、--clash-file、--due 一起給"
                .to_string(),
        );
    }
    let to = match (said.name, said.auto) {
        (Some(_), true) => return Err("--sub 與 --sub-auto 只能給一個".to_string()),
        (Some(name), false) => Some(
            Words::new(name).ok_or("job edit 的 --sub 不能是空白；要改回照標題算用 --sub-auto")?,
        ),
        (None, _) => None,
    };
    let write = match seen_at {
        // 只看時多給的當打錯：帶的人以為改了。
        None if why.is_some() => {
            return Err(
                "job edit 要改才給 --why，而且要跟 --seen <你看到的版本號> 一起給".to_string(),
            );
        }
        None => None,
        Some(n) => {
            let why = (why.and_then(Words::new))
                .ok_or("job edit 給了 --seen 就要給 --why <他為什麼要改>，不能是空白")?;
            Some((seen(Some(n), "job edit")?, why))
        }
    };
    Ok(Cmd::Edit {
        job: job_id(job)?,
        cmd: EditCmd {
            purpose: None,
            about: None,
            clash: None,
            stream: None,
            write,
            due: None,
            sub: Some(to),
        },
        db,
    })
}

/// `--due` 給這個字是拿掉截止日。
pub const NO_DUE: &str = "無";

const GRASP_NEEDS_NOW: &str = "--know、--depth 要跟 --now 一起給：沒帶 --now 的工作，在首頁決定要不要做時會再選一次；\
     用 job start 開始的不會再問，要標就帶 --now 開";

/// 給的字要在清單裡；不在就列出每個字與它的意思。`names` 跟 `list` 同一個順序。
fn one_of(flag: &str, got: Option<&str>, list: &[&str], names: &[&str]) -> Result<(), String> {
    let Some(got) = got.filter(|g| !list.contains(g)) else {
        return Ok(());
    };
    let all: Vec<String> = (list.iter().zip(names))
        .map(|(code, name)| format!("{code}（{name}）"))
        .collect();
    Err(format!(
        "{flag} 要寫 {}其中一個，收到「{got}」",
        all.join("、")
    ))
}

/// 可以給好幾次的工作編號（`--after`、`--not-after`）。
fn numbers(flag: &str, all: &[String]) -> Result<Vec<JobId>, String> {
    all.iter().map(|a| number(flag, a)).collect()
}

/// `--after`、`--under` 這類的工作編號。
fn number(flag: &str, text: &str) -> Result<JobId, String> {
    (text.parse::<JobId>().ok())
        .filter(|n| *n > 0)
        .ok_or(format!(
            "{flag} 要接工作編號（C1004 這種或正整數），收到「{text}」"
        ))
}

/// `--seen`：要有、要是正整數。`sub` 是哪個指令，寫進錯誤訊息。
fn seen(raw: Option<String>, sub: &str) -> Result<i64, String> {
    let seen = raw.ok_or(format!(
        "{sub} 要給 --seen <你看到的版本號>（job show 印的「第幾版」）"
    ))?;
    seen.parse::<i64>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or(format!("--seen 要是正整數，收到「{seen}」"))
}

const NOT_BEFORE_FORMS: &str = "寫成 +30m、+2h、+1d（從現在起），或帶時差的 2026-12-10T09:00+08:00";

/// `--not-before`：`+N` 接 `m`（分）、`h`（小時）、`d`（天），或 `YYYY-MM-DDTHH:MM[:SS]` 接時差 `±HH:MM`。
/// 沒寫時差不收：本機時區猜錯就差好幾小時，寧可要人寫清楚。
pub fn not_before(text: &str) -> Result<NotBefore, String> {
    let bad = |why: &str| format!("--not-before 看不懂「{text}」：{why}；{NOT_BEFORE_FORMS}");
    if let Some(rest) = text.strip_prefix('+') {
        let unit = rest.chars().last().ok_or_else(|| bad("+ 後面沒東西"))?;
        let per: Millis = match unit {
            'm' => 60_000,
            'h' => 3_600_000,
            'd' => 86_400_000,
            _ => return Err(bad("單位只收 m、h、d")),
        };
        let digits = &rest[..rest.len() - unit.len_utf8()];
        // 只收 ASCII 數字：`parse` 自己吃得下開頭的 `+`（`++5h`），跟寫給人看的格式不一樣。
        let n = (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
            .then(|| digits.parse::<Millis>().ok())
            .flatten()
            .filter(|n| *n > 0)
            .ok_or_else(|| bad("數字要是正整數"))?;
        return n
            .checked_mul(per)
            .map(NotBefore::In)
            .ok_or_else(|| bad("太久了"));
    }
    moment(text).map(NotBefore::At).map_err(bad)
}

/// 帶時差的時間（`2026-12-10T09:00+08:00`，秒可以不寫）換成毫秒；看不懂回為什麼。
pub fn moment(text: &str) -> Result<Millis, &'static str> {
    let at = text.find('T').ok_or("日期和時間之間要用 T 隔開")?;
    let (date, rest) = (&text[..at], &text[at + 1..]);
    let zone_at = rest
        .find(['+', '-'])
        .ok_or("沒寫時差（例如台灣是 +08:00）")?;
    let (clock, zone) = rest.split_at(zone_at);
    let num = |s: &str| -> Option<i64> {
        (!s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
            .then(|| s.parse().ok())
            .flatten()
    };
    // 每一段的位數照寫給人看的格式固定（年 4 位、其餘 2 位），`+8:00` 這種少一位的不收。
    let parts = |s: &str, sep: char, widths: &[usize]| -> Option<Vec<i64>> {
        let cut: Vec<&str> = s.split(sep).collect();
        (cut.len() == widths.len() && cut.iter().zip(widths).all(|(c, w)| c.len() == *w))
            .then(|| cut.into_iter().map(num).collect())
            .flatten()
    };
    let date = parts(date, '-', &[4, 2, 2]);
    let [y, mo, d] = date.as_deref().ok_or("日期寫成 YYYY-MM-DD")? else {
        return Err("日期寫成 YYYY-MM-DD");
    };
    let clock = parts(clock, ':', &[2, 2]).or_else(|| parts(clock, ':', &[2, 2, 2]));
    let clock = clock.ok_or("時間寫成 HH:MM 或 HH:MM:SS")?;
    let (h, mi, sec) = (clock[0], clock[1], clock.get(2).copied().unwrap_or(0));
    let sign = if zone.starts_with('-') { -1 } else { 1 };
    let zone = parts(&zone[1..], ':', &[2, 2]);
    let [zh, zm] = zone.as_deref().ok_or("時差寫成 +HH:MM")? else {
        return Err("時差寫成 +HH:MM");
    };
    if !(1..=9999).contains(y) || !(1..=12).contains(mo) || *d < 1 || *d > days_in_month(*y, *mo) {
        return Err("沒有這一天");
    }
    if h > 23 || mi > 59 || sec > 59 || *zh > 23 || *zm > 59 {
        return Err("時、分、秒或時差超出範圍");
    }
    let local = days_from_civil(*y, *mo, *d) * 86_400 + h * 3600 + mi * 60 + sec;
    let utc = local - sign * (zh * 3600 + zm * 60);
    Ok(utc * 1000)
}

/// 公曆那個月有幾天。
fn days_in_month(y: i64, m: i64) -> i64 {
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    match m {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// 公曆年月日是 1970-01-01 之後第幾天（之前是負的）。用通用的換算公式（把三月當一年的第一個月），
/// 不加時間套件。
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// 放進還空著的格子；已經有值回 `None`。
fn once<T>(slot: &mut Option<T>, value: T) -> Option<()> {
    if slot.is_some() {
        return None;
    }
    *slot = Some(value);
    Some(())
}

/// 位置參數剛好要一個。
fn take(positional: Vec<OsString>, missing: &str) -> Result<[OsString; 1], String> {
    let n = positional.len();
    <[OsString; 1]>::try_from(positional).map_err(|_| match n {
        0 => missing.to_string(),
        _ => format!("多給了參數：只要一個，收到 {n} 個"),
    })
}

/// 剩下的事的編號（`job show` 每件最前面那個數字）。
fn item_id(raw: &OsString) -> Result<i64, String> {
    let text = raw.to_string_lossy();
    (text.parse::<i64>().ok()).filter(|n| *n > 0).ok_or(format!(
        "件號要是正整數（job show 每件剩下的事最前面的數字），收到「{text}」"
    ))
}

/// 塊號（`job blocks` 每塊最前面那個數字）。
fn block_id(raw: &OsString) -> Result<i64, String> {
    let text = raw.to_string_lossy();
    (text.parse::<i64>().ok())
        .filter(|n| *n > 0)
        .ok_or(format!("塊號要是正整數（看 job blocks），收到「{text}」"))
}

fn job_id(raw: &OsString) -> Result<JobId, String> {
    let text = raw.to_string_lossy();
    text.parse::<JobId>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or(format!("工作編號要是 C1004 這種或正整數，收到「{text}」"))
}
