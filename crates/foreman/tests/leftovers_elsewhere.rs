//! 要改別的專案的檔的小事：能歸過去的進那個專案的清單、照那邊湊批；歸不過去的交給使用者，各寫各的原因。
//!
//! 邊界：資料檔、寫入的執行緒、巡查是真的；沒有工人，AI 交什麼由測試直接送。
//! 保護不到：換句話說帶到原本專案的事、原本專案裡的檔名（程式認不出來，題目叫 AI 不要寫：`prompt_parts.rs`、`claude_real.rs`）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod engine_common;
mod leftovers_common;
mod store_common;

use foreman::store::said::SaidLeftover;
use foreman::store::{By, ChoreDrop, JobId, Project};
use foreman_core::decide::Status;
use leftovers_common::*;

fn to(project: &str, what: &str) -> SaidLeftover {
    SaidLeftover {
        other_project: Some(project.to_string()),
        ..item(what, "ai")
    }
}

impl T {
    fn register(&self, name: &str, path: &str, remote: Option<&str>) {
        let p = Project {
            name: name.to_string(),
            path: path.to_string(),
            remote: remote.map(str::to_string),
            ..project()
        };
        self.h.set_project(p, By::Cli).unwrap();
    }

    /// 清單現在有的：「專案 號 內容」。
    fn lists(&self) -> Vec<String> {
        let all = self.list().into_iter();
        all.map(|c| format!("{} {} {}", c.project, c.id, c.what))
            .collect()
    }

    /// 報一件，不進清單、交給使用者，來源那件印得出這個原因。
    fn kept(&mut self, x: SaidLeftover, why: &str) {
        let before = self.lists();
        let from = self.left(vec![x]);
        self.ticks(2);
        self.shows(from, &[why]);
        assert_eq!(self.lists(), before, "{why}");
        assert!(matches!(self.status(from), Status::WaitingYou { .. }));
    }
}

/// 店面、後台兩個專案都登記好，後台的 repo 名跟專案名不同。
fn two(name: &str) -> T {
    let t = t(name);
    t.register(
        "foreman",
        "/home/me/work/shop/tower",
        Some("git@github.com:me/Control-Tower.git"),
    );
    t.register("shop", "/home/me/work/shop", None);
    t
}

/// 各進各的清單、各自湊批，來源自己結束。開到別的專案的一批，標題與說明找不到來源的編號、標題；清單上找得到。
#[test]
fn it_goes_to_the_list_of_that_project() {
    let mut t = two("else-list");
    let from = t.left(vec![to("shop", "店名錯字"), item("甲", "ai")]);
    t.ticks(2);
    assert_eq!(t.status(from), Status::Done);
    assert_eq!(t.lists(), ["foreman 2 甲", "shop 1 店名錯字"]);
    assert_eq!(t.list()[1].from, "工作 1");
    t.wrapped_in("shop", &[("價錢沒對齊", "ai")]);
    t.left(vec![to("shop", "按鈕太小")]);
    assert_eq!(t.ticks(3), [4], "照那個專案的件數湊批");
    assert_eq!(t.column("SELECT project FROM jobs WHERE id = 4"), ["shop"]);
    let row = t.row(4);
    let said = format!(
        "{} {} {}",
        row.title,
        row.purpose.unwrap(),
        row.about.unwrap()
    );
    assert!(
        said.contains("店名錯字。為什麼要處理：會看錯。建議：照畫面改。碰到的：別的專案的工作\n"),
        "{said}"
    );
    assert!(
        said.contains("價錢沒對齊。為什麼要處理：會看錯。建議：照畫面改。碰到的：工作 2"),
        "{said}"
    );
    for not in ["工作 1", "工作 3", "改存檔失敗的提示", "foreman"] {
        assert!(!said.contains(not), "{not}：{said}");
    }
    assert_eq!(t.states(), "batch open batch batch");
}

