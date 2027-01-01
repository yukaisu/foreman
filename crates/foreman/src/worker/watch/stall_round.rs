//! AI 還在跑、但看起來卡住時派另一個 AI 去看：這一版只有排進去（`Watcher::ring_stalls`，每輪巡完之後叫），
//! 派與收由之後的改動接上。查的 AI 本身與什麼時候響（`rings`）在 `worker/stall.rs`。
//!
//! 排進去：在跑、已經交給工人的 AI 格子（統籌工作起來看那格、程式格子、紅隊練習不看），`rings` 說該響、這次執行還沒排過
//! 這一列就寫一列 `todo`。這次執行已經真的看完 `LOOKS_MAX` 次，寫入那層直接記 `capped`。
//! 同一段安靜每秒都會再響：排過的記在 `Watcher.rung`，不再送寫入；第一次碰到某次執行時從資料檔讀回來填。
//! `Config.stalls` 空的（現在所有地方都是）就什麼都不做。

use super::{Flow, Watcher};
use crate::store::stall::{Key, StallWrite, State};
use crate::store::{JobId, Millis, Read, RunRow, StoreError};
use crate::worker::service::Services;
use crate::worker::stall::{self as looker, LOOKS_MAX, Live, rings};
use foreman_core::table::Body;
use std::collections::BTreeSet;

/// 看有沒有卡住要用的設定：有值才排進去。派查的 AI 要用的（看多久算沒看成、排多久放手、整理紀錄那支）跟派與收一起加。
#[derive(Debug, Clone, Default)]
pub struct Stalls {}

impl<V: Services> Watcher<V> {
    /// 排進去（檔頭第一段）。列不出、讀不到的記一筆、這一輪不排；寫入那支停了這一輪就停。
    pub(super) fn ring_stalls(&mut self, now: Millis) {
        if self.config.stalls.is_none() {
            return;
        }
        let runs = match self.reader.open_runs() {
            Ok(r) => r,
            Err(e) => {
                self.error(format!("列不出在跑的執行，這一輪不看有沒有卡住：{e}"));
                return;
            }
        };
        let open: BTreeSet<(JobId, u64)> = runs.iter().map(|r| (r.job, r.run)).collect();
        self.rung.retain(|k, _| open.contains(k));
        // 先用不讀檔的判法篩：交給工人一定在開始之後，照開始時刻算都還不到就一定不響。平常一輪一次都不多讀。
        let quiet = looker::QUIET_MIN * 60_000;
        let maybe: Vec<&RunRow> = (runs.iter())
            .filter(|r| r.worker.is_some())
            .filter(|r| {
                let since = r.last_output_at.unwrap_or(r.started_at).max(r.started_at);
                now.saturating_sub(since.max(self.back_at)) >= quiet
            })
            .collect();
        if maybe.is_empty() {
            return;
        }
        let handed = match self.reader.handed_times() {
            Ok(h) => h,
            Err(e) => {
                self.error(format!("查不到交給工人的時間，這一輪不看有沒有卡住：{e}"));
                return;
            }
        };
        let mut live = Vec::new();
        for r in maybe {
            // 還沒交給工人：排隊的時間不算。
            let Some(&handed_at) = handed.get(&(r.job, r.run)) else {
                continue;
            };
            if self.ai_at_work(r) {
                live.push(Live {
                    job: r.job,
                    run: r.run,
                    handed_at,
                    last_output_at: r.last_output_at,
                });
            }
        }
        for (job, run, ring, mark) in rings(now, self.back_at, &live) {
            let key = Key {
                job,
                run,
                ring,
                mark,
            };
            if self.queue_stall(now, key) == Err(Flow::Closed) {
                return;
            }
        }
    }

    /// 這次執行是 AI 在做的格子（不是統籌工作起來看那格、程式格子），表也不是紅隊練習。讀不到當成不是。
    fn ai_at_work(&mut self, r: &RunRow) -> bool {
        let readable = match self.reader.job(r.job) {
            Ok(Some(Read::Ok(x))) => x,
            Ok(_) => return false,
            Err(e) => {
                self.error(format!("工作 {}：讀不到，這一輪不看有沒有卡住：{e}", r.job));
                return false;
            }
        };
        let Some(table) = readable.table.as_ref() else {
            return false;
        };
        readable.row.job.is_running(r.step, r.run)
            && !table.redteam
            && matches!(
                table.steps.get(r.step).map(|s| &s.body),
                Some(Body::Ai { .. })
            )
    }

    /// 響了：這次執行還沒排過這一列才送寫入。第一次碰到這次執行時從資料檔讀回排過哪些。
    fn queue_stall(&mut self, now: Millis, key: Key) -> Result<(), Flow> {
        let run = (key.job, key.run);
        if !self.rung.contains_key(&run) {
            match self.reader.stall_checks(key.job, key.run) {
                Ok(rows) => {
                    let seen = rows.iter().map(|c| (c.key.ring, c.key.mark)).collect();
                    self.rung.insert(run, seen);
                }
                Err(e) => {
                    self.error(format!(
                        "工作 {} 執行 {}：排過哪些看卡住讀不到：{e}",
                        key.job, key.run
                    ));
                    return Ok(());
                }
            }
        }
        if self
            .rung
            .get(&run)
            .is_some_and(|s| s.contains(&(key.ring, key.mark)))
        {
            return Ok(());
        }
        if !self.put_stall(StallWrite::Queue { key, now })? {
            return Ok(());
        }
        self.rung
            .entry(run)
            .or_default()
            .insert((key.ring, key.mark));
        // 寫入那層可能直接記了滿 3 次：讀回來照實寫巡查紀錄。
        let capped = (self.reader.stall_checks(key.job, key.run).ok())
            .and_then(|rows| rows.into_iter().find(|c| c.key == key))
            .is_some_and(|c| c.state == State::Capped);
        if capped {
            self.stall_note(
                now,
                &key,
                State::Capped,
                &format!("這次執行已經看完 {LOOKS_MAX} 次"),
                None,
            );
        }
        Ok(())
    }

    /// 巡查紀錄那行：工作、執行、訊號、結果、判斷或原因、花多久。
    fn stall_note(
        &mut self,
        now: Millis,
        k: &Key,
        state: State,
        said: &str,
        started: Option<Millis>,
    ) {
        let took = started.map_or_else(String::new, |s| {
            format!("，看了 {} 秒", now.saturating_sub(s) / 1_000)
        });
        self.current.checked.push(format!(
            "看有沒有卡住：工作 {} 第 {} 次執行（{}）→ {}：{said}{took}",
            k.job,
            k.run,
            k.ring.words(),
            ended_word(state)
        ));
    }

    /// 寫那一列。寫入那支停了回 `Closed`（這一輪停）；其他錯記一筆、回沒寫到（下一輪照資料檔的再來一次）。
    fn put_stall(&mut self, w: StallWrite) -> Result<bool, Flow> {
        let job = match &w {
            StallWrite::Queue { key, .. } | StallWrite::Set { key, .. } => key.job,
        };
        match self.handle.stall(w) {
            Ok(wrote) => Ok(wrote),
            Err(StoreError::Closed) => Err(Flow::Closed),
            Err(e) => {
                self.error(format!("工作 {job}：看有沒有卡住記不上：{e}"));
                Ok(false)
            }
        }
    }
}

/// 巡查紀錄那行寫的結局。
fn ended_word(state: State) -> &'static str {
    match state {
        State::Done => "看完",
        State::GaveUp => "沒看成",
        State::Skipped => "不用看了",
        State::Capped => "滿 3 次不派",
        State::Todo | State::Running => "還在看",
    }
}
