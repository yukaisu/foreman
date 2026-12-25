//! `foreman job list`：全部工作一件一行。只讀，不搶鎖。
//!
//! 列全部，含做完、放棄的；要篩選等工作真的多了再加。一件讀不出來的照樣一行、寫原因，其他件照常，
//! 結束碼還是 0（列表本身讀到了）；整個資料檔讀不了才照 `report` 回。

use super::text::{self, Steps};
use super::{Ctx, open_reader, report};
use crate::cmd_table::say;
use crate::store::Read;

pub fn run(ctx: &Ctx) -> u8 {
    let reader = match open_reader(&ctx.db) {
        Ok(Some(r)) => r,
        Ok(None) => {
            say("還沒有工作");
            return 0;
        }
        Err(e) => return report(ctx, &e),
    };
    let jobs = match reader.jobs() {
        Ok(jobs) => jobs,
        Err(e) => return report(ctx, &e),
    };
    if jobs.is_empty() {
        say("還沒有工作");
        return 0;
    }
    let now = super::now();
    let readable: Vec<_> = (jobs.iter())
        .filter_map(|r| match r {
            Read::Ok(r) => Some(&**r),
            Read::Unreadable(_) => None,
        })
        .collect();
    let waiting = super::waiting(&ctx.db, &reader, &readable);
    for read in &jobs {
        let cols = match read {
            // 做完、取消的工作沒帶回步驟表：狀態句是「走完了／取消了」，用不到格子名，不補讀。
            Read::Ok(r) => {
                let row = &r.row;
                let steps = Steps::new(r.table.as_ref());
                let status = (waiting.get(&row.id))
                    .and_then(|w| text::waiting_status(&row.job.status, w, &steps))
                    .unwrap_or_else(|| {
                        let (status, place) = (&row.job.status, row.place);
                        text::row_status(status, r.wrap_up, place, row.started, &steps)
                    });
                line(
                    row.id,
                    text::place(row.place).to_string(),
                    status,
                    &row.project,
                    &row.title,
                    row.version,
                    text::ago(now, row.updated_at),
                )
            }
            Read::Unreadable(u) => line(
                u.id,
                text::stored_place(&u.place, None),
                format!("讀不出來：{}", u.error),
                &u.project,
                &u.title,
                u.version,
                text::ago(now, u.updated_at),
            ),
        };
        say(&cols);
    }
    0
}

/// 一件一行：編號（右對齊 4 格）· 去處 · 狀態 · 專案 · 標題 · 第幾版 · 多久前改過。
fn line(
    id: i64,
    place: String,
    status: String,
    project: &str,
    title: &str,
    version: i64,
    ago: String,
) -> String {
    // 整行的換行換成空格（標題、專案、讀不出來的原因都可能有）：一件工作只佔一行。
    format!("{id:>4}  {place} · {status} · {project} · {title} · 第 {version} 版 · {ago}")
        .replace(['\r', '\n'], " ")
}
