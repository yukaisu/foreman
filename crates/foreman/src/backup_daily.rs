//! 每天自動備份一份資料檔（`backup::make`，種類 `daily`）：巡查每一輪叫一次 `patrol`，過了半夜（台北時間）就做，
//! 控制程式半夜沒開的話開起來就補。同一天只有一份：做之前先看放備份的資料夾裡今天的在不在。
//!
//! **巡查那條執行緒不碰放備份的硬碟**，連列資料夾都不做：硬碟睡著時醒來要十幾秒，兩輪隔超過 30 秒，巡查會當成自己停過。
//! 全部在另一條執行緒做，同時最多一條；`round` 只看它回來了沒。拿掉這點 `tests/backup_daily.rs` 卡住那支會紅。
//!
//! 重試：沒做成的不管哪一種，`RETRY`（30 分鐘）後再試、不設次數上限。會失敗的幾乎都是環境（硬碟沒接、滿了），隨時可能好；
//! 重做只在本機多寫一份暫存，不叫 AI、不碰 GitHub。資料檔不在或壞了重跑多半一樣，照樣試：從備份換回來之後要自己好起來。
//! 不會進重試的：`--backups` 不是完整路徑（開場檢查就擋）。
//!
//! 卡住（滿 `backup::WAIT` 還沒回來）：亮提醒，不起第二條；之後回來了照結果處理。停下控制程式時不等它，
//! 做到一半的留成 `.tmp-`，下一次清掉。
//!
//! 提醒寫不進資料檔：`TELL_AGAIN`（1 分鐘）後再交，不設次數上限。不等下一次結果：做成之後今天就不再試了，
//! 收掉提醒那次沒寫進去的話，頁頂會一直寫著沒做成到隔天。只重寫一列，不印第二次。寫進去之前，要亮的那則由記憶體給首頁
//! （`Gate::backup_alert`）：資料檔壞的剛好是放提醒的那張表時也看得到。
//!
//! 提醒的原文同一個原因要一字不差：使用者把那行收起來之後，字變了會當成新的一則又冒出來。
//!
//! 做成了、但有還沒推的改動沒留到（`backup_work.rs`）：照樣算今天做過、不再試，只亮提醒，到隔天那份都留到了才收。
//! 同一天重開時從今天那份的 `backup.json` 再讀一次，不會誤收。
//!
//! 刻意不處理：
//! - 控制程式整支停著時沒備份、也沒有提醒（頁頂那時寫的是「連不上」）。
//! - 今天做過之後資料檔才壞掉一部分：下一次備份才查得出來。

use crate::backup::{self, Failed, Kind, Order};
use crate::backup_work::{self, Limits};
use crate::store::Millis;
use crate::taipei;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// 沒做成之後多久再試。30 分鐘：硬碟接回去之後不用等太久，一直沒接也只是一天試 48 次；
/// 放備份的硬碟滿了時，先試寫 1 MB 就停。寫到一半才滿的那種，一次最多打包 5 分鐘、暫放約 1 GB。
/// 什麼時候改：後面那種常碰到、明顯佔住硬碟時放長。
pub const RETRY: Duration = Duration::from_secs(30 * 60);

/// 提醒沒寫進資料檔之後多久再交。1 分鐘：多半是硬碟滿了，好了之後頁頂不用等太久就對；一直不好也只是一分鐘試寫一列。
/// 什麼時候改：寫不進去的紀錄多到洗掉別的行時放長。
pub const TELL_AGAIN: Duration = Duration::from_secs(60);

/// 沒給 `--backups` 時頁頂的提醒，開場也印這一行。
pub const NOT_SET: &str =
    "沒設定備份放哪，資料檔不會每天自動備份。請編輯器裡的 AI 照 README〈備份與還原〉設好。";

/// 試一次的結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tried {
    pub got: Result<Got, Failed>,
    /// 同一份資料檔現在最新的那份備份是幾點做的（兩種都算）；列不到是 `None`。
    pub newest: Option<Millis>,
    /// 不影響結果的事（跳過了什麼、舊的刪不掉），一句一行。
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Got {
    /// 今天的已經有了。`missing`：有還沒推的改動沒留到時要亮的那句（`backup_work::alert`）。
    Had { missing: Option<String> },
    Made {
        dir: PathBuf,
        jobs: i64,
        missing: Option<String>,
    },
}

/// 試一次：看今天的在不在，不在就做。參數是現在幾點。
pub type Try = Arc<dyn Fn(Millis) -> Tried + Send + Sync>;

/// 這一輪要印的行，與提醒要不要動：`Some(Some(原文))` 開著、`Some(None)` 收掉、`None` 不動。
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Turn {
    pub lines: Vec<String>,
    pub alert: Option<Option<String>>,
}

