//! 造 `web/fixtures/many.json`：件數接近真實（做完、以後各上百件）的假資料，畫面拿來試捲動與分組。
//!
//! 這支同時是產生程式與檢查：`many_json_is_up_to_date` 重產一次跟 repo 裡的檔逐字比，
//! 不同就紅；帶 `FOREMAN_WRITE_FIXTURES=1` 跑時改成把檔蓋掉。亂數用固定的種子、時間從固定的「現在」
//! 往回推，同樣的程式每次造出一模一樣的檔。
//!
//! 每件工作照現有情境假資料裡同一種的那件複製一份，再換掉編號、標題、專案、時間這些：
//! 說明加了欄位時，情境假資料先補上（`web_fixtures_shape.rs` 會紅著提醒），這裡重產就跟上。
//! 形狀由 `web_fixtures_shape.rs` 逐份檢查時查到，這裡不重查。
//!
//! 保護不到：件數只照 `COUNTS`，不保證跟看板真實的比例一樣。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod web_common;

use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use web_common::{doc, fixture, mapping_rows, repo, row_matches};

/// 每個去處造幾件（替使用者定的數字：做完約一個月收的量；以後是現在「還沒開始＋擱置」的三四倍）。
/// 改了這裡就照 `web/format/README.md`「改這份格式時」那條重產。
const COUNTS: [(&str, usize); 6] = [
    ("this_week", 40),
    ("undecided", 40),
    ("later", 150),
    ("paused", 20),
    ("done", 800),
    ("dropped", 80),
];

/// 本週裡的指揮線件數，與每件底下的子工作件數（都算在本週那 40 件裡）。
const UMBRELLAS: usize = 2;
const CHILDREN_EACH: usize = 3;

const DAY: u64 = 86_400_000;

/// 四個專案：（repo、主線名、動作、對象）。標題由「動作＋對象」組。
const PROJECTS: [(&str, &str, &[&str], &[&str]); 4] = [
    (
        "findmybook",
        "找書",
        &["改", "加上", "修好", "整理", "拆開", "重寫"],
        &[
            "書目頁的作者連結",
            "搜尋結果排序",
            "購物車運費",
            "門市庫存查詢",
            "會員登入流程",
            "首頁推薦書單",
            "書評匯入",
            "結帳頁地址欄",
        ],
    ),
    (
        "vfa",
        "商品辨識",
        &["量", "調", "換掉", "加快", "補上", "重訓"],
        &[
            "相似商品比對",
            "貨架照片裁切",
            "條碼辨識門檻",
            "批次推論排程",
            "模型評估報表",
            "標註資料清理",
        ],
    ),
    (
        "foreman",
        "工具與流程",
        &["改", "加上", "拆掉", "補測試給", "簡化", "記錄"],
        &[
            "每週回顧的報表",
            "背景工作的重派",
            "步驟表的版本號",
            "資料檔的備份",
            "按鈕的防連按",
            "新首頁的分組",
        ],
    ),
    (
        "argus",
        "部署",
        &["升級", "搬移", "加監控給", "修好", "設定", "關掉"],
        &[
            "預備環境",
            "日誌收集",
            "憑證自動更新",
            "資料庫備份排程",
            "告警通知",
        ],
    ),
];

const DROPPED_REASONS: [&str; 5] = [
    "不做了：需求取消",
    "跟另一件重複",
    "做法不對，換一件重開",
    "等太久，之後再說",
    "量過沒有差，不值得做",
];

/// 固定種子的線性同餘亂數（不新增套件；只要同樣的種子每次出一樣的數）。
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    /// `lo..hi` 之間（不含 hi）。
    fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.next() % (hi - lo)
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.next() as usize % items.len()]
    }
}

struct Maker {
    rng: Lcg,
    now: u64,
    next_id: u64,
    next_pr: u64,
    /// normal 那份本週目標的編號：每件隨機掛一個或不掛（整包的 `week` 照抄 normal 的）。
    goals: Vec<Value>,
}