/// 網頁的清單：送到別的專案的列在那個專案、來源照樣點得到；換過去的這邊不留，指令拿掉的不再列。
#[test]
fn the_page_lists_it_under_the_project_it_went_to() {
    let mut t = two("else-page");
    t.wrapped(&[("甲", "ai")]);
    t.ticks(1);
    let page = |t: &T| -> Vec<String> {
        let all = foreman::web::data::home(&t.reader(), t.now).unwrap();
        let one = |c: &serde_json::Value| {
            format!("{} {} {}", c["project"], c["what"], c["from"][0]["id"]).replace('"', "")
        };
        all["chores"].as_array().unwrap().iter().map(one).collect()
    };
    assert_eq!(page(&t), ["foreman 甲 1"]);
    let moved = SaidLeftover {
        same_as: Some(1),
        ..to("shop", "甲")
    };
    t.left(vec![moved, to("shop", "店名錯字")]);
    t.ticks(2);
    assert_eq!(page(&t), ["shop 甲 2", "shop 店名錯字 2"]);
    let act = ChoreDrop {
        chore: t.list()[0].id,
        why: words("不用做"),
        editor: false,
    };
    t.h.drop_chore(act).unwrap();
    assert_eq!(page(&t), ["shop 店名錯字 2"]);
}

/// 兩個專案各報同一件、後報的寫了那邊的號：清單只有一筆，列得出兩個來源；內容用原本那筆的，所以不管這次寫了什麼。
#[test]
fn the_same_thing_from_two_projects_is_one() {
    let mut t = two("else-same");
    t.wrapped_in("shop", &[("店名錯字", "ai")]);
    t.ticks(1);
    let again = SaidLeftover {
        same_as: Some(1),
        ..to("shop", "foreman 的工作 2 也看到店名錯字")
    };
    let from = t.left(vec![again]);
    t.ticks(1);
    assert_eq!(t.status(from), Status::Done);
    assert_eq!(t.lists(), ["shop 1 店名錯字"]);
    assert_eq!(t.list()[0].from, "工作 1、工作 2");
    // 號是別的專案清單上的，卻沒寫哪個專案：不猜。
    t.kept(
        same("又是店名", "ai", 1),
        "寫了 shop 清單第 1 件的號，沒寫要改的是哪個專案，交給你看",
    );
}

/// 歸不過去的三種，各寫各的原因；要等時間的也不收。
#[test]
fn what_cannot_go_there_is_left_to_you() {
    let mut t = two("else-no");
    t.kept(
        to("Shop", "店名錯字"),
        "要改的檔在別的專案（Shop），沒有登記叫 Shop 的專案，交給你看",
    );
    let later = SaidLeftover {
        look_on: Some("2027-01-05".to_string()),
        kind: "later".to_string(),
        ..to("shop", "過年後看一次")
    };
    t.kept(
        later,
        "要改的檔在別的專案（shop），要等時間的排不進清單，交給你看",
    );
    let opens =
        "[[step]]\nid = \"open-workspace\"\nkind = \"program\"\naction = \"open-workspace\"\n";
    t.publish(&SMALL.replacen(
        "[[step]]\nid = \"brief\"",
        &format!("{opens}[[step]]\nid = \"brief\""),
        1,
    ));
    t.kept(
        to("shop", "店名錯字"),
        "要改的檔在別的專案（shop），專案 shop 尚未登記檢查腳本，無法建立修改程式的工作（仍可建立討論、量測等工作），交給你看",
    );
}

