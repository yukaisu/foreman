//! 一件工作放在哪：還沒決定、以後、本週、暫停、做完、放棄。
//!
//! 去處跟步驟表無關（照表算下一步的 `decide` 不看它），存在資料檔 `jobs` 表自己的欄位上，
//! 讀不出狀態的工作也給得出去處。代號就是資料檔與畫面格式（`web/format/README.md`「`place` 去處」）
//! 的寫法；資料檔的 CHECK、格式 README 各有一份，`crates/foreman/tests/store_place.rs` 與
//! `crates/foreman/tests/web_format.rs` 各比一次，少一個多一個都紅。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Undecided,
    Later,
    ThisWeek,
    Paused,
    Done,
    Dropped,
}

impl Place {
    /// 全部六個，順序跟畫面格式列的一樣。
    pub const ALL: [Place; 6] = [
        Place::Undecided,
        Place::Later,
        Place::ThisWeek,
        Place::Paused,
        Place::Done,
        Place::Dropped,
    ];

    /// 資料檔與畫面格式裡的代號。
    pub fn as_str(self) -> &'static str {
        match self {
            Place::Undecided => "undecided",
            Place::Later => "later",
            Place::ThisWeek => "this_week",
            Place::Paused => "paused",
            Place::Done => "done",
            Place::Dropped => "dropped",
        }
    }

    /// 代號讀回去處；不認得的回 `None`。
    pub fn parse(s: &str) -> Option<Place> {
        Place::ALL.into_iter().find(|p| p.as_str() == s)
    }
}

/// 這件工作現在能不能往下走：放在本週、而且這次進本週後按過〔開始〕。
/// 只看工作自己的兩個欄位、不讀資料檔，資料檔那層、派工人、巡查都問這一個，不各寫一套。
pub fn may_go(place: Place, started: bool) -> bool {
    place == Place::ThisWeek && started
}