impl Maker {
    /// 換掉一件複製來的工作的編號、標題、專案與主線；回傳新編號。
    fn identity(&mut self, job: &mut Value) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let (project, stream, verbs, things) = *self.rng.pick(&PROJECTS);
        let title = format!("{}{}", self.rng.pick(verbs), self.rng.pick(things));
        job["id"] = json!(id);
        job["title"] = json!(title);
        job["project"] = json!(project);
        // 專案換了，範本分到的子專案就不對；這份不演子專案。
        job["sub"] = Value::Null;
        job["stream"] = json!(stream);
        job["seen_at"] = Value::Null;
        job["merged_in"] = json!([]);
        // 範本可能來自別份情境（目標編號不同），一律重掛；選去處（review_pick 與 B44）只在回顧中、規劃中，這份是平常模式。
        let n = self.goals.len() as u64;
        let pick = self.rng.range(0, n + 1) as usize;
        job["goal"] = self.goals.get(pick).cloned().unwrap_or(Value::Null);
        job["review_pick"] = Value::Null;
        if let Some(b) = job["buttons"].as_object_mut() {
            b.remove("B44");
        }
        if job["pr"].is_object() {
            job["pr"]["number"] = json!(self.next_pr);
            job["pr"]["url"] = json!(format!(
                "https://github.com/example/{project}/pull/{}",
                self.next_pr
            ));
            self.next_pr += 1;
        }
        if self.rng.range(0, 10) == 0 {
            job["moved_from"] = json!(format!("old-{:03}", self.rng.range(1, 1000)));
        } else {
            job["moved_from"] = Value::Null;
        }
        id
    }

    /// 不在本週的那幾種：時間往回推，做完的補原本想做與做出了，放棄的補原因。
    fn elsewhere(&mut self, template: &Value, place: &str) -> Value {
        let mut job = template.clone();
        self.identity(&mut job);
        let back = match place {
            "done" => 400,
            _ => 90,
        };
        let since =
            self.now - self.rng.range(1, back) * DAY - self.rng.range(0, DAY / 60_000) * 60_000;
        let created = since - self.rng.range(0, 60) * DAY;
        job["created_at"] = json!(created);
        job["place_since"] = json!(since);
        job["changed_at"] = json!(since);
        job["version"] = json!(self.rng.range(2, 25));
        let title = job["title"].as_str().unwrap().to_string();
        match place {
            "done" => {
                job["intended"] = json!(format!("{title}，照計畫做完並補測試"));
                job["delivered"] = json!(format!("{title}已上線，測試都過"));
            }
            "dropped" => {
                job["dropped_reason"] = json!(*self.rng.pick(&DROPPED_REASONS));
                job["merged_into"] = Value::Null;
            }
            _ => {}
        }
        job
    }
}

/// 某個去處的範本：情境假資料裡第一件那個去處、沒有上下層、沒被併走的一般工作。
fn template_for(place: &str, pool: &[Value]) -> Value {
    pool.iter()
        .find(|j| {
            j["place"] == place
                && j["kind"] == "work"
                && j["parent"].is_null()
                && j["merged_into"].is_null()
        })
        .unwrap_or_else(|| panic!("情境假資料裡沒有去處是 {place} 的一般工作可以當範本"))
        .clone()
}