/// 內容帶到原本專案的事就交給使用者；說的是要去的那個專案自己的檔、或只是別的字裡有同樣幾個字母，照收。
#[test]
fn what_mentions_where_it_came_from_is_left_to_you() {
    let mut t = two("else-leak");
    t.register("foreman-play", "/home/me/work/foreman-play", None);
    let at = |project: &str, text: &str| SaidLeftover {
        advice: text.to_string(),
        ..to(project, "改一句說明")
    };
    for (text, what) in [
        ("照 Foreman 的寫法", "foreman"),
        ("跟control-tower那邊一樣", "control-tower"),
        ("做「改存檔失敗的提示」時看到的", "標題「改存檔失敗的提示」"),
        ("工作 C9001 留下的", "工作 C9001"),
        ("工作「C9001」留下的", "工作 C9001"),
        ("工作１７ 留下的", "工作 17"),
        ("工作＃17 留下的", "工作 17"),
        ("工作（C9001）留下的", "工作 C9001"),
        ("工作 17 小修時看到的", "工作 17"),
        ("工作 17 分支上的寫法", "工作 17"),
        ("工作 17 天數算錯那件", "工作 17"),
        ("工作 17 週報的標題", "工作 17"),
        ("工作【C9001】", "工作 C9001"),
        ("工作編號：C9001", "工作 C9001"),
        ("工作 17 年度報表那段", "工作 17"),
        ("工作１７年度報表", "工作 17"),
        ("工作 17 天氣元件的寫法", "工作 17"),
        ("工作（17）留下的", "工作 17"),
        ("工作：17 留下的", "工作 17"),
        ("工作：17 處理掉的那段", "工作 17"),
        ("工作編號：17 個人資料頁", "工作 17"),
        ("工作 17 個檔案的寫法", "工作 17"),
        ("工作（1）留下的", "工作 1"),
        ("工作：1. 留下的，間距改 12.5", "工作 1"),
        ("工作：1. 留下的，改成 2.0 版", "工作 1"),
        ("改 /home/me/work/shop/.., 看", "/home/me/work/shop/..,"),
        (
            "抄 /home/me/work/shop.bak/a.md",
            "/home/me/work/shop.bak/a.md",
        ),
        (
            "抄 /home/me/work/shop/../x/a.md",
            "/home/me/work/shop/../x/a.md",
        ),
        (
            "抄 /home/me/work/shop/tower/a.md",
            "/home/me/work/shop/tower/a.md",
        ),
        ("見工作12", "工作 12"),
        ("抄 `~/work/shop/tower/b.md`", "~/work/shop/tower/b.md"),
        ("放在 /home/you/x", "/home/you/x"),
        ("看 ~/work/shop-old/a.md", "~/work/shop-old/a.md"),
    ] {
        let why = format!("要改的檔在別的專案（shop），內容寫到了原本專案的事（{what}），交給你看");
        t.kept(at("shop", text), &why);
    }
    // 三段都查。
    let why = SaidLeftover {
        why: "foreman 會壞".to_string(),
        ..to("shop", "改一句說明")
    };
    t.kept(why, "（foreman）");
    t.kept(to("shop", "foreman 的說明"), "（foreman）");
    for text in [
        "改 /home/me/work/shop/README.md",
        "改 ~/work/shop/README.md 那句",
        "改 /home/me/work/shop。",
        "這份工作 3 天就做得完",
        "這份工作 3 個工作天就好",
        "要做的工作（1）改標題（2）改內文",
        "這份工作 3 年了",
        "要做的工作：1. 改標題 2. 改內文",
        "剩下的工作：\n1. 改標題\n2. 改內文",
        "要做的工作 (1) 改標題 (2) 改內文",
        "這份工作：2 個檔各改一句",
        "剩下的工作:3 處改名",
        "剩下的工作（3 個檔）改名",
        "這份工作 3 天完成",
        "這份工作 3 天沒做完",
        "這份工作 30 分鐘改完",
        "改 /home/me/work/shop/...底下那幾個檔",
        "改 src/home/index.vue 與 web/~x",
        "foremanship、my-foreman 都不是",
    ] {
        let from = t.left(vec![at("shop", text)]);
        t.ticks(1);
        assert_eq!(t.status(from), Status::Done, "{text}");
    }
    // 名字前半一樣的兩個專案，位置比到資料夾邊界。
    let play = "改 ~/work/foreman-play/a.md";
    let from = t.left(vec![at("foreman-play", play)]);
    t.ticks(1);
    assert_eq!(t.status(from), Status::Done);
    let new = t.busy_in("foreman-play");
    t.gave(new, 1, vec![at("foreman", play)]);
    t.shows(new, &["原本專案的事（foreman-play）"]);
}

/// 存完、收進來之前，那個專案的名字對不上了：不收，交給使用者。
#[test]
fn it_is_checked_again_when_collected() {
    let mut t = two("else-late");
    let from = t.left(vec![to("shop", "店名錯字")]);
    let conn = rusqlite::Connection::open(&t.db).unwrap();
    conn.execute("DELETE FROM projects WHERE name = 'shop'", [])
        .unwrap();
    t.ticks(2);
    assert!(t.lists().is_empty());
    t.shows(from, &["沒有登記叫 shop 的專案，交給你看"]);
}

