//! 工作合進主分支之後，把你電腦上那份專案往前更新（`LocalRepos`）。怎麼更新、什麼情況一個檔都不動在 `update.rs`。
//!
//! 巡查每一輪叫一次 `patrol`：收回做完的、到時間就起一條執行緒去看下一個專案，馬上回來。**巡查那條不碰 git、不碰你的資料夾**，
//! 同時最多看一個。更新失敗、卡住都碰不到已經合併的工作：那件早就走完合併那一格了。
//!
//! 看哪些專案：有遠端、有工作合進去過，而且最晚那次合併比這次開著時處理好的那次新；三天前的就算了，除非提醒還開著。
//! 處理好到哪只放記憶體：重開之後三天內合過的再看一次，已經是新版就什麼都不做。記的是開始看的那一刻看到的合併時間，
//! 看的途中又合一件不會被當成處理過。
//!
//! 重試（都不設次數上限：重做只是再抓一次、再判一次，不會重複做出東西）：
//! - 一下就過去的（`Why::passing`）：第一次只印一行，`SOON`（1 分鐘）後再看；連兩次以上才提醒，之後每 `LATER`（10 分鐘）看一次。
//! - 其他的：馬上提醒，每 `LATER` 看一次。
//! - 剛合併 `FRESH`（2 分鐘）內看完都好：`SOON` 後再看一次。GitHub 剛合完可能還給舊的，不再看就會停在舊版又沒有提醒。
//! - 收掉提醒沒寫進資料檔：`SOON` 後再看一次。開提醒沒寫進去的，下一次看的時候照樣再寫。
//!
//! 提醒一個專案最多一則（`ALERT_LOCAL_REPO`，`subject` 是專案名），更新好了自己收掉。同一個原因、同樣的檔，原文一字不差：
//! 使用者把那行收起來之後，字變了會當成新的一則又冒出來；換了檔名就該是新的一則。
//!
//! 停下控制程式（`finish`）：正在換檔案的等它做完，還沒開始換的關上門不讓它開始。主程式一結束，
//! 系統會強制砍剩下的，換到一半被砍就留下半套。

pub mod update;

use crate::store::read::Reader;
use crate::store::{Millis, Project};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};
use update::{Door, Miss, Why, once};

/// 多久查一次資料檔有沒有新的合併。10 秒：合併後半分鐘內要更新好；再短只是多讀幾次。
pub const LIST: Duration = Duration::from_secs(10);
/// 一下就過去的原因、剛合併完，隔多久再看。
pub const SOON: Duration = Duration::from_secs(60);
/// 沒更新的隔多久再看。提醒上寫「10 分鐘內會自己更新」，改這個要一起改 `Why::words`。
pub const LATER: Duration = Duration::from_secs(600);
/// 合併後多久以內看完還要再看一次（毫秒）。
pub const FRESH: Millis = 2 * 60 * 1000;
/// 多久以前的合併就不看了（毫秒）：重開時不去翻很久以前的專案。
pub const OLD: Millis = 3 * 24 * 60 * 60 * 1000;
/// 停下時最多等正在換的那次多久。系統滿 90 秒會整組強制砍，留 30 秒給其他收尾。
const LAST: Duration = Duration::from_secs(60);

/// 看一次的結果與要印的行。
pub struct Seen {
    pub got: Result<(String, bool), Miss>,
    pub notes: Vec<String>,
}

/// 看一次（測試換成照排好的回答）。
pub type Look = Arc<dyn Fn(&Project, &Door) -> Seen + Send + Sync>;
/// 開（`Some`）或收（`None`）那個專案的提醒，寫不進資料檔回那句話。
pub type Tell<'a> = &'a mut dyn FnMut(&str, Option<String>) -> Result<(), String>;

/// 正在看的那一次。
struct Going {
    back: Receiver<Seen>,
    door: Arc<Door>,
    project: Project,
    merged: Millis,
    now: Millis,
}

/// 一個專案看到哪了。
#[derive(Default)]
struct One {
    /// 處理好到哪一次合併。
    done: Option<Millis>,
    /// 到這時候才再看。
    again: Option<Instant>,
    /// 連續幾次是一下就過去的原因。
    passing: u32,
    /// 上次印的那一行，一樣就不再印。
    said: Option<String>,
}

pub struct LocalRepos {
    db: PathBuf,
    look: Look,
    going: Option<Going>,
    each: BTreeMap<String, One>,
    list: Option<Instant>,
    /// 上次讀不了資料檔的原因，一樣就不再印。
    unread: Option<String>,
}

impl LocalRepos {
    pub fn new(db: &Path) -> LocalRepos {
        let mut name = db.file_name().unwrap_or_default().to_os_string();
        name.push("-local-repo.json");
        let note = db.with_file_name(name);
        let look: Look = Arc::new(move |p, door| {
            let mut notes = Vec::new();
            let got = once(p, Path::new("/proc"), &note, door, &mut |l| notes.push(l));
            Seen { got, notes }
        });
        LocalRepos::with(db, look)
    }

