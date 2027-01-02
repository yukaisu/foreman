//! 改版：改版檔的編號與清單一致、合併後不改、空檔升得到最新、每一版的樣本資料升到最新讀得回來、
//! 多一號（把「工作」整張表重建）再升時舊資料還在、結構比程式新的檔不開也不動。
//!
//! 邊界：真的在暫存資料夾開資料檔。樣本資料在 `tests/fixtures/db/vNNN.sql`，只有 INSERT。
//! 最新那一版的樣本由 `write_sample_for_latest`（手動跑）產生，`latest_sample_is_not_stale` 比它沒過期；
//! 更舊的版本現在的程式寫不出來，靠它在 git 裡不動。
//! 第 2 版起的樣本是用 `Handle::apply` 真的把工作走出來的（連同歷史與要做的事）；第 1 版的樣本是手造的。
//! 去處與按過開始（第 3、4 版）：每份樣本升上來後逐件比對寫死的答案，補錯值會紅。
//! 第 3 版的樣本跟第 4 版同一支程式造的（兩號同一張 PR 加進來，沒有只升到第 3 版的程式），
//! 用來驗 004 不動已經有去處的列。第 5、6 版同理（006 不重補已經有每次執行那一列的工作）。
//! 每次執行（第 5、6 版）：升級前在跑、在等子工作的工作各補一列，逐件比對寫死的答案；補上的列之後照常收尾。
//! 放棄原因、被併進哪件、主線（第 7 版）：第 1～6 版的樣本升上來三欄全是空的；第 7 版起的樣本逐件比。
//! 子工作哪一次執行開的、清單第幾件（第 8 版）：第 1～7 版的樣本升上來兩欄全是空的；第 8 版的樣本有一件
//! 真的開過子工作的大工作，逐件比；整張重建 jobs 後兩欄的值與「同一批同一件只能一件」都還在。
//! 借給的工人的主程序（第 9 版）：第 1～8 版的樣本升上來兩欄全是空的；第 9 版的樣本裡借出那一列有值，逐列比。
//! 步驟表的登記（第 10 版，三張新表）：第 1～9 版的樣本升上來三張表都是空的（不補舊資料）；第 10 版的樣本
//! 發布過一份現行版、一份試用版再取消試用，逐列比。
//! 第 4 關要存的東西（第 15 版，一次加好、還沒有程式寫）：第 15 版的樣本最後用一條直接的 SQL 連線把每張新表、
//! 每個新欄位各塞一列（`FILL_UNWRITTEN`；之後哪一張有程式寫了，就把那一句換成走程式）。第 15 版整張重建 `runs`：
//! 第 1～14 版的樣本升上來，每一列每一欄都跟升之前一樣。AI 交的文字、短句、示意圖從第 16 版的樣本起是走程式寫的。
//! 保護不到：改版檔語意對不對（除了去處那兩欄，只驗升得上去、讀得回來）；第 1 版升上來的工作沒有歷史（第 2 版只加結構）。
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod store_common;

use foreman::store::chat::{AiSaid, Heard, RunChat};
use foreman::store::denials::Denied;
use foreman::store::helpers::{HelperEnd, HelperNote};
use foreman::store::notes::{NoteDone, NoteWrite};
use foreman::store::read::Reader;
use foreman::store::said::{CheckSaid, Gave, Image, Said, SaidOption, SaidQuestion};
use foreman::store::schema::{MIGRATIONS, latest, migrate, version};
use foreman::store::writer::Writer;
use foreman::store::{
    Act, Actor, Answer, AnswerHow, By, DropTrial, DueAct, Ledger, LedgerAct, MarkAct, Move,
    NewChild, NewJob, OpenChildren, Opened, Opening, OutputsMove, OutputsMoved, PaceWrite,
    PlacedFile, ProcId, Publish, QuestionWrite, Shelf, StoreError, WaitOn, WaitWrite, Words,
};
use foreman_core::decide::{Effect, Event, Status};
use foreman_core::snapshot::fingerprint;
use rusqlite::Connection;
use std::path::{Path, PathBuf};
use store_common::{
    NOW, WALK, child, clock, drop_job, move_to, passed, readable, send, snapshot_of,
    started_walk_job, temp_dir, walk_job,
};

/// 已經合併的改版檔內容的指紋。要改舊檔就得同一張 PR 改這裡，diff 裡躲不掉。
const PINNED: &[(&str, &str)] = &[
    (
        "001_init",
        "486156b394556dffc8766c96d648ab35165ea0b360511d6ea213feb0758e7c3d",
    ),
    (
        "002_history_effects",
        "830b268c7e1d83fd4b64838ec4cff64f867fed0db1b2746bfa3a2314d934b217",
    ),
    (
        "003_place",
        "313dfd2c6e07b22f6ecd3cbc2c82d7daf5e37f2683851b5c0c245612cba834c4",
    ),
    (
        "004_place_fill",
        "876940a39109944e6671dc9726f7885997c8099e8345dfdb02d4325aaf610585",
    ),
    (
        "005_runs",
        "1e2c9d1a9752231731aec01fd8add0353c0c98f8209a063a04656bb79a154aa4",
    ),
    (
        "006_runs_fill",
        "971168d1b74ebc5c4b8e9126434014df1f953c9c07f599750b3136d3b81be061",
    ),
    (
        "007_drop_merge_stream",
        "841eab6c1109b560fa95daaac08720e345c414ab4247f6e59e43c067825149d2",
    ),
    (
        "008_children",
        "7cf639019d8ad9e27344d030a8894619466d19fa15e2ddad03b41d8e5018b9b7",
    ),
    (
        "009_worker_proc",
        "ad3ea4895fa6afb7ffc0bdef6c9afbe185a25987498fb1272d5eb34d9e9e9692",
    ),
    (
        "010_tables",
        "e14d431586710d8a7c9406affa22ff9f8098a153a03df8bc489e5302c096c666",
    ),
    (
        "011_switches",
        "858f7a91df34f9ce23e9922e360a126b1b3c1e78734a21b9511f3b46ec1c0178",
    ),
    (
        "012_upgrades",
        "211a44ebfda82314cba78b3168382787623c0b41e63ad372c890b6f8478b346e",
    ),
    (
        "013_upgrade_pick",
        "2846d4cfa901849e3c844478c81f38e43efc3ebe5aa1ab5a37c855f991268fcd",
    ),
    (
        "014_upgrade_again",
        "f08f53bfb764597cce561d615f0903647a90ac8df741714d5ed97f983fdd38b1",
    ),
    (
        "015_stage_four",
        "afc5e49225fea72408eef4f69778796be69aba50bb2b58fd47474020e789b432",
    ),
    (
        "016_words",
        "75f4eeddca915c3b0ab526d453add4321458cf70d1967c86f3a6de7a546bfe0d",
    ),
    (
        "017_check_head",
        "142755eeffd7cb3fe144c6b4ada4c6b11a535779820917ac25cda61ad41e6183",
    ),
    (
        "018_tidies",
        "ee1396a29c68716677637ca6f2b254f821f1ef04cae544359e5916e6a4dced24",
    ),
    (
        "019_retry_notes",
        "69039a036c35ea150e6bd8b8d001e24e1c6d31021fbe616163f00c3b054a7d57",
    ),
    (
        "020_chat_seq",
        "0ad1592413065816380aa032c7b10f0350d54741c69f0039b536f915d0f6bad0",
    ),
    (
        "021_denials",
        "197dd829c3b44e508ed4c45cc93e17c5b303e2f749d5fe74b9e233f2882375db",
    ),
    (
        "022_run_model",
        "913b9e58aa5246c5d344339f9e704a70b9ab647987c7c6ea38894632283ce526",
    ),
    (
        "023_pr_others",
        "f5e0119ce1d1d074c04a0a776f1dfdbb466898946c1846d93ca91742847df0b0",
    ),
    (
        "024_leftovers",
        "14330da1d61cbf1d371f49102ef1161af29b77b37f69d9ab9baa86526cc712e5",
    ),
    (
        "025_project_check",
        "45f5fd73f984a60c2d2ee039e6c18990e6080fb9db92758b783d5336fc4a6413",
    ),
    (
        "026_project_ui",
        "eefd8e5a6dd765b09d96ece7df1fbfda996a033861d1b3d7fc9dfd7e2cde2367",
    ),
    (
        "027_leftovers_open",
        "0cfb9cdf045d3ab68d416531e3f1f4bae7b7031145a8ac8d5f2412489e831eb1",
    ),
    (
        "028_leftovers_later",
        "7d25326a1782d9cf64d5b458e9916bf9e5c571f336d79e6c603953c8ec80399d",
    ),
    (
        "029_leftovers_blocks",
        "07f2b97fa9664d2b930d52152d95652eb1538ca68c22eb99c13e062066680df3",
    ),
    (
        "030_through",
        "f27aa5b4f580b0c1d65758ff156907b2e61589c2bc4d8f302857ae9fe33f9670",
    ),
    (
        "031_pr_latest",
        "44c72f40b72d794d25061632eda46e4ec05d3cdc65cd062afa49b3ba7db4dc81",
    ),
    (
        "032_pr_local_only",
        "fece306d1c135a6b2d6e5c54bfc805880286a2a00992bda241b4f2df3538768b",
    ),
    (
        "033_chat_settled",
        "c614605f487517310f2400e6022de2bc563406f5442a170812ff3d96641174a2",
    ),
    (
        "034_shots",
        "9954928093b507e696289ad59528dd20d8cad2877b3f36e5ad43432c7467566a",
    ),
    (
        "035_project_lessons",
        "d4ddaf95982cd5442b44196dd86673b55757761329f483bc03e954b0d5052254",
    ),
    (
        "036_pr_title_and_issue",
        "402583d64e10e88e55aab2396c0655eb634cdb30cbc5207b79d5cce0c54a6d68",
    ),
    (
        "037_agreed",
        "77abdc5239189577bf679bec2fb43d6cf18a00178d2dbde6cb37093aace37d17",
    ),
    (
        "038_digest",
        "f85b13b47e4662b465089ef4db95a818aaf4dc22417bc9ec110839ba86097a77",
    ),
    (
        "039_upgrade_picked_by",
        "b7873ba49b3299a38b522ca1b604558d93d2ebbead93213520eb9f7445e29cc9",
    ),
    (
        "040_project_keep_running",
        "8d3744c0b5a261b48d3c1691913e090b9093e7d3807ae93b1d2a4e2ec1aac908",
    ),
    (
        "041_helpers",
        "44ba493a3e517a08be4eee233a97ceb8c031ef4412108d1e0596e16bfd0f64e5",
    ),
    (
        "042_project_only_you",
        "8e7f3450574c93a19b0f76ad421f35cdc806c7351537cd0cddf3000030996cef",
    ),
    (
        "043_pr_only_you",
        "a1685ef49b33b8a20f1a65f05eab73b978c023888c5caf557a31161c31fa2c30",
    ),
    (
        "044_plan_looks",
        "c3e67b9de866b961b7f6321d8ca70a4a8587e35f65a4cb70a443610cb3b185f2",
    ),
    (
        "045_parent_any",
        "be5757d37431987b4ec593c1d164fc82dbc5e6c44c1b7abfea5aa783f7eaa497",
    ),
    (
        "046_work_type",
        "e95850d05a307f42b434cf35c9a185f1150d8eb7acb2100ae717f0e6461eae9f",
    ),
    (
        "047_work_panel",
        "9ef32eade038a1f842f527c2257c1e40eec9307c55d70f16d01f357490861812",
    ),
    (
        "048_job_codes",
        "c79547ed7acb281e8b94117616b01092117ce9e3393f20e3aee18ec59bf22554",
    ),
    (
        "049_chores",
        "8fa3348216b567be877e7926ca09972e40211923939b798d3aa498885f25e1fd",
    ),
    (
        "050_job_talks",
        "ee5280890c80fb3932dafc01b15c46297a2b7f088bbfce6c016b2b8c1a34ddbf",
    ),
    (
        "051_conclusion_seen",
        "dfbcf0a2530610952dae9056156610f1ed6608e5941b01dbc866a8ee5ef9c8e1",
    ),
    (
        "052_said_sorted",
        "e24b8561da7de616c28d2ad89f775ee6ac945d42faa1e2bb0c1b8bb5339f7a07",
    ),
    (
        "053_chat_must_sort",
        "ea08c299200e9bddb58951e077edfefa56e72221e613264c0068ee78cc708ec7",
    ),
    (
        "054_mainlines",
        "c26359218d10d46e99f0286a941aad53ae513444523e92f7d54990c82477ea1f",
    ),
    (
        "055_mainline_settled",
        "d273481aa44042bdfcb83e5480c6fbd657b448664bda6a5af72c2b591f275269",
    ),
    (
        "056_checks_left",
        "d07711b6801dd996ecd59cc92c7204e2ddfa1c5ee9cc9cbeae2694248fa23065",
    ),
    (
        "057_checkups",
        "f13b822ee69210642aa27c5618c5907eceba9aa940740967009e4d938a077ca9",
    ),
    (
        "058_code_loans",
        "56c1534c21c30fc7a4245bfb201d13f06e285cf0808527259925e3be8d5c9638",
    ),
    (
        "059_output_files",
        "e5e2bd6afa100435cbea9e8ca4d0767af675f4c0c943754b4eaf2b7335438a6b",
    ),
    (
        "060_project_outputs",
        "f5bb7c2be6b9ba9c6775caa5c9cda9b1aae808e3627baf7aca1b62b6e9774a5d",
    ),
    (
        "061_subprojects",
        "6f91432e7c1f40d573add4929529efdf62ff3a44bef8a9b1b8788bcd1d43366a",
    ),
    (
        "062_tidy_keep",
        "f6d54ca0f4c4d75ac11afdbef064f9753bc1772d725e7947cdc80cb974189013",
    ),
    (
        "063_checkup_retry",
        "886ec091dded9703ca6fe5fb1f75eacdfb4a1a7486f80ed1e13f94ee4c1c2021",
    ),
    (
        "064_outputs_was",
        "91e2c2cf131e919532e7a3e620412454f6720c789186e7ac5814d145f7734ccb",
    ),
    (
        "065_checkup_actions",
        "bd0b4bd9008c5c766821dab8177bda43bc5b47b8822f82337b48abff711da7b4",
    ),
    (
        "066_spoken",
        "7954605ebd3f027d768c18d4ec8f8d6f77b08ef82f7418a7747eb6c8b393d44b",
    ),
    (
        "067_project_merge_behind",
        "dca1a63b4d1fa517d6c47236e9afe806c16f106262204be4ebd7bd5f4c01b5b5",
    ),
    (
        "068_stall_checks",
        "ae996a8b1b9fcef6595d4eae146cf50fb5bb0f41fa3ef8a41d07a3d275e48cfd",
    ),
    (
        "069_settled_wait",
        "f24e33edfcc95502ea0a56143b94d26a1386a18531d3a4b7d03e533e993cf47f",
    ),
    (
        "070_priority",
        "470c8ea3356df30f348151186b0e05b7be5aa9cad8abed7b7738874cbd90c641",
    ),
    (
        "071_dues",
        "bd85f78512fe8e75c3bc1563e969c8de27dcdedd0c382c007aeec4f5ff53046e",
    ),
    (
        "072_results_seen",
        "2e439f3cfbb2f3128cdac82f2aea7c26eea724749921b1a64e5048600083105e",
    ),
    (
        "073_results_start_fill",
        "4ed026cc1cad561ab6d35b589480d091e62fbae7f2fccfc995e7871148c6e98b",
    ),
    (
        "074_prevent",
        "337a6d759d9f6cf83bebc8dced89f49b297599c2de7d9ee03f66d2969f2bf92c",
    ),
    (
        "075_question_held",
        "c61b124aeed76f25641b03569145affe4d3315c9217aace9c55c893fcda17e5c",
    ),
    (
        "076_stall_detail",
        "334b1a0c726bd1c046be42c6e2f0e17ebd6f94bf03ce13151ef101717f9ba9fd",
    ),
    (
        "077_stall_act",
        "990d0e74094928c3dbca01d712ed716332d2eed7bd183d58e83dca8f2d6a57d3",
    ),
    (
        "078_notes",
        "f2a2ee0ee5bb363734df042dba73e8193b69b3ce251671fa8337d5ac4f337004",
    ),
    (
        "079_question_repick",
        "f42b85f88e94b20e5d11074efd46a6e317786f6d8de8fae41aa16277f33c34c2",
    ),
    (
        "080_stall_misses",
        "d9248ebf1cc169a46f8c6621eeaea6738e36889a4765c7a5e6b0a5757c524092",
    ),
    (
        "081_settled_board",
        "b79966bd4888e2f2acb9339dfce8abe5bea0b56e9323f409a2ebca1032f80bc7",
    ),
    (
        "082_digest_gather",
        "e8d72fd48af143f968c5244e201ff523b1810299cf45554f09be491fed945eb3",
    ),
    (
        "083_question_auto",
        "67e8ce7cfa29aa5987d20fb6bfe19e871109d6dd2b7f84ff5b0358fe9072765b",
    ),
    (
        "084_own_merge",
        "e169fe50ab2a9f1690cbfb1801c19f2fd9e44011f8dba4ec203fee8843632142",
    ),
    (
        "085_own_off_backfill",
        "5a0c4a5c954b823c576f019b66b711d883f22e5a5331b7e2936a47a793e3d955",
    ),
];