/// 要去那個專案、還沒收完的，只讓那個專案先不開；自己的照開。
#[test]
fn only_the_project_it_goes_to_waits() {
    let mut t = two("else-wait");
    t.left(THREE.map(|(what, kind)| item(what, kind)).to_vec());
    t.wrapped_in("shop", &THREE);
    let last = t.left(vec![to("shop", "丁"), to("shop", "戊")]);
    let opened = t.ticks(6);
    let project = |t: &T, job| t.column(&format!("SELECT project FROM jobs WHERE id = {job}"));
    assert_eq!(opened.len(), 1);
    assert_eq!(project(&t, opened[0]), ["foreman"], "自己的照開");
    let status = |t: &T, project: &str| {
        let mut all = t.list().into_iter().filter(|c| c.project == project);
        all.next().unwrap().status
    };
    let waits = format!("等待工作 {last} 的小事收齊");
    assert!(status(&t, "shop") == waits, "{}", status(&t, "shop"));
    let opened = t.ticks(3);
    assert_eq!(opened.len(), 1);
    assert_eq!(project(&t, opened[0]), ["shop"]);
}

/// 一批裡的一件其實要改別的專案的檔：換到那邊的清單，這邊不留第二份；重寫交接、其實沒合併而放棄也只有一份。
#[test]
fn one_in_a_batch_moves_to_the_other_list() {
    let moved = || {
        let x = SaidLeftover {
            same_as: Some(1),
            ..to("shop", "店名錯字")
        };
        vec![x, item("要選", "you")]
    };
    let made = |name: &str| {
        let mut t = bare(name);
        t.publish(&merging());
        t.register("shop", "/home/me/work/shop", None);
        t.wrapped(&THREE);
        assert_eq!(t.ticks(4), [2]);
        t.begin(2);
        t.accounts(2, t.run(2), moved(), &[2, 3], &[]);
        assert_eq!(t.states(), "dropped done done");
        let how = t.column("SELECT how FROM chores WHERE id = 1");
        assert_eq!(how, ["要改的檔在 shop，換到那邊的清單"]);
        t
    };
    let mut t = made("else-batch");
    t.ticks(1);
    assert_eq!(t.lists(), ["shop 4 店名錯字"]);
    t.again(2, 2, moved(), &[2, 3], &[]);
    t.ticks(1);
    assert_eq!(t.lists(), ["shop 4 店名錯字"], "重寫交接不會多一份");

    // 收進那邊之前、之後才發現沒合併：都只有一份。
    for (i, (ticks, want)) in [(0, "foreman 1 甲"), (1, "shop 4 店名錯字")]
        .into_iter()
        .enumerate()
    {
        let mut t = made(&format!("else-unmerged-{i}"));
        t.ticks(ticks);
        t.unmerged(2);
        t.drop_it(2);
        t.ticks(2);
        let one: Vec<_> = (t.lists().into_iter())
            .filter(|l| l.contains("甲") || l.contains("店名"))
            .collect();
        assert_eq!(one, [want]);
    }
}

/// 層數到頂的一批：要去別的專案的新的事交給使用者；那邊清單上本來就有的，掛上去。
#[test]
fn layers_count_across_projects() {
    let mut t = bare("else-layers");
    t.publish(&merging());
    t.register("shop", "/home/me/work/shop", None);
    t.wrapped(&[THREE[0], THREE[1], THREE[2]]);
    assert_eq!(t.ticks(4), [2]);
    t.begin(2);
    let shop = ["一", "二", "三"].map(|w| to("shop", w)).to_vec();
    t.accounts(2, t.run(2), shop, &[1, 2, 3], &[]);
    assert_eq!(t.ticks(4), [3]);
    t.begin(3);
    t.wrapped(&[("早就有", "ai")]);
    t.ticks(1);
    // 店面清單的第 8 件剛被別件換走、成了第 9 件：第 3 件工作還寫舊的號，也不是新的事。
    t.wrapped_in("shop", &[("換走的", "ai")]);
    t.ticks(1);
    let mover = t.busy_in("shop");
    let x = SaidLeftover {
        same_as: Some(8),
        ..to("foreman", "換走的")
    };
    t.gave(mover, 1, vec![x]);
    t.ticks(1);
    let old = SaidLeftover {
        same_as: Some(7),
        ..to("foreman", "也看到")
    };
    t.accounts(
        3,
        t.run(3),
        vec![to("foreman", "新的"), old, same("也是換走的", "ai", 8)],
        &[4, 5, 6],
        &[],
    );
    t.ticks(3);
    assert_eq!(t.lists(), ["foreman 7 早就有", "foreman 9 換走的"]);
    let said = t.shows(3, &["第 2 層，交給你看", "在小事清單第 7 件：也看到"]);
    assert_eq!(said.matches("交給你看").count(), 1, "{said}");
}

