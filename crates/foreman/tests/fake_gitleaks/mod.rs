//! 假的 gitleaks（GitHub 自動檢查的機器沒有真的）：看標準輸入有沒有 `FOREMAN-DECOY-` 開頭的字，有就照真的格式
//! 回結束碼 42 與行號（規則名 `github-pat`）。另幾種演出錯：睡過時限、印讀不懂的東西、回結束碼 1。
//! `BATCHES` 照真的那樣切批，認好幾行的私鑰與幾種兩三行的命中，給「長的一份切成幾遍查」那幾支用。
//! 檔要經 `tests/exec_file/mod.rs` 寫（呼叫的一方自己引那個模組），這裡只給內容與組設定。
//! 真的 gitleaks 那支在 `tests/outbound_real_gitleaks.rs`。
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

use foreman::outbound::OutboundSpec;
use std::path::Path;

/// 誘餌的開頭（`DECOY`）。原始碼不放一整串真的長得像金鑰的字（foreman 自己的提交前檢查會擋）。
pub const MARK: &str = "FOREMAN-DECOY-";

/// 好幾行的一把：從有 `BLOCK` 的那行到有 `BLOCK_END` 的那行算一筆，照真的給 `EndLine`。
pub const BLOCK: &str = "FOREMAN-DECOYS-BEGIN";
pub const BLOCK_END: &str = "FOREMAN-DECOYS-END";

/// 第一行以 `MZ` 開頭時整份跳過、回乾淨（真的把它當成執行檔）。
/// 找到誘餌就回 42；沒帶 `--redact` 時 `Secret` 給誘餌原文（跟真的一樣）。第一個參數要是 `stdin`、要帶 `--ignore-gitleaks-allow`，不然回 3（控制程式叫錯了）。
pub const DECOY: &str = r##"#!/bin/sh
[ "$1" = stdin ] || exit 3
case " $* " in *" --ignore-gitleaks-allow "*) ;; *) exit 3 ;; esac
case " $* " in *" --redact "*) red=1 ;; *) red=0 ;; esac
out=$(awk -v red=$red 'NR == 1 && /^MZ/ { exit } /FOREMAN-DECOYS-BEGIN/ { from = NR; next } /FOREMAN-DECOYS-END/ { if (n++) printf ","; printf "{\"RuleID\":\"private-key\",\"StartLine\":%d,\"EndLine\":%d,\"Secret\":\"REDACTED\"}", from, NR; next } index($0, "FOREMAN-DECOY-") { if (n++) printf ","; match($0, /FOREMAN-DECOY-[A-Za-z0-9]*/); s = red ? "REDACTED" : substr($0, RSTART, RLENGTH); printf "{\"RuleID\":\"github-pat\",\"StartLine\":%d,\"Secret\":\"%s\"}", NR, s } END { if (n) exit 42 }')
code=$?
printf '[%s]\n' "$out"
exit $code
"##;

/// 照真的那樣切批的假 gitleaks：在空行切，超過 25,000 個位元組都沒有空行也切；一把沒被切到才找得到。
/// 好幾行的一把（`BLOCK`…`BLOCK_END`）回 `private-key`。另認三種兩行的（都回 `generic-api-key`）：
/// - `GAP` 那行、下一行是空的：只有原本的空行照送才報得到。
/// - `PAIR` 那行、下一行緊接 `PAIR_END`：兩行之間被切開就報不到。
/// - `JOIN` 那行、下一行是 `JOIN_END`：兩行原本隔著空行，只有空行被拿掉才會相鄰。
/// - `SPAN` 那行、中間只隔空行、再來是 `SPAN_END`：跨過空行的一筆（像「`api_key =`、空一行、值」），
///   空行照送時報的範圍中間有空行，不能因此不收。
pub const BATCHES: &str = r##"#!/bin/sh
out=$(awk '
function hit(rule, a, b) { printf "%s{\"RuleID\":\"%s\",\"StartLine\":%d,\"EndLine\":%d,\"Secret\":\"REDACTED\"}", (n++ ? "," : ""), rule, a, b }
{ sum += length($0) + 1 }
/^$/ && gap { hit("generic-api-key", gap, gap) }
sum > 25000 { span = 0 }
span && index($0, "FOREMAN-SPAN-END") { hit("generic-api-key", span, NR); span = 0 }
!/^$/ && !index($0, "FOREMAN-SPAN") { span = 0 }
index($0, "FOREMAN-SPAN") && !index($0, "FOREMAN-SPAN-END") { span = NR }
/^$/ || sum > 25000 { from = 0; sum = 0; pair = 0; join = 0 }
pair && index($0, "FOREMAN-PAIR-END") { hit("generic-api-key", pair, NR) }
join && index($0, "FOREMAN-JOIN-END") { hit("generic-api-key", join, NR) }
{ gap = 0; pair = 0; join = 0 }
index($0, "FOREMAN-GAP") { gap = NR }
index($0, "FOREMAN-PAIR") && !index($0, "FOREMAN-PAIR-END") { pair = NR }
index($0, "FOREMAN-JOIN") && !index($0, "FOREMAN-JOIN-END") { join = NR }
/FOREMAN-DECOYS-BEGIN/ { from = NR }
/FOREMAN-DECOYS-END/ && from { hit("private-key", from, NR); from = 0 }')
[ -n "$out" ] || exit 0
printf '[%s]' "$out"
exit 42
"##;

/// `BATCHES` 的三種兩行記號。
pub const GAP: &str = "FOREMAN-GAP";
pub const PAIR: &str = "FOREMAN-PAIR";
pub const PAIR_END: &str = "FOREMAN-PAIR-END";
pub const JOIN: &str = "FOREMAN-JOIN";
pub const JOIN_END: &str = "FOREMAN-JOIN-END";
pub const SPAN: &str = "FOREMAN-SPAN";
pub const SPAN_END: &str = "FOREMAN-SPAN-END";

/// 跟 `BATCHES` 一樣，另外每被叫一次就在 `count` 這個檔多寫一行。
pub fn counted(count: &Path) -> String {
    BATCHES.replacen(
        "#!/bin/sh\n",
        &format!("#!/bin/sh\necho x >> '{}'\n", count.display()),
        1,
    )
}

/// 睡過時限。
pub const SLEEP: &str = "#!/bin/sh\nexec sleep 30\n";
/// 結束碼 42、輸出讀不懂。
pub const GARBAGE: &str = "#!/bin/sh\ncat >/dev/null\necho 'not json'\nexit 42\n";
/// 結束碼 1（設定讀不到那種）。
pub const CODE1: &str = "#!/bin/sh\ncat >/dev/null\nexit 1\n";

/// 測試用的家目錄（不會出現在場地的內容裡）。
pub const HOME: &str = "/nonexistent-home/foreman-test";

/// 這支假 gitleaks 的設定（啟動時算的指紋）。
pub fn spec(path: &Path) -> OutboundSpec {
    OutboundSpec::load(path, Path::new(HOME)).unwrap()
}