    /// 測試換掉「看一次」用。
    pub fn with(db: &Path, look: Look) -> LocalRepos {
        LocalRepos {
            db: db.to_path_buf(),
            look,
            going: None,
            each: BTreeMap::new(),
            list: None,
            unread: None,
        }
    }

    /// 控制程式每一輪叫這支，回要印的行。
    pub fn patrol(&mut self, now: Millis, at: Instant, tell: Tell) -> Vec<String> {
        let mut lines = Vec::new();
        if let Some(going) = self.going.take() {
            let seen = match going.back.try_recv() {
                Ok(seen) => seen,
                Err(TryRecvError::Disconnected) => broken("做到一半程式自己出錯"),
                Err(TryRecvError::Empty) => {
                    self.going = Some(going);
                    return lines;
                }
            };
            self.settle(&going, seen, at, tell, &mut lines);
        }
        if self.list.is_some_and(|t| at < t) {
            return lines;
        }
        self.list = Some(at + LIST);
        let failed = self.start(now, at, tell, &mut lines).err();
        if failed != self.unread {
            lines.extend(failed.clone());
            self.unread = failed;
        }
        lines
    }

    /// 有沒有一個正在看（測試等它做完用）。
    pub fn busy(&self) -> bool {
        self.going.is_some()
    }

    /// 停下控制程式前叫（見檔頭）。
    pub fn finish(self) {
        if let Some(going) = self.going
            && !going.door.shut()
        {
            // 等到做完、那條自己當掉、或滿時間。結果不收：下次開起來會再看一次。
            drop(going.back.recv_timeout(LAST));
        }
    }

    /// 查資料檔，挑一個該看的起一條執行緒去看。
    fn start(
        &mut self,
        now: Millis,
        at: Instant,
        tell: Tell,
        lines: &mut Vec<String>,
    ) -> Result<(), String> {
        let bad = |e| format!("讀不了有哪些專案合併過：{e}");
        let reader = Reader::open(&self.db).map_err(bad)?;
        // 專案沒登記了、或改成沒有遠端：不會再更新，提醒留著也沒辦法處理。
        for name in reader.stray_local_alerts().map_err(bad)? {
            lines.extend(tell(&name, None).err());
        }
        for (project, merged, open) in reader.merged_projects().map_err(bad)? {
            let one = self.each.entry(project.name.clone()).or_default();
            let new = one.done.is_none_or(|d| merged > d) && (open || now - merged <= OLD);
            if !new || one.again.is_some_and(|t| at < t) {
                continue;
            }
            let (send, back) = mpsc::channel();
            let (look, door) = (Arc::clone(&self.look), Arc::new(Door::default()));
            let (p, d) = (project.clone(), Arc::clone(&door));
            let started = std::thread::Builder::new()
                .name("local-repo".to_string())
                // 收的那頭先走了（控制程式停下）也沒關係：整支程式跟著結束。
                .spawn(move || drop(send.send(look(&p, &d))));
            let going = Going {
                back,
                door,
                project,
                merged,
                now,
            };
            match started {
                Ok(_) => self.going = Some(going),
                Err(e) => {
                    let seen = broken(&format!("起不了：{e}"));
                    self.settle(&going, seen, at, tell, lines);
                }
            }
            break;
        }
        Ok(())
    }

    /// 收下一次的結果：印一行、開或收提醒、排下一次。
    fn settle(
        &mut self,
        going: &Going,
        seen: Seen,
        at: Instant,
        tell: Tell,
        lines: &mut Vec<String>,
    ) {
        let p = &going.project;
        let one = self.each.entry(p.name.clone()).or_default();
        lines.extend(seen.notes);
        match seen.got {
            Ok((commit, moved)) => {
                if moved {
                    let short: String = commit.chars().take(7).collect();
                    let line = format!("{} 合併後更新好了：{} 現在是 {short}", p.name, p.path);
                    lines.push(line);
                }
                (one.passing, one.said) = (0, None);
                let unwritten = tell(&p.name, None).err();
                if unwritten.is_some() || going.now - going.merged < FRESH {
                    one.again = Some(at + SOON);
                } else {
                    (one.done, one.again) = (Some(going.merged), None);
                }
                lines.extend(unwritten);
            }
            Err((why, detail)) => {
                one.passing = if why.passing() { one.passing + 1 } else { 0 };
                let words = why.words(p);
                // 紀錄連細節一起比：同一個原因換了檔名、換了 git 的原話，也要查得到。
                let line = if detail.is_empty() {
                    words.clone()
                } else {
                    format!("{words}（{detail}）")
                };
                if one.said.as_ref() != Some(&line) {
                    lines.push(line.clone());
                }
                one.said = Some(line);
                let first = one.passing == 1;
                one.again = Some(at + if first { SOON } else { LATER });
                if !first {
                    lines.extend(tell(&p.name, Some(words)).err());
                }
            }
        }
    }
}

fn broken(why: &str) -> Seen {
    Seen {
        got: Err((Why::GitFailed, why.to_string())),
        notes: Vec::new(),
    }
}