/// 給 AI 看的：能歸過去的專案與那邊的清單、不能寫的字；沒有別的專案能收就整段沒有。
#[test]
fn the_ai_is_told_where_it_can_go() {
    let mut t = two("else-told");
    t.wrapped_in("shop", &[("店名錯字", "ai")]);
    t.ticks(1);
    let told = |t: &T, job: JobId, project: &str| {
        t.reader().chores_elsewhere(t.now, job, project).unwrap()
    };
    let job = t.busy_in("foreman");
    let e = told(&t, job, "foreman").unwrap();
    let list = vec![(1, "店名錯字（會看錯）".to_string())];
    assert_eq!(e.projects, [("shop".to_string(), list)]);
    let want = [
        "foreman",
        "control-tower",
        "/home/me/work/shop/tower",
        "改存檔失敗的提示",
    ];
    assert_eq!(e.avoid, want);
    let code = "INSERT INTO job_codes (job_id, letter, num) VALUES (2, 'C', 88)";
    rusqlite::Connection::open(&t.db)
        .unwrap()
        .execute(code, [])
        .unwrap();
    assert!(
        told(&t, job, "foreman")
            .unwrap()
            .avoid
            .contains(&"C88".to_string())
    );
    t.gave(job, 1, vec![to("shop", "跟 c88 一起改")]);
    t.shows(job, &["原本專案的事（c88）"]);
    let alone = self::t("else-told-alone");
    let job = alone.busy_in("foreman");
    assert!(told(&alone, job, "foreman").is_none());
}

/// 兩個專案的 repo 名一樣：那個字說的是要去的那個，照收。
#[test]
fn a_repo_name_they_share_is_fine() {
    let mut t = t("else-shared");
    t.register(
        "foreman",
        "/home/me/a",
        Some("https://git.test/me/mono.git"),
    );
    t.register("shop", "/home/me/b", Some("https://git.test/me/mono"));
    let from = t.left(vec![to("shop", "mono 的說明少一句")]);
    t.ticks(1);
    assert_eq!(t.status(from), Status::Done);
}

/// 一批，第 1 件已經換到店面的清單（第 4 件）。
fn moved_away(name: &str) -> T {
    let mut t = bare(name);
    t.publish(&merging());
    t.register("shop", "/home/me/work/shop", None);
    t.wrapped(&THREE);
    assert_eq!(t.ticks(4), [2]);
    t.begin(2);
    let x = SaidLeftover {
        same_as: Some(1),
        ..to("shop", "店名錯字")
    };
    t.accounts(2, t.run(2), vec![x, item("要選", "you")], &[2, 3], &[]);
    t.ticks(1);
    assert_eq!(t.states(), "dropped done done open");
    t
}

/// 換過去之後，重寫交接改口：那邊還沒動的收回來；已經在一批裡的不收回，這邊維持換過去。都只有一份。
#[test]
fn changing_its_mind_leaves_one_copy() {
    let you = || item("要選", "you");
    let failed = || vec![same("甲", "ai", 1), you()];
    let mut t = moved_away("else-mind-failed");
    t.again(2, 2, failed(), &[2, 3], &[]);
    t.ticks(2);
    assert_eq!(t.states(), "open done done dropped");
    // 又改回來：那邊開新的一筆，不掛在收回來的那筆上。
    let x = SaidLeftover {
        same_as: Some(1),
        ..to("shop", "店名錯字")
    };
    t.again(2, 3, vec![x, you()], &[2, 3], &[]);
    t.ticks(1);
    assert_eq!(t.states(), "dropped done done dropped open");

    let mut t = moved_away("else-mind-done");
    t.again(2, 2, vec![you()], &[1, 2, 3], &[]);
    t.ticks(1);
    assert_eq!(t.states(), "done done done dropped");

    // 改口說在另一個專案：前一個專案的收回來。
    let mut t = moved_away("else-mind-third");
    t.register("blog", "/home/me/work/blog", None);
    let x = SaidLeftover {
        same_as: Some(1),
        ..to("blog", "店名錯字")
    };
    t.again(2, 2, vec![x, you()], &[2, 3], &[]);
    t.ticks(1);
    assert_eq!(t.lists(), ["blog 5 店名錯字"]);

    let mut t = moved_away("else-mind-late");
    t.wrapped_in("shop", &[("一", "ai"), ("二", "ai")]);
    assert_eq!(t.ticks(3).len(), 1);
    t.again(2, 2, failed(), &[2, 3], &[]);
    t.ticks(1);
    assert_eq!(t.states(), "dropped done done batch batch batch");
    t.shows(2, &["小事清單第 1 件已經換到別的專案的清單"]);

    // 別件工作也報過那邊那件的，也不收回。
    let mut t = moved_away("else-mind-shared");
    t.wrapped_in("shop", &[]);
    let x = SaidLeftover {
        same_as: Some(4),
        ..to("shop", "也看到")
    };
    t.left(vec![x]);
    t.ticks(1);
    t.again(2, 2, failed(), &[2, 3], &[]);
    t.ticks(1);
    assert_eq!(t.states(), "dropped done done open");
}