/// 正在跑的那一次。
struct Running {
    back: Receiver<Tried>,
    now: Millis,
    began: Instant,
    /// 已經說過卡住了。
    stuck: bool,
}

pub struct Daily {
    /// 放備份的資料夾與怎麼試一次；沒設定是 `None`。
    how: Option<(PathBuf, Try)>,
    running: Option<Running>,
    /// 哪一天的已經確認有了（`taipei::date`）。
    done: Option<String>,
    /// 沒做成之後，到這時候才再試。
    again: Option<Instant>,
    newest: Option<Millis>,
    /// 上次交出去的提醒；`None` 是這次開著還沒交過。
    told: Option<Option<String>>,
    /// `told` 沒寫進資料檔：到這時候再交一次。
    owed: Option<Instant>,
    /// 上次寫不進去的原因，一樣就不再印；寫進去了就清掉。
    unwritten: Option<String>,
}

impl Daily {
    /// 正式的：把 `db` 備份到 `to`，連 `config`（設定資料夾）裡的設定檔；它由叫的人給，理由見 `backup::Order`。
    pub fn new(db: &Path, to: Option<&Path>, config: Option<&Path>) -> Daily {
        // 開場時就換成真的完整路徑：之後資料檔被刪了，還認得出哪幾份備份是它的。
        let db = db.canonicalize().unwrap_or_else(|_| db.to_path_buf());
        let config = config.map(Path::to_path_buf);
        Daily::with(to.map(|to| {
            let at = to.to_path_buf();
            let once: Try = Arc::new(move |now| once(&db, &at, config.as_deref(), now));
            (to.to_path_buf(), once)
        }))
    }

    /// 測試換掉「試一次」用。
    pub fn with(how: Option<(PathBuf, Try)>) -> Daily {
        Daily {
            how,
            running: None,
            done: None,
            again: None,
            newest: None,
            told: None,
            owed: None,
            unwritten: None,
        }
    }

    /// 控制程式每一輪叫這支：`round` 之後把提醒交給 `put` 寫進資料檔，回要印的行。
    /// 沒寫進去的記著，`TELL_AGAIN` 後再交；中間有新的就只交新的。
    pub fn patrol(
        &mut self,
        now: Millis,
        at: Instant,
        put: &mut dyn FnMut(Option<String>) -> Result<(), String>,
    ) -> Vec<String> {
        let Turn { mut lines, alert } = self.round(now, at);
        let owed = self.owed.is_some_and(|t| at >= t);
        let Some(open) = alert.or_else(|| self.told.clone().filter(|_| owed)) else {
            return lines;
        };
        let failed = put(open).err();
        self.owed = failed.as_ref().map(|_| at + TELL_AGAIN);
        if failed != self.unwritten {
            lines.extend(failed.clone());
            self.unwritten = failed;
        }
        lines
    }

    /// 收回做完的、到時間就起一條去做。馬上回來，不等硬碟。提醒只交一次，寫不寫得進去由 `patrol` 管。
    pub fn round(&mut self, now: Millis, at: Instant) -> Turn {
        let mut turn = Turn::default();
        let Some((to, once)) = self.how.clone() else {
            self.tell(&mut turn, Some(NOT_SET.to_string()));
            return turn;
        };
        if let Some(run) = &mut self.running {
            let tried = match run.back.try_recv() {
                Ok(tried) => tried,
                Err(TryRecvError::Disconnected) => broken("做到一半程式自己出錯"),
                Err(TryRecvError::Empty) => {
                    if !run.stuck && at.saturating_duration_since(run.began) >= backup::WAIT {
                        run.stuck = true;
                        let raw = stuck(&to, self.newest);
                        self.tell(&mut turn, Some(raw));
                    }
                    return turn;
                }
            };
            let day = taipei::date(run.now);
            self.running = None;
            self.settle(tried, day, at, &mut turn);
        }
        let today = taipei::date(now);
        if self.done.as_ref() == Some(&today) || self.again.is_some_and(|t| at < t) {
            return turn;
        }
        let (send, back) = mpsc::channel();
        let started = std::thread::Builder::new()
            .name("daily-backup".to_string())
            // 收的那頭先走了（控制程式停下）也沒關係：整支程式跟著結束。
            .spawn(move || drop(send.send(once(now))));
        match started {
            Ok(_) => {
                self.running = Some(Running {
                    back,
                    now,
                    began: at,
                    stuck: false,
                });
            }
            Err(e) => self.settle(broken(&format!("起不了：{e}")), today, at, &mut turn),
        }
        turn
    }

