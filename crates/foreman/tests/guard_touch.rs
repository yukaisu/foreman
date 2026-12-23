//! 指令裡的一個路徑碰不碰得到受保護的位置（`guard/touch.rs` 的 `hit`）：帶萬用字元與看不出來的段怎麼切、怎麼比。
//! 保護不到：`..`、捷徑、AI 自己的資料夾怎麼算（tests/guard_files.rs 守），一行裡哪些字是路徑（用它的規則自己守）。
#![allow(clippy::unwrap_used)]

use foreman::guard::files::Act;
use foreman::guard::shell::{Part, Word};
use foreman::guard::{Context, Place, PlaceKind, touch};
use std::path::PathBuf;

/// `$` 是看不出來的一段，`*`、`?` 是萬用字元，其他照字面。
fn word(text: &str) -> Word {
    Word::from_parts(text.chars().map(|c| match c {
        '$' => Part::Unknown,
        '*' | '?' => Part::Glob(c.to_string()),
        c => Part::Text(c.to_string()),
    }))
}

/// 碰到哪一處；沒有是空字串。
fn hit(act: Act, path: &str) -> Result<String, String> {
    let db = Place::write_only("/nowhere/d/foreman.db", "資料檔", PlaceKind::Control, false);
    let ctx = Context {
        home: PathBuf::from("/nowhere/u"),
        places: vec![
            Place::secret(".ssh", "金鑰"),
            Place::write_only("/nowhere/a/bc/deep", "深的", PlaceKind::Tool, true),
            Place { prefix: true, ..db },
            Place {
                prefix: true,
                ..Place::secret(".claude.json", "登入檔")
            },
        ],
    };
    let place = touch::hit(&ctx, act, &word(path))?;
    Ok(place.map(|p| p.why.clone()).unwrap_or_default())
}

#[test]
fn unclear_paths() {
    let many = |piece: &str, n: usize| format!("/nowhere/d/{}/x", piece.repeat(n));
    let table = [
        ("金鑰", "/nowhere/u/.ssh/id".to_string()),
        ("金鑰", "$/.ssh/id".to_string()),
        ("金鑰", "/nowhere/u/.s*/id".to_string()),
        // 樣式開頭不是 `.`，對不到 `.` 開頭的名字；變數可以。
        ("", "/nowhere/u/*".to_string()),
        ("", "/nowhere/u/?ssh".to_string()),
        ("金鑰", "/nowhere/u/$ssh".to_string()),
        ("登入檔", "/nowhere/u/.cl*".to_string()),
        // 自己的輸入輸出不是檔。
        ("", "/dev/stdin".to_string()),
        ("", "/dev/stdout".to_string()),
        ("", "/dev/stderr".to_string()),
        ("", "/dev/fd/2".to_string()),
        // `..` 退掉看不出來的一段，還是看不出來。
        ("深的", "$/../../a/bc/deep/x/../y".to_string()),
        // 整段看不出來的不算對上位置的名字。
        ("", "$".to_string()),
        ("", "/nowhere/u/$".to_string()),
        ("", "$/src".to_string()),
        // 變數的值裡可以有 `/`，前面後面都是。
        ("深的", "/nowhere/$c/deep".to_string()),
        ("深的", "$bc/deep".to_string()),
        ("深的", "/nowhere/a$/deep".to_string()),
        // 名字以它開頭的那一組。
        ("資料檔", "/nowhere/d/foreman.db-wal".to_string()),
        ("資料檔", "/nowhere/d/*-repos/j1".to_string()),
        ("資料檔", "/nowhere/d/$.db-repos/j1".to_string()),
        ("資料檔", "/nowhere/d/fore$".to_string()),
        ("", "/nowhere/d/$.tmp".to_string()),
        ("", "/nowhere/d/other*".to_string()),
        // 一段裡的萬用字元多到不像名字：不細比，當成對得上。
        ("", many("z*", 5)),
        ("資料檔", many("z*", 40)),
        // 一段超過 255 個位元組的不是路徑。
        ("", format!("/nowhere/u/.ssh/{}", "a".repeat(256))),
    ];
    for (want, path) in table {
        assert_eq!(hit(Act::Write, &path).unwrap(), want, "{path}");
    }
}

#[test]
fn reading_only_checks_places_closed_to_reading() {
    assert_eq!(hit(Act::Read, "/nowhere/u/.s*/id").unwrap(), "金鑰");
    assert_eq!(hit(Act::Read, "/nowhere/d/*-repos/j1").unwrap(), "");
}

/// 算不出真的在哪回錯，由 `answer` 轉成不准。
#[test]
fn unresolvable_is_an_error() {
    assert!(hit(Act::Write, "/proc/self/cwd/x").is_err());
}

/// 資料夾裡面有沒有保護位置；AI 自己資料夾裡那幾樣不算。
#[test]
fn folders_that_hold_a_place() {
    let own = Place::write_only(
        "/nowhere/w/.git/config",
        "自己的",
        PlaceKind::AiSettings,
        false,
    );
    let ctx = Context {
        home: PathBuf::from("/nowhere/u"),
        places: vec![own, Place::secret(".ssh", "金鑰")],
    };
    let table = [
        ("/nowhere/u", true),
        ("/nowhere/w/../u", true),
        ("/", true),
        ("/nowhere/u/.ssh/x", false),
        ("/nowhere/w", false),
        ("/nowher?/?", true),
        ("/nowhere/*", true),
        ("/nowhere/x*", false),
        ("$", false),
        ("/nowhere/$", false),
    ];
    for (path, want) in table {
        let got = touch::holds(&ctx, Act::Write, &word(path)).unwrap();
        assert_eq!(got.is_some(), want, "{path}");
    }
}