/// 換過去、又重寫一次交接，還沒收進來就發現沒合併而放棄：那邊已經有了，不放回這邊。
#[test]
fn a_move_told_twice_then_not_merged_leaves_one_copy() {
    let mut t = moved_away("else-twice");
    let x = SaidLeftover {
        same_as: Some(1),
        ..to("shop", "店名錯字")
    };
    t.again(2, 2, vec![x, item("要選", "you")], &[2, 3], &[]);
    t.unmerged_at(2, 3);
    t.drop_it(2);
    t.ticks(2);
    assert_eq!(t.states(), "dropped open open open");
    assert_eq!(t.lists().last().unwrap(), "shop 4 店名錯字");
}

/// 一次交兩件不同的事、寫了同一號：那邊兩件都看得到，不疊成一件。
#[test]
fn two_things_with_one_number_are_both_listed() {
    let mut t = bare("else-pair");
    t.publish(&merging());
    t.register("shop", "/home/me/work/shop", None);
    t.wrapped(&THREE);
    t.ticks(4);
    t.begin(2);
    let x = |what| SaidLeftover {
        same_as: Some(1),
        ..to("shop", what)
    };
    t.accounts(
        2,
        t.run(2),
        vec![x("店名錯字"), x("價錢沒對齊")],
        &[2, 3],
        &[],
    );
    t.ticks(2);
    assert_eq!(t.lists(), ["shop 4 店名錯字", "shop 5 價錢沒對齊"]);
}

/// 寫自己專案清單的號、又寫要改別的專案：那件換過去，這邊不留；再報一次也認得。
/// 已經在一批裡的、拿掉過的、歸不過去的，掛回這邊那件。
#[test]
fn one_already_on_its_own_list_moves_over() {
    let x = |n, what: &str| SaidLeftover {
        same_as: Some(n),
        ..to("shop", what)
    };
    let mut t = two("else-own");
    t.wrapped(&[("甲", "ai"), ("乙", "ai")]);
    t.ticks(2);
    for _ in 0..2 {
        let from = t.left(vec![x(1, "店名錯字")]);
        t.ticks(1);
        assert_eq!(t.status(from), Status::Done);
        assert_eq!(t.lists(), ["foreman 2 乙", "shop 3 店名錯字"]);
    }
    t.shows(1, &["第 1 件已經清掉了（要改的檔在 shop，換到那邊的清單）"]);
    // 內容帶到原本專案的事，歸不過去：這邊那件還在，不另外交給使用者。
    let from = t.left(vec![x(2, "foreman 的乙")]);
    t.ticks(1);
    assert_eq!(t.status(from), Status::Done);
    assert_eq!(t.list()[0].from, format!("工作 1、工作 {from}"));
    let act = foreman::store::ChoreDrop {
        chore: 2,
        why: words("不用做"),
        editor: false,
    };
    t.h.drop_chore(act).unwrap();
    t.left(vec![x(2, "又是乙")]);
    t.ticks(1);
    assert_eq!(t.lists(), ["shop 3 店名錯字"], "拿掉的不再做");

    let mut t = batch("else-own-batched");
    t.register("shop", "/home/me/work/shop", None);
    t.left(vec![x(1, "店名錯字")]);
    t.ticks(2);
    assert_eq!(t.states(), "batch batch batch");
}