    /// 有沒有一條正在做（測試等它做完用）。
    pub fn busy(&self) -> bool {
        self.running.is_some()
    }

    /// 收下一次的結果；`day` 是那一次開始的日子。
    fn settle(&mut self, tried: Tried, day: String, at: Instant, turn: &mut Turn) {
        turn.lines.extend(tried.notes);
        self.newest = tried.newest.or(self.newest);
        match tried.got {
            Ok(got) => {
                let missing = match got {
                    Got::Had { missing } => missing,
                    Got::Made { dir, jobs, missing } => {
                        let line = format!("每天的備份做好了：{}（{jobs} 件工作）", dir.display());
                        turn.lines.push(line);
                        missing
                    }
                };
                self.done = Some(day);
                self.again = None;
                self.tell(turn, missing);
            }
            Err(why) => {
                self.again = Some(at + RETRY);
                self.tell(turn, Some(not_made(&why, self.newest)));
            }
        }
    }

    /// 跟上次交出去的一樣就不交，也不再印一次。
    fn tell(&mut self, turn: &mut Turn, alert: Option<String>) {
        if self.told.as_ref() == Some(&alert) {
            return;
        }
        turn.lines.extend(alert.clone());
        turn.alert = Some(alert.clone());
        self.told = Some(alert);
    }
}

fn broken(why: &str) -> Tried {
    Tried {
        got: Err(Failed::NotMade(why.to_string())),
        newest: None,
        notes: Vec::new(),
    }
}

const LOOK: &str = "先看上面寫的位置：那顆硬碟有沒有接好、滿了沒有；都正常就請編輯器裡的 AI 查。";

fn not_made(why: &Failed, newest: Option<Millis>) -> String {
    let last = newest.map(taipei::day_clock);
    match why {
        Failed::BadInput(why) | Failed::NotMade(why) => {
            let last = last.map_or(String::new(), |t| format!("；上一份好的是 {t}"));
            format!("今天的備份沒做成：{why}。工作照做，每 30 分鐘自己再試{last}。{LOOK}")
        }
        // 控制程式手上可能還留著完整的內容，一關就沒了。
        Failed::Source(why) | Failed::Damaged(why) => {
            let last = last.map_or(String::new(), |t| format!("上一份好的是 {t}。"));
            format!(
                "今天的備份沒做成：{why}。先不要關控制程式、也不要換新版，請編輯器裡的 AI 照 README〈備份與還原〉處理。{last}"
            )
        }
    }
}

fn stuck(to: &Path, newest: Option<Millis>) -> String {
    let last = newest.map_or(String::new(), |t| {
        format!("；上一份好的是 {}", taipei::day_clock(t))
    });
    format!(
        "今天的備份跑了超過 {} 分鐘還沒好，放備份的硬碟可能沒回應（{}）。工作照做，硬碟有回應就會自己做完，一直沒有就要重新開機{last}。{LOOK}",
        backup::WAIT.as_secs() / 60,
        to.display()
    )
}

/// 真的試一次：全部會碰放備份的硬碟的事都在這裡。
fn once(db: &Path, to: &Path, config: Option<&Path>, now: Millis) -> Tried {
    let today = taipei::date(now);
    let had = backup::newest_note(to, db, Some(Kind::Daily));
    let had = had.filter(|note| taipei::date(note.at) == today);
    let missing = |note: &backup::Note| {
        backup_work::alert(&note.left_out, note.left_out_more, note.unlisted.is_some())
    };
    let mut notes = Vec::new();
    let got = match had {
        Some(note) => Ok(Got::Had {
            missing: missing(&note),
        }),
        None => {
            let order = Order {
                db,
                to,
                kind: Kind::Daily,
                now,
                program: &[],
                limits: Limits::default(),
                config,
            };
            backup::make(&order, &mut |line| notes.push(line.to_string()))
                .map(|made| Got::Made {
                    missing: missing(&made.note),
                    dir: made.dir,
                    jobs: made.note.jobs,
                })
                .map_err(|why| same_words(why, db, now))
        }
    };
    Tried {
        newest: backup::newest(to, db, None),
        got,
        notes,
    }
}

/// 原因裡這一次的資料夾名字拿掉（見檔頭「一字不差」）。
fn same_words(why: Failed, db: &Path, now: Millis) -> Failed {
    let clean = |why: String| backup::without_name(&why, db, Kind::Daily, now);
    match why {
        Failed::BadInput(w) => Failed::BadInput(clean(w)),
        Failed::NotMade(w) => Failed::NotMade(clean(w)),
        Failed::Source(w) => Failed::Source(clean(w)),
        Failed::Damaged(w) => Failed::Damaged(clean(w)),
    }
}