/// 造出 `many.json` 的全文。
fn generate() -> String {
    let doc = doc();
    let normal = fixture("normal");
    let now = normal["now"].as_u64().unwrap();
    let mut pool: Vec<Value> = Vec::new();
    for name in ["normal", "review", "planning", "trouble"] {
        pool.extend(
            fixture(name)["snapshot"]["jobs"]
                .as_array()
                .unwrap()
                .iter()
                .cloned(),
        );
    }
    let mut m = Maker {
        rng: Lcg(20_261_209),
        now,
        next_id: 1,
        next_pr: 300,
        goals: normal["snapshot"]["week"]["goals"]
            .as_array()
            .expect("normal.json 要有本週目標，many 照它掛")
            .iter()
            .map(|g| g["id"].clone())
            .collect(),
    };
    let counts: BTreeMap<&str, usize> = COUNTS.into_iter().collect();
    let mut jobs: Vec<Value> = Vec::new();

    // 本週：對照表裡去處是本週的每一列，照它寫的情境檔裡對得上的那件複製。
    // 結果五格一樣的兩列（例如本週沒按過開始、核准後等你按開始）先挑前面還沒被挑過的那件，各演各的。
    let mut used: Vec<(String, u64)> = Vec::new();
    let mut row_templates: Vec<Value> = Vec::new();
    for r in mapping_rows(&doc).iter().filter(|r| r[1] == "this_week") {
        let f = fixture(&r[7]);
        let matches: Vec<&Value> = f["snapshot"]["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|j| row_matches(r, j))
            .collect();
        let key = |j: &Value| (r[7].clone(), j["id"].as_u64().unwrap());
        let pick = matches
            .iter()
            .find(|j| !used.contains(&key(j)))
            .or(matches.first())
            .unwrap_or_else(|| panic!("對照表「{}」在 {}.json 找不到對得上的工作", r[0], r[7]));
        used.push(key(pick));
        row_templates.push((*pick).clone());
    }
    let rows_slots = counts["this_week"] - UMBRELLAS * (1 + CHILDREN_EACH);
    assert!(
        row_templates.len() <= rows_slots,
        "本週的對照表列有 {} 種，本週 {} 件扣掉指揮線與子工作只剩 {rows_slots} 件排不下：把 COUNTS 的 this_week 加大",
        row_templates.len(),
        counts["this_week"]
    );
    let umbrella = pool
        .iter()
        .find(|j| j["kind"] == "umbrella" && j["state"] == "working")
        .expect("情境假資料裡沒有在做的指揮線可以當範本")
        .clone();
    let child_templates: Vec<&Value> = row_templates
        .iter()
        .filter(|j| j["kind"] == "work" && j["waits_for"].is_null())
        .collect();
    let mut child_n = 0;
    for _ in 0..UMBRELLAS {
        let mut u = umbrella.clone();
        let uid = m.identity(&mut u);
        let mut kids = Vec::new();
        for _ in 0..CHILDREN_EACH {
            let mut c = child_templates[child_n % child_templates.len()].clone();
            child_n += 1;
            m.identity(&mut c);
            c["parent"] = json!({"id": uid, "code": null, "title": u["title"]});
            kids.push(c);
        }
        let done = kids.iter().filter(|c| c["state"] == "finished").count();
        u["children"] = json!({"done": done, "cancelled": 0, "total": kids.len()});
        jobs.push(u);
        jobs.extend(kids);
    }
    let week_start = jobs.len();
    for i in 0..rows_slots {
        let mut j = row_templates[i % row_templates.len()].clone();
        m.identity(&mut j);
        jobs.push(j);
    }
    // 在等別件的：改成等本週第一件還沒結束的一般工作（範本裡的編號在這份不存在）。
    let target = jobs[week_start..]
        .iter()
        .find(|j| j["state"] == "working" && j["kind"] == "work")
        .map(|j| json!({"id": j["id"], "code": null, "title": j["title"]}))
        .expect("本週沒有在做的一般工作可以讓別件等");
    for j in &mut jobs {
        // 用 get_mut、不用 j["waits_for"]["jobs"]：後者在 null 上會插出一個空物件。
        if let Some(w) = j
            .get_mut("waits_for")
            .and_then(|w| w.get_mut("jobs"))
            .and_then(Value::as_array_mut)
            && !w.is_empty()
        {
            *w = vec![target.clone()];
        }
    }

    for (place, n) in COUNTS {
        if place == "this_week" {
            continue;
        }
        let template = template_for(place, &pool);
        for _ in 0..n {
            jobs.push(m.elsewhere(&template, place));
        }
    }

    let mut snapshot: Map<String, Value> = normal["snapshot"].as_object().unwrap().clone();
    snapshot.remove("jobs");
    snapshot.insert("revisions".to_string(), json!([]));
    // 工作的專案是亂挑的，跟 normal 登記的子專案對不起來：這份不演子專案。
    snapshot.insert("subprojects".to_string(), json!([]));
    // 左欄清單照 normal 抄。工作身上的〔看完了〕（B27）、考題按鈕（B28）指到的那則，所屬工作換成第一件指到它的
    // 複製品（一則只屬於一件）；同一個範本後面幾份拿掉那顆。沒有複製品認領、又有所屬工作的那則拿掉
    // （編號在這份指到別件）；系統通知照抄。每日整理給 null：這份沒有面板假資料，點開也要不到內文。
    let mut claimed: BTreeSet<(&str, String)> = BTreeSet::new();
    for j in &mut jobs {
        for (button, key, list) in [("B27", "report", "reports"), ("B28", "quiz", "quizzes")] {
            let Some(id) = j
                .pointer(&format!("/buttons/{button}/check/{key}"))
                .cloned()
            else {
                continue;
            };
            let item = snapshot
                .get_mut(list)
                .and_then(Value::as_array_mut)
                .and_then(|items| items.iter_mut().find(|x| x["id"] == id));
            match item {
                Some(it) if claimed.insert((list, id.to_string())) => {
                    it["job"] = json!({"id": j["id"], "title": j["title"]});
                }
                _ => {
                    j["buttons"].as_object_mut().unwrap().remove(button);
                }
            }
        }
    }
    for list in ["reports", "quizzes"] {
        if let Some(items) = snapshot.get_mut(list).and_then(Value::as_array_mut) {
            items.retain(|x| x["job"].is_null() || claimed.contains(&(list, x["id"].to_string())));
        }
    }
    snapshot.insert("digest".to_string(), Value::Null);
    let mut outer: Map<String, Value> = normal.as_object().unwrap().clone();
    outer.remove("snapshot");
    outer.insert("scenario".to_string(), json!("many"));
    outer.insert(
        "about".to_string(),
        json!("件數接近真實：做完八百件、以後一百五十件，加上本週每一種情況，試捲動與分組；程式造的，不要手改"),
    );
    outer.insert("replies".to_string(), json!([]));

    // 一件工作一行，讀 diff 時看得出是哪一件變了。
    let head = serde_json::to_string(&outer).unwrap();
    let snap = serde_json::to_string(&snapshot).unwrap();
    let lines: Vec<String> = jobs
        .iter()
        .map(|j| serde_json::to_string(j).unwrap())
        .collect();
    format!(
        "{},\"snapshot\":{},\"jobs\":[\n{}\n]}}}}\n",
        head.strip_suffix('}').unwrap(),
        snap.strip_suffix('}').unwrap(),
        lines.join(",\n")
    )
}

const REWRITE: &str =
    "FOREMAN_WRITE_FIXTURES=1 cargo test --locked -p foreman --test all web_fixtures_many::";

#[test]
fn many_json_is_up_to_date() {
    let path = repo().join("web/fixtures/many.json");
    let fresh = generate();
    // 只認 1：設成 0 或空字串不該默默把檔蓋掉。
    if std::env::var("FOREMAN_WRITE_FIXTURES").as_deref() == Ok("1") {
        std::fs::write(&path, &fresh).unwrap();
        println!("已重寫 {}", path.display());
        return;
    }
    let on_disk = std::fs::read_to_string(&path).unwrap_or_default();
    if on_disk != fresh {
        let line = on_disk
            .lines()
            .zip(fresh.lines())
            .position(|(a, b)| a != b)
            .map_or_else(
                || on_disk.lines().count().min(fresh.lines().count()) + 1,
                |i| i + 1,
            );
        panic!("many.json 跟產生程式造出來的不一樣，第一處不同在第 {line} 行。重產：{REWRITE}");
    }
}

#[test]
fn many_counts() {
    // 數產生程式的輸出、不讀檔：帶 FOREMAN_WRITE_FIXTURES 重寫時兩支測試同時跑，讀檔可能讀到寫一半的。
    // 檔跟輸出一字不差由 many_json_is_up_to_date 查。
    let f: Value = serde_json::from_str(&generate()).unwrap();
    let mut got: BTreeMap<String, usize> = BTreeMap::new();
    for j in f["snapshot"]["jobs"].as_array().unwrap() {
        *got.entry(j["place"].as_str().unwrap().to_string())
            .or_default() += 1;
    }
    let want: BTreeMap<String, usize> =
        COUNTS.iter().map(|(p, n)| ((*p).to_string(), *n)).collect();
    assert_eq!(got, want, "many.json 各去處的件數跟 COUNTS 不一樣");
}