/// 舊的那批重寫交接說要換過去，那件已經進了更新的一批：由新的那批處理，不另外收一份。
#[test]
fn an_older_batch_cannot_move_what_a_newer_one_holds() {
    let mut t = batch("else-newer");
    t.register("shop", "/home/me/work/shop", None);
    t.begin(2);
    t.accounts(
        2,
        t.run(2),
        vec![same("甲", "ai", 1), item("要選", "you")],
        &[2, 3],
        &[],
    );
    assert_eq!(t.tick_after(3 * 86_400_000).opened, [3]);
    let x = SaidLeftover {
        same_as: Some(1),
        ..to("shop", "店名錯字")
    };
    t.again(2, 2, vec![x, item("要選", "you")], &[2, 3], &[]);
    t.ticks(2);
    assert_eq!(t.states(), "batch done done");
}

/// 標題用全形字寫的、登記在家目錄外面的專案旁邊的資料夾，也認得出來。
#[test]
fn odd_titles_and_places_are_still_recognized() {
    let mut t = t("else-odd");
    let remote = Some("https://git.test/me/ＴＯＷＥＲ.git");
    t.register("foreman", "/srv/tower-src", remote);
    t.register("shop", "/home/me/work/shop", None);
    t.kept(
        to("shop", "抄 /srv/tower-src.bak/a.md"),
        "原本專案的事（/srv/tower-src.bak/a.md）",
    );
    t.kept(to("shop", "照 tower 的寫法"), "原本專案的事（ｔｏｗｅｒ）");
    let conn = rusqlite::Connection::open(&t.db).unwrap();
    let job = t.busy_in("foreman");
    let sql = "UPDATE jobs SET title = '修第１季報表', version = version + 1 WHERE id = ?1";
    conn.execute(sql, [job]).unwrap();
    t.gave(job, 1, vec![to("shop", "做修第１季報表時看到的")]);
    t.shows(job, &["原本專案的事（標題「修第１季報表」）"]);
}

/// 兩件工作幾乎同時報同一件：先的那件把它換到別的專案，後的只寫了原本的號，掛到換過去的那筆。
/// 號是第三個專案的，兩邊對不上，交給使用者。
#[test]
fn a_number_that_just_moved_is_followed() {
    let mut t = two("else-race");
    t.register("blog", "/home/me/work/blog", None);
    t.wrapped(&[("甲", "ai")]);
    t.ticks(1);
    let late = t.busy_in("foreman");
    let x = SaidLeftover {
        same_as: Some(1),
        ..to("shop", "店名錯字")
    };
    t.left(vec![x.clone()]);
    t.ticks(1);
    t.gave(late, 1, vec![same("也是甲", "ai", 1)]);
    t.ticks(1);
    assert_eq!(t.lists(), ["shop 2 店名錯字"]);
    assert_eq!(t.status(late), Status::Done);
    // 別的專案的號、沒寫是哪個專案：不跟過去，內容看得到。
    let typo = t.busy_in("blog");
    t.gave(typo, 1, vec![same("文章的圖太大", "ai", 1)]);
    t.ticks(1);
    assert_eq!(t.lists(), ["blog 3 文章的圖太大", "shop 2 店名錯字"]);
    let third = t.busy_in("blog");
    let x = SaidLeftover {
        same_as: Some(2),
        ..to("foreman", "店名")
    };
    t.gave(third, 1, vec![x]);
    t.ticks(1);
    t.shows(third, &["（foreman），寫的號卻是 shop 清單上的，交給你看"]);
    assert_eq!(t.lists().len(), 2);
}

