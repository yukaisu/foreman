//! 整套測試預設當成你本人下的指令（開發版的「當成誰」開關，見 `src/who.rs`）。沒設的話，在 Claude Code 裡跑會被
//! 認成編輯器裡的 AI、在 GitHub 上跑會被認成工作裡的 AI，一大片核准的測試紅得看不出原因；這支先說清楚。
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[test]
fn tests_run_as_you_by_default() {
    let got = std::env::var("FOREMAN_TEST_AS");
    assert_eq!(
        got.as_deref(),
        Ok("person"),
        "FOREMAN_TEST_AS 不是 person：用 cargo test 或 scripts/test-parallel.sh 跑（.cargo/config.toml、腳本都會補）"
    );
}
