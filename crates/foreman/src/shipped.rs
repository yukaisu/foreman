//! 這一版程式附的步驟表：`tables/` 底下的檔編譯時收進執行檔（`build.rs` 的 `table_files`），
//! `table publish --shipped` 從這裡發布，頁頂也拿它跟資料檔登記的現行版比，還沒發布的提醒（`Shipped`）。
//!
//! 只看程式裡這一份，不讀 repo 的資料夾：那裡可能已經更新到下一版、或不在了，比出來會是錯的。
//! 比的是凍結之後的指紋，跟發布時判「有沒有變」同一個比法：`.toml` 裡的註解不算，提示詞與腳本每個字都算。
//!
//! 提醒最多兩則（`ALERT_TABLES`），`subject` 是 `new`（附的還沒發布）與 `other`（現行的可能比較新）。
//! 只提醒、不自動發布：有做到一半的舊工作時，發布會另開改版工作，時間由人決定。
//! 原文只放表名與版號，同一個情況一字不差：使用者把那行收起來之後，字變了會當成新的一則又冒出來。
//!
//! 重試：讀不了資料檔、提醒寫不進去都當成暫時的，`LOOK` 後再試、不設次數上限，不停控制程式。只讀幾列、寫一列，重做沒有副作用。
//!
//! 刻意不處理：
//! - 從沒發布過的表不提醒：分不出是示範用的還是忘了發布。全新的正式表第一次發布靠換版的人。
//! - 裝的程式內容比較舊、它附的那份又從沒當過現行版時，會寫成「還沒發布」；步驟表改回以前發布過的內容再換版，
//!   會寫成「可能比較新」。資料檔裡沒有東西分得出來，兩種都還是會提醒。

use crate::cmd_job::shell_word;
use crate::store::prevent_rows::ASK_TABLE;
use crate::store::read::Reader;
use crate::store::{Millis, StoreError};
use foreman_core::snapshot::{Frozen, Snapshot, freeze};
use foreman_core::table::{FileError, Problem, ProblemCode};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

// `FILES`：`tables/` 底下每個檔的（相對路徑, 內容）。
include!(concat!(env!("OUT_DIR"), "/table_files.rs"));

/// 不發布的表：查專案、補問以後怎麼防那兩張直接從執行檔拿來開工作（`cmd_project.rs`、`engine/mod.rs` 的 `ask_owed`），
/// 發布了反而要多顧一份登記。
const NOT_FOR_PUBLISH: [&str; 2] = ["project-check", ASK_TABLE];
/// 改版工作自己用的表。
const UPGRADE: &str = "upgrade";

/// 多久比一次。5 秒：發布完那行很快就消失；再短只是多讀幾次。
/// 什麼時候改：發布紀錄多到每次比明顯拖慢巡查時，改成資料檔有變動才比。
pub const LOOK: Duration = Duration::from_secs(5);

/// 附的步驟表有哪幾份，照該發布的順序：改版工作用的排最前（先發布它，後面幾份開的改版工作才用得到新的），其餘照字母。
pub fn names() -> Vec<&'static str> {
    let mut names: Vec<&str> = FILES
        .iter()
        .filter(|(path, _)| !path.contains('/'))
        .filter_map(|(path, _)| path.strip_suffix(".toml"))
        .filter(|n| !NOT_FOR_PUBLISH.contains(n))
        .collect();
    names.sort_by_key(|n| (*n != UPGRADE, *n));
    names
}

fn file(path: &str) -> Option<&'static str> {
    let hit = FILES.iter().find(|(p, _)| *p == path);
    hit.map(|(_, text)| *text)
}

/// 凍結附的那一份；沒有這個名字（`names` 沒列的）回一筆問題。
pub fn freeze_one(name: &str) -> Result<(Snapshot, Frozen), Vec<Problem>> {
    freeze_file(name, names().contains(&name))
}

/// 凍結補問以後怎麼防那一份：它不發布，`names` 沒列。
pub fn freeze_ask() -> Result<Snapshot, String> {
    let all = |problems: Vec<Problem>| {
        let all: Vec<String> = problems.iter().map(ToString::to_string).collect();
        all.join("；")
    };
    freeze_file(ASK_TABLE, true).map(|(s, _)| s).map_err(all)
}

fn freeze_file(name: &str, known: bool) -> Result<(Snapshot, Frozen), Vec<Problem>> {
    let text = file(&format!("{name}.toml")).filter(|_| known);
    let Some(text) = text else {
        return Err(vec![Problem {
            code: ProblemCode::BadValue,
            step: None,
            field: String::new(),
            detail: format!("這支程式沒有附「{name}」這份步驟表"),
        }]);
    };
    freeze(text, &|rel| {
        file(rel).map(str::to_string).ok_or(FileError::Missing)
    })
}

/// 開（`Some`）或收（`None`）哪一則提醒，寫不進資料檔回那句話。
pub type Tell<'a> = &'a mut dyn FnMut(&str, Option<String>) -> Result<(), String>;

