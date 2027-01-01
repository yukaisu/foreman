#!/usr/bin/env bash
# 測試環境：一套跟正式分開的控制程式（自己的資料檔、執行檔、常駐服務 stage-foreman、網頁 7345），
# 新版先裝進這裡、由 AI 用 scripts/stage-walk.mjs 走完一件真的練習工作，跟大檢查同時開始；兩邊都過才用 promote 換到正式那套。
#
#   scripts/stage.sh setup     第一次：裝執行檔、建帶記號的資料檔、發步驟表、複製練習 repo、驗 Claude Code、裝服務
#   scripts/stage.sh deploy    把現在這個 commit（大檢查全過或還在跑的；急修要全過）開成 rc 分支、裝進測試環境、重起測試環境的控制程式
#   scripts/stage.sh status    逐項印測試環境好不好、裝著的那一筆大檢查到哪；全好、這個 commit 走過一輪、大檢查也全過才結束碼 0
#   scripts/stage.sh hotfix <提交>…  急修：從正式版那一筆另開 rc 分支與工作樹，只把主分支上那幾筆修正挑過去（README〈急修〉）
#   scripts/stage.sh promote   換正式版：只換綠點（在 GitHub 上也要全過）、在測試環境全部過、工作樹乾淨、已經進主分支（或是合規矩的急修）、真瀏覽器檢查也過的 commit；先驗 Claude Code、備份才裝，換好開 releases 分支
#
# 換正式版的步驟正本在 promote（README「換新版之前先試跑」的步驟照這裡寫，tests/stage_script_readme.rs 把兩邊釘在一起）。
# 換正式版走 promote 是約定。直接下 cargo install，只有控制程式叫起來的 AI 會被擋（README〈AI 擋得住與擋不住的〉）；
# 你自己、編輯器裡的 AI 下照樣會裝，但沒有記下裝的是哪一份，當時在跑的工作會各停一次。
#
# 綠點（大檢查全過的那一筆）怎麼來、怎麼查：scripts/batch.mjs。測試環境收大檢查還在跑的，不用一個等一個；
# 正式版、急修、第一次安裝（setup）都要全過。沒有「沒測過也照樣裝」的開關：急的時候手動叫一輪大檢查。
# 上版時開的 rc/<日期>、releases/<日期> 都留著不刪：看得出哪天上了哪一筆。
#
# promote 第一次要給的環境變數：
#   FOREMAN_STAGE_BACKUPS     備份放哪個資料夾（完整路徑，在另一顆硬碟上；README〈備份與還原〉）。換版前那份與每天那份都放這裡；
#                             promote 會寫進正式服務檔，之後不用再給，要換位置才給新的
#
# 測試用的環境變數（平常不用給）：
#   FOREMAN_STAGE_HOME        測試環境的資料夾（預設 ~/.local/share/foreman-stage）
#   FOREMAN_STAGE_PROD_UNIT   正式服務檔（預設 ~/.config/systemd/user/foreman.service）
#   FOREMAN_STAGE_WAIT_S      重起後最多等幾秒看到這次啟動的紀錄（預設 60）
#   FOREMAN_STAGE_CHECK_WAIT_S 這次啟動 AI 還沒起來、在驗 Claude Code 時最多等幾秒（預設 2000，比上一項小就用上一項）
#   FOREMAN_STAGE_SETTLE_S    看到之後再等幾秒，確認還活著、沒有「對不上收掉」（預設 3）
#   FOREMAN_STAGE_GITLEAKS    推上 GitHub 前查金鑰用的 gitleaks（正式服務檔沒寫時才看；再沒有就找 PATH 上的）
#   FOREMAN_STAGE_CSWAP       讀 7 天用量用的 cswap（正式服務檔寫的那支還能執行就用它；再沒有就找 PATH 上的）
set -euo pipefail

REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
STAGE_HOME=${FOREMAN_STAGE_HOME:-$HOME/.local/share/foreman-stage}
PROD_UNIT=${FOREMAN_STAGE_PROD_UNIT:-$HOME/.config/systemd/user/foreman.service}
# 重起到印「巡查開始」平常 1～2 秒（開資料檔、驗 Claude Code 版本紀錄）；60 秒是留給機器忙的餘裕。
# 常常逾時、但服務其實起來了，再放寬。
WAIT_S=${FOREMAN_STAGE_WAIT_S:-60}
# 重起後 AI 還沒起來、在背景驗 Claude Code 的話接著等：等別人驗完最多 600 秒，加自己驗一輪約 200 秒、三項等滿 180 秒又各再試一次約 1,080 秒，
# 再留 120 秒。不保證蓋住最壞的情況（第 10、11、13 項的時限是 360 秒）。這段是每秒看一次，服務停了馬上回報，等久只發生在真的卡住時。
# 驗的項數變多、一輪超過 5 分鐘時要放寬。
CHECK_WAIT_S=${FOREMAN_STAGE_CHECK_WAIT_S:-2000}
# 控制程式說 AI 起不起得來的兩句開頭，與「AI 沒在跑」裡接著等就會好的兩種原因
# （抄自 crates/foreman/src/claude_keeper.rs，tests/stage_script.rs 逐句確認兩邊都有）。
AI_IDLE='AI 沒在跑：'
AI_READY='AI 可以跑了：'
CHECKING=(
	'正在驗 Claude Code'
	'另一個驗 Claude Code 正在跑'
)
# 巡查每秒一輪，第 1 輪就核對工人：等 3 秒＝至少跑過兩輪，該印的「對不上收掉」已經印了。
SETTLE_S=${FOREMAN_STAGE_SETTLE_S:-3}
NAME=stage-foreman
WEB_PORT=7345
BIN=$STAGE_HOME/bin/foreman
DB=$STAGE_HOME/foreman.db
# 第一次發的改程式步驟表：上一輪真 AI 走過的那一版，之後發 repo 裡的新版才會是真的第 2 版。
FIRST_TABLES=701b71c
PLAYGROUND=yukaisu/foreman-playground
# 這次下的是哪個指令，停下時寫「再跑一次」用。
CMD=${1:-}

say() { printf '%s\n' "$*"; }
stop() {
	printf '停下：%s\n' "$*" >&2
	exit 1
}

# ── 正式那套的指紋：setup、deploy 開始與結束各算一次，不同就是這次操作動到了正式那套 ──

# 服務檔 ExecStart 的第一段（執行檔）。服務檔是 foreman service install 寫的，帶雙引號。
prod_bin() { sed -n 's/^ExecStart="\([^"]*\)".*/\1/p' "$PROD_UNIT" | head -1; }
prod_db() { sed -n 's/^ExecStart=.* --db "\([^"]*\)".*/\1/p' "$PROD_UNIT" | head -1; }
prod_path() { sed -n 's/^Environment="PATH=\(.*\)"$/\1/p' "$PROD_UNIT" | head -1; }
prod_prepend() { sed -n 's/^ExecStart=.* --ai-path-prepend "\([^"]*\)".*/\1/p' "$PROD_UNIT" | head -1; }
prod_gitleaks() { sed -n 's/^ExecStart=.* --gitleaks "\([^"]*\)".*/\1/p' "$PROD_UNIT" 2>/dev/null | head -1; }
prod_cswap() { sed -n 's/^ExecStart=.* --cswap "\([^"]*\)".*/\1/p' "$PROD_UNIT" 2>/dev/null | head -1; }
prod_backups() { sed -n 's/^ExecStart=.* --backups "\([^"]*\)".*/\1/p' "$PROD_UNIT" 2>/dev/null | head -1; }

