//! 給人看的時刻（「13:00」「12/18 13:00」「12/12（六）」，與備份資料夾的名字）一律照台北時間寫：使用者在台北，控制程式也在同一台機器上。
//! 不讀本機時區設定（跟 `engine/program/workspace/branch.rs` 的分支名同一個做法）；搬到別的時區時改 `OFFSET`。

use crate::cmd_job::args::days_from_civil;
use crate::store::Millis;

/// 台北比世界標準時間快 8 小時（沒有日光節約）。
const OFFSET: Millis = 8 * 3_600_000;
const DAY: Millis = 86_400_000;

/// 台北時間的（年, 月, 日, 星期幾 0＝日, 時, 分）。
fn parts(at: Millis) -> (i64, i64, i64, i64, i64, i64) {
    let local = at + OFFSET;
    let days = local.div_euclid(DAY);
    let in_day = local.rem_euclid(DAY) / 60_000;
    // 從 1970-01-01 起的天數換成月日（Howard Hinnant 的 civil_from_days）；1970-01-01 是星期四。
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    let weekday = (days + 4).rem_euclid(7);
    (y, m, d, weekday, in_day / 60, in_day % 60)
}

/// `at` 是幾點：跟 `now` 同一天（台北時間）寫「13:00」，不同天寫「12/18 13:00」。
pub fn clock(now: Millis, at: Millis) -> String {
    let (_, _, _, _, h, min) = parts(at);
    if (now + OFFSET).div_euclid(DAY) == (at + OFFSET).div_euclid(DAY) {
        format!("{h:02}:{min:02}")
    } else {
        day_clock(at)
    }
}

/// `at` 是哪天幾點，今天的也寫日期：「12/18 13:00」。給會留在畫面上好幾天的句子用：過了半夜字不會變。
pub fn day_clock(at: Millis) -> String {
    let (_, m, d, _, h, min) = parts(at);
    format!("{m}/{d} {h:02}:{min:02}")
}

/// `at` 那天：「12/12（六）」。
pub fn day(at: Millis) -> String {
    let (_, m, d, w, _, _) = parts(at);
    let name = ["日", "一", "二", "三", "四", "五", "六"]
        .get(usize::try_from(w).unwrap_or(0))
        .copied()
        .unwrap_or("日");
    format!("{m}/{d}（{name}）")
}

/// `at` 那天（台北時間）零點。
pub fn day_start(at: Millis) -> Millis {
    (at + OFFSET).div_euclid(DAY) * DAY - OFFSET
}

/// `at` 那一週（台北時間，週一到週日）的週一零點。
pub fn week_start(at: Millis) -> Millis {
    let (_, _, _, weekday, _, _) = parts(at);
    day_start(at) - (weekday + 6).rem_euclid(7) * DAY
}

/// `at` 那天，不寫星期：「12/21」。
pub fn month_day(at: Millis) -> String {
    let (_, m, d, _, _, _) = parts(at);
    format!("{m}/{d}")
}

/// `at` 那天的日期，給存檔、比先後用：「2026-12-17」（字串照字典序比就是照日期比）。
pub fn date(at: Millis) -> String {
    let (y, m, d, _, _, _) = parts(at);
    format!("{y:04}-{m:02}-{d:02}")
}

/// 「2026-12-17」那天早上九點；寫法不對、沒有那一天回 `None`。算完再寫回字串比一次，二月三十日這種就對不上。
pub fn morning(text: &str) -> Option<Millis> {
    Some(midnight(text)? + 9 * 3_600_000)
}

/// 「2027-01-31」那天 00:00；讀不懂、沒有那一天是 `None`。
pub fn midnight(text: &str) -> Option<Millis> {
    let mut nums = text.splitn(3, '-').map(|p| p.parse::<i64>().ok());
    let (y, m, d) = (nums.next()??, nums.next()??, nums.next()??);
    if !(1970..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let at = days_from_civil(y, m, d) * DAY - OFFSET;
    (date(at) == text).then_some(at)
}

/// `at` 是哪年哪天幾點，給要照抄、要讀回來的地方用：「2026-12-28 09:00」。
pub fn date_clock(at: Millis) -> String {
    let (_, _, _, _, h, min) = parts(at);
    format!("{} {h:02}:{min:02}", date(at))
}

/// 讀 `date_clock` 那種寫法；寫法不對、沒有那個時刻回 `None`（跟 `morning` 一樣寫回字串比一次）。
pub fn minute(text: &str) -> Option<Millis> {
    let (day, clock) = text.split_once(' ')?;
    let (h, min) = clock.split_once(':')?;
    let (h, min): (u8, u8) = (h.parse().ok()?, min.parse().ok()?);
    let at = day_start(morning(day)?) + (i64::from(h) * 60 + i64::from(min)) * 60_000;
    (date_clock(at) == text).then_some(at)
}

/// 「2026-12-28T04:55:02Z」「2026-12-28T06:50:00.917725+00:00」這種寫法的時刻，記到毫秒；別的寫法回 `None`。
pub fn instant(text: &str) -> Option<Millis> {
    let (date, rest) = text.split_once('T')?;
    let num = |s: &str| -> Option<i64> {
        let digits = !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| s.parse().ok()).flatten()
    };
    let three = |s: &str, by: char| -> Option<(i64, i64, i64)> {
        let mut it = s.split(by).map(num);
        let all = (it.next()??, it.next()??, it.next()??);
        it.next().is_none().then_some(all)
    };
    let (time, offset) = match rest.strip_suffix('Z') {
        Some(time) => (time, 0),
        None => {
            let at = rest.rfind(['+', '-'])?;
            let (time, zone) = rest.split_at(at);
            let (h, m) = zone.get(1..)?.split_once(':')?;
            let minutes = num(h)? * 60 + num(m)?;
            let sign = if zone.starts_with('-') { -1 } else { 1 };
            (time, sign * minutes)
        }
    };
    let (time, part) = time.split_once('.').unwrap_or((time, "0"));
    num(part)?;
    let ms = num(&format!("{part:0<3}")[..3])?;
    let (y, mo, d) = three(date, '-')?;
    let (h, mi, s) = three(time, ':')?;
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 60 {
        return None;
    }
    let seconds = days_from_civil(y, mo, d) * 86_400 + h * 3_600 + (mi - offset) * 60 + s;
    Some(seconds * 1_000 + ms)
}

/// 給資料夾名字用：「20261224-153012」（字串照字典序比就是照時間比）。
pub fn stamp(at: Millis) -> String {
    let (y, m, d, _, h, min) = parts(at);
    let sec = at.div_euclid(1_000).rem_euclid(60);
    format!("{y:04}{m:02}{d:02}-{h:02}{min:02}{sec:02}")
}