/// 巡查用的那一塊：每 `LOOK` 比一次，有變才交出去。
pub struct Shipped {
    db: PathBuf,
    /// 每一份的（表名, 指紋），開場凍結一次。
    each: Vec<(&'static str, String)>,
    /// 執行檔的修改時間；讀不到是 `None`。
    built: Option<Millis>,
    /// 照貼的指令開頭（這支程式的完整路徑）與結尾要帶的 `--db`。
    exe: String,
    db_flag: String,
    next: Option<Instant>,
    /// 上次交出去的兩則，照 `new`、`other`；`None` 是這次開著還沒交過（關著時發布的，舊的那則要收）。
    told: [Option<Option<String>>; 2],
    /// 上次讀不了、寫不進去的原因，一樣就不再印。
    said: Option<String>,
}

impl Shipped {
    /// `db_flag`：資料檔不是預設位置時給，照貼的指令要帶上。回這一塊與要印的行（有哪一份凍結不了）。
    pub fn new(
        exe: &str,
        db: &Path,
        db_flag: Option<&Path>,
        built: Option<Millis>,
    ) -> (Shipped, Vec<String>) {
        let (mut each, mut lines) = (Vec::new(), Vec::new());
        for name in names() {
            match freeze_one(name) {
                Ok((snapshot, _)) => each.push((name, snapshot.fingerprint)),
                Err(problems) => {
                    lines.extend(problems.iter().map(|p| {
                        format!("這一版附的步驟表 {name} 讀不懂，還沒發布也不會提醒：{p}")
                    }))
                }
            }
        }
        let shipped = Shipped {
            db: db.to_path_buf(),
            each,
            built,
            exe: shell_word(exe),
            db_flag: db_flag.map_or(String::new(), |p| {
                format!(" --db {}", shell_word(&p.to_string_lossy()))
            }),
            next: None,
            told: [None, None],
            said: None,
        };
        (shipped, lines)
    }

    /// 控制程式每一輪叫這支，回要印的行。
    pub fn patrol(&mut self, at: Instant, tell: Tell) -> Vec<String> {
        if self.next.is_some_and(|t| at < t) {
            return Vec::new();
        }
        self.next = Some(at + LOOK);
        let failed = match self.compare() {
            Ok(now) => self.hand_over(now, tell).err(),
            Err(e) => Some(format!("比不了附的步驟表發布了沒有：{e}")),
        };
        if failed == self.said {
            return Vec::new();
        }
        self.said = failed.clone();
        failed.into_iter().collect()
    }

    /// 跟上次交出去的不同才寫；沒寫進去的不記成交過，下次再交。
    fn hand_over(&mut self, now: [Option<String>; 2], tell: Tell) -> Result<(), String> {
        let mut failed = Ok(());
        for ((told, open), subject) in self.told.iter_mut().zip(now).zip(["new", "other"]) {
            if told.as_ref() == Some(&open) {
                continue;
            }
            match tell(subject, open.clone()) {
                Ok(()) => *told = Some(open),
                Err(why) => failed = Err(why),
            }
        }
        failed
    }

    /// 現在該亮的兩則，照 `new`、`other`。
    fn compare(&self) -> Result<[Option<String>; 2], StoreError> {
        let reader = Reader::open(&self.db)?;
        let (mut fresh, mut other) = (Vec::new(), Vec::new());
        for (name, fingerprint) in &self.each {
            let Some(m) = reader.table_mark(name, fingerprint)? else {
                continue; // 沒發布過
            };
            if m.this == Some(m.current) || (m.this.is_some() && m.this == m.trial) {
                continue; // 一樣，或正在試用
            }
            // 兩個條件拿掉任何一個，照貼就可能把較新的現行版換回舊的，字卻寫「還沒發布」。
            if !m.was_current && self.built.is_none_or(|built| m.current_at < built) {
                fresh.push(*name);
            } else {
                other.push((*name, m.current));
            }
        }
        Ok([self.new_text(&fresh), self.other_text(&other)])
    }

    fn new_text(&self, names: &[&str]) -> Option<String> {
        if names.is_empty() {
            return None;
        }
        Some(format!(
            "步驟表改好了還沒發布：{}。新工作還在照舊的走。有做到一半的舊工作時，會另開工作讓 AI 判斷要不要換，有空看再貼。\
             要發布，在終端機貼：{}",
            names.join("、"),
            self.cmd(names, "發布這一版附的步驟表")
        ))
    }

    fn other_text(&self, tables: &[(&str, i64)]) -> Option<String> {
        if tables.is_empty() {
            return None;
        }
        let each: Vec<String> = (tables.iter())
            .map(|(name, v)| format!("{name}（現行第 {v} 版）"))
            .collect();
        let names: Vec<&str> = tables.iter().map(|(name, _)| *name).collect();
        Some(format!(
            "步驟表 {}現行的跟這一版程式附的不同，現行的可能比較新。要繼續用現行的就不用理，下次換版會重算。\
             要換成程式附的那份，在終端機貼：{}",
            each.join("、"),
            self.cmd(&names, "換成這一版附的步驟表")
        ))
    }

    /// 照貼就能跑的一整行。用這支程式的完整路徑：內容來自跑這行的那一支，正式版與測試環境各附各的。
    /// 結尾的 `#`：畫面會在後面接「（3 分鐘前開始）」，一起貼到才不會變成參數。
    fn cmd(&self, names: &[&str], why: &str) -> String {
        format!(
            "{} table publish --shipped {} --why {}{} # 整行照貼",
            self.exe,
            names.join(" "),
            shell_word(why),
            self.db_flag
        )
    }
}