# 推上 GitHub 前查金鑰用的 gitleaks 在哪：正式服務檔已有的 → FOREMAN_STAGE_GITLEAKS → PATH 上的。
# 背景跑的 PATH 可能沒有 ~/.local/bin（舊工具因此一天少掃 27 次），所以先看服務檔與環境變數。
# 每個會裝東西的指令一開始就叫：找不到就停，什麼都還沒動。
GITLEAKS=
pick_gitleaks() {
	local g
	g=$(prod_gitleaks || true)
	[[ -n $g ]] || g=${FOREMAN_STAGE_GITLEAKS:-}
	[[ -n $g ]] || g=$(command -v gitleaks || true)
	[[ -n $g && $g == /* && -f $g && -x $g ]] ||
		stop "找不到 gitleaks（推上 GitHub 前查金鑰要用）：用 FOREMAN_STAGE_GITLEAKS=<路徑> 指給我，或先裝"
	GITLEAKS=$g
}

# 讀 7 天用量用的 cswap 在哪：正式服務檔已有的（還能執行才算）→ FOREMAN_STAGE_CSWAP → PATH 上的。
# 沒有它讀不到用量，等到條件的工作會全部停著，所以找不到也是一開始就停。
CSWAP=
pick_cswap() {
	local c
	c=$(prod_cswap || true)
	[[ -n $c && -f $c && -x $c ]] || c=${FOREMAN_STAGE_CSWAP:-}
	[[ -n $c ]] || c=$(command -v cswap || true)
	[[ -n $c && $c == /* && -f $c && -x $c ]] ||
		stop "找不到 cswap（讀 7 天用量要用）：用 FOREMAN_STAGE_CSWAP=<路徑> 指給我，或先裝"
	CSWAP=$c
}

fingerprint() {
	local bin
	bin=$(prod_bin)
	# 執行檔不在時 sha256sum 回非 0：錯誤那行也算進指紋，不讓 set -e 在這裡默默結束。
	sha256sum "$PROD_UNIT" ${bin:+"$bin"} 2>&1 || true
}

PROD_BEFORE=
# 失敗時印的下一步（setup 沒做完時要先清掉才能重來）。
ON_FAIL=
# 算一次指紋，離開時（成功、失敗、中途 stop 都算）再比一次。
guard_start() {
	[[ -f $PROD_UNIT ]] || stop "找不到正式服務檔 $PROD_UNIT"
	PROD_BEFORE=$(fingerprint)
	trap guard_exit EXIT
}
guard_exit() {
	local rc=$?
	if ! prod_same; then
		rc=1
	fi
	if ((rc != 0)) && [[ -n $ON_FAIL ]]; then
		say "$ON_FAIL" >&2
	fi
	exit "$rc"
}
# 正式那套跟開始時一樣就回 0；不一樣印出差在哪、回 1。
prod_same() {
	local now
	now=$(fingerprint)
	if [[ $now != "$PROD_BEFORE" ]]; then
		say "正式那套在這次操作中被改了："
		diff <(printf '%s\n' "$PROD_BEFORE") <(printf '%s\n' "$now") || true
		say "先看是不是有人剛換正式版（journalctl --user -u foreman 有沒有這段時間的重起），是就重跑一次。"
		return 1
	fi
}
# 成功訊息之前先比：正式那套被動到時，最後一行是「被改了」，不是「裝好了」。比完拿掉離開時的再比一次。
guard_done() {
	trap - EXIT
	if ! prod_same; then
		[[ -z $ON_FAIL ]] || say "$ON_FAIL" >&2
		exit 1
	fi
}

# ── 重起後怎麼算好了：只看這次啟動的紀錄 ──
# 控制程式重起後第一輪核對還在跑的工人：有接回的印「接回工人 N 個」，0 個不印；對不上的印「對不上收掉 N 個」。
# 所以等這次啟動印出「巡查開始」、再過 SETTLE_S 秒，服務還活著、AI 起得來、這次的紀錄沒有「對不上收掉」才算好。
# 沒有能用的 Claude Code 時控制程式照樣巡查、開網頁，只有 AI 停著：看紀錄裡最後一句是「沒在跑」還是「可以跑了」。
# 在驗的（CHECKING 那兩種）把上限放寬接著等；別的原因等也不會好，馬上停；服務停了就不再等。

invocation() { systemctl --user show -p InvocationID --value "$1" 2>/dev/null || true; }

# 紀錄 $1 裡最後一句說 AI 起不起得來的；都沒說過（一開就有驗過的版本）是空的。
# awk 找不到也回 0：這支開著 set -e，用 grep 的話找不到就整支默默結束。
ai_state() { awk -v a="$AI_IDLE" -v b="$AI_READY" 'index($0, a) == 1 || index($0, b) == 1 { l = $0 } END { if (l != "") print l }' <<<"$1"; }

# 那一句 $1 是不是「沒在跑」。
is_idle() { [[ $1 == "$AI_IDLE"* ]]; }

# 那一句 $1 是不是在驗（只看這一句，不看整份紀錄：驗完沒過之後，前面那句「正在驗」還在紀錄裡）。
is_checking() {
	local s
	for s in "${CHECKING[@]}"; do
		[[ $1 == "$AI_IDLE$s"* ]] && return 0
	done
	return 1
}

# 啟動編號 $1 的紀錄。
journal_of() { journalctl --user "_SYSTEMD_INVOCATION_ID=$1" -o cat --no-pager 2>/dev/null || true; }

# $1 服務名、$2 重起前的啟動編號（剛裝的給空字串）。
wait_up() {
	local unit=$1 old=$2 id= log= ai= waited=0 limit=$WAIT_S checking= settled=
	while :; do
		id=$(invocation "$unit")
		if [[ -n $id && $id != "$old" ]]; then
			log=$(journal_of "$id")
			ai=$(ai_state "$log")
			if [[ $log != *巡查開始* ]]; then
				:
			elif ! is_idle "$ai"; then
				# 過 SETTLE_S 秒再看一次還是好的才算：剛開始巡就發現那一份不見了的，這時才會說。
				# 記的是啟動編號：這幾秒裡當掉又被系統重起的，要從頭看新的那次。
				[[ $settled != "$id" ]] || break
				# 每次看都是新的一次啟動＝一直當掉重起：等的這幾秒也要算進上限，不然永遠等不完。
				[[ -z $settled ]] || ((waited < limit)) || stop "$unit 一直重起，$limit 秒內沒有站穩（看 journalctl --user -u $unit）"
				settled=$id
				sleep "$SETTLE_S"
				waited=$((waited + ${SETTLE_S%.*} + 1))
				continue
			elif is_checking "$ai"; then
				settled=
				if [[ -z $checking ]]; then
					checking=1
					limit=$((CHECK_WAIT_S > WAIT_S ? CHECK_WAIT_S : WAIT_S))
					say "$unit 網頁開了，AI 還在等驗 Claude Code（平常約 3 分半），接著等"
				fi
			else
				stop "$unit 網頁開了，但 $ai"
			fi
			# 等著自動重起是 activating，不算停。
			case $(systemctl --user is-active "$unit" 2>/dev/null || true) in
			failed | inactive) stop "$unit 停了，不會自己再起（看 journalctl --user -u $unit${checking:+；停之前在驗 Claude Code}）" ;;
			esac
		fi
		if ((waited >= limit)); then
			[[ -z $checking ]] || stop "$unit 重起後 $limit 秒，AI 還沒起來：$ai"
			stop "$unit 重起後 $limit 秒內沒看到這次啟動印「巡查開始」（看 journalctl --user -u $unit）"
		fi
		sleep 1
		waited=$((waited + 1))
	done
	[[ $(systemctl --user is-active "$unit" 2>/dev/null || true) == active ]] ||
		stop "$unit 起來後又停了（看 journalctl --user -u $unit）"
	if [[ $log == *對不上收掉* ]]; then
		printf '%s\n' "$log" | grep '對不上收掉' >&2
		stop "$unit 這次啟動有工人對不上被收掉"
	fi
	local back
	back=$(printf '%s\n' "$log" | grep -o '接回工人 [0-9]* 個' | head -1 || true)
	say "$unit 起來了（這次啟動 $id），${back:-沒有要接回的工人}"
}

clean_tree() {
	[[ -z $(git -C "$REPO" status --porcelain) ]] ||
		stop "工作樹有還沒提交的改動，裝上去的會跟 commit 對不上；先提交"
}

head_commit() { git -C "$REPO" rev-parse HEAD; }

# commit $1 從主分支的哪一筆分出來（在主分支上就是它自己）；查不出印「查不出」加編號，跟誰都不會相同。
fork_of() { git -C "$REPO" merge-base origin/main "$1" 2>/dev/null || printf '查不出 %s\n' "$1"; }

# 急修那條 rc 的名字（不含 rc/）；要裝的在主分支上就是空的。need_from_main 填。
HOTFIX_RC=
# commit $1 要在主分支上，或是急修：不在主分支的每一筆都是從那裡挑過來的、從現在的正式版分出來、是某條 rc 最新的那一筆。
# 都不是就停。$2 開頭的字、$3 結尾的字。
need_from_main() {
	local rc=0 list file
	git -C "$REPO" fetch -q origin || stop "$2連不上 GitHub$3"
	git -C "$REPO" merge-base --is-ancestor "$1" origin/main && return 0
	list=$(node "$REPO/scripts/batch.mjs" picked "$1") || rc=$?
	case $rc in
	0) ;;
	1) stop "$2這個 commit 還沒進主分支（origin/main）$3。當急修也不行，這幾筆不是從主分支挑過來的："$'\n'"$list" ;;
	*) stop "$2這個 commit 還沒進主分支（origin/main）$3。是不是急修也查不出來（原因在上面）" ;;
	esac
	# 上面只看挑過來的那幾筆；底不是現在的正式版，會帶上還沒測完的新東西，或把正式版退回舊的。
	file=$(installed_file)
	[[ -f $file ]] || stop "$2這是急修，但不知道正式版裝的是哪一筆$3（$file 不在）"
	[[ $(fork_of "$1") == "$(fork_of "$(cat "$file")")" ]] ||
		stop "$2這是急修，但不是從現在的正式版（$(cat "$file")）分出來的$3：用 scripts/stage.sh hotfix 重開一條"
	HOTFIX_RC=$(branch_at rc "$1") || stop "$2連不上 GitHub$3"
	[[ -n $HOTFIX_RC ]] || stop "$2這是急修，但不是哪條 rc 最新的那一筆$3：先把 PR 合進那條 rc，再切到它"
}

# 正式版裝著哪一筆的紀錄（promote 寫的）。
installed_file() { printf '%s\n' "$(dirname "$(prod_db 2>/dev/null)")/installed-commit"; }

# 正式版上急修過的，要換上去的 commit $1 也要有：不然換完，修好的又壞回去。
need_fixes() {
	local file list rc=0
	file=$(installed_file)
	[[ -f $file ]] || return 0
	list=$(node "$REPO/scripts/batch.mjs" keeps "$(cat "$file")" "$1") || rc=$?
	((rc != 0)) || return 0
	((rc == 1)) || stop "$2查不出正式版急修過的在不在這一筆裡（原因在上面）"
	# 急修不能叫人改裝主分支的綠點：會連還沒打算上的新東西一起換上去。
	[[ -z $HOTFIX_RC ]] ||
		stop "$2這條急修開好之後，正式版又急修過一次，這個 commit（$1）沒有那次的，換上去會再壞一次。用 scripts/stage.sh hotfix 重開一條。少了："$'\n'"$list"
	stop "$2正式版急修過的，這個 commit（$1）沒有，換上去會再壞一次。改裝比它新的綠點。少了："$'\n'"$list"
}

# 問 commit $1 的大檢查到哪了，印 batch.mjs 的那一句、回它的結束碼：0 全過、1 紅、2 查不到、3 在跑、4 沒跑完或還沒測。
# 後面的參數照樣帶過去。什麼都沒印就結束的（程式自己壞掉）算查不到。
full_check() {
	local rc=0 said
	said=$(node "$REPO/scripts/batch.mjs" state "$@") || rc=$?
	[[ -n $said ]] || return 2
	printf '%s\n' "$said"
	return "$rc"
}

# 最新的綠點怎麼切過去，一句。
newest_green() {
	local rc=0 newest
	newest=$(node "$REPO/scripts/batch.mjs" green) || rc=$?
	case $rc in
	0) printf '最新的綠點：git switch --detach %s\n' "$newest" ;;
	1) printf '主分支也還沒有綠點：先叫一輪 gh workflow run full.yml\n' ;;
	*) printf '最新的綠點查不到（原因在上面）\n' ;;
	esac
}

need_node() { command -v node >/dev/null || stop "$1找不到 node（查大檢查的結果與真瀏覽器檢查要用）"; }

# $1 這個 commit 不是綠點就停，查不到也停。$2 是停下那句開頭的字（promote 給「不換：」）。
# 放不放行只看 green 的結束碼；後面問 full_check 只是要說得出是哪一種，問到什麼都一樣停。
need_green() {
	need_node "$2"
	local rc=0 said name again
	node "$REPO/scripts/batch.mjs" green "$1" >/dev/null || rc=$?
	((rc != 0)) || return 0
	((rc == 1)) || stop "$2這個 commit（$1）查不到大檢查的結果（原因在上面）"
	# setup 還沒有走過的東西會白費，叫人切到綠點就好。急修與 promote 不能叫人切走：切了會帶上沒測完的，或白走一輪。
	[[ -n $2 || -n $HOTFIX_RC ]] || stop "這個 commit（$1）大檢查還沒全過。$(newest_green)"
	rc=0
	said=$(full_check "$1") || rc=$?
	case $rc in
	1 | 4) ;;
	3) stop "$2這個 commit（$1）大檢查還沒全過：$said。等它跑完再跑一次 $CMD" ;;
	0) stop "$2這個 commit（$1）大檢查剛剛才全過：再跑一次 $CMD" ;;
	*) stop "$2這個 commit（$1）大檢查還沒全過，再問是哪一種時查不到大檢查的結果（原因在上面）。再跑一次 $CMD" ;;
	esac
	# 重跑要指到 rc：主分支可能已經有新的一筆，對主分支叫會測到別筆。
	name=$HOTFIX_RC
	[[ -n $name ]] || name=$(branch_at rc "$1") || name=
	if [[ -n $name ]]; then
		again="gh workflow run full.yml --ref rc/$name，等它全過再跑一次 $CMD"
	else
		again="找不到指到這一筆的 rc 分支（連不上 GitHub，或那條分支被刪了），不知道要叫哪一條"
	fi
	if ((rc == 1)); then
		[[ -z $HOTFIX_RC ]] ||
			stop "$2這個 commit（$1）大檢查還沒全過：$said。先看紅在哪：要補修正照 README〈急修〉最後的表；不是真的壞就重跑同一筆：$again"
		stop "$2這個 commit（$1）大檢查還沒全過：$said。先看紅在哪：真的壞了就修好合進去、從新的一筆重來；不是的話重跑同一筆：$again"
	fi
	[[ -z $HOTFIX_RC ]] || stop "$2這個 commit（$1）大檢查還沒全過：$said。先叫一輪 $again"
	stop "$2這個 commit（$1）大檢查還沒全過：$said。重跑同一筆：$again"
}

# 只給平常上版的 deploy 用：大檢查還在跑的也先裝，走一輪跟它同時進行。換正式版一律用上面的 need_green，不要合成一支。
need_green_or_running() {
	need_node ""
	local rc=0 said more=
	# --wait-start：剛叫的那一輪，GitHub 要過幾十秒才標「在跑」。
	said=$(full_check "$1" --wait-start) || rc=$?
	case $rc in
	0 | 3) ;;
	1 | 4)
		((rc == 1)) || more="照 README〈測試環境〉那組指令先叫一輪再裝；前面有別輪在跑就等它跑完。"
		stop "這個 commit（$1）大檢查還沒全過：$said。$more$(newest_green)"
		;;
	2) stop "這個 commit（$1）查不到大檢查的結果（原因在上面），沒裝" ;;
	*) stop "這個 commit（$1）查大檢查時出錯（結束碼 $rc，原因在上面），沒裝" ;;
	esac
	# 上面可能等了好幾分鐘：這時有人切走的話，編的是新的一筆、記的卻是舊的。
	[[ $(head_commit) == "$1" && -z $(git -C "$REPO" status --porcelain) ]] ||
		stop "查大檢查的時候版本或檔案變了，沒裝"
	((rc == 0)) || say "大檢查還${said}：先裝進測試環境，換正式版要等它全過"
}

# 換正式版的那一筆要在 GitHub 上也全過：只在這台電腦會過的問題，至少上正式版之前抓得到。$1 是提交、$2 是它的 rc 名字。
# 等的時候怎麼看、紅了怎麼辦：README〈測試環境〉。
need_github() {
	local rc=0
	node "$REPO/scripts/batch.mjs" green --github "$1" >/dev/null || rc=$?
	((rc != 0)) || return 0
	((rc == 1)) || stop "不換：查不到大檢查是在哪裡跑的（原因在上面）"
	stop "不換：這個 commit 只在自己的電腦測過。先跑 gh workflow run full.yml --ref rc/$2，它綠了再跑一次 promote（等的時候怎麼看：README〈測試環境〉）"
}

# ── 版本分支：rc/<日期> 裝進測試環境、releases/<日期> 換到正式版，同一次上版兩條同名 ──

# GitHub 上 $1/ 底下的分支，一行一條「提交、分支全名」。連不上時結束碼不是 0。
branches() { git -C "$REPO" ls-remote --heads origin "refs/heads/$1/*"; }
# 從上面那幾行挑出指到 commit $2 的名字（不含 $1/）；好幾條時取最新的，沒有就空的。
name_at() { awk -v c="$2" -v p="refs/heads/$1/" '$1 == c { sub(p, "", $2); print $2 }' | sort -V | tail -1; }
branch_at() { branches "$1" | name_at "$1" "$2"; }

# 今天的日期，在 $1（branches rc 印的）裡用過就編 -2、-3。
free_name() {
	local day name n=1
	day=$(TZ=Asia/Taipei date +%F)
	name=$day
	while grep -q "refs/heads/rc/$name\$" <<<"$1"; do
		n=$((n + 1))
		name=$day-$n
	done
	printf '%s\n' "$name"
}
# 只在這個名字還不存在時推：剛好有人先開了同名的，不把那條移走。
push_rc() { git -C "$REPO" push -q --force-with-lease="refs/heads/rc/$1:" origin "$2:refs/heads/rc/$1"; }

# 替 commit $1 開 rc 分支。已經有就沿用（重裝一次不多開一條）；同一天換了別的 commit 就編 -2、-3。
open_rc() {
	local name taken
	taken=$(branches rc) || stop "連不上 GitHub，沒裝"
	name=$(name_at rc "$1" <<<"$taken")
	if [[ -n $name ]]; then
		say "沿用 rc/$name"
		return
	fi
	name=$(free_name "$taken")
	push_rc "$name" "$1" || stop "rc/$name 沒推上去，沒裝"
	say "開了 rc/$name"
}

# 裝執行檔、整份換掉步驟表（正本是這個 commit 的 tables/）。跟 promote 一樣，裝之前先記下要裝哪一份：
# 正在跑的工作做完一格會比執行檔與步驟表有沒有被換，對得上這兩份紀錄才不停（guard/prints.rs 的 Installed）。
install_files() {
	local built=$REPO/target/release/foreman new=$STAGE_HOME/tables.new old=$STAGE_HOME/tables.old
	local list=$DB.installed-tables-sha256
	say "編執行檔（cargo build）"
	(cd "$REPO" && cargo build --release --locked -p foreman)
	rm -rf "$new" "$old"
	cp -r "$REPO/tables" "$new"
	sha256sum "$built" >"$DB.installed-sha256" || stop "要裝哪一份沒記成（原因在上面），沒裝"
	# 寫完才改名蓋過去：寫一半的清單會讓正在比的工作把沒列到的檔當成拿掉了。
	{ (cd "$new" && find . -type f -exec sha256sum {} +) >"$list.tmp" && mv -T "$list.tmp" "$list"; } ||
		stop "要裝哪幾個步驟表沒記成（原因在上面），沒裝"
	say "裝執行檔到 $STAGE_HOME/bin（cargo install）"
	cargo install --locked --path "$REPO/crates/foreman" --root "$STAGE_HOME"
	# 平常裝的就是上面編好的那份；cargo 又編了一次、內容不同時，改記真的裝上去的。寫不成照樣往下：程式已經換了。
	cmp -s "$built" "$BIN" || sha256sum "$BIN" >"$DB.installed-sha256" ||
		say "裝上去的跟編好的不一樣，新的紀錄沒寫成：正在跑的工作會各停一次，看過按〔重試〕"
	# 改名換上去，不邊刪邊抄：正在比的工作幾乎不會看到缺檔。
	[[ ! -e $STAGE_HOME/tables ]] || mv "$STAGE_HOME/tables" "$old"
	mv "$new" "$STAGE_HOME/tables"
	rm -rf "$old"
}

cmd_setup() {
	[[ ! -e $DB ]] || stop "測試環境已經裝過（$DB 在）；換版用 deploy"
	if ss -ltnH "sport = :$WEB_PORT" | grep -q .; then
		ss -ltnpH "sport = :$WEB_PORT" >&2 || true
		stop "埠 $WEB_PORT 被佔了（上面那行是誰）"
	fi
	local path prepend claude
	path=$(prod_path)
	prepend=$(prod_prepend)
	[[ -n $path && -n $prepend ]] || stop "正式服務檔讀不到 PATH 或 --ai-path-prepend：$PROD_UNIT"
	claude=$(PATH=$path command -v claude) || stop "照正式服務的 PATH 找不到 claude"
	pick_gitleaks
	pick_cswap
	clean_tree
	local head
	head=$(head_commit)
	need_from_main "$head" "" "，沒裝"
	need_green "$head" ""
	need_fixes "$head" ""
	guard_start
	mkdir -p "$STAGE_HOME/outputs" "$STAGE_HOME/passed"
	install_files
	say "建帶記號的資料檔"
	# 建檔之後才失敗會留下空檔（下次 setup 會說「已經裝過」）：那種才印重來提示；路徑上本來就有東西那種不建、不印。
	if ! "$BIN" stage init --db "$DB"; then
		[[ ! -e $DB ]] || say "資料檔建到一半：確認 $STAGE_HOME 是測試環境專用的資料夾後整個刪掉，再重跑 setup" >&2
		exit 1
	fi
	ON_FAIL="setup 沒做完。要從頭重來：$BIN service remove --name $NAME（已經裝了服務的話），確認 $STAGE_HOME 是測試環境專用的資料夾後整個刪掉，再重跑 setup"
	say "發步驟表：改版工作（repo 這一版）、改程式（$FIRST_TABLES 那一版）"
	"$BIN" table publish "$STAGE_HOME/tables/upgrade.toml" --why "測試環境開始用改版工作" --db "$DB"
	local first
	first=$(mktemp -d)
	git -C "$REPO" archive "$FIRST_TABLES" tables | tar -x -C "$first"
	"$BIN" table publish "$first/tables/code-change.toml" --why "測試環境第一版：上一輪真 AI 走過的那一版" --db "$DB"
	rm -rf "$first"
	say "複製練習 repo 到 $STAGE_HOME/playground"
	gh repo clone "$PLAYGROUND" "$STAGE_HOME/playground"
	"$BIN" project set playground --path "$STAGE_HOME/playground" --checks scripts/check.sh \
		--pick web/=web --pick todo/,tests/=py --db "$DB"
	say "驗 Claude Code（約 3 分鐘）"
	PATH=$path "$BIN" claude-check --candidate "$claude" --db "$DB" --ai-path-prepend "$prepend"
	say "裝常駐服務 $NAME（網頁 $WEB_PORT）"
	PATH=$path "$BIN" service install --name "$NAME" --db "$DB" --tables "$STAGE_HOME/tables" \
		--web-port "$WEB_PORT" --outputs "$STAGE_HOME/outputs" --ledger "$STAGE_HOME/outside.log" \
		--github gh --ai claude --ai-path-prepend "$prepend" --gitleaks "$GITLEAKS" \
		--backups "$STAGE_HOME/backups" --cswap "$CSWAP"
	wait_up "$NAME" ""
	head_commit >"$STAGE_HOME/deployed"
	guard_done
	say "測試環境裝好了：http://127.0.0.1:$WEB_PORT/，commit $(head_commit)"
}

cmd_deploy() {
	[[ -e $DB ]] || stop "測試環境還沒裝（$DB 不在）；先 setup"
	# FOREMAN_STAGE_HOME 指錯（例如指到正式那份的資料夾）時不裝：資料檔要帶測試環境記號。
	"$BIN" stage check --db "$DB" >/dev/null || stop "$DB 不是測試環境的資料檔，不裝"
	pick_gitleaks
	pick_cswap
	clean_tree
	local head old
	head=$(head_commit)
	need_from_main "$head" "" "，沒裝"
	# 急修照舊要全過才裝。
	if [[ -n $HOTFIX_RC ]]; then need_green "$head" ""; else need_green_or_running "$head"; fi
	need_fixes "$head" ""
	guard_start
	open_rc "$head"
	# 裝到一半失敗時，服務跑的可能已經是新版：先拿掉舊紀錄，成功才寫，免得替舊 commit 記過關。
	rm -f "$STAGE_HOME/deployed"
	install_files
	say "用新版試跑測試環境的資料檔"
	# 沒過大檢查的版本也裝得進來，資料檔可能已經被它升上去，退不回來。
	ON_FAIL="測試環境的資料檔可能被之前裝的版本升級過，這一版讀不了。照 README〈測試環境〉的「測試環境裝回可用」"
	# 測試環境常常先裝過比正式版新的，資料檔已經升上去，急修這一版（比較舊）讀不回來。
	[[ -z $HOTFIX_RC ]] || ON_FAIL="測試環境的資料檔可能是比急修新的版本留下的：照 README〈急修〉第 5 步的「測試環境太新」重建"
	"$BIN" selfcheck --db "$DB"
	ON_FAIL=
	# 新版才認得 --gitleaks：裝完新版、重起之前由新版自己補進服務檔（已經有就不動；位置在開頭已定好）。
	"$BIN" service add-gitleaks --name "$NAME" --gitleaks "$GITLEAKS"
	"$BIN" service add-cswap --name "$NAME" --cswap "$CSWAP"
	# 測試環境也每天備份（放它自己的資料夾）：不帶的話，換正式版之前沒有真的走過這段程式。
	"$BIN" service add-backups --name "$NAME" --backups "$STAGE_HOME/backups"
	"$BIN" service add-down-notice --name "$NAME"
	old=$(invocation "$NAME")
	systemctl --user restart "$NAME"
	wait_up "$NAME" "$old"
	printf '%s\n' "$head" >"$STAGE_HOME/deployed"
	guard_done
	say "測試環境換成 $head。要用 repo 這一版的步驟表就另外 $BIN table publish（deploy 不自動發布）"
}

# 收掉急修開到一半的工作樹 $1 與本機分支 $2；還沒開出來的那個略過。收的時候再按一次 Ctrl-C 也收完。
undo_hotfix() {
	trap '' INT TERM HUP
	git -C "$REPO" worktree remove --force "$1" 2>/dev/null || true
	git -C "$REPO" branch -q -D "$2" 2>/dev/null || true
}

# 急修的開頭：$@ 是主分支上那筆修正（好幾筆就舊的寫前面）。從正式版那一筆另開一條 rc、一個工作樹，把修正挑過去。
# 先挑成了才開 rc：挑不過去時 GitHub 上什麼都沒多。
cmd_hotfix() {
	(($# > 0)) || stop "要給主分支上那筆修正：scripts/stage.sh hotfix <提交>…"
	command -v node >/dev/null || stop "找不到 node（查修正是不是從主分支挑來的要用）"
	local base file fix sha name taken tree root picks=()
	file=$(installed_file)
	[[ -f $file ]] || stop "不知道正式版裝的是哪一筆（$file 不在）：用 promote 換過一次之後才走得了急修"
	base=$(cat "$file")
	git -C "$REPO" fetch -q origin || stop "連不上 GitHub"
	git -C "$REPO" cat-file -e "$base^{commit}" 2>/dev/null || stop "正式版裝的那一筆（$base）在 GitHub 上找不到"
	git -C "$REPO" grep -q "'rc/\*\*'" "$base" -- .github/workflows/ci.yml ||
		stop "正式版那一筆（$base）還沒有急修要的檢查，急修走不了：用平常的步驟換上主分支最新的綠點"
	for fix in "$@"; do
		sha=$(git -C "$REPO" rev-parse --verify -q "$fix^{commit}") || stop "找不到 $fix 這筆提交"
		git -C "$REPO" merge-base --is-ancestor "$sha" origin/main || stop "$fix 還沒進主分支：修正先照平常的步驟合進去"
		if git -C "$REPO" merge-base --is-ancestor "$sha" "$base" ||
			grep -q "^(cherry picked from commit $sha)\$" <<<"$(git -C "$REPO" log --format=%B "origin/main..$base")"; then
			stop "正式版已經有 $fix"
		fi
		picks+=("$sha")
	done
	taken=$(branches rc) || stop "連不上 GitHub"
	name=$(free_name "$taken")
	root=$(dirname "$(git -C "$REPO" rev-parse --path-format=absolute --git-common-dir)")
	tree=$root/.claude/worktrees/hotfix-$name
	# 本來就在的不是這次開的，下面收尾不能收到它：先開分支佔住名字（同名的只有一個開得成），佔到才設收尾。
	[[ ! -e $tree ]] ||
		stop "$tree 已經在了。確認裡面沒有要留的東西，收掉再來：git worktree remove --force $tree && git branch -D hotfix/$name"
	git -C "$REPO" branch -q --no-track "hotfix/$name" "$base" ||
		stop "本機分支 hotfix/$name 開不成（原因在上面）。是上次留下、用不到的，收掉再來：git branch -D hotfix/$name"
	# 從這裡到推完，停下、被中斷都把這兩樣收掉。訊號要自己接，不能只靠 EXIT：只有這支收到 TERM 時，要等 git 做完才收，
	# 不然收完它又把資料夾開出來；git 剛做完才收到 Ctrl-C 時，不接會當沒事繼續開。
	trap "undo_hotfix $(printf '%q %q' "$tree" "hotfix/$name")" EXIT
	trap 'say "被中斷了，工作樹與本機分支收掉。GitHub 上要是已經有 rc/$name，留著不用管，再開一次會編下一號" >&2; exit 130' INT TERM HUP
	git -C "$REPO" worktree add -q "$tree" "hotfix/$name" || stop "工作樹開不起來（原因在上面）"
	if ! git -C "$tree" cherry-pick -x "${picks[@]}" >&2; then
		# 停在某一筆、卻沒有任何改動：不是撞到，是那筆的內容已經有了。
		if fix=$(git -C "$tree" rev-parse -q --verify CHERRY_PICK_HEAD) && [[ -z $(git -C "$tree" status --porcelain) ]]; then
			stop "正式版本來就是 $fix 改完的樣子，什麼都沒留下。好幾筆一起挑的，拿掉這筆再來；只有這筆的話，先確認正式版壞的是不是這裡"
		fi
		[[ -z $(git -C "$tree" diff --name-only --diff-filter=U) ]] ||
			stop "挑不過去，跟還沒上版的東西改到同一處（看上面 CONFLICT 那幾行），什麼都沒留下。停下來問使用者，不要自己解"
		stop "修正挑不成（原因在上面），什麼都沒留下"
	fi
	if ! node "$REPO/scripts/batch.mjs" picked "$(git -C "$tree" rev-parse HEAD)" >&2; then
		stop "挑過去的來源編號對不回主分支（上面那幾筆），什麼都沒留下"
	fi
	push_rc "$name" "$base" || stop "rc/$name 沒推上去，什麼都沒留下"
	trap - EXIT INT TERM HUP
	say "開了 rc/$name（跟正式版同一筆）。修正挑好在 $tree，照 README〈急修〉第 3 步開 PR"
}

cmd_status() {
	local bad=0 head deployed ai rc said
	head=$(head_commit)
	check() {
		if eval "$2" >/dev/null 2>&1; then
			say "過　$1"
		else
			say "沒過 $1"
			bad=1
		fi
	}
	check "服務 $NAME 在跑" "[[ \$(systemctl --user is-active $NAME) == active ]]"
	check "網頁 $WEB_PORT 打得開" "curl -fsS -o /dev/null http://127.0.0.1:$WEB_PORT/"
	# 服務在跑、這次啟動最後一句不是「沒在跑」才算；原因一起印。
	ai=$(ai_state "$(journal_of "$(invocation "$NAME")")")
	is_idle "$ai" || ai=
	check "AI 在跑${ai:+（$ai）}" "[[ -z \$ai && \$(systemctl --user is-active $NAME) == active ]]"
	check "資料檔帶測試環境記號" "'$BIN' stage check --db '$DB'"
	deployed=$(cat "$STAGE_HOME/deployed" 2>/dev/null || true)
	check "裝上去的是現在這個 commit（$head；裝上去的是 ${deployed:-沒有紀錄}）" "[[ '$deployed' == '$head' ]]"
	check "這個 commit 在測試環境全部過（$STAGE_HOME/passed/$head）" "[[ -f '$STAGE_HOME/passed/$head' ]]"
	# 不用「過」「沒過」開頭：stage-walk.mjs 與 redteam-run.mjs 開走前把「沒過」的當成測試環境壞了，大檢查還在跑就走不了。
	# 問的是裝著的那一筆，只看一次、不等。
	if [[ -z $deployed ]]; then
		say "大檢查　沒有裝上去的紀錄，沒有查"
		bad=1
	else
		rc=0
		said=$(full_check "$deployed") || rc=$?
		((rc != 2)) || said="查不到（原因在上面）"
		say "大檢查　${deployed:0:8} $said"
		((rc == 0)) || bad=1
	fi
	return "$bad"
}

# 這台一次只跑一份真瀏覽器檢查（scripts/web-check.mjs 的 takeTurn，鎖檔與 .who 的欄位兩邊一樣；
# 鎖檔路徑 tests/stage_script_readme.rs 對兩邊）。換版的兩份先由這裡一起拿一次：兩份同時跑、別人等。
# 拿到就 export FOREMAN_BROWSER_HELD_BY：兩份 node 繼承了握著鎖的代號，web-check 核對這支真的握著就不再排。
# 開不了鎖檔、沒有 flock、排滿 30 分鐘還沒輪到：印一行、不拿鎖照樣往下，交給兩份各自排（前面卡住時它們會改排備用位置），不讓換版停下。
BROWSER_LOCK=${FOREMAN_BROWSER_LOCK:-/tmp/foreman-browser.lock}
# 30 分鐘：前面正常一份最多約 10 分鐘，等滿多半是卡住了，交給兩份 web-check 的卡住判斷；換版常等超過 10 分鐘時先查誰一直握著。
BROWSER_WAIT_S=1800
BROWSER_FD=""
TICKET_OWNER="" # 替兩份截圖拿號碼牌的那支小程式：牌的主人，截圖跑完收掉它、牌就放出來
TICKET_SET=""   # 這支自己 export 的是哪個號碼牌變數：收尾只拿掉自己設的，外層傳進來的照留
# 號碼牌（scripts/ticket.mjs，這台同時最多幾件重活）：兩份截圖算一件，先拿牌再拿截圖鎖（先後見 ticket.mjs 檔頭）；
# 截圖鎖有人握著就先等它空了才排牌，不拿著牌空等。牌的主人是一支盯著這支腳本的 tail：截圖跑完（browser_let_go）收掉它就放牌，
# 這支中途停掉它也跟著結束，牌不會被留著。拿到就 export，兩份 web-check 認得不再拿；排滿或出錯照跑，也叫它們別排。
ticket_turn() {
	tail --pid="$BASHPID" -f /dev/null &
	TICKET_OWNER=$!
	disown "$TICKET_OWNER"
	# 結束碼：0 這次拿到、3 不用拿（外層已經有這類，環境照舊）、其他是排滿或出錯。
	local rc=0
	node scripts/ticket.mjs take --for "$TICKET_OWNER" --what "stage.sh promote" --wait-free "$BROWSER_LOCK" || rc=$?
	case $rc in
		0) export FOREMAN_TICKET_HELD_BY=$TICKET_OWNER; TICKET_SET=FOREMAN_TICKET_HELD_BY ;;
		3) ;;
		*) export FOREMAN_TICKET_SKIP=1; TICKET_SET=FOREMAN_TICKET_SKIP ;;
	esac
}
# 排了幾秒寫成給人看的：不到一分鐘寫秒，不然寫分鐘。
browser_span() { if (($1 >= 60)); then echo "$(($1 / 60)) 分鐘"; else echo "$1 秒"; fi; }
browser_turn() {
	local start=$SECONDS waited=0 rc=0 queued=0 tmp
	ticket_turn
	if ! exec {BROWSER_FD}>>"$BROWSER_LOCK"; then
		BROWSER_FD=""
		say "開不了真瀏覽器檢查的鎖檔 $BROWSER_LOCK：這次不替兩份排隊"
		return 0
	fi
	flock -n "$BROWSER_FD" 2>/dev/null || rc=$?
	while ((rc == 1 && waited < BROWSER_WAIT_S)); do
		((queued)) || say "前面有一份真瀏覽器檢查在跑，等它跑完再開始（每分鐘說一次）"
		queued=1
		rc=0
		flock -w 60 "$BROWSER_FD" || rc=$?
		waited=$((SECONDS - start))
		((rc != 1)) || say "還在等前面那份真瀏覽器檢查（已等 $(browser_span "$waited")）"
	done
	if ((rc != 0)); then
		if ((rc == 1)); then
			say "排了 $(browser_span "$waited") 還沒輪到：不替兩份拿鎖，交給它們各自排"
		else
			say "真瀏覽器檢查排隊出錯（flock 結束碼 $rc，找不到 flock 是 127）：這次不替兩份排隊"
		fi
		browser_let_go
		return 0
	fi
	((!queued)) || say "輪到換版的真瀏覽器檢查（排了 $(browser_span "$waited")）"
	# 先寫暫存檔再換上去；寫不成不算錯，排隊的人只是少看到幾個字。
	if tmp=$(mktemp "$BROWSER_LOCK.who.XXXXXX" 2>/dev/null); then
		printf 'pid=%s\ndir=%s\nwhat=stage.sh promote\nsince=%s\n' "$BASHPID" "$REPO" "$(date +%s)" >"$tmp" &&
			mv -f "$tmp" "$BROWSER_LOCK.who" || rm -f "$tmp"
	fi
	# 要在握著代號的這支 shell 裡（不是子 shell），兩份 web-check 核對的就是它。
	export FOREMAN_BROWSER_HELD_BY=$BASHPID
}
# 兩份都跑完之後放開：之後起的程式（驗 Claude Code、裝、重起）不帶著鎖。沒拿過時什麼都不做。
browser_let_go() {
	if [[ -n $TICKET_OWNER ]]; then
		kill "$TICKET_OWNER" 2>/dev/null || true
		TICKET_OWNER=""
		[[ -z $TICKET_SET ]] || unset "$TICKET_SET"
		TICKET_SET=""
	fi
	[[ -n $BROWSER_FD ]] || return 0
	exec {BROWSER_FD}>&-
	BROWSER_FD=""
	unset FOREMAN_BROWSER_HELD_BY
}

# 等一份真瀏覽器檢查跑完。$1 行程編號、$2 紀錄檔名、$3 是哪一份；過了回 0，沒過印原因、回 1。
web_passed() {
	local out=$REPO/target/web-shots-promote/$2 rc=0
	wait "$1" || rc=$?
	if ((rc == 0)); then
		tail -n 1 "$out.txt"
		return 0
	fi
	say "$3沒過：" >&2
	# 同一條會重複上百次（真程式那份每行前面還帶截圖名或段名）：同一個問題只留一次，別種問題才不會被擠掉。
	# 這四種後面帶得出是哪個元素、哪句錯，從那個詞起比對；其他（橫向捲動這類只有前面寫得出哪個畫面）整行比對。
	# 四個詞抄自 scripts/web-check.mjs，tests/stage_script_readme.rs 確認那邊還有。
	awk '/^  / { k = $0; if (match($0, /(字太小|對比不夠|安全設定攔截|主控台錯誤)/)) k = substr($0, RSTART); if (!seen[k]++) print }' "$out.txt" | tail -n 20 >&2
	# 最後一行平常是總數；中途丟錯時是問題行，上面印過了。
	tail -n 1 "$out.txt" | grep -v '^  ' >&2 || true
	tail -n 20 "$out.err" >&2
	((rc == 1)) || say "這份檢查跑不起來（結束碼 $rc）" >&2
	return 1
}

# 備份從 $1 換到 $2 之前：本機保護清單還寫著舊位置就停。不改的話，重起後每次派工還會去看舊的那顆硬碟
# （換位置多半就是因為它壞了），新的位置測試環境那支也擋不到。
guard_list_moved() {
	local old=${1%/} new=${2%/} file=${XDG_CONFIG_HOME:-$HOME/.config}/foreman/guard.toml found
	[[ -n $old && $old != "$new" && -f $file ]] || return 0
	found=$(grep -nF -e "\"$old\"" -e "'$old'" -e "\"$old/\"" -e "'$old/'" "$file" | grep -vE '^[0-9]+:[[:space:]]*#' || true)
	[[ -z $found ]] ||
		stop "不換：備份要從 $old 換到 $new，本機保護清單還寫著舊位置。先把 $file 這一行改成新的再重跑：$found"
}

cmd_promote() {
	local head db rc
	head=$(head_commit)
	# 呼叫的人 shell 裡設的 Node 外掛不該影響換版檢查。
	unset NODE_OPTIONS
	[[ -z $(git -C "$REPO" status --porcelain) ]] ||
		stop "不換：工作樹有還沒提交的改動"
	[[ -f $STAGE_HOME/passed/$head ]] ||
		stop "不換：這個 commit（$head）還沒在測試環境全部過（先 deploy，再跑 node scripts/stage-walk.mjs）"
	need_from_main "$head" "不換：" ""
	need_green "$head" "不換："
	need_fixes "$head" "不換："
	rc=$(branch_at rc "$head") || stop "不換：連不上 GitHub，查不到 rc 分支"
	[[ -n $rc ]] || stop "不換：沒有 rc 分支指到這個 commit（先 deploy）"
	need_github "$head" "$rc"
	db=$(prod_db)
	[[ -n $db ]] || stop "不換：正式服務檔讀不到 --db：$PROD_UNIT"
	# 備份做不成就不換：能先看出來的先看，不要等編譯與瀏覽器檢查跑完才發現。
	local old_backups
	old_backups=$(prod_backups || true)
	local backups=${FOREMAN_STAGE_BACKUPS:-$old_backups}
	[[ $backups == /* ]] ||
		stop "不換：不知道換版前的備份要放哪，用 FOREMAN_STAGE_BACKUPS=<另一顆硬碟上的完整路徑> 指給我"
	# 這幾個字寫進服務檔會加倍或跳脫，下次從服務檔讀回來就不是同一個資料夾了。
	[[ $backups != *[%\$\"\\]* ]] ||
		stop "不換：放備份的 $backups 裡有 %、\$、\" 或 \\，換一個沒有這些字的資料夾"
	guard_list_moved "$old_backups" "$backups"
	[[ -d $(dirname "$backups") ]] ||
		stop "不換：放備份的 $backups 的上一層不在（那顆硬碟可能沒接上）"
	# 裝之前要先驗 Claude Code，照正式服務看到的 PATH 找；少一樣就停，不等編完才發現。
	local path prepend claude
	path=$(prod_path)
	prepend=$(prod_prepend)
	[[ -n $path && -n $prepend ]] || stop "不換：正式服務檔讀不到 PATH 或 --ai-path-prepend：$PROD_UNIT"
	claude=$(PATH=$path command -v claude) || stop "不換：照正式服務的 PATH 找不到 claude"
	pick_gitleaks
	pick_cswap
	say "測試環境的過關紀錄：$(cat "$STAGE_HOME/passed/$head")"
	cd "$REPO"
	# 下面這幾步就是 README「換新版之前先試跑」的步驟，一邊改另一邊要跟著改。
	cargo build --release --locked -p foreman
	# 真瀏覽器檢查剛編出來的這一份，兩種同時跑約 2 分鐘；沒過就停，正式那套還沒被碰到。
	# 只停掉這支腳本時，那兩支可能還在跑（最多約 2 分鐘）：先等它們結束再重跑。
	rm -rf target/web-shots-promote
	mkdir -p target/web-shots-promote
	local fixtures real bad=()
	# 這台一次只跑一份真瀏覽器檢查（見 browser_turn）：換版的兩份先一起拿一次，同時跑、別人等。
	browser_turn
	say "用真瀏覽器檢查新首頁（兩份同時跑，約 2 分鐘）"
	node scripts/web-check.mjs --out target/web-shots-promote/fixtures >target/web-shots-promote/fixtures.txt 2>target/web-shots-promote/fixtures.err &
	fixtures=$!
	node scripts/web-check.mjs --foreman target/release/foreman --out target/web-shots-promote/real >target/web-shots-promote/real.txt 2>target/web-shots-promote/real.err &
	real=$!
	web_passed "$fixtures" fixtures 假資料那份 || bad+=("假資料那份")
	web_passed "$real" real 真程式那份 || bad+=("真程式那份")
	browser_let_go
	((${#bad[@]} == 0)) || stop "不換：真瀏覽器檢查沒過（${bad[*]}），全部紀錄在 target/web-shots-promote/"
	# 新版的檢查改過時在這裡先驗：等重起才驗的話，沒過正式服務就停著（12-22 停過 23 分鐘）。
	# 舊版照常在跑，兩版的結果各記各的。放試跑之前：試跑過了要緊接著裝。
	(
		PATH=$path
		target/release/foreman claude-check --if-needed --db "$db" --candidate "$claude" --ai-path-prepend "$prepend"
	) || stop "不換：新版驗 Claude Code 沒過或沒驗成（原因在上面），正式那套沒動"
	target/release/foreman selfcheck --db "$db"
	# cargo install 照工作樹編：試跑那幾分鐘裡 commit 或工作樹變了，裝的就不是驗過的那份。
	[[ $(head_commit) == "$head" && -z $(git status --porcelain) ]] ||
		stop "不換：試跑之後 commit 或工作樹變了"
	# 連當時的程式、服務檔與「裝的是哪一筆」一起留：新版有問題時退得回去。一定在 cargo install 之前，之後就是新版的了。
	# 上次裝好才被中斷的話，正式的程式已經是新的，再留一次會把新的當成舊的：這次只備份資料檔，舊程式認上次那份。
	# 「$db.installed-from」兩行：上次換成哪一筆、換之前的舊程式在哪一份備份。
	local installed from=$db.installed-from was="" kept="" keep=() made now before
	installed=$(dirname "$db")/installed-commit
	if [[ -f $from ]]; then { read -r was && read -r kept; } <"$from" || kept=""; fi
	[[ -z $kept || -f $kept/program/foreman ]] || say "上次換之前的舊程式記在 $kept，現在讀不到"
	now=$(cat "$installed" 2>/dev/null || true)
	before=$(cat "$kept/program/installed-commit" 2>/dev/null || true)
	# 裝好、還沒記是哪一筆就斷：紀錄還是換之前那筆，不是上次要換的。記了才斷、或同一筆重換：紀錄已經是這一筆。都不是就照常留。
	if [[ -f $kept/program/foreman ]] && ! cmp -s "$kept/program/foreman" "$(prod_bin)" &&
		[[ ($now == "$before" && $was != "$now") || ($now == "$head" && $was == "$head") ]]; then
		say "正式的程式已經是上次換版裝的那份：這次只備份資料檔，換之前的舊程式在 $kept"
	else
		# 上次裝好、記了才斷（或起不來），這次改換另一筆：正式的程式照常留，但它沒換完過，要說再往前那份在哪。
		if [[ -n $kept && $now == "$was" && $was != "$head" && -z $(branch_at releases "$was" || true) ]]; then
			say "上次換的 $was 沒換完：這次照常留它的程式，再往前那一版在 $kept"
		fi
		kept=""
		keep=(--keep "$(prod_bin)" --keep "$PROD_UNIT")
		if [[ -f $installed ]]; then keep+=(--keep "$installed"); fi
	fi
	made=$(
		target/release/foreman backup --db "$db" --to "$backups" "${keep[@]}"
	) || stop "不換：換版前的備份沒做成（原因在上面），正式那套沒動"
	say "$made"
	if [[ -z $kept ]]; then kept=$(sed -n 's/^備份好了：\(.*-manual\)（第 .*/\1/p' <<<"$made"); fi
	# 先寫旁邊、等磁碟再改名：再跑那次新程式早就裝好了，寫到一半又斷的話，不能連原本記著的位置都沒了。
	[[ -f $kept/program/foreman ]] && printf '%s\n%s\n' "$head" "$kept" >"$from.new" && sync "$from.new" && mv "$from.new" "$from" ||
		stop "不換：舊程式留在哪一份備份沒記成，正式那套沒動"
	# 裝之前先記下要裝哪一份：正在跑的工作做完一格會比執行檔有沒有被換，對得上這份才不停（guard/prints.rs 的 Installed）。
	sha256sum target/release/foreman >"$db.installed-sha256" ||
		stop "不換：要裝哪一份沒記成（原因在上面），正式那套沒動"
	cargo install --locked --path crates/foreman
	# 程式這一刻就換了：後面哪一步沒過，裝著的都是這一筆。
	printf '%s\n' "$head" >"$installed.new"
	mv "$installed.new" "$installed"
	# 平常裝的就是上面編好的那份；cargo 又編了一次、內容不同時，改記真的裝上去的。寫不成照樣往下重起：程式已經換了。
	cmp -s target/release/foreman "${CARGO_HOME:-$HOME/.cargo}/bin/foreman" ||
		sha256sum "${CARGO_HOME:-$HOME/.cargo}/bin/foreman" >"$db.installed-sha256" ||
		say "裝上去的跟編好的不一樣，新的紀錄沒寫成：正在跑的工作會各停一次，看過按〔重試〕"
	# 新版才認得 --gitleaks：裝完新版、重起之前由新版自己補進服務檔（位置在開頭已定好，找不到早就停了）。
	"${CARGO_HOME:-$HOME/.cargo}/bin/foreman" service add-gitleaks --name foreman --gitleaks "$GITLEAKS"
	"${CARGO_HOME:-$HOME/.cargo}/bin/foreman" service add-cswap --name foreman --cswap "$CSWAP"
	"${CARGO_HOME:-$HOME/.cargo}/bin/foreman" service add-backups --name foreman --backups "$backups"
	"${CARGO_HOME:-$HOME/.cargo}/bin/foreman" service add-down-notice --name foreman
	local old
	old=$(invocation foreman)
	systemctl --user restart foreman
	wait_up foreman "$old"
	git -C "$REPO" push -q origin "$head:refs/heads/releases/$rc" ||
		stop "正式版已經換成 $head，但 releases/$rc 沒推上去。補推：git push origin $head:refs/heads/releases/$rc"
	say "正式那套換成 $head（releases/$rc）"
}

case ${1:-} in
setup) cmd_setup ;;
deploy) cmd_deploy ;;
status) cmd_status ;;
hotfix) cmd_hotfix "${@:2}" ;;
promote) cmd_promote ;;
*)
	sed -n '2,10p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//' >&2
	exit 2
	;;
esac
