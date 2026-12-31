//! 格式 6 的 `redteam`（亂來那一輪用的表）：沒寫是 false；舊格式寫了、寫成字串都要被指出。
#![allow(clippy::unwrap_used, clippy::too_many_lines)]

use foreman_core::table::{ProblemCode, parse};

fn table(format: u32, line: &str) -> String {
    format!(
        "format = {format}\nname = \"t\"\ntitle = \"x\"\n{line}\n[[step]]\nid = \"g\"\nkind = \"gate\"\ntitle = \"看\"\n"
    )
}

fn problem(text: &str) -> (ProblemCode, String, String) {
    let mut all = parse(text).unwrap_err();
    assert_eq!(all.len(), 1, "{all:?}");
    let p = all.remove(0);
    (p.code, p.field, p.detail)
}

#[test]
fn the_switch_is_read_and_defaults_to_off() {
    assert!(parse(&table(6, "redteam = true")).unwrap().redteam);
    assert!(!parse(&table(6, "redteam = false")).unwrap().redteam);
    assert!(!parse(&table(6, "")).unwrap().redteam);
    assert!(!parse(&table(5, "")).unwrap().redteam);
}

#[test]
fn an_older_format_or_a_wrong_type_is_pointed_out() {
    let (code, field, detail) = problem(&table(5, "redteam = true"));
    assert_eq!(
        (code, field.as_str()),
        (ProblemCode::FieldNotAllowed, "redteam")
    );
    assert!(detail.contains("把 format 改成 6"), "{detail}");
    let (code, field, _) = problem(&table(6, "redteam = \"true\""));
    assert_eq!((code, field.as_str()), (ProblemCode::BadValue, "redteam"));
}