/// 一件工作的（編號, 去處, 按過開始）。
type Place = (i64, &'static str, bool);

/// 步驟表登記的三張表攤成一串字，照順序：每一版（表名, 第幾版）、每個表名（現行, 試用）、每筆發布（第幾版, 做了什麼, 原因, 是誰）。
fn publishes(conn: &Connection) -> Vec<String> {
    let rows = |sql: &str| -> Vec<String> {
        conn.prepare(sql)
            .unwrap()
            .query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let mut out = rows(
        "SELECT name || ' 第 ' || version || ' 版' FROM table_versions ORDER BY name, version",
    );
    out.extend(rows(
        "SELECT name || ' 現行 ' || current || ' 試用 ' || coalesce(trial, '無') FROM tables ORDER BY name",
    ));
    out.extend(rows(
        "SELECT name || ' ' || version || ' ' || role || ' ' || why || ' ' || actor FROM table_publishes ORDER BY id",
    ));
    out
}

/// 現在的 `build_sample` 發布的：walk 第 1 版成為現行、第 2 版成為試用再取消。
fn want_publishes() -> Vec<String> {
    [
        "walk 第 1 版",
        "walk 第 2 版",
        "walk 現行 1 試用 無",
        "walk 1 current 第一版 cli",
        "walk 2 trial 試新提示詞 cli",
        "walk 2 drop_trial 不試了 web",
    ]
    .map(str::to_string)
    .to_vec()
}

/// 每份樣本升到最新後，每件工作的（編號, 去處, 按過開始）。第 1、2 版照 004 的規則手推：
/// 取消的是放棄、等開始的是還沒決定、其他是本週；在跑、等你、等子工作、做完算按過開始。
/// 第 3～6 版是當時的 `build_sample` 走出來的（九件），004、006 不該動它們；第 7 版是當時的（十一件）；
/// 第 8～16 版是現在的（十三件）。
const PLACES: &[(usize, &[Place])] = &[
    (
        1,
        &[
            (1, "undecided", false), // 等開始
            (2, "this_week", false), // 該走下一格
            (3, "this_week", true),  // 在跑
            (4, "this_week", true),  // 等你
            (5, "this_week", true),  // 等子工作
            (6, "this_week", true),  // 做完
            (7, "dropped", false),   // 取消
        ],
    ),
    (
        2,
        &[
            (1, "undecided", false),
            (2, "this_week", true),
            (3, "this_week", true),
            (4, "this_week", true),
            (5, "this_week", true),
            (6, "dropped", false),
        ],
    ),
    (3, BUILT_V6),
    (4, BUILT_V6),
    (5, BUILT_V6),
    (6, BUILT_V6),
    (7, BUILT_V7),
    (8, BUILT),
    (9, BUILT),
    (10, BUILT),
    (11, BUILT),
    (12, BUILT),
    (13, BUILT),
    (14, BUILT),
    (15, BUILT),
    (16, BUILT),
    (17, BUILT_V17),
    (18, BUILT_V18),
    (19, BUILT_V18),
    (20, BUILT_V18),
    (21, BUILT_V18),
    (22, BUILT_V18),
    (23, BUILT_V18),
    (24, BUILT_V18),
    (25, BUILT_V18),
    (26, BUILT_V18),
    (27, BUILT_V18),
    (28, BUILT_V18),
    (29, BUILT_V18),
    (30, BUILT_V18),
    (31, BUILT_V18),
    (32, BUILT_V18),
    (33, BUILT_V18),
    (34, BUILT_V18),
    (35, BUILT_V18),
    (36, BUILT_V18),
    (37, BUILT_V18),
    (38, BUILT_V18),
    (39, BUILT_V18),
    (40, BUILT_V18),
    (41, BUILT_V18),
    (42, BUILT_V18),
    (43, BUILT_V18),
    (44, BUILT_V18),
    (45, BUILT_V18),
    (46, BUILT_V18),
    (47, BUILT_V18),
    (48, BUILT_V18),
    (49, BUILT_V18),
    (50, BUILT_V18),
    (51, BUILT_V18),
    (52, BUILT_V18),
    (53, BUILT_V18),
    (54, BUILT_V18),
    (55, BUILT_V18),
    (56, BUILT_V18),
    (57, BUILT_V18),
    (58, BUILT_V18),
    (59, BUILT_V18),
    (60, BUILT_V18),
    (61, BUILT_V18),
    (62, BUILT_V18),
    (63, BUILT_V18),
    (64, BUILT_V18),
    (65, BUILT_V18),
    (66, BUILT_V18),
    (67, BUILT_V18),
    (68, BUILT_V18),
    (69, BUILT_V18),
    (70, BUILT_V18),
    (71, BUILT_V18),
    (72, BUILT_V18),
    (73, BUILT_V18),
    (74, BUILT_V18),
    (75, BUILT_V18),
    (76, BUILT_V18),
    (77, BUILT_V18),
    (78, BUILT_V18),
    (79, BUILT_V18),
    (80, BUILT_V18),
    (81, BUILT_V18),
    (82, BUILT_V18),
    (83, BUILT_V18),
    (84, BUILT_V18),
    (85, BUILT_V18),
];

/// 第 3～6 版的 `build_sample` 造的九件的（編號, 去處, 按過開始）。
const BUILT_V6: &[Place] = &[
    (1, "undecided", false), // 等開始
    (2, "this_week", true),  // 在跑
    (3, "this_week", true),  // 等你
    (4, "this_week", true),  // 等子工作
    (5, "this_week", true),  // 做完
    (6, "dropped", false),   // 取消
    (7, "later", false),     // 被停掉
    (8, "later", false),     // 存著的該走下一格
    (9, "paused", false),    // 暫停的等開始
];

/// 第 7 版的 `build_sample` 造的十一件的（編號, 去處, 按過開始）。
const BUILT_V7: &[Place] = &[
    (1, "undecided", false), // 等開始
    (2, "this_week", true),  // 在跑
    (3, "this_week", true),  // 等你
    (4, "this_week", true),  // 等子工作
    (5, "this_week", true),  // 做完
    (6, "dropped", false),   // 取消
    (7, "later", false),     // 被停掉
    (8, "later", false),     // 存著的該走下一格
    (9, "paused", false),    // 暫停的等開始
    (10, "dropped", false),  // 還沒決定時放棄
    (11, "dropped", false),  // 併進做完的那件
];

/// 現在的 `build_sample` 造的十三件的（編號, 去處, 按過開始）。
const BUILT: &[Place] = &[
    (1, "undecided", false), // 等開始
    (2, "this_week", true),  // 在跑
    (3, "this_week", true),  // 等你
    (4, "this_week", true),  // 等子工作
    (5, "this_week", true),  // 做完
    (6, "dropped", false),   // 取消
    (7, "later", false),     // 被停掉
    (8, "later", false),     // 存著的該走下一格
    (9, "paused", false),    // 暫停的等開始
    (10, "dropped", false),  // 還沒決定時放棄
    (11, "dropped", false),  // 併進做完的那件
    (12, "this_week", true), // 第 4 件開的子工作
    (13, "this_week", true), // 第 4 件開的子工作
];

/// 第 17 版起的 `build_sample` 多一件：跑檢查那格停下的。
const BUILT_V17: &[Place] = &[
    (1, "undecided", false), // 等開始
    (2, "this_week", true),  // 在跑
    (3, "this_week", true),  // 等你
    (4, "this_week", true),  // 等子工作
    (5, "this_week", true),  // 做完
    (6, "dropped", false),   // 取消
    (7, "later", false),     // 被停掉
    (8, "later", false),     // 存著的該走下一格
    (9, "paused", false),    // 暫停的等開始
    (10, "dropped", false),  // 還沒決定時放棄
    (11, "dropped", false),  // 併進做完的那件
    (12, "this_week", true), // 第 4 件開的子工作
    (13, "this_week", true), // 第 4 件開的子工作
    (14, "this_week", true), // 檢查停下
];

/// 第 18 版的樣本後來（題目表有程式寫之後）多一件：AI 問了題、停著等你的。
const BUILT_V18: &[Place] = &[
    (1, "undecided", false), // 等開始
    (2, "this_week", true),  // 在跑
    (3, "this_week", true),  // 等你
    (4, "this_week", true),  // 等子工作
    (5, "this_week", true),  // 做完
    (6, "dropped", false),   // 取消
    (7, "later", false),     // 被停掉
    (8, "later", false),     // 存著的該走下一格
    (9, "paused", false),    // 暫停的等開始
    (10, "dropped", false),  // 還沒決定時放棄
    (11, "dropped", false),  // 併進做完的那件
    (12, "this_week", true), // 第 4 件開的子工作
    (13, "this_week", true), // 第 4 件開的子工作
    (14, "this_week", true), // 檢查停下
    (15, "this_week", true), // 問了題、等你答
];

/// 一件子工作的（編號, 父工作, 父工作第幾格, 哪一次執行開的, 清單第幾件）。
type Batch = (i64, i64, i64, i64, i64);

/// 現在的 `build_sample` 裡第 4 件（等子工作）開的兩件。
const BATCH: &[Batch] = &[(12, 4, 2, 3, 0), (13, 4, 2, 3, 1)];

/// 讀回來的一件子工作：批次兩欄可能是空的（讀的是任何有一欄有值的）。
type BatchRow = (i64, i64, i64, Option<i64>, Option<i64>);

/// 有 parent_run 或 parent_index 的每一件，照編號排。
fn batch_columns(conn: &Connection) -> Vec<BatchRow> {
    conn.prepare(
        "SELECT id, parent_job, parent_step, parent_run, parent_index FROM jobs \
         WHERE parent_run IS NOT NULL OR parent_index IS NOT NULL ORDER BY id",
    )
    .unwrap()
    .query_map([], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
    })
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

fn want_batch_columns() -> Vec<BatchRow> {
    BATCH
        .iter()
        .map(|(id, job, step, run, index)| (*id, *job, *step, Some(*run), Some(*index)))
        .collect()
}

/// 現在的 `build_sample` 借出時記的主程序（工作 2 執行 1）。
const SAMPLE_PROC: ProcId = ProcId {
    pid: 4312,
    started: 12_345_678_901,
};

/// 一列執行的（工作, 編號, 主程序編號, 啟動時間）。
type ProcColumns = (i64, i64, Option<i64>, Option<i64>);

/// 主程序兩欄有任一欄有值的每一列，照工作、編號排。
fn proc_columns(conn: &Connection) -> Vec<ProcColumns> {
    conn.prepare(
        "SELECT job_id, run, worker_pid, worker_started FROM runs \
         WHERE worker_pid IS NOT NULL OR worker_started IS NOT NULL ORDER BY job_id, run",
    )
    .unwrap()
    .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

fn want_proc_columns() -> Vec<ProcColumns> {
    vec![(
        2,
        1,
        Some(i64::from(SAMPLE_PROC.pid)),
        Some(i64::try_from(SAMPLE_PROC.started).unwrap()),
    )]
}

/// 現在的 `build_sample` 造的工作裡，有放棄原因或被併進哪件的（編號, 原因, 被併進哪件）。
const DROPPED: &[(i64, &str, Option<i64>)] = &[
    (6, "不做了", None),
    (10, "跟別件重複", None),
    (11, "併進：做完", Some(5)),
];

/// 一件工作的（編號, 放棄原因, 被併進哪件, 主線）。
type DropColumns = (i64, Option<String>, Option<i64>, Option<String>);

/// 每件有放棄原因、被併進哪件或主線的，照編號排。
fn drop_columns(conn: &Connection) -> Vec<DropColumns> {
    conn.prepare(
        "SELECT id, dropped_reason, merged_into, stream FROM jobs \
         WHERE dropped_reason IS NOT NULL OR merged_into IS NOT NULL OR stream IS NOT NULL ORDER BY id",
    )
    .unwrap()
    .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

fn want_drop_columns() -> Vec<DropColumns> {
    DROPPED
        .iter()
        .map(|(id, reason, into)| (*id, Some(reason.to_string()), *into, None))
        .collect()
}

/// 每件工作的（編號, 去處, 按過開始），照編號排。
fn places(conn: &Connection) -> Vec<(i64, String, bool)> {
    conn.prepare("SELECT id, place, started FROM jobs ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? == 1)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn want_places(n: usize) -> Vec<(i64, String, bool)> {
    let (_, rows) = PLACES
        .iter()
        .find(|(v, _)| *v == n)
        .unwrap_or_else(|| panic!("PLACES 沒寫第 {n} 版樣本的答案"));
    rows.iter()
        .map(|(id, p, s)| (*id, p.to_string(), *s))
        .collect()
}

const REGENERATE: &str = "cargo test --locked -p foreman --test all store_migrations::write_sample_for_latest -- --ignored";

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn sample_path(n: usize) -> PathBuf {
    manifest_dir().join(format!("tests/fixtures/db/v{n:03}.sql"))
}

#[test]
fn numbers_and_list_match_the_folder() {
    let mut files: Vec<String> = std::fs::read_dir(manifest_dir().join("migrations"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    let names: Vec<String> = files
        .iter()
        .map(|f| {
            f.strip_suffix(".sql")
                .unwrap_or_else(|| panic!("{f} 不是 .sql"))
                .to_string()
        })
        .collect();
    let listed: Vec<String> = MIGRATIONS.iter().map(|(n, _)| n.to_string()).collect();
    assert_eq!(
        names, listed,
        "migrations/ 裡的檔要跟 schema.rs 的 MIGRATIONS 一致、順序一樣"
    );
    for (i, name) in names.iter().enumerate() {
        assert_eq!(
            &name[..3],
            format!("{:03}", i + 1),
            "{name}：編號要從 001 起連續"
        );
        assert_eq!(name.as_bytes()[3], b'_', "{name}：編號後面接底線");
    }
    println!("改版檔 {} 號，編號連續、跟清單一致", names.len());
}

#[test]
fn merged_migrations_are_not_edited() {
    for (i, (name, sql)) in MIGRATIONS.iter().enumerate() {
        let actual = fingerprint(sql.as_bytes());
        let pinned = PINNED.get(i).filter(|(n, _)| n == name).map(|(_, fp)| *fp);
        assert_eq!(
            pinned,
            Some(actual.as_str()),
            "{name} 的指紋是 {actual}。已經合併的改版檔不能改，把改動還原、要改結構就加下一號；\
             這張 PR 自己新加的檔才更新這裡的 PINNED"
        );
    }
    assert_eq!(
        PINNED.len(),
        MIGRATIONS.len(),
        "PINNED 多了清單上沒有的改版檔"
    );
}

#[test]
fn an_empty_file_reaches_the_latest() {
    let dir = temp_dir("mig-empty");
    drop(Writer::open(&dir.join("foreman.db"), clock()).unwrap());
    let conn = Connection::open(dir.join("foreman.db")).unwrap();
    assert_eq!(version(&conn).unwrap(), latest(MIGRATIONS));
}

/// 開一個空檔、升到第 `n` 版、放進第 `n` 版的樣本、升到最新。回樣本裡幾件工作。
fn load_sample_then_upgrade(db: &Path, n: usize, upgrade_to: &[(&str, &str)]) -> usize {
    let sample = std::fs::read_to_string(sample_path(n)).unwrap_or_else(|_| {
        panic!(
            "第 {n} 版沒有樣本資料（{}）。產生它：{REGENERATE}",
            sample_path(n).display()
        )
    });
    let mut conn = Connection::open(db).unwrap();
    migrate(&mut conn, &MIGRATIONS[..n]).unwrap();
    conn.execute_batch(&sample).unwrap();
    migrate(&mut conn, upgrade_to).unwrap();
    let ok: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(ok, "ok", "第 {n} 版的樣本升級後檔壞了");
    let dangling: i64 = conn
        .query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(dangling, 0, "第 {n} 版的樣本升級後有指不到的列");
    sample.matches("INSERT INTO \"jobs\"").count()
}

/// 用 Reader 把每件工作讀出來、每份凍結讀回來；回件數。
fn read_everything(db: &Path) -> usize {
    let reader = Reader::open(db).unwrap();
    let jobs = reader.jobs().unwrap();
    let count = jobs.len();
    for read in jobs {
        reader.frozen(&readable(read).row.fingerprint).unwrap();
    }
    count
}

#[test]
fn every_version_sample_upgrades_to_the_latest() {
    let mut seen = Vec::new();
    for n in 1..=MIGRATIONS.len() {
        let dir = temp_dir(&format!("mig-sample-{n}"));
        let db = dir.join("foreman.db");
        let count = load_sample_then_upgrade(&db, n, MIGRATIONS);
        assert!(count > 0, "第 {n} 版的樣本沒有工作");
        assert_eq!(read_everything(&db), count, "第 {n} 版的樣本升級後件數不對");
        let conn = Connection::open(&db).unwrap();
        assert_eq!(
            places(&conn),
            want_places(n),
            "第 {n} 版的樣本升級後去處或按過開始不對"
        );
        // 第 7 版以前沒有這三欄：升上來全是空的；之後的樣本是現在的程式造的，逐件比。
        let want = if n < 7 {
            Vec::new()
        } else {
            want_drop_columns()
        };
        assert_eq!(
            drop_columns(&conn),
            want,
            "第 {n} 版的樣本升級後放棄原因、被併進哪件或主線不對"
        );
        // 第 8 版以前沒有這兩欄：升上來全是空的。
        let want = if n < 8 {
            Vec::new()
        } else {
            want_batch_columns()
        };
        assert_eq!(
            batch_columns(&conn),
            want,
            "第 {n} 版的樣本升級後子工作的批次兩欄不對"
        );
        // 第 9 版以前沒有這兩欄：升上來全是空的。
        let want = if n < 9 {
            Vec::new()
        } else {
            want_proc_columns()
        };
        assert_eq!(
            proc_columns(&conn),
            want,
            "第 {n} 版的樣本升級後工人主程序兩欄不對"
        );
        // 第 10 版以前沒有登記步驟表的三張表：升上來全是空的，不補。
        let want = if n < 10 { Vec::new() } else { want_publishes() };
        assert_eq!(
            publishes(&conn),
            want,
            "第 {n} 版的樣本升級後步驟表的登記不對"
        );
        seen.push(format!("第 {n} 版 {count} 件"));
    }
    println!(
        "驗了 {} 份樣本資料檔（{}）：都升到最新的第 {} 版，每件都讀得回來",
        seen.len(),
        seen.join("、"),
        MIGRATIONS.len()
    );
}

/// 一列還沒結束的執行的（工作, 編號, 格子, 第幾次進, 開始時間）。
type OpenRun = (i64, i64, i64, i64, i64);

/// 第 1～4 版的樣本升上來後，006 補的列：在跑、在等子工作的工作各一列。照 006 的規則手推：
/// 格子與編號照狀態、第幾次進取狀態裡記的（第 1 版手造的樣本沒記，給 1）、開始時間取 updated_at。
const FILLED: &[(usize, &[OpenRun])] = &[
    (1, &[(3, 1, 0, 1, NOW), (5, 3, 0, 1, NOW)]),
    (2, &[(2, 1, 0, 1, NOW), (4, 3, 2, 1, NOW)]),
    (3, &[(2, 1, 0, 1, NOW), (4, 3, 2, 1, NOW)]),
    (4, &[(2, 1, 0, 1, NOW), (4, 3, 2, 1, NOW)]),
];

fn open_runs(conn: &Connection) -> Vec<OpenRun> {
    conn.prepare(
        "SELECT job_id, run, step, entry, started_at FROM runs WHERE ended_at IS NULL ORDER BY job_id, run",
    )
    .unwrap()
    .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

#[test]
fn old_running_and_waiting_jobs_get_a_run_row() {
    for (n, want) in FILLED {
        let dir = temp_dir(&format!("mig-fill-{n}"));
        let db = dir.join("foreman.db");
        load_sample_then_upgrade(&db, *n, MIGRATIONS);
        let conn = Connection::open(&db).unwrap();
        assert_eq!(open_runs(&conn), want.to_vec(), "第 {n} 版的樣本補的列不對");
        let all: i64 = conn
            .query_row("SELECT count(*) FROM runs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(all, want.len() as i64, "第 {n} 版的樣本多補了列");
    }
    // 用新程式產的樣本本來就有列：不重補、不撞主鍵。
    for n in 5..=MIGRATIONS.len() {
        let dir = temp_dir(&format!("mig-fill-{n}"));
        let db = dir.join("foreman.db");
        let sample = std::fs::read_to_string(sample_path(n)).unwrap();
        load_sample_then_upgrade(&db, n, MIGRATIONS);
        let conn = Connection::open(&db).unwrap();
        let rows: i64 = conn
            .query_row("SELECT count(*) FROM runs", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            rows,
            sample.matches("INSERT INTO \"runs\"").count() as i64,
            "第 {n} 版的樣本升上來多了列"
        );
    }
    println!("第 1～4 版樣本升上來各補 2 列；第 5 版以後的樣本不重補");
}

#[test]
fn filled_rows_close_like_any_other() {
    let dir = temp_dir("mig-fill-close");
    let db = dir.join("foreman.db");
    load_sample_then_upgrade(&db, 4, MIGRATIONS);
    // 第 4 件（等子工作）補上的列先用測試自己的連線刪掉，模擬補列之前就沒有列的情況。
    Connection::open(&db)
        .unwrap()
        .execute("DELETE FROM runs WHERE job_id = 4", [])
        .unwrap();
    {
        let writer = Writer::open(&db, clock()).unwrap();
        let h = writer.handle();
        send(&h, 2, passed(1, Some(Vec::new())), Actor::Program).unwrap();
        send(
            &h,
            4,
            Event::ChildrenDone {
                run: 3,
                cancelled: 0,
            },
            Actor::Program,
        )
        .unwrap();
    }
    let conn = Connection::open(&db).unwrap();
    let closed: (Option<i64>, Option<String>) = conn
        .query_row(
            "SELECT ended_at, result FROM runs WHERE job_id = 2 AND run = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        closed,
        (Some(NOW), Some("passed".to_string())),
        "補上的列沒收尾"
    );
    // 沒有列的那件照常收下：舊編號 3 沒有列、也沒補出來；往下走到下一格開了新的一列。
    let rows: Vec<(i64, Option<String>)> = conn
        .prepare("SELECT run, result FROM runs WHERE job_id = 4 ORDER BY run")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(rows, vec![(4, None)], "沒有列的那件收下結果後列不對");
}

/// 第 31 版的 `prs` 多 `latest`、第 32 版多 `local_only`：前一版的樣本升上來，原本的欄位一欄不差，新的都是 0
/// （沒確認過是最新的，不會自己合；不說是靠這台電腦判的）。第 37 版多的六欄都是沒有：升級前同意過的，解完衝突照舊停下等你按。
/// 第 43 版多的一欄是空的；第 84 版多的 `own_head` 也是空的（升級前沒有總開關過關的）。
#[test]
fn prs_keep_their_columns_and_are_not_latest_yet() {
    let rows = |conn: &Connection| -> Vec<String> {
        let mut stmt = conn.prepare("SELECT * FROM prs").unwrap();
        let n = stmt.column_count();
        stmt.query_map([], |r| {
            (0..n)
                .map(|i| {
                    r.get::<_, rusqlite::types::Value>(i)
                        .map(|v| format!("{v:?}"))
                })
                .collect::<Result<Vec<_>, _>>()
        })
        .unwrap()
        .map(|r| r.unwrap().join("|"))
        .collect()
    };
    let none = "|Null|Null|Null|Null|Null|Integer(0)|Null|Null";
    for (from, added) in [
        (30, format!("|Integer(0)|Integer(0){none}")),
        (31, format!("|Integer(0){none}")),
        (36, none.to_string()),
    ] {
        let dir = temp_dir(&format!("mig-prs-{from}"));
        let mut conn = Connection::open(dir.join("foreman.db")).unwrap();
        migrate(&mut conn, &MIGRATIONS[..from]).unwrap();
        conn.execute_batch(&std::fs::read_to_string(sample_path(from)).unwrap())
            .unwrap();
        let before = rows(&conn);
        assert!(!before.is_empty(), "樣本裡沒有 PR");
        migrate(&mut conn, MIGRATIONS).unwrap();
        let after: Vec<String> = before.iter().map(|r| format!("{r}{added}")).collect();
        assert_eq!(rows(&conn), after, "第 {from} 版");
    }
}

/// 第 40 版的 `projects` 多 `keep_running`：第 39 版登記的專案升上來都還在、原本的欄位照舊，這一項是沒登記。
#[test]
fn registered_projects_stay_and_wait_for_everything() {
    let db = temp_dir("mig-keep-running").join("foreman.db");
    load_sample_then_upgrade(&db, 39, MIGRATIONS);
    let p = Reader::open(&db).unwrap().project("p").unwrap().unwrap();
    assert_eq!(p.path, "/work/p");
    assert_eq!(p.checks.as_deref(), Some("scripts/check.sh"));
    assert_eq!(p.pr_title.as_deref(), Some("conventional"));
    assert_eq!(p.keep_running, None);
}

/// 第 42 版的 `projects` 多 `only_you`：第 41 版登記的專案升上來都還在、原本的欄位照舊，這一項是沒登記。
#[test]
fn registered_projects_stay_and_name_no_file_that_waits_for_you() {
    let db = temp_dir("mig-only-you").join("foreman.db");
    load_sample_then_upgrade(&db, 41, MIGRATIONS);
    let p = Reader::open(&db).unwrap().project("p").unwrap().unwrap();
    assert_eq!(p.path, "/work/p");
    assert_eq!(p.checks.as_deref(), Some("scripts/check.sh"));
    assert_eq!(p.pr_title.as_deref(), Some("conventional"));
    assert_eq!(p.only_you, None);
}

/// 第 67 版的 `projects` 多 `merge_behind`：第 66 版登記的專案升上來都還在、原本的欄位照舊，落後主分支照合都是關。
#[test]
fn registered_projects_stay_and_do_not_merge_behind() {
    let db = temp_dir("mig-merge-behind").join("foreman.db");
    load_sample_then_upgrade(&db, 66, MIGRATIONS);
    let all = Reader::open(&db).unwrap().projects().unwrap();
    assert!(!all.is_empty(), "樣本裡沒有專案");
    let p = all.iter().find(|p| p.name == "p").unwrap();
    assert_eq!(p.path, "/work/p");
    assert_eq!(p.checks.as_deref(), Some("scripts/check.sh"));
    assert!(all.iter().all(|p| !p.merge_behind), "{all:?}");
}

/// 第 43 版的 `prs` 多 `only_you`：第 42 版的 PR 升上來還在、原本的欄位照舊，這一項是空的（停在合併那關的照舊由合併那格擋）。
#[test]
fn open_prs_stay_and_name_no_file_that_waits_for_you() {
    let db = temp_dir("mig-pr-only-you").join("foreman.db");
    load_sample_then_upgrade(&db, 42, MIGRATIONS);
    let row: (String, String, bool, Option<String>) = Connection::open(&db)
        .unwrap()
        .query_row(
            "SELECT head, state, latest, only_you FROM prs WHERE job_id = 2",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    let want = ("abc123".to_string(), "mergeable".to_string(), true, None);
    assert_eq!(row, want);
}

/// 第 41 版的 `denials` 多 `agent`：第 21 版起的樣本升上來，原本的擋下一筆不少，不知道是誰下的就是空的；沒有小幫手。
#[test]
fn old_denials_stay_and_name_no_helper() {
    let db = temp_dir("mig-helpers").join("foreman.db");
    load_sample_then_upgrade(&db, 21, MIGRATIONS);
    let r = Reader::open(&db).unwrap();
    let rows = r.denials(2).unwrap();
    assert_eq!(rows.len(), 1);
    let d = &rows[0].denied;
    assert_eq!((d.n, d.what.as_str()), (2, "gh pr merge 4"));
    assert_eq!(d.agent, None);
    assert_eq!(r.helpers(2).unwrap(), []);
}

/// 第 15 版把 `runs` 整張重建：每份舊樣本先升到第 14 版、記下每一列每一欄，再升一號，一列不少、一欄不差，
/// 只多一個空的 `doing`。搬資料那句漏抄一欄（例如 `worker_pid`）這裡就紅。
#[test]
fn rebuilding_runs_keeps_every_column_of_every_row() {
    // 一列一串字：每一欄「名字=值」，照欄位順序；`doing` 另外看。
    let rows = |conn: &Connection| -> Vec<String> {
        let mut stmt = conn
            .prepare(
                "SELECT name FROM pragma_table_info('runs') WHERE name <> 'doing' ORDER BY cid",
            )
            .unwrap();
        let columns: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .map(|c| c.map(|c| format!("'{c}=' || quote(\"{c}\")")))
            .collect::<Result<_, _>>()
            .unwrap();
        let sql = format!(
            "SELECT {} FROM runs ORDER BY job_id, run",
            columns.join(" || ' ' || ")
        );
        conn.prepare(&sql)
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let mut total = 0;
    for n in 1..=14 {
        let db = temp_dir(&format!("mig-runs-{n}")).join("foreman.db");
        load_sample_then_upgrade(&db, n, &MIGRATIONS[..14]);
        let mut conn = Connection::open(&db).unwrap();
        let before = rows(&conn);
        assert!(!before.is_empty(), "第 {n} 版的樣本沒有每次執行");
        migrate(&mut conn, &MIGRATIONS[..15]).unwrap();
        assert_eq!(rows(&conn), before, "第 {n} 版的樣本重建 runs 後不一樣");
        let doing: i64 = conn
            .query_row(
                "SELECT count(*) FROM runs WHERE doing IS NOT NULL",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(doing, 0, "升上來的 doing 應該是空的");
        total += before.len();
    }
    println!("第 1～14 版樣本共 {total} 列每次執行，重建後一欄不差");
}

/// 測試用的下一號：把 jobs 整張重建（建新表、搬資料、刪舊表、改名），模擬之後改欄位的檢查條件。
const REBUILD_JOBS: &str = "
CREATE TABLE jobs_new (
  id            INTEGER PRIMARY KEY AUTOINCREMENT,
  version       INTEGER NOT NULL CHECK (version >= 1),
  project       TEXT NOT NULL CHECK (project <> '' AND length(project) < 200),
  title         TEXT NOT NULL,
  fingerprint   TEXT NOT NULL REFERENCES snapshots(fingerprint),
  state         TEXT NOT NULL CHECK (json_valid(state)),
  status        TEXT    GENERATED ALWAYS AS (json_extract(state, '$.status.kind')) VIRTUAL,
  step          INTEGER GENERATED ALWAYS AS (json_extract(state, '$.status.step')) VIRTUAL,
  run           INTEGER GENERATED ALWAYS AS (json_extract(state, '$.status.run'))  VIRTUAL,
  waiting_since INTEGER,
  not_before    INTEGER,
  parent_job    INTEGER REFERENCES jobs(id) CHECK (parent_job <> id),
  parent_step   INTEGER,
  moved_from    TEXT,
  created_at    INTEGER NOT NULL,
  updated_at    INTEGER NOT NULL,
  place         TEXT NOT NULL DEFAULT 'this_week'
    CHECK (place IN ('undecided', 'later', 'this_week', 'paused', 'done', 'dropped')),
  place_since   INTEGER NOT NULL DEFAULT 0,
  started       INTEGER NOT NULL DEFAULT 0 CHECK (started IN (0, 1)),
  dropped_reason TEXT
    CHECK (dropped_reason IS NULL OR trim(dropped_reason, ' ' || char(9, 10, 11, 12, 13, 12288)) <> ''),
  merged_into   INTEGER REFERENCES jobs(id) CHECK (merged_into IS NULL OR merged_into <> id),
  stream        TEXT CHECK (stream IS NULL OR trim(stream, ' ' || char(9, 10, 11, 12, 13, 12288)) <> ''),
  parent_run    INTEGER CHECK (parent_run IS NULL OR parent_run >= 0),
  parent_index  INTEGER CHECK (parent_index IS NULL OR parent_index >= 0),
  purpose       TEXT CHECK (purpose IS NULL OR purpose <> ''),
  about         TEXT,
  risk_why      TEXT,
  know          TEXT CHECK (know IN ('none', 'some', 'full')),
  depth         TEXT CHECK (depth IN ('skip', 'gist', 'edit', 'deep'))
) STRICT;
INSERT INTO jobs_new (id, version, project, title, fingerprint, state, waiting_since, not_before,
  parent_job, parent_step, moved_from, created_at, updated_at, place, place_since, started,
  dropped_reason, merged_into, stream, parent_run, parent_index, purpose, about, risk_why, know, depth)
  SELECT id, version, project, title, fingerprint, state, waiting_since, not_before,
  parent_job, parent_step, moved_from, created_at, updated_at, place, place_since, started,
  dropped_reason, merged_into, stream, parent_run, parent_index, purpose, about, risk_why, know, depth FROM jobs;
DROP TABLE jobs;
ALTER TABLE jobs_new RENAME TO jobs;
CREATE INDEX jobs_by_status ON jobs(status);
CREATE INDEX jobs_by_project ON jobs(project);
CREATE UNIQUE INDEX jobs_child_once ON jobs(parent_job, parent_run, parent_index)
  WHERE parent_run IS NOT NULL;
CREATE TRIGGER jobs_child_rules_update BEFORE UPDATE ON jobs
WHEN (NEW.parent_run IS NULL) IS NOT (NEW.parent_index IS NULL)
  OR (NEW.parent_run IS NOT NULL AND NEW.parent_job IS NULL)
BEGIN
  SELECT RAISE(ABORT, 'x');
END;
CREATE TRIGGER jobs_child_rules_insert BEFORE INSERT ON jobs
WHEN (NEW.parent_run IS NULL) IS NOT (NEW.parent_index IS NULL)
  OR (NEW.parent_run IS NOT NULL AND NEW.parent_job IS NULL)
BEGIN
  SELECT RAISE(ABORT, 'x');
END;
CREATE TRIGGER jobs_place_rules_update BEFORE UPDATE ON jobs
WHEN (NEW.place = 'dropped') IS NOT (coalesce(json_extract(NEW.state, '$.status.kind'), '') = 'cancelled')
  OR (NEW.place = 'done' AND coalesce(json_extract(NEW.state, '$.status.kind'), '') <> 'done')
  OR (NEW.started = 1 AND NEW.place <> 'this_week')
  OR (json_extract(NEW.state, '$.status.kind') = 'running' AND NOT (NEW.place = 'this_week' AND NEW.started = 1))
  OR (json_extract(NEW.state, '$.status.kind') = 'halted' AND NEW.started = 1)
  OR (json_extract(NEW.state, '$.status.kind') = 'ready' AND NEW.place = 'this_week' AND NEW.started = 1)
BEGIN
  SELECT RAISE(ABORT, 'x');
END;
CREATE TRIGGER jobs_place_rules_insert BEFORE INSERT ON jobs
WHEN (NEW.place = 'dropped') IS NOT (coalesce(json_extract(NEW.state, '$.status.kind'), '') = 'cancelled')
  OR (NEW.place = 'done' AND coalesce(json_extract(NEW.state, '$.status.kind'), '') <> 'done')
  OR (NEW.started = 1 AND NEW.place <> 'this_week')
  OR (json_extract(NEW.state, '$.status.kind') = 'running' AND NOT (NEW.place = 'this_week' AND NEW.started = 1))
  OR (json_extract(NEW.state, '$.status.kind') = 'halted' AND NEW.started = 1)
  OR (json_extract(NEW.state, '$.status.kind') = 'ready' AND NEW.place = 'this_week' AND NEW.started = 1)
BEGIN
  SELECT RAISE(ABORT, 'x');
END;
CREATE TRIGGER jobs_drop_rules_update BEFORE UPDATE ON jobs
WHEN (NEW.dropped_reason IS NOT NULL AND NEW.place <> 'dropped')
  OR (NEW.merged_into IS NOT NULL AND NEW.place <> 'dropped')
  OR (NEW.merged_into IS NOT NULL AND NEW.dropped_reason IS NULL)
BEGIN
  SELECT RAISE(ABORT, 'x');
END;
CREATE TRIGGER jobs_drop_rules_insert BEFORE INSERT ON jobs
WHEN (NEW.dropped_reason IS NOT NULL AND NEW.place <> 'dropped')
  OR (NEW.merged_into IS NOT NULL AND NEW.place <> 'dropped')
  OR (NEW.merged_into IS NOT NULL AND NEW.dropped_reason IS NULL)
BEGIN
  SELECT RAISE(ABORT, 'x');
END;
";

/// 第 28 版：升級前就停著的「時候沒到」沒寫在等什麼，改成交給使用者；處理過的、別種的不動。重建的「要等哪件」一列不少。
#[test]
fn a_later_item_from_before_is_left_to_you() {
    let db = temp_dir("mig-later").join("foreman.db");
    load_sample_then_upgrade(&db, 27, &MIGRATIONS[..27]);
    let mut conn = Connection::open(&db).unwrap();
    conn.execute_batch(
        "INSERT INTO leftovers (job_id, run, n, what, why, kind, kind_why, advice, state, at, how, actor, settled_at) VALUES
         (5, 1, 3, '改店名', 'w', 'later', 'k', 'a', 'open', 3, NULL, NULL, NULL),
         (5, 1, 4, '看客服', 'w', 'later', 'k', 'a', 'done', 3, '看過了', 'cli', 4),
         (5, 1, 5, '提示', 'w', 'ai', 'k', 'a', 'open', 3, NULL, NULL, NULL);",
    )
    .unwrap();
    let waits = |conn: &Connection| -> String {
        let sql = "SELECT group_concat(job_id || '等' || waits_for) FROM job_waits";
        conn.query_row(sql, [], |r| r.get(0)).unwrap()
    };
    let before = waits(&conn);
    migrate(&mut conn, MIGRATIONS).unwrap();
    assert_eq!(waits(&conn), before);
    let mut stmt = conn
        .prepare("SELECT n || ' ' || yours || ' ' || coalesce(note, '-') FROM leftovers WHERE n > 2 ORDER BY n")
        .unwrap();
    let rows = stmt.query_map([], |r| r.get(0)).unwrap();
    let rows: Vec<String> = rows.collect::<Result<_, _>>().unwrap();
    assert_eq!(rows, ["3 1 沒寫在等什麼，交給你看", "4 0 -", "5 0 -"]);
}

/// 第 29 版：升級前的剩事（連處理過的）一件自己一塊，塊號就是件號，專案照來源那件，塊名用那件的內容。
#[test]
fn every_old_leftover_gets_its_own_block() {
    let db = temp_dir("mig-blocks").join("foreman.db");
    load_sample_then_upgrade(&db, 28, &MIGRATIONS[..28]);
    let mut conn = Connection::open(&db).unwrap();
    conn.execute_batch(
        "INSERT INTO leftovers (job_id, run, n, what, why, kind, kind_why, advice, state, at, how, actor, settled_at) VALUES
         (5, 1, 3, '改店名', 'w', 'you', 'k', 'a', 'open', 3, NULL, NULL, NULL),
         (5, 1, 4, '看客服', 'w', 'you', 'k', 'a', 'done', 3, '看過了', 'cli', 4);",
    )
    .unwrap();
    migrate(&mut conn, MIGRATIONS).unwrap();
    let count = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
    let all = count("SELECT count(*) FROM leftovers");
    assert!(all > 2, "樣本裡沒有剩事");
    assert_eq!(count("SELECT count(*) FROM blocks"), all);
    let same = "SELECT count(*) FROM leftovers l JOIN jobs j ON j.id = l.job_id JOIN blocks b ON b.id = l.block_id \
         WHERE b.id = l.id AND b.project = j.project AND b.name = l.what AND b.why IS NULL AND b.alone = 0";
    assert_eq!(count(same), all);
}

/// 換上〔看完了〕那版時，起點設在換版那一刻往前三天（跟原本首頁「剛做完」留的三天一樣）；
/// `migrations/073_results_start_fill.sql` 寫的是同一個數字，正式程式只讀它補好的那一列。
const RESULTS_BACK: i64 = 3 * 86_400_000;

/// 第 73 版：〔收尾〕結果的起點補成「工作最後更新的時間 − 3 天」，換版那一刻三天以前做完的當看過；
/// 之後寫入的執行緒開檔（時鐘往後走了）不動它，不然每次重開，三天前交接、還沒按〔看完了〕的結果就會掉出〔收尾〕。
/// 新開的資料檔沒有工作，不寫這一列（讀的那側就不設起點）。
#[test]
fn results_start_is_filled_from_the_last_update_and_left_alone() {
    let start = |db: &Path| -> Vec<(i64, i64)> {
        let conn = Connection::open(db).unwrap();
        let mut stmt = conn.prepare("SELECT id, at FROM results_start").unwrap();
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    };
    let db = temp_dir("mig-results-start").join("foreman.db");
    load_sample_then_upgrade(&db, 71, &MIGRATIONS[..72]);
    assert_eq!(start(&db), [], "第 72 版只建表");
    let last: i64 = Connection::open(&db)
        .unwrap()
        .query_row("SELECT max(updated_at) FROM jobs", [], |r| r.get(0))
        .unwrap();
    migrate(&mut Connection::open(&db).unwrap(), MIGRATIONS).unwrap();
    assert_eq!(start(&db), [(1, last - RESULTS_BACK)]);
    let later = NOW + 10 * 86_400_000;
    drop(Writer::open(&db, Box::new(move || later)).unwrap());
    assert_eq!(start(&db), [(1, last - RESULTS_BACK)], "開檔不該改起點");

    let empty = temp_dir("mig-results-start-empty").join("foreman.db");
    drop(Writer::open(&empty, clock()).unwrap());
    assert_eq!(start(&empty), [], "新開的資料檔沒有更早的結果要藏");
}

/// 第 82 版重建每日整理那張表（一件能對到好幾則）：升級前的每一列原樣搬過去、沒有引用、不算攢的，每一則都還查得到開成哪件。
#[test]
fn old_digest_rows_survive_the_new_key() {
    let db = temp_dir("mig-digest-gather").join("foreman.db");
    load_sample_then_upgrade(&db, 81, &MIGRATIONS[..81]);
    let mut conn = Connection::open(&db).unwrap();
    conn.execute_batch(
        "INSERT INTO digest_jobs (job_id, date, key, url) VALUES
         (2, '2026-12-08', 'b', ''), (3, '2026-12-07', 'a', 'https://example.com/plugin');",
    )
    .unwrap();
    let rows = |conn: &Connection, cols: &str| -> Vec<String> {
        let sql = format!("SELECT {cols} FROM digest_jobs ORDER BY job_id");
        let mut stmt = conn.prepare(&sql).unwrap();
        let rows = stmt.query_map([], |r| r.get(0)).unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    };
    let cols = "job_id || '|' || date || '|' || key || '|' || url";
    let before = rows(&conn, cols);
    assert_eq!(before.len(), 3);
    migrate(&mut conn, MIGRATIONS).unwrap();
    assert_eq!(rows(&conn, cols), before);
    let added = "coalesce(quote, '-') || gather";
    assert_eq!(rows(&conn, added), vec!["-0"; 3]);
    drop(conn);
    let reader = Reader::open(&db).unwrap();
    for (job, date, key, url) in [(1, "2026-12-09", "a", "x"), (2, "2026-12-08", "b", "")] {
        let got = reader.one_read(|s| s.digest_taken(date, key, url)).unwrap();
        assert_eq!(got.map(|(j, _)| j), Some(job), "{date} {key}");
    }
}

/// 第 30 版重建授權那張表：升級前勾的每一格原樣搬過去。
#[test]
fn old_grants_survive_the_new_kind() {
    let db = temp_dir("mig-through").join("foreman.db");
    load_sample_then_upgrade(&db, 29, &MIGRATIONS[..29]);
    let mut conn = Connection::open(&db).unwrap();
    conn.execute_batch(
        "INSERT INTO grants (job_id, what, given, head, actor, at) VALUES
         (3, 'plan', 1, NULL, 'web', 5), (3, 'merge', 0, NULL, 'cli', 6), (4, 'children_plan', 1, NULL, 'web', 7);",
    )
    .unwrap();
    let rows = |conn: &Connection| -> Vec<String> {
        let sql = "SELECT job_id || what || given || coalesce(head, '-') || actor || at FROM grants ORDER BY 1";
        let mut stmt = conn.prepare(sql).unwrap();
        let rows = stmt.query_map([], |r| r.get(0)).unwrap();
        rows.collect::<Result<_, _>>().unwrap()
    };
    let before = rows(&conn);
    assert_eq!(before.len(), 4);
    migrate(&mut conn, MIGRATIONS).unwrap();
    assert_eq!(rows(&conn), before);
}

#[test]
fn one_more_migration_keeps_old_data() {
    let dir = temp_dir("mig-one-more");
    let db = dir.join("foreman.db");
    let mut steps = MIGRATIONS.to_vec();
    steps.push(("999_test_rebuild_jobs", REBUILD_JOBS));
    let n = MIGRATIONS.len();
    let count = load_sample_then_upgrade(&db, n, &steps);
    let conn = Connection::open(&db).unwrap();
    assert_eq!(version(&conn).unwrap(), latest(&steps));
    let jobs: i64 = conn
        .query_row("SELECT count(*) FROM jobs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(jobs, i64::try_from(count).unwrap());
    assert_eq!(
        places(&conn),
        want_places(n),
        "整張重建後去處或按過開始沒搬過去"
    );
    assert_eq!(
        drop_columns(&conn),
        want_drop_columns(),
        "整張重建後放棄原因、被併進哪件沒搬過去"
    );
    assert_eq!(
        batch_columns(&conn),
        want_batch_columns(),
        "整張重建後子工作的批次兩欄沒搬過去"
    );
    assert_eq!(
        proc_columns(&conn),
        want_proc_columns(),
        "再升一號後工人主程序兩欄不見了"
    );
    let about: Vec<Option<String>> = conn
        .query_row(
            "SELECT purpose, about, risk_why, know, depth FROM jobs WHERE id = 1",
            [],
            |r| (0..5).map(|i| r.get(i)).collect(),
        )
        .unwrap();
    assert!(
        about.iter().all(Option::is_some),
        "整張重建後目標、說明那五欄沒搬過去：{about:?}"
    );
    // 同一批同一件再塞一列（照抄第 12 件、換個編號）會被唯一索引擋。
    let again = conn.execute(
        "INSERT INTO jobs (id, version, project, title, fingerprint, state, created_at, updated_at, \
         place, place_since, started, parent_job, parent_step, parent_run, parent_index) \
         SELECT 99, 1, project, title, fingerprint, state, created_at, updated_at, place, place_since, \
         started, parent_job, parent_step, parent_run, parent_index FROM jobs WHERE id = 12",
        [],
    );
    assert!(again.is_err(), "整張重建後同一批同一件塞得進第二列");
    let waits: i64 = conn
        .query_row("SELECT count(*) FROM job_waits", [], |r| r.get(0))
        .unwrap();
    let sample = std::fs::read_to_string(sample_path(n)).unwrap();
    assert_eq!(
        waits,
        i64::try_from(sample.matches("INSERT INTO \"job_waits\"").count()).unwrap()
    );
    assert!(waits > 0, "樣本裡沒有先後，這支驗不到先後還在");
    drop(conn);

    // 升完外鍵是開的：migrate 自己關了要再開。
    let mut conn = Connection::open(&db).unwrap();
    conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
    migrate(&mut conn, &steps).unwrap();
    let on: i64 = conn
        .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
        .unwrap();
    assert_eq!(on, 1, "升級完外鍵沒有再開");
    let dangling = conn.execute("INSERT INTO job_waits VALUES (100, 99)", []);
    assert!(dangling.is_err(), "指到不存在工作的先後寫進去了");
    println!("多加一號測試用的改版檔再升一次：第 {n} 版那 {count} 件都還在");
}

#[test]
fn a_migration_that_leaves_dangling_rows_is_rolled_back() {
    let dir = temp_dir("mig-dangling");
    let db = dir.join("foreman.db");
    let n = MIGRATIONS.len();
    load_sample_then_upgrade(&db, n, MIGRATIONS);
    let mut steps = MIGRATIONS.to_vec();
    // 最新的樣本裡第 9 件要等第 1 件：刪掉第 1 件，先後那一列就指不到了（舊版的樣本是第 2、4 件）。
    steps.push(("999_test_dangling", "DELETE FROM jobs WHERE id = 1;"));
    let mut conn = Connection::open(&db).unwrap();
    assert!(
        migrate(&mut conn, &steps).is_err(),
        "留下指不到的列卻升級成功"
    );
    assert_eq!(
        version(&conn).unwrap(),
        latest(MIGRATIONS),
        "失敗了版本卻動了"
    );
    let jobs: i64 = conn
        .query_row("SELECT count(*) FROM jobs WHERE id = 1", [], |r| r.get(0))
        .unwrap();
    assert_eq!(jobs, 1, "失敗的那一號沒有整筆退回");
}

#[test]
fn a_newer_file_is_refused_and_left_alone() {
    let dir = temp_dir("mig-too-new");
    let db = dir.join("foreman.db");
    {
        // 刻意不設 WAL：設了 WAL 檔頭就會變，守的是「判斷排在設 WAL 之前」。
        let mut conn = Connection::open(&db).unwrap();
        migrate(&mut conn, MIGRATIONS).unwrap();
        conn.pragma_update(None, "user_version", latest(MIGRATIONS) + 1)
            .unwrap();
    }
    let before = std::fs::read(&db).unwrap();
    let err = Writer::open(&db, clock()).err().unwrap();
    let want = StoreError::TooNew {
        file: latest(MIGRATIONS) + 1,
        program: latest(MIGRATIONS),
    };
    assert_eq!(err, want);
    println!("{err}");
    assert_eq!(
        std::fs::read(&db).unwrap(),
        before,
        "結構比程式新的檔被動了"
    );
    let mut conn = Connection::open(&db).unwrap();
    assert_eq!(migrate(&mut conn, MIGRATIONS), Err(want));
}

/// 第 15 版加的表與欄位還沒有程式寫：樣本用這幾句直接塞，每張新表一列、每個新欄位至少一列有值。
/// 之後哪一張有程式寫了，就拿掉那一句、改成在 `build_sample` 走程式。改 `jobs` 要把版本號加 1。
/// 換版與改版三張表（`job_switches`、`upgrades`、`upgrade_items`）早就有程式寫，但走一遍要發布新版、判斷、換過去，
/// 那條路由 `job_switch`、`job_upgrade` 兩支測試走；這裡只要每張表有一列，直接塞。
/// 剩下的事三張表同樣直接塞，走程式的由 `store_leftovers` 走。
/// 可能漏抓（`stall_misses`）也直接塞：走程式要多開一件做了 15 分鐘的 AI 格子再放棄，會動到上面每一版的件數與去處；
/// 走程式的由 `stall_talk` 走。
const FILL_UNWRITTEN: &str = "
UPDATE jobs SET version = version + 1, purpose = '待辦清單能帶走', about = '加一個匯出指令', issue = 412,
  risk_why = '只加一個指令、不動既有的', know = 'none', depth = 'deep' WHERE id = 1;
INSERT INTO projects VALUES ('p', '/work/p', 'https://github.com/o/p', 'main', 'scripts/check.sh', 1,
  '[{\"paths\":[\"web/\"],\"run\":[\"web\"]}]', 'failed', '{\"missing\":[\"測試有 1 個紅的\"]}', 2, '[\"web/\"]', 1, '/work/p-lessons.md', 'conventional', '[\"bin/\"]', '[\"hooks/\"]', 1, 1);
INSERT INTO grants VALUES (2, 'merge', 1, 'abc123', 'web', 2);
INSERT INTO snoozes VALUES (3, 9, 0, 2);
INSERT INTO priority VALUES (3, 2);
INSERT INTO seen VALUES (3, 2);
INSERT INTO prs VALUES (2, 233, 'https://github.com/o/p/pull/233', 'abc123', 'mergeable', 'abc123', 3, 'def456', 4,
  '[{\"sha\":\"fed987\",\"title\":\"補抽查用的商品照清單\"}]', 1, 1, 'abc123', 7, 0,
  '{\"from\":\"abc123\",\"at\":\"abc123\",\"main\":\"b0b0b0\",\"places\":[{\"path\":\"src/a.rs\",\"n\":2,\"lines\":14}]}', 'abc123', 1,
  '{\"files\":[\"hooks/gate.py\"],\"total\":1,\"pressed\":\"abc123\"}', 'abc123');
INSERT INTO accounts VALUES ('a@example.com', 2, 9, 'rejected', 2);
INSERT INTO account_usage VALUES ('a@example.com', 'five_hour', 23, 9);
INSERT INTO alerts (kind, subject, raw, since, cleared_at) VALUES ('account', 'a@example.com', 'rejected', 2, 9);
INSERT INTO reports (job_id, title, gist, body, at, seen_at) VALUES (5, '改版做完', '換了 2 件', '全文', 3, 4);
INSERT INTO chat (job_id, who, text, at, run, delivered_at) VALUES (2, 'you', '先做匯出', 2, 1, 3);
INSERT INTO held (job_id, slot, press, at, due_at, ended, ended_at) VALUES (15, 'question:1', '{\"button\":\"B12\"}', 3, 10003, 'sent', 10003);
INSERT INTO web_state VALUES (1, 1, 2, 3);
INSERT INTO leftover_lists VALUES (5, 1, 3);
INSERT INTO blocks VALUES (5, 'p', '店內配置頁', '都在改同一頁', 1, '示意圖說可以', 4);
INSERT INTO chores VALUES (5, 'p', '提示的錯字', '看的人會看錯', '照畫面改', 3, 4, 'open', NULL, NULL, '還沒開成一批：小修的步驟表還沒發布'),
  (6, 'p', '多一個空行', '難看', '拿掉', 3, 3, 'done', '工作 5 做完了', 4, NULL);
INSERT INTO chore_batches VALUES (5, 5, 'failed'), (5, 6, 'done');
INSERT INTO job_talks VALUES (5, 1, '談定：先做手機版', 4);
INSERT INTO conclusion_seen VALUES (5, 1, '可以', 4);
INSERT INTO results_seen VALUES (5, 4, 'web');
INSERT INTO results_start VALUES (1, 1);
INSERT INTO mainlines VALUES ('書店', 2);
INSERT INTO mainline_projects VALUES ('p', '書店');
INSERT INTO mainline_olds VALUES ('P1', '書店主線', '書店');
INSERT INTO said_sorted VALUES (5, 1, 1, 'talking', '手機版要不要先做', '我再想想', 'chat:1#0', 3, 4);
INSERT INTO mainline_settled (id, job_id, topic, key, body, at, over) VALUES (1, 5, '手機版', '手機版', '先做手機版', 4, NULL);
INSERT INTO mainline_settled (id, job_id, topic, key, body, at, over, board, source, said_at, fp, gone_at)
  VALUES (2, NULL, '排序', '排序', '照書名', 5, NULL, 'P1', '線 T12，2026-12-01，使用者原話「照書名」', 3, printf('%064d', 7), 6);
INSERT INTO spoken VALUES (1, 5, 'plan_approve', 'u1', '可以', 3, 4, 4), (2, 5, 'plan_return', 'u2', '首頁先不要動', 5, 6, NULL);
INSERT INTO settled_to VALUES (1, 5, 1, 1, 1, NULL, 4), (2, 5, 1, 1, NULL, '只有這件', 5);
INSERT INTO leftovers (job_id, run, n, what, why, kind, kind_why, advice, drop_as, by_job, doubt, state, became_job, how, said, actor, at, settled_at, yours, note, go, wait_job, look_on, looks, block_id, chore_id, same_as, other_project)
  VALUES (5, 1, 1, '示意圖要不要換成新的', '還是舊版面', 'you', '要選', '換', NULL, NULL, NULL, 'done', NULL, '換好了', '換', 'cli', 3, 4, 1, NULL, NULL, NULL, NULL, 0, 5, 5, 6, 'q'),
  (5, 1, 2, '提示的錯字', '看的人會看錯', 'drop', '工作 2 在改', '等它合併', 'taken', 2, '工作 2 現在沒在做', 'job', 2, NULL, NULL, 'program', 3, 4, 0, '要你選哪一種', 0, 4, '2026-12-24', 2, 5, NULL, NULL, NULL);
INSERT INTO pair_keys VALUES (printf('%064d', 3), 2, 9);
INSERT INTO press_days VALUES ('2026-12-09', 20, 1);
INSERT INTO job_switches (job_id, from_fp, to_fp, seen_before, seen_after, from_state, rows, how, why, actor, at)
  SELECT 5, fingerprint, fingerprint, 1, 2, state, '[]', 'move_on', '示範', 'cli', 2 FROM jobs WHERE id = 5;
INSERT INTO upgrades (job_id, table_name, to_version, at, skipped)
  VALUES (5, 'walk', 1, 2, '[{\"job\":9,\"title\":\"暫停\",\"raw\":\"讀不懂\"}]');
INSERT INTO upgrade_items (upgrade, target, from_version, from_fp, listed, outcome, kept_by_you)
  SELECT 5, 8, 1, fingerprint, state, 'kept', 1 FROM jobs WHERE id = 8;
INSERT INTO digest_jobs VALUES (1, '2026-12-09', 'a', 'https://example.com/plugin', '一句話：可以直接裝外掛', 1);
INSERT INTO plan_looks VALUES (2, 'review', '會刪資料', NULL, 2);
INSERT INTO prevent_items (title, make, scope, again, proposal, state, rev, decided_at, actor, by_editor, said, text, rule_at, project, became_job, must, proof)
  VALUES ('測試拿秒數判斷', 'check', 'project', '新寫的測試', '寫了就紅', 'closed', 4, 5, 'cli', 1, '做成檢查', NULL, NULL, 'p', 5, '放壞例子會紅', '放了，紅了');
INSERT INTO prevent_items (title, make, scope, again, proposal, state, waiting_since, note, text, rule_at, merged_into)
  VALUES ('沒跑過就說過', 'rule', 'all', '每次交結果', '沒跑過就寫沒跑過', 'open', 6, '做過之後又發生', '沒跑過就寫沒跑過', 'all', 1);
INSERT INTO prevent_seen (item_id, job_id, from_code, project, at, title, happened, again, proposal, make, scope, evidence)
  VALUES (1, 5, NULL, 'p', 4, '測試拿秒數判斷', '機器一忙就紅', '新寫的測試', '寫了就紅', 'check', 'project', '[{\"kind\":\"words\",\"say\":\"那次的紀錄\"}]'),
  (1, NULL, 'C987', NULL, 3, '測試拿秒數判斷', '等 5 秒寫死', '新寫的測試', '寫了就紅', 'check', 'project', '[]');
UPDATE jobs SET version = version + 1, came_from = 5 WHERE id = 14;
UPDATE runs SET doing = '跑測試' WHERE job_id = 2 AND run = 1;
UPDATE runs SET retry = '{\"format\":1,\"action\":\"merge\",\"attempt\":2,\"since\":1,\"next_at\":2,\"give_up_at\":3,\"raw\":\"gh: HTTP 502\"}' WHERE job_id = 2 AND run = 1;
UPDATE tidies SET state = 'retry', detail = '連不上', tries = 2, failing_since = 1, next_at = 4 WHERE job_id = 6;
INSERT INTO code_loans VALUES (2, 1, 'talk-a', 2, 1, NULL, 3, 'handed_back', '按鈕字改短', 4),
  (2, 2, 'talk-b', 4, 0, 5, NULL, NULL, NULL, NULL);
INSERT INTO subprojects VALUES ('p', '後台', 0), ('p', '本體', 2);
INSERT INTO subproject_rules VALUES ('p', 'scope', 'admin-*', '後台'), ('p', 'project', 'q', '本體');
UPDATE jobs SET version = version + 1, sub = '後台' WHERE id = 1;
UPDATE checkups SET why = '連不上 AI 伺服器（連線斷了）', tries = 1, next_at = 5 WHERE job_id = 14;
INSERT INTO checkups (job_id, run, ran, state, why, at, started_at, tries, fault)
  VALUES (5, 10, 1, 'gave_up', '查超過 20 分鐘', 3, 3, 1, 'own'),
  (5, 11, 1, 'gave_up', '停下 30 分鐘還沒派出去', 3, NULL, 0, 'outside'),
  (5, 12, 1, 'gave_up', '舊版記的', 3, 3, 0, NULL);
INSERT INTO settled_wait VALUES (2, 1, '[]', '{}', 3, 2, 3, NULL),
  (2, 2, '[]', '{}', 5, 4, NULL, NULL);
INSERT INTO stall_misses VALUES (6, 1, 5, 'cancelled', 1200000, 300000);
INSERT INTO own_off VALUES (3, 4);
";

/// 七種狀態（存得下來的六種加被停掉）各一件，外加一件不在本週、存著的「該走下一格」、一件暫停的、
/// 一件還沒決定時放棄的、一件併進做完那件的、等子工作那件開出的兩件子工作，用 `Handle` 真的走出來，存在 `db`；還沒有程式寫的表另外直接塞（`FILL_UNWRITTEN`）；回最新一版的樣本內容（每張表每一列一句 INSERT）。
fn build_sample(db: &Path) -> String {
    {
        let writer = Writer::open(db, clock()).unwrap();
        let h = writer.handle();
        let open = |new: NewJob| h.open_job(new).unwrap();
        let go = |job, event, actor| {
            send(&h, job, event, actor).unwrap();
        };
        let shelve = |job, shelf| {
            move_to(&h, job, Move::To(shelf), Actor::Program).unwrap();
        };
        let p = Actor::Program;
        let none = || Some(Vec::new());

        open(walk_job("等開始", true));

        // 最早時間已經過了才開得出來就在跑（要等的沒好、時間沒到的只記按過開始）。
        open(NewJob {
            not_before: Some(NOW - 3_600_000),
            ..started_walk_job("某格在跑", true)
        });

        let job = open(NewJob {
            moved_from: Words::new("C123"),
            ..started_walk_job("等你", true)
        });
        // 這件的第一格連文字、短句、示意圖一起交；查過黑話沒有那欄是空的（這份表沒有查詞的格子）。
        let said = Said::Gave(Gave {
            texts: vec![("plan".to_string(), "# 計畫".to_string())],
            lines: vec![("how".to_string(), serde_json::json!(["加指令", "加測試"]))],
            mockups: vec![Image {
                name: "a.png".to_string(),
                sha: "1".repeat(64),
                w: 1000,
                h: 800,
            }],
            mockup_n: None,
            leftovers: None,
            prevent: None,
            chores_done: Vec::new(),
            chores_skipped: Vec::new(),
            start_check: None,
            questions: Vec::new(),
            judged: None,
            sorted: Vec::new(),
            settled: Vec::new(),
        });
        h.apply(Act {
            said: Some(said),
            ..Act::new(job, passed(1, none()), p)
        })
        .unwrap();

        let job = open(started_walk_job("等子工作", true));
        go(job, passed(1, Some(vec![child("子一"), child("子二")])), p);
        go(job, Event::Approve { run: 2 }, Actor::Web { seen: 2 });

        let job = open(started_walk_job("做完", false));
        go(job, passed(1, none()), p);
        go(job, Event::Approve { run: 2 }, Actor::Web { seen: 2 });
        go(job, passed(3, None), p);

        let job = open(NewJob {
            snapshot: snapshot_of(WALK, "另一份提示詞"),
            ..started_walk_job("取消", true)
        });
        drop_job(&h, job, "不做了", Actor::Cli { seen: 1 }).unwrap();

        let job = open(started_walk_job("被停掉", true));
        shelve(job, Shelf::Later);

        let job = open(started_walk_job("以後才走下一格", true));
        go(job, passed(1, none()), p);
        shelve(job, Shelf::Later);
        go(job, Event::Approve { run: 2 }, Actor::Web { seen: 3 });

        // 先後掛在還沒開始的這件（要等的還沒好）。
        let job = open(NewJob {
            opening: Opening::Undecided,
            after: vec![1, 2],
            ..walk_job("暫停", true)
        });
        shelve(job, Shelf::Paused);

        // 在跑的那件借給一個工人，讓樣本裡有記帳欄有值的列。
        let lent = h
            .ledger(LedgerAct {
                job: 2,
                run: 1,
                write: Ledger::Lend {
                    worker: "foreman-sample-j2-r1.service".to_string(),
                    lease_until: NOW + 60_000,
                    proc: Some(SAMPLE_PROC),
                },
            })
            .unwrap();
        assert!(lent, "樣本裡在跑的那件借不出去");

        // 前後的空白存進去前拿掉。
        let job = open(walk_job("放棄", true));
        drop_job(&h, job, " 跟別件重複\u{3000}", Actor::Web { seen: 1 }).unwrap();

        let job = open(walk_job("併進", true));
        move_to(&h, job, Move::MergeInto { into: 5 }, Actor::Web { seen: 1 }).unwrap();

        // 第 4 件（等子工作）真的開出兩件子工作，讓樣本裡有批次兩欄有值的列。子工作開出來就在跑。
        let effect = Reader::open(db)
            .unwrap()
            .open_effects()
            .unwrap()
            .into_iter()
            .find(|e| e.job == 4 && matches!(e.effect, Ok(Effect::OpenChildren { .. })))
            .expect("第 4 件沒有開子工作那一筆")
            .id;
        let kid = |title: &str| NewChild {
            title: Words::new(title).unwrap(),
            snapshot: snapshot_of(WALK, "子工作的提示詞"),
            given: walk_job("", true).given,
        };
        let opened = h
            .open_children(OpenChildren {
                effect,
                parent: 4,
                run: 3,
                children: vec![kid("子一"), kid("子二")],
            })
            .unwrap();
        assert_eq!(opened, Opened::Opened(vec![12, 13]), "樣本的子工作沒開好");

        // 第 14 件：跑檢查那格停下（同一個測試第二次不穩），檢查結果跟停下同一筆寫進 checks（第 17 版起有程式寫）。
        let job = open(started_walk_job("檢查停下", true));
        let checks = Said::Checks(CheckSaid {
            place: "local",
            total: 12,
            red: Vec::new(),
            skipped: vec!["t_skip".to_string()],
            flaky: vec!["t_flaky".to_string(), "t_flaky".to_string()],
            first_red: Some("t_flaky 逾時".to_string()),
            head: Some("abc123".to_string()),
            full: Some(true),
            script_changed: Some(false),
            outcome: Some("stopped".to_string()),
            // 第 56 版起：腳本留給 GitHub 的關名。
            left_to: Some(vec!["rust (1)".to_string()]),
        });
        let reason = "t_flaky 這件工作第二次時好時壞".to_string();
        h.apply(Act {
            said: Some(checks),
            ..Act::new(job, Event::Broken { run: 1, reason }, p)
        })
        .unwrap();

        // 第 15 件：AI 問了三題（題目表有程式寫之後改走程式）：第一題人選了，第二題按了〔再討論〕、還在等，
        // 第三題只差一個選擇、交出來就照建議答掉（第 83 版起）。
        let job = open(started_walk_job("問了題", true));
        let option = |key: &str, text: &str, outcome: &str, recommended| SaidOption {
            key: key.to_string(),
            text: text.to_string(),
            outcome: outcome.to_string(),
            recommended,
            goes: None,
        };
        let ask = |text: &str, context: Option<&str>, undoable, needs_you| SaidQuestion {
            text: text.to_string(),
            context: context.map(str::to_string),
            options: vec![
                option("csv", "CSV", "Excel 打得開", true),
                option("json", "JSON", "程式好讀", false),
            ],
            default: "csv".to_string(),
            due_hours: 24,
            undoable,
            needs_you,
            why: None,
            redo: None,
        };
        let asked = Said::Gave(Gave {
            lines: vec![("asks".to_string(), serde_json::json!("匯出前要問兩件事"))],
            questions: vec![
                ask("匯出成哪種格式？", Some("兩種都做得到"), true, Some(true)),
                ask("已完成的要不要一起匯出？", None, false, None),
                ask("檔名要不要帶日期？", None, true, Some(false)),
            ],
            ..Gave::default()
        });
        h.apply(Act {
            said: Some(asked),
            ..Act::new(job, Event::Asked { run: 1, count: 3 }, p)
        })
        .unwrap();
        h.question(QuestionWrite::Answer(Answer {
            job,
            question: 1,
            key: "json".to_string(),
            how: AnswerHow::Chosen(By::Web),
            text: Some("匯出成哪種格式？".to_string()),
        }))
        .unwrap();
        h.question(QuestionWrite::Rediscuss {
            job,
            question: 2,
            on: true,
        })
        .unwrap();

        // 最後才發布：發布之後同名的表開工作要等於登記的版本，上面「取消」那件用的是另一份提示詞。
        let publish = |prompt: &str, trial: bool, why: &str, by: By| {
            h.publish_table(
                Publish {
                    snapshot: snapshot_of(WALK, prompt),
                    trial,
                    why: Words::new(why).unwrap(),
                },
                by,
            )
            .unwrap()
        };
        publish("做一件事", false, "第一版", By::Cli);
        publish("試用的提示詞", true, "試新提示詞", By::Cli);
        h.drop_trial(
            DropTrial {
                name: "walk".to_string(),
                why: Words::new("不試了").unwrap(),
            },
            By::Web,
        )
        .unwrap();
        // 產出資料夾：巡查第一次放產出時記的那一筆。
        let write = Ledger::OutputDir {
            dir: "/work/out/2".to_string(),
        };
        h.ledger(LedgerAct {
            job: 2,
            run: 1,
            write,
        })
        .unwrap();
        // 產出資料夾裡放好的檔（第 59 版起）：使用者改過原名那份，AI 重交的另存成 -2。
        let write = Ledger::OutputFiles {
            files: vec![
                PlacedFile {
                    name: "回覆草稿.md".to_string(),
                    base: "回覆草稿.md".to_string(),
                    n: 1,
                    size: 120,
                    mtime_us: 1_796_774_400_000_000,
                },
                PlacedFile {
                    name: "回覆草稿-2.md".to_string(),
                    base: "回覆草稿.md".to_string(),
                    n: 2,
                    size: 98,
                    mtime_us: 1_796_774_460_000_000,
                },
            ],
        };
        h.ledger(LedgerAct {
            job: 2,
            run: 1,
            write,
        })
        .unwrap();
        // 各專案的產出放哪（第 60 版起）：一個設了又改、一個設了又清掉。
        h.project_outputs("p", Some("/work/old-outputs")).unwrap();
        h.project_outputs("p", Some("/work/p-outputs")).unwrap();
        h.project_outputs("不分專案", Some("/work/x")).unwrap();
        h.project_outputs("不分專案", None).unwrap();
        // 產出資料夾搬家（第 64 版起）：記新位置，舊位置記進 was。要搬的工作不能有還沒結束的執行，
        // 所以用沒開始過的工作 1（工作 2 有在跑的執行，會回 Running）。
        let write = Ledger::OutputDir {
            dir: "/work/out/1".to_string(),
        };
        h.ledger(LedgerAct {
            job: 1,
            run: 1,
            write,
        })
        .unwrap();
        let moved = h.move_outputs(OutputsMove {
            job: 1,
            from: "/work/out/1".to_string(),
            to: "/work/p-outputs/lines/C1-搬過來".to_string(),
            was: Some("/work/out/1".to_string()),
        });
        assert_eq!(moved.unwrap(), OutputsMoved::Done);
        // 看 AI 有沒有卡住（第 68 版起）：在跑那件響過一次、看完判卡住了，又響一次還在等派。
        {
            use foreman::store::stall::{Key, Ring, StallWrite, State};
            use foreman::worker::stall::Look;
            let key = |mark| Key {
                job: 2,
                run: 1,
                ring: Ring::Quiet,
                mark,
            };
            let first = key(NOW - 40 * 60_000);
            let set = |state, look: Option<Look>| StallWrite::Set {
                key: first,
                state,
                look,
                found: look.map(|_| "等鎖的指令一直沒回".to_string()),
                advice: look.map(|_| "停掉重做".to_string()),
                why: None,
                no_fault: false,
                now: NOW,
            };
            h.stall(StallWrite::Queue {
                key: first,
                now: NOW,
                detail: None,
            })
            .unwrap();
            h.stall(set(State::Running, None)).unwrap();
            h.stall(set(State::Done, Some(Look::Stuck))).unwrap();
            let again = key(NOW - 10 * 60_000);
            h.stall(StallWrite::Queue {
                key: again,
                now: NOW,
                detail: None,
            })
            .unwrap();
            // 第 76 版起多一欄細節：同一個動作同樣的結果滿 6 次，排了一列還在等派。
            let repeat = Key {
                ring: Ring::Repeat,
                ..key(NOW - 5 * 60_000)
            };
            h.stall(StallWrite::Queue {
                key: repeat,
                now: NOW,
                detail: Some(
                    "同一個動作、同樣的結果出現了 6 次，最近一次在 12-31 10:53:41。\
                     動作：Bash cargo test。回來的開頭：「test result: FAILED」"
                        .to_string(),
                ),
            })
            .unwrap();
        }
        // 截止日（第 71 版起）：工作 1 填了又改，留兩列，最新那列算數。改截止日不加版本號，兩次比的是同一個。
        let seen = readable(Reader::open(db).unwrap().job(1).unwrap().unwrap())
            .row
            .version;
        for (due, why) in [
            ("2027-01-08", "1/8 Mac 要到手"),
            ("2027-01-15", "Mac 晚一週到"),
        ] {
            h.set_due(DueAct {
                job: 1,
                due: Some(due.to_string()),
                why: Words::new(why).unwrap(),
                seen,
                editor: false,
            })
            .unwrap();
        }
        // 對話（第 20 版起有程式寫）：在跑那件你說一句、AI 讀到了，AI 說了一段、在做什麼記上。
        h.mark(MarkAct::Say {
            job: 2,
            text: "欄位順序照畫面上的".to_string(),
            now: NOW,
        })
        .unwrap();
        let chat = RunChat {
            run: 1,
            heard: vec![Heard { id: 1, at: NOW }],
            said: vec![AiSaid {
                n: 1,
                at: NOW,
                text: "收到，欄位順序改成照畫面".to_string(),
            }],
            doing: Some("收到，欄位順序改成照畫面".to_string()),
            // 被擋下的動作（第 21 版起有程式寫）。
            denied: vec![Denied {
                n: 2,
                at: NOW,
                tool: "Bash".to_string(),
                what: "gh pr merge 4".to_string(),
                layer: "list".to_string(),
                by: None,
                rule: Some("demo-merge".to_string()),
                why: Some("合併由控制程式在使用者按〔合併〕後做".to_string()),
                agent: Some("a1b2".to_string()),
            }],
            // 派過的小幫手（第 41 版起有程式寫）。
            helpers: vec![HelperNote {
                nth: 1,
                kind: "Explore".to_string(),
                what: "找誰用到匯出指令".to_string(),
                started_at: Some(NOW),
                end: Some(HelperEnd {
                    at: NOW,
                    from: "line".to_string(),
                    status: Some("completed".to_string()),
                    reported: Some(true),
                    tools: Some(14),
                    ms: Some(192_000),
                }),
            }],
        };
        h.ledger(LedgerAct {
            job: 2,
            run: 1,
            write: Ledger::Chat(chat),
        })
        .unwrap();
        // 放著等、自己開始的開關、7 天用量（第 47 版）：暫停那件等外部。
        let seen = readable(Reader::open(db).unwrap().job(9).unwrap().unwrap())
            .row
            .version;
        h.wait(WaitWrite::Set {
            job: 9,
            seen,
            on: WaitOn::Outside("設備到貨".to_string()),
        })
        .unwrap();
        h.pace(PaceWrite::IgnorePace(true)).unwrap();
        h.pace(PaceWrite::Read {
            account: "a@example.com".to_string(),
            used: 30.0,
            expected: Some(41.6),
            read_at: NOW,
        })
        .unwrap();
        // 記下的事（第 78 版）：記兩句，一句劃掉、一句劃掉又拿回來。
        let note = |w| match h.note(w).unwrap() {
            NoteDone::Done(id) => id,
            NoteDone::Refused(why) => panic!("記下的事不收：{why}"),
        };
        let add = |text: &str| NoteWrite::Add {
            text: text.to_string(),
            project: None,
            by: By::Web,
        };
        let (kept, gone) = (note(add("匯出也要能選欄位")), note(add("清單字太小")));
        for id in [kept, gone] {
            let why = "你在網頁按了〔劃掉〕".to_string();
            note(NoteWrite::Drop {
                note: id,
                why,
                by: By::Web,
            });
        }
        note(NoteWrite::Restore {
            note: kept,
            by: By::Cli,
        });
        // 實際用的模型（第 22 版起有）：在跑那件記一次。
        let write = Ledger::Model {
            model: "claude-opus-5-6".to_string(),
            asked: Some("opus".to_string()),
        };
        h.ledger(LedgerAct {
            job: 2,
            run: 1,
            write,
        })
        .unwrap();
        // 編號（第 48 版）：常駐程式打開發號，沒有舊看板時從 1 編起。
        h.number_jobs(None).unwrap();
    }
    let conn = Connection::open(db).unwrap();
    conn.execute_batch(FILL_UNWRITTEN).unwrap();
    let statuses: Vec<String> = conn
        .prepare("SELECT status FROM jobs ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let want = [
        Status::Pending,
        Status::Running { step: 0, run: 1 },
        Status::WaitingYou {
            step: 1,
            run: 2,
            why: foreman_core::decide::Why::Gate,
        },
        Status::WaitingChildren {
            step: 2,
            run: 3,
            open: false,
        },
        Status::Done,
        Status::Cancelled,
        Status::Halted { step: 0 },
        Status::Ready { step: 2 },
        Status::Pending,
        Status::Cancelled,
        Status::Cancelled,
        Status::Running { step: 0, run: 1 },
        Status::Running { step: 0, run: 1 },
        Status::WaitingYou {
            step: 0,
            run: 1,
            why: foreman_core::decide::Why::Broken {
                reason: String::new(),
                doubt: None,
            },
        },
        Status::Running { step: 0, run: 1 },
    ]
    .map(|s| {
        serde_json::to_value(s).unwrap()["kind"]
            .as_str()
            .unwrap()
            .to_string()
    });
    assert_eq!(statuses, want, "樣本沒走到該到的狀態");
    assert_eq!(
        places(&conn),
        want_places(MIGRATIONS.len()),
        "樣本的去處不對"
    );
    assert_eq!(
        drop_columns(&conn),
        want_drop_columns(),
        "樣本的放棄原因、被併進哪件不對"
    );
    assert_eq!(
        batch_columns(&conn),
        want_batch_columns(),
        "樣本的子工作不對"
    );
    assert_eq!(
        proc_columns(&conn),
        want_proc_columns(),
        "樣本借出那一列的主程序不對"
    );
    assert_eq!(publishes(&conn), want_publishes(), "樣本的步驟表登記不對");
    let mut out = format!(
        "-- 資料檔第 {} 版的樣本資料：七種狀態各一件加兩件不在本週的、放棄與併進各一件、等子工作那件開的兩件子工作、發布過的步驟表，真的走出來的；還沒有程式寫的表各直接塞一列。由 store_migrations 的 write_sample_for_latest 產生，不要手改。\n",
        MIGRATIONS.len()
    );
    // 照建表的先後（重建過的表排在重建那時）：只有指到前面的表，照這個順序塞不會被外鍵擋。
    // `blocks`、`chores` 排最前面：`leftovers` 建得比它們早，指它們的那兩欄是後來加的；它們自己不指別的表。
    // `jobs` 第 45 版整張重建、排到最後，幾乎每張表都指它：拉回 `snapshots` 後面。
    // `mainline_settled` 第 81 版整張重建，`settled_to` 指它、它只指 `jobs`：排在 `jobs` 後面。
    let tables: Vec<String> = conn
        .prepare(
            "SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%' \
             ORDER BY CASE name WHEN 'blocks' THEN 0 WHEN 'chores' THEN 0 WHEN 'snapshots' THEN 1 WHEN 'jobs' THEN 2 \
             WHEN 'mainline_settled' THEN 3 ELSE 4 END, rowid",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    for table in &tables {
        // pragma_table_info 不列算出來的欄位（那幾欄也寫不進去）。
        let columns: Vec<String> = conn
            .prepare("SELECT name FROM pragma_table_info(?1) ORDER BY cid")
            .unwrap()
            .query_map([table], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let names = columns
            .iter()
            .map(|c| format!("\"{c}\""))
            .collect::<Vec<_>>();
        let values = columns
            .iter()
            .map(|c| format!("quote(\"{c}\")"))
            .collect::<Vec<_>>();
        let sql = format!(
            "SELECT {} FROM \"{table}\" ORDER BY {}",
            values.join(" || ', ' || "),
            names.join(", ")
        );
        let mut stmt = conn.prepare(&sql).unwrap();
        let rows: Vec<String> = stmt
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert!(
            !rows.is_empty(),
            "樣本裡 {table} 一列都沒有：在 build_sample 走程式寫一列，還沒有程式寫的加進 FILL_UNWRITTEN"
        );
        for row in rows {
            out.push_str(&format!(
                "INSERT INTO \"{table}\" ({}) VALUES ({row});\n",
                names.join(", ")
            ));
        }
    }
    out
}

#[test]
#[ignore = "手動跑：最新那一版的樣本資料不在時產生它"]
fn write_sample_for_latest() {
    let path = sample_path(MIGRATIONS.len());
    if path.exists() {
        println!("{} 已經在，不動它（要重產先刪掉）", path.display());
        return;
    }
    let dir = temp_dir("mig-write-sample");
    let sample = build_sample(&dir.join("foreman.db"));
    std::fs::write(&path, sample).unwrap();
    println!("寫好 {}", path.display());
}

#[test]
fn latest_sample_is_not_stale() {
    let path = sample_path(MIGRATIONS.len());
    let Ok(stored) = std::fs::read_to_string(&path) else {
        panic!(
            "最新一版沒有樣本資料（{}）。產生它：{REGENERATE}",
            path.display()
        );
    };
    let dir = temp_dir("mig-stale");
    let fresh = build_sample(&dir.join("foreman.db"));
    assert!(
        stored == fresh,
        "{} 跟現在的程式產生的不一樣。先刪掉它，再跑：{REGENERATE}",
        path.display()
    );
}

/// 第 44 版多一張 `plan_looks`：第 43 版的工作升上來還在，一件都沒有標「計畫要使用者本人看」。
#[test]
fn old_jobs_are_not_marked_for_the_user() {
    let db = temp_dir("mig-plan-looks").join("foreman.db");
    load_sample_then_upgrade(&db, 43, MIGRATIONS);
    let c = Connection::open(&db).unwrap();
    let count = |t: &str| -> i64 {
        c.query_row(&format!("SELECT count(*) FROM {t}"), [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(count("plan_looks"), 0);
    assert!(count("jobs") > 0);
    assert_eq!(Reader::open(&db).unwrap().plan_mark(1).unwrap(), None);
}

/// 第 46 版多一欄工作類型：第 45 版的工作每件每一欄照舊、讀得回來，類型是空的（不補猜的）。
#[test]
fn old_jobs_keep_everything_and_have_no_type() {
    let db = temp_dir("mig-work-type").join("foreman.db");
    load_sample_then_upgrade(&db, 45, &MIGRATIONS[..45]);
    let mut conn = Connection::open(&db).unwrap();
    let (jobs, rest) = (dump(&conn, JOBS), dump(&conn, REST));
    migrate(&mut conn, &MIGRATIONS[..46]).unwrap();
    let after = dump(&conn, JOBS);
    assert_eq!(after.len(), jobs.len());
    for (new, old) in after.iter().zip(&jobs) {
        let old = old.strip_suffix(']').unwrap();
        assert_eq!(*new, format!("{old}, Null]"));
    }
    assert_eq!(dump(&conn, REST), rest);
    migrate(&mut conn, MIGRATIONS).unwrap();
    drop(conn);
    let mut status = std::collections::BTreeSet::new();
    for read in Reader::open(&db).unwrap().jobs().unwrap() {
        if let foreman::store::Read::Ok(r) = read {
            assert_eq!(r.row.work_type, None);
            status.insert(
                format!("{:?}", r.row.job.status)
                    .chars()
                    .take(7)
                    .collect::<String>(),
            );
        }
    }
    // 在跑、停著、做完的都在樣本裡。
    assert!(
        ["Running", "Waiting", "Done"]
            .iter()
            .all(|s| status.contains(*s)),
        "{status:?}"
    );
}

/// 第 47 版（在等什麼、開關、用量、從哪件來）：第 46 版的工作每件每一欄照舊，來源是空的，三張新表都是空的；
/// 原本的表、索引、觸發器一個不變。
#[test]
fn old_jobs_wait_for_nothing_and_came_from_nowhere() {
    let db = temp_dir("mig-work-panel").join("foreman.db");
    load_sample_then_upgrade(&db, 46, &MIGRATIONS[..46]);
    let mut conn = Connection::open(&db).unwrap();
    let (jobs, rest) = (dump(&conn, JOBS), dump(&conn, REST));
    migrate(&mut conn, &MIGRATIONS[..47]).unwrap();
    let after = dump(&conn, JOBS);
    assert_eq!(after.len(), jobs.len());
    for (new, old) in after.iter().zip(&jobs) {
        let old = old.strip_suffix(']').unwrap();
        assert_eq!(*new, format!("{old}, Null]"));
    }
    let now = dump(&conn, REST);
    assert!(rest.iter().all(|r| now.contains(r)), "原本的結構被動了");
    for table in ["waits", "switches", "account_pace"] {
        assert!(dump(&conn, &format!("SELECT * FROM {table}")).is_empty());
    }
}

/// 升級前說的話不用分（不然正在做的工作換版後突然合不了），升級後說的要。
#[test]
fn only_what_you_say_after_the_upgrade_must_be_sorted() {
    let db = temp_dir("mig-must-sort").join("foreman.db");
    load_sample_then_upgrade(&db, 52, &MIGRATIONS[..52]);
    let mut conn = Connection::open(&db).unwrap();
    let say = |conn: &Connection, text: &str| {
        let sql = "INSERT INTO chat (job_id, who, text, at) VALUES (3, 'you', ?1, 5)";
        conn.execute(sql, [text]).unwrap();
    };
    say(&conn, "升級前");
    migrate(&mut conn, MIGRATIONS).unwrap();
    say(&conn, "升級後");
    let sql = "SELECT text, must_sort FROM chat WHERE text LIKE '升級%' ORDER BY id";
    let want = [("升級前", 0), ("升級後", 1)].map(|(t, n)| format!("[Text({t:?}), Integer({n})]"));
    assert_eq!(dump(&conn, sql), want);
    let old = "SELECT count(*) FROM chat WHERE must_sort = 1";
    assert_eq!(dump(&conn, old), ["[Integer(1)]"]);
}

/// 停在第 44 版、放了樣本的資料檔；號碼往後撥 7，跟最大的編號不一樣，才看得出有沒有搬過去。
fn at_44(tag: &str) -> Connection {
    let db = temp_dir(tag).join("foreman.db");
    load_sample_then_upgrade(&db, 44, &MIGRATIONS[..44]);
    let conn = Connection::open(&db).unwrap();
    conn.execute(
        "UPDATE sqlite_sequence SET seq = seq + 7 WHERE name = 'jobs'",
        [],
    )
    .unwrap();
    conn
}

/// 一句查詢的每一列，每一欄連型別都印出來。
fn dump(conn: &Connection, sql: &str) -> Vec<String> {
    let mut stmt = conn.prepare(sql).unwrap();
    let n = stmt.column_count();
    let rows = stmt.query_map([], |r| {
        let cells: Result<Vec<rusqlite::types::Value>, _> = (0..n).map(|i| r.get(i)).collect();
        Ok(format!("{:?}", cells?))
    });
    rows.unwrap().collect::<Result<_, _>>().unwrap()
}

const JOBS: &str = "SELECT * FROM jobs ORDER BY id";
const REST: &str = "SELECT type, name, tbl_name, sql FROM sqlite_master \
     WHERE NOT (type = 'table' AND name = 'jobs') ORDER BY type, name";
const SEQ: &str = "SELECT name, seq FROM sqlite_sequence ORDER BY name";

/// `jobs` 的定義，拿掉註解與空白：加欄位時接上去的跟整張寫的，排法不同、內容一樣。
fn jobs_sql(conn: &Connection) -> String {
    let sql: String = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'jobs'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let bare = sql.lines().map(|l| l.split("--").next().unwrap());
    bare.collect::<String>()
        .split_whitespace()
        .collect::<String>()
        .replacen("\"jobs\"", "jobs", 1)
}

/// 第 45 版重建 `jobs`：每件每一欄、號碼、別的表、七個觸發器與三個索引都跟原本一樣，只有「上面那件的編號」那條檢查變了。
/// 改版檔漏建一個觸發器或索引、漏搬一欄、沒搬號碼，這支會紅。
#[test]
fn rebuilding_jobs_changes_one_check_only() {
    let mut conn = at_44("mig-parent-any");
    let (jobs, rest, seq) = (dump(&conn, JOBS), dump(&conn, REST), dump(&conn, SEQ));
    let sql = jobs_sql(&conn);
    assert!(jobs.len() > 10, "樣本只有 {} 件", jobs.len());
    migrate(&mut conn, &MIGRATIONS[..45]).unwrap();
    assert_eq!(dump(&conn, JOBS), jobs);
    assert_eq!(dump(&conn, REST), rest);
    assert_eq!(dump(&conn, SEQ), seq);
    let (old, new) = ("CHECK(parent_job<id)", "CHECK(parent_job<>id)");
    assert_eq!(sql.matches(old).count(), 1);
    assert_eq!(jobs_sql(&conn), sql.replace(old, new));

    // 上面那件的編號可以比較大，還是不能是自己。
    let put = |parent: i64| {
        let sql = "UPDATE jobs SET parent_job = ?1, version = version + 1 WHERE id = 1";
        conn.execute(sql, [parent])
    };
    assert_eq!(put(5), Ok(1));
    let own = put(1).unwrap_err().to_string();
    assert!(own.contains("CHECK constraint failed"), "{own}");
}

/// 第 81 版重建 `mainline_settled`：第 80 版的每一列每一欄照搬、新欄位是空的，`settled_to` 照舊指得到、號碼接著數；
/// 從舊看板抄來的（沒有工作）收得下，兩邊欄位混寫的不收。漏搬一欄、搬錯欄位、檢查條件寫反，這支會紅。
#[test]
fn rebuilding_settled_keeps_every_row_and_takes_board_rows() {
    let db = temp_dir("mig-settled-board").join("foreman.db");
    load_sample_then_upgrade(&db, 80, &MIGRATIONS[..80]);
    let mut conn = Connection::open(&db).unwrap();
    // 樣本只有一列、`over` 空、主題與鍵一樣：多塞一列，漏搬 `over`、主題與鍵對調才看得出來。
    let sql = "INSERT INTO mainline_settled (id, job_id, topic, key, body, at, over) \
         VALUES (7, 5, '**手機版**', '手機版', '手機版改成平板也要', 8, 1)";
    conn.execute(sql, []).unwrap();
    const OLD: &str =
        "SELECT id, job_id, topic, key, body, at, over FROM mainline_settled ORDER BY id";
    const TO: &str = "SELECT * FROM settled_to ORDER BY id";
    let (old, to) = (dump(&conn, OLD), dump(&conn, TO));
    assert!(!old.is_empty() && !to.is_empty(), "樣本沒有定案");
    migrate(&mut conn, &MIGRATIONS[..81]).unwrap();
    assert_eq!(dump(&conn, OLD), old);
    assert_eq!(dump(&conn, TO), to);
    let blank = "SELECT count(*) FROM mainline_settled WHERE board IS NOT NULL OR source IS NOT NULL \
         OR said_at IS NOT NULL OR fp IS NOT NULL OR gone_at IS NOT NULL OR under IS NOT NULL";
    assert_eq!(
        conn.query_row(blank, [], |r| r.get::<_, i64>(0)).unwrap(),
        0
    );
    let joined = "SELECT count(*) FROM settled_to t JOIN mainline_settled m ON m.id = t.settled";
    let joined: i64 = conn.query_row(joined, [], |r| r.get(0)).unwrap();
    assert!(joined > 0, "settled_to 指不到重建後的表");

    let put = |job: Option<i64>, board: Option<&str>, source: Option<&str>, fp: Option<&str>| {
        let sql = "INSERT INTO mainline_settled (job_id, topic, key, body, at, board, source, fp) \
             VALUES (?1, '排序', '排序', '照書名', 9, ?2, ?3, ?4)";
        conn.execute(sql, rusqlite::params![job, board, source, fp])
    };
    assert_eq!(put(None, Some("P7"), Some("線 T12"), Some("a")), Ok(1));
    let id: i64 = conn
        .query_row("SELECT max(id) FROM mainline_settled", [], |r| r.get(0))
        .unwrap();
    assert!(id > 7, "號碼接著數");
    for (job, board, source, fp, why) in [
        (
            None,
            Some("P7"),
            Some("線 T12"),
            Some("a"),
            "同一個代號同一個指紋",
        ),
        (None, None, None, None, "沒有工作也沒有代號"),
        (
            Some(5),
            Some("P7"),
            Some("線 T12"),
            Some("b"),
            "有工作又有代號",
        ),
        (None, Some("P7"), None, Some("c"), "抄來的沒有出處"),
        (Some(5), None, Some("線 T12"), None, "foreman 寫的有出處"),
    ] {
        let e = put(job, board, source, fp);
        assert!(e.is_err(), "{why}：不該收");
    }
    let sql = "UPDATE mainline_settled SET under = 1 WHERE id = 1";
    let e = conn.execute(sql, []);
    assert!(e.is_err(), "foreman 寫的壓在別列底下：不該收");
}

/// 升到一半失敗（後面一號寫壞、磁碟沒有空間）：整筆退回，停在第 44 版、內容一樣。升到一半被砍由 `migrate_kill.rs` 走。
#[test]
fn a_failed_rebuild_of_jobs_leaves_the_file_as_it_was() {
    let mut conn = at_44("mig-parent-any-fails");
    let all = |conn: &Connection| [JOBS, REST, SEQ].map(|sql| dump(conn, sql));
    let (before, sql) = (all(&conn), jobs_sql(&conn));

    let mut broken = MIGRATIONS[..45].to_vec();
    broken.push(("046_test_broken", "INSERT INTO no_such_table VALUES (1);"));
    let said = migrate(&mut conn, &broken).unwrap_err().to_string();
    assert!(said.contains("no_such_table"), "{said}");
    assert_eq!(version(&conn).unwrap(), 44);
    assert_eq!((all(&conn), jobs_sql(&conn)), (before.clone(), sql.clone()));

    let pages: i64 = conn
        .pragma_query_value(None, "page_count", |r| r.get(0))
        .unwrap();
    let limit = |conn: &Connection, n: i64| {
        conn.pragma_update_and_check(None, "max_page_count", n, |r| r.get::<_, i64>(0))
            .unwrap()
    };
    assert_eq!(limit(&conn, pages), pages);
    let said = migrate(&mut conn, &MIGRATIONS[..45])
        .unwrap_err()
        .to_string();
    assert!(said.contains("full"), "{said}");
    assert_eq!(version(&conn).unwrap(), 44);
    assert_eq!((all(&conn), jobs_sql(&conn)), (before.clone(), sql));

    // 有空間了再升就成功。
    limit(&conn, pages + 1000);
    migrate(&mut conn, &MIGRATIONS[..45]).unwrap();
    assert_eq!(all(&conn), before);
}

/// 看 AI 有沒有卡住那張表的 CHECK 是抄的：狀態的正本是 `State::ALL`，訊號的正本是 `Ring::ALL`，
/// 判斷的正本是 `Look::ALL`（經 `look_code` 轉成代號），做了什麼的正本是 `Action::ALL`。程式多一種、資料檔沒跟著加，寫進去會被拒。
#[test]
fn stall_checks_match_the_code() {
    use foreman::store::stall::{Action, Ring, State};
    use foreman::worker::stall::{Look, look_code};
    let dir = temp_dir("mig-stall-checks");
    drop(Writer::open(&dir.join("foreman.db"), clock()).unwrap());
    let conn = Connection::open(dir.join("foreman.db")).unwrap();
    let sql: String = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE name = 'stall_checks'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let listed = |column: &str| -> Vec<String> {
        let start = format!("{column} IN (");
        let at = sql.find(&start).unwrap_or_else(|| panic!("{sql}")) + start.len();
        let end = at + sql[at..].find(')').unwrap();
        sql[at..end]
            .split(',')
            .map(|w| w.trim().trim_matches('\'').to_string())
            .collect()
    };
    let states: Vec<String> = State::ALL.iter().map(|s| s.as_str().to_string()).collect();
    assert_eq!(listed("state"), states);
    let rings: Vec<String> = Ring::ALL.iter().map(|r| r.as_str().to_string()).collect();
    assert_eq!(listed("ring"), rings);
    let looks: Vec<String> = Look::ALL
        .iter()
        .map(|(l, _)| look_code(*l).to_string())
        .collect();
    assert_eq!(listed("look"), looks);
    let actions: Vec<String> = Action::ALL.iter().map(|a| a.as_str().to_string()).collect();
    assert_eq!(listed("action"), actions);
}

/// 升到第 77 版時，這一版之前就走到最後的列（看完、沒看成、滿 3 次）記 `before`、不補動手，還沒走到最後的留空。
/// 拿掉遷移檔補 `before` 那句這裡紅。
#[test]
fn old_looked_rows_are_not_acted_on() {
    let dir = temp_dir("mig-stall-before");
    let mut conn = Connection::open(dir.join("foreman.db")).unwrap();
    migrate(&mut conn, &MIGRATIONS[..76]).unwrap();
    // 第 76 版的樣本有工作 2 第 1 次的一列看完、兩列 todo（安靜、重複各一）；另補其他幾種。
    conn.execute_batch(&std::fs::read_to_string(sample_path(76)).unwrap())
        .unwrap();
    for (mark, state) in [
        (1, "gave_up"),
        (2, "capped"),
        (3, "running"),
        (4, "skipped"),
    ] {
        conn.execute(
            "INSERT INTO stall_checks (job_id, run, ring, mark, state, at) VALUES (2, 1, 'quiet', ?1, ?2, 5)",
            rusqlite::params![mark, state],
        )
        .unwrap();
    }
    migrate(&mut conn, &MIGRATIONS[..77]).unwrap();
    let got: Vec<(String, Option<String>)> = conn
        .prepare("SELECT state, action FROM stall_checks ORDER BY mark")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let old = |s: &str, a: Option<&str>| (s.to_string(), a.map(str::to_string));
    let want = [
        old("gave_up", Some("before")),
        old("capped", Some("before")),
        old("running", None),
        old("skipped", None),
        old("done", Some("before")),
        old("todo", None),
        old("todo", None),
    ];
    assert_eq!(got, want);
}

/// 查停下原因那張表的 CHECK 是抄的：狀態的正本是 `State::ALL`，判斷的正本是 `Verdict::ALL`（經 `verdict_code` 轉成代號）。
/// 程式多一種、資料檔沒跟著加，寫進去會被拒；兩邊要一字不差。
#[test]
fn checkup_checks_match_the_code() {
    use foreman::store::checkup::{State, verdict_code};
    use foreman::worker::checkup::Verdict;
    let dir = temp_dir("mig-checkups");
    drop(Writer::open(&dir.join("foreman.db"), clock()).unwrap());
    let conn = Connection::open(dir.join("foreman.db")).unwrap();
    let sql: String = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE name = 'checkups'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let listed = |column: &str| -> Vec<String> {
        let start = format!("{column} IN (");
        let at = sql.find(&start).unwrap_or_else(|| panic!("{sql}")) + start.len();
        let end = at + sql[at..].find(')').unwrap();
        sql[at..end]
            .split(',')
            .map(|w| w.trim().trim_matches('\'').to_string())
            .collect()
    };
    let states: Vec<String> = State::ALL.iter().map(|s| s.as_str().to_string()).collect();
    assert_eq!(listed("state"), states);
    let verdicts: Vec<String> = Verdict::ALL
        .iter()
        .map(|(v, _)| verdict_code(*v).to_string())
        .collect();
    assert_eq!(listed("verdict"), verdicts);
}

/// 第 63 版加的「沒查出來是誰的原因」CHECK 也是抄的：正本是 `Fault::ALL`（經 `Fault::code`）。
/// 程式多一種、資料檔沒跟著加，寫進去會被拒；兩邊要一字不差。
#[test]
fn checkup_fault_check_matches_the_code() {
    use foreman::store::checkup::Fault;
    let dir = temp_dir("mig-checkup-fault");
    drop(Writer::open(&dir.join("foreman.db"), clock()).unwrap());
    let conn = Connection::open(dir.join("foreman.db")).unwrap();
    let sql: String = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE name = 'checkups'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let start = "fault IN (";
    let at = sql.find(start).unwrap_or_else(|| panic!("{sql}")) + start.len();
    let end = at + sql[at..].find(')').unwrap();
    let listed: Vec<String> = sql[at..end]
        .split(',')
        .map(|w| w.trim().trim_matches('\'').to_string())
        .collect();
    let codes: Vec<String> = Fault::ALL.iter().map(|f| f.code().to_string()).collect();
    assert_eq!(listed, codes);
}

/// 第 65 版加的「做了什麼」CHECK 是抄 `Action::ALL` 的；升到這一版時已經查完的列填 `before`（上線前查完的不補判），
/// 還沒查完的留空、查完照常判，沒查出來的（第 10～12 次）也留空。拿掉遷移檔那句 UPDATE，這裡紅。
#[test]
fn checkup_actions_match_the_code_and_old_done_rows_are_skipped() {
    use foreman::store::checkup::Action;
    let dir = temp_dir("mig-checkup-actions");
    let path = dir.join("foreman.db");
    let mut conn = Connection::open(&path).unwrap();
    migrate(&mut conn, &MIGRATIONS[..64]).unwrap();
    // 第 64 版的樣本裡那件停下的（工作 14，第 2 次在 todo）另補一列查完的。
    conn.execute_batch(&std::fs::read_to_string(sample_path(64)).unwrap())
        .unwrap();
    conn.execute(
        "INSERT INTO checkups (job_id, run, ran, state, verdict, at) VALUES (14, 9, 8, 'done', 'again', 5)",
        [],
    )
    .unwrap();
    migrate(&mut conn, &MIGRATIONS[..65]).unwrap();
    let got: Vec<(i64, Option<String>)> = conn
        .prepare("SELECT run, action FROM checkups ORDER BY run")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let before = Some("before".to_string());
    let want = [(2, None), (9, before), (10, None), (11, None), (12, None)];
    assert_eq!(got, want);
    let sql: String = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE name = 'checkups'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let start = "action TEXT CHECK (action IN (";
    let at = sql.find(start).unwrap_or_else(|| panic!("{sql}")) + start.len();
    let end = at + sql[at..].find(')').unwrap();
    let listed: Vec<&str> = sql[at..end]
        .split(',')
        .map(|w| w.trim().trim_matches('\''))
        .collect();
    let code: Vec<&str> = Action::ALL.iter().map(|a| a.as_str()).collect();
    assert_eq!(listed, code);
}

/// 第 84 版把 foreman、claude-config 標成自己的工具（別的專案不標）；第 85 版替這兩個專案裡還沒結束、
/// 以前收回過合併同意（merge 或 through 那格 given = 0）的工作補「不要自己合」，兩格都有取晚的；
/// 做完的、同意還在的、別的專案的、收回的是計畫那格（第 14 件）都不補。只在合併那關退回或改選過、沒勾過任何格的從歷史補：有 PR、
/// 退回的那格不比那次之後通過過的最後一格前面，或退回之後換過步驟表。補的：第 2 件退回、第 13 件改選、
/// 第 7 件退回後換表、第 1 件先換表（舊表走到更後面）再退回、第 4 件退回後又通過同一格。不補的：第 8 件先換表、
/// 退回在前面、之後走得更遠；第 12 件沒有 PR、第 5 件做完、第 15 件別的專案。拿掉 085 的任一條件這支紅。
#[test]
fn own_tools_are_marked_and_old_take_backs_stay_off() {
    let db = temp_dir("mig-own-merge").join("foreman.db");
    load_sample_then_upgrade(&db, 83, &MIGRATIONS[..83]);
    let mut conn = Connection::open(&db).unwrap();
    conn.execute_batch(
        "CREATE TEMP TABLE t AS SELECT * FROM projects WHERE name = 'p';
         UPDATE t SET name = 'foreman'; INSERT INTO projects SELECT * FROM t;
         UPDATE t SET name = 'claude-config'; INSERT INTO projects SELECT * FROM t;
         DROP TABLE t;
         UPDATE jobs SET project = 'p', version = version + 1 WHERE id = 15;
         INSERT INTO grants (job_id, what, given, head, actor, at) VALUES
           (3, 'merge', 0, NULL, 'web', 7),
           (5, 'merge', 0, NULL, 'web', 7),
           (9, 'through', 0, NULL, 'web', 5), (9, 'merge', 0, NULL, 'web', 8),
           (14, 'through', 1, NULL, 'web', 6), (14, 'plan', 0, NULL, 'web', 6),
           (15, 'merge', 0, NULL, 'web', 7);
         INSERT INTO history (job_id, seq, at, version, actor, note) VALUES
           (2, 4, 10, 1, 'program', '{\"kind\":\"passed\",\"step\":5,\"run\":2}'),
           (2, 5, 11, 1, 'web', '{\"kind\":\"rejected\",\"step\":9,\"to\":5,\"note\":\"再改\"}'),
           (8, 8, 9, 4, 'cli', '{\"kind\":\"table_switched\",\"from\":\"a\",\"to\":\"b\",\"how\":\"ask\",\"step\":2,\"why\":\"換表\"}'),
           (8, 9, 10, 4, 'web', '{\"kind\":\"rejected\",\"step\":3,\"to\":2,\"note\":\"換方向\"}'),
           (8, 10, 12, 4, 'program', '{\"kind\":\"passed\",\"step\":7,\"run\":5}'),
           (1, 2, 10, 1, 'program', '{\"kind\":\"passed\",\"step\":10,\"run\":2}'),
           (1, 3, 11, 1, 'cli', '{\"kind\":\"table_switched\",\"from\":\"a\",\"to\":\"b\",\"how\":\"ask\",\"step\":6,\"why\":\"換表\"}'),
           (1, 4, 12, 1, 'program', '{\"kind\":\"passed\",\"step\":6,\"run\":3}'),
           (1, 5, 17, 1, 'web', '{\"kind\":\"rejected\",\"step\":9,\"to\":5,\"note\":\"再改\"}'),
           (4, 8, 18, 1, 'web', '{\"kind\":\"rejected\",\"step\":9,\"to\":5,\"note\":\"再改\"}'),
           (4, 9, 19, 1, 'program', '{\"kind\":\"passed\",\"step\":9,\"run\":4}'),
           (12, 4, 10, 1, 'web', '{\"kind\":\"rejected\",\"step\":9,\"to\":5,\"note\":\"再改\"}'),
           (13, 4, 10, 1, 'program', '{\"kind\":\"passed\",\"step\":5,\"run\":2}'),
           (13, 5, 13, 1, 'web', '{\"kind\":\"redone\",\"step\":9,\"to\":5}'),
           (7, 6, 14, 1, 'web', '{\"kind\":\"rejected\",\"step\":9,\"to\":5,\"note\":\"再改\"}'),
           (7, 7, 15, 1, 'cli', '{\"kind\":\"table_switched\",\"from\":\"a\",\"to\":\"b\",\"how\":\"ask\",\"step\":6,\"why\":\"換表\"}'),
           (7, 8, 16, 1, 'program', '{\"kind\":\"passed\",\"step\":10,\"run\":6}'),
           (5, 12, 10, 4, 'web', '{\"kind\":\"rejected\",\"step\":9,\"to\":5,\"note\":\"再改\"}'),
           (15, 7, 10, 4, 'web', '{\"kind\":\"rejected\",\"step\":9,\"to\":5,\"note\":\"再改\"}');
         CREATE TEMP TABLE r AS SELECT * FROM prs WHERE job_id = 2;
         UPDATE r SET job_id = 8, number = 234; INSERT INTO prs SELECT * FROM r;
         UPDATE r SET job_id = 13, number = 235; INSERT INTO prs SELECT * FROM r;
         UPDATE r SET job_id = 7, number = 236; INSERT INTO prs SELECT * FROM r;
         UPDATE r SET job_id = 5, number = 237; INSERT INTO prs SELECT * FROM r;
         UPDATE r SET job_id = 15, number = 238; INSERT INTO prs SELECT * FROM r;
         UPDATE r SET job_id = 1, number = 239; INSERT INTO prs SELECT * FROM r;
         UPDATE r SET job_id = 4, number = 240; INSERT INTO prs SELECT * FROM r;
         DROP TABLE r;",
    )
    .unwrap();
    migrate(&mut conn, MIGRATIONS).unwrap();
    let mut stmt = conn
        .prepare("SELECT name || '=' || own_tool FROM projects ORDER BY name")
        .unwrap();
    let marks: Vec<String> = stmt
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(marks, ["claude-config=1", "foreman=1", "p=0"]);
    let mut stmt = conn
        .prepare("SELECT job_id, at FROM own_off ORDER BY job_id")
        .unwrap();
    let off: Vec<(i64, i64)> = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        off,
        [(1, 17), (2, 11), (3, 7), (4, 18), (7, 14), (9, 8), (13, 13)],
        "只補還沒結束、收回過、算自己的工具的那幾件"
    );
}