/// 重寫交接時同一號多說了一件事：那邊兩件都看得到。
#[test]
fn a_second_thing_added_in_a_rewrite_is_listed() {
    let mut t = moved_away("else-pair-late");
    let x = |what| SaidLeftover {
        same_as: Some(1),
        ..to("shop", what)
    };
    let list = vec![x("店名錯字"), x("價錢沒對齊"), item("要選", "you")];
    t.again(2, 2, list, &[2, 3], &[]);
    t.ticks(3);
    assert_eq!(t.lists(), ["shop 4 店名錯字", "shop 5 價錢沒對齊"]);

    // 原本那件換了說法：分不出是哪一件，兩件都另開，不能有一件看不到。
    let mut t = moved_away("else-pair-reworded");
    let list = vec![x("價錢沒對齊"), x("店名有錯字"), item("要選", "you")];
    t.again(2, 2, list, &[2, 3], &[]);
    t.ticks(3);
    let lists = t.lists();
    assert!(lists.iter().any(|l| l.ends_with("價錢沒對齊")), "{lists:?}");
    assert!(lists.iter().any(|l| l.ends_with("店名有錯字")), "{lists:?}");

    // 換了說法、同一號的另一件不是要去那邊的：不會搶，那邊還是一份。
    for (n, kind) in ["drop", "you", "ai"].into_iter().enumerate() {
        let mut t = moved_away(&format!("else-pair-other-{n}"));
        let list = vec![
            x("店名有錯字"),
            same("這邊的那半", kind, 1),
            item("要選", "you"),
        ];
        t.again(2, 2, list, &[2, 3], &[]);
        t.ticks(3);
        let lists = t.lists();
        let there = lists.iter().filter(|l| l.starts_with("shop"));
        assert_eq!(there.collect::<Vec<_>>(), ["shop 4 店名錯字"], "{kind}");
    }

    // 新的那件寫在前面也一樣。
    let mut t = moved_away("else-pair-first");
    let list = vec![x("價錢沒對齊"), x("店名錯字"), item("要選", "you")];
    t.again(2, 2, list, &[2, 3], &[]);
    t.ticks(3);
    assert_eq!(t.lists(), ["shop 4 店名錯字", "shop 5 價錢沒對齊"]);
}

/// 收回來之後，那邊裝過它的一批重寫交接、別件工作晚一步又報它：都不會再冒出第二份。
#[test]
fn what_was_called_back_stays_back() {
    let you = || item("要選", "you");
    let failed = |n| vec![same("沒做成", "ai", n), you()];
    let mut t = moved_away("else-back-batch");
    assert_eq!(t.tick_after(3 * 86_400_000).opened, [3]);
    t.begin(3);
    t.accounts(3, t.run(3), failed(4), &[], &[]);
    t.again(2, 2, failed(1), &[2, 3], &[]);
    assert_eq!(t.states(), "open done done dropped");
    t.again(3, 3, failed(4), &[], &[]);
    t.shows(3, &["小事清單第 4 件已經從這個專案收回了"]);
    t.ticks(1);
    assert_eq!(t.states(), "open done done dropped");

    let mut t = moved_away("else-back-late");
    let x = SaidLeftover {
        same_as: Some(4),
        ..to("shop", "也看到店名")
    };
    t.left(vec![x]);
    t.again(2, 2, vec![you()], &[1, 2, 3], &[]);
    t.ticks(2);
    assert_eq!(t.lists(), ["shop 4 店名錯字"], "別件也報過，不收回");

    // AI 說不用做的理由剛好同樣開頭，不是收回：改口說沒做成，照樣放回清單。
    let mut t = bare("else-back-reason");
    t.publish(&merging());
    t.wrapped(&THREE);
    assert_eq!(t.ticks(4), [2]);
    t.begin(2);
    let x = SaidLeftover {
        kind_why: "收回了：不用改了".to_string(),
        ..same("不用做", "drop", 1)
    };
    t.accounts(2, t.run(2), vec![x, you()], &[2, 3], &[]);
    assert_eq!(t.states(), "dropped done done");
    t.again(2, 2, failed(1), &[2, 3], &[]);
    assert_eq!(t.states(), "open done done");

    // 你拿掉的理由剛好一樣，也還是拿掉的。
    let mut t = moved_away("else-back-words");
    let act = foreman::store::ChoreDrop {
        chore: 4,
        why: words("收回了：後來說不是改這個專案的檔"),
        editor: false,
    };
    t.h.drop_chore(act).unwrap();
    let x = SaidLeftover {
        same_as: Some(1),
        ..to("shop", "店名錯字")
    };
    t.again(2, 2, vec![x, you()], &[2, 3], &[]);
    t.ticks(1);
    assert!(t.lists().is_empty(), "{:?}", t.lists());
}
