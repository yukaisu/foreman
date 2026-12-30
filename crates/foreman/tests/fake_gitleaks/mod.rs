//! 假的 gitleaks（GitHub 自動檢查的機器沒有真的）：看標準輸入有沒有 `FOREMAN-DECOY-` 開頭的字，有就照真的格式
//! 回結束碼 42 與行號（規則名 `github-pat`）。另幾種演出錯：睡過時限、印讀不懂的東西、回結束碼 1。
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
