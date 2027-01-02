#!/usr/bin/env node
// 合併前的檢查（scripts/checks.sh small，與 foreman 自己的檢查）要跑哪幾個後端測試檔，由這支照「這次改到哪些檔」挑，
// 其他留給合併後的大檢查。大檢查一律全跑，只有在 GitHub 分份時問這支怎麼分（不給 --base，見下面「沒給 --base」那句）。
//
// 每個測試檔都要分類：TESTS 寫改到哪些檔才跑它，掃過全部程式碼的寫進 EVERY_TIME。沒分類的 --problems 會報，檢查會紅。
// 改到的檔裡有一個符合下面任一條，就跑那個測試檔：
//   - TESTS 寫了那個路徑。
//   - 改到它自己，或它直接、間接用到的共用模組（tests/<名字>/）。
//   - 它會讀那個檔（從原始碼查，見 readsOf）。看不出讀哪個檔的，當成整個 repo 都讀；會起網頁伺服器的，當成送出去的網頁檔都讀。
//   - 改到 tests/fixtures/<名字>，而它或它用到的模組提到這個名字。
//   - 改到核心套件，而它是核心套件自己的測試（都很小，不值得挑）。
// 只改文件（根目錄的 .md）：一個都不跑。
// 全部都跑的，都會印原因：改到 ALL 那幾種（編譯設定、檢查腳本自己）、改到沒有任何測試對得到的檔、什麼都沒改、比不出改了什麼。
// 往多跑的方向倒：讀法認不得的照跑。想不跑要在 READS_ANYWAY 寫理由。
//
//   git diff -z --name-only <提交> | node scripts/long-tests.mjs small --base <提交> --to <資料夾> [--part 2/4] [--list]
//       從標準輸入讀這次改到的檔（用 NUL 隔開）。印這次算哪一種、跑幾個，並在 <資料夾> 寫：
//         skip        留給大檢查的，一行一個
//         elsewhere   分給別份跑的
//         run         這裡要跑的；空的就是一個都不用跑
//         docs-only   有這個檔：只改文件
//         everything  有這個檔：該全跑，其他步驟也要全開
//       沒給 --base 就當成比不出來：全部都跑、一樣可以分份。
//   … node scripts/long-tests.mjs small --base <提交> --to <資料夾> --kind    只印這次算哪一種、寫後兩個記號檔
//   node scripts/long-tests.mjs --problems     這份清單自己有沒有寫錯、寫漏；有就一行一個印出來、結束碼 1；沒有就印分類了幾個
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { dirname, join, posix, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const REPO = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const SRC = 'crates/foreman/src/';
const CORE = 'crates/foreman-core/src/';

// 每個測試檔 → 改到哪些檔才要跑它（開頭比對）。全部都要有一列，沒有的 --problems 會報、檢查會紅。
// 寫「那個檔的行為主要由它驗」的；只是拿來搭場景的（開資料檔、走流程、假的 GitHub）不寫，不然每次都全跑。
// 測試檔直接讀的檔也要寫（--problems 會查）。該跑的沒跑，壞掉的地方要到合併後才發現，所以拿不準就寫寬一點。
// 同一個檔兩次在大檢查才紅、小檢查都沒挑到：把它的路徑加寬。掃過全部程式碼的寫進 EVERY_TIME。
const TESTS = {
  access_watch: [`${SRC}access.rs`, `${SRC}cmd_access.rs`, `${SRC}cmd_run.rs`, `${SRC}timer_watch.rs`, `${SRC}cli.rs`],
  always_a_way_out: [
    CORE, `${SRC}engine/program/github`, `${SRC}engine/program/workspace/`, `${SRC}store/`, `${SRC}web/`, `${SRC}wrap_view.rs`, 'examples/tables/next/demo-gates.toml', 'tables/code-change.toml',
    'tables/lead.toml', 'tables/prevent-ask.toml', 'tables/project-check.toml', 'tables/prompts/upgrade', 'tables/redteam.toml', 'tables/report.toml', 'tables/small-fix.toml', 'tables/topic.toml',
    'tables/upgrade.toml', 'web/format/',
  ],
  backup: [`${SRC}backup.rs`, `${SRC}backup_work.rs`, `${SRC}store/read.rs`, `${SRC}store/writer.rs`, `${SRC}taipei.rs`],
  backup_daily: [`${SRC}backup.rs`, `${SRC}backup_daily.rs`, `${SRC}taipei.rs`],
  backup_put_back: [`${SRC}backup.rs`, `${SRC}backup_put_back.rs`, `${SRC}backup_work.rs`, `${SRC}cmd_backup.rs`, `${SRC}engine/program/workspace`, `${SRC}workspace/`, `${SRC}taipei.rs`],
  backup_work: [`${SRC}backup_work.rs`, `${SRC}engine/program/workspace/rerun_mark.rs`, `${SRC}paused_work.rs`, `${SRC}workspace/`],
  batch_watch: [`${SRC}batch_watch.rs`, `${SRC}cmd_run.rs`, 'scripts/batch-local.mjs', 'scripts/batch.mjs', `${SRC}taipei.rs`],
  board_plan: [`${SRC}cmd_board/`, 'tables/code-change.toml', 'tables/report.toml', 'tables/small-fix.toml', 'tables/topic.toml'],
  build_sweep: [`${SRC}build_sweep.rs`, `${SRC}cmd_run.rs`, `${SRC}store/read.rs`, `${SRC}worker/watch.rs`, `${SRC}workspace/`],
  card_rounds: [`${CORE}card.rs`, `${SRC}worker/message.rs`, `${SRC}worker/parts.rs`, `${SRC}worker/polish.rs`, `${SRC}worker/run.rs`, `${SRC}worker/watch.rs`],
  chat_flow: [`${SRC}store/chat.rs`, `${SRC}web/data/job.rs`, `${SRC}web/press/`, `${SRC}worker/editor.rs`, `${SRC}worker/gate.rs`, `${SRC}worker/message.rs`, `${SRC}worker/parts.rs`, `${SRC}worker/talks.rs`, `${SRC}worker/watch.rs`],
  check_alongside: [`${SRC}claude_`, `${SRC}cmd_claude_check.rs`, `${SRC}cmd_run.rs`, `${SRC}worker/queue.rs`, `${SRC}worker/service.rs`],
  check_words: [`${SRC}engine/program/check_words.rs`, `${SRC}store/apply.rs`, `${SRC}store/read.rs`, `${SRC}store/said.rs`, `${SRC}worker/watch.rs`, 'examples/tables/style/jargon.txt'],
  checkup: [`${SRC}worker/checkup`, `${SRC}guard/prints.rs`, `${SRC}guard/mod.rs`, `${SRC}store/read.rs`, `${SRC}worker/message.rs`, `${SRC}worker/parts.rs`],
  checkup_flow: [`${SRC}engine/program/github/mod.rs`, `${SRC}store/apply.rs`, `${SRC}store/checkup.rs`, `${SRC}store/read.rs`, `${SRC}store/snap.rs`, `${SRC}store/stall.rs`, `${SRC}store/writer.rs`, `${SRC}web/data/mod.rs`, `${SRC}worker/checkup`, `${SRC}worker/message.rs`, `${SRC}worker/name.rs`, `${SRC}worker/watch`, `${SRC}cmd_job/show.rs`, `${SRC}cmd_job/text.rs`],
  checkup_hide: [`${CORE}recover.rs`, `${SRC}cmd_job/text.rs`, `${SRC}notify/`, `${SRC}store/checkup.rs`, `${SRC}store/mod.rs`, `${SRC}store/read.rs`, `${SRC}web/data/job.rs`, `${SRC}web/data/sort.rs`, `${SRC}worker/watch/checkup_round.rs`],
  checks_leftovers: [`${SRC}cmd_program.rs`, `${SRC}engine/program/pen.rs`, `${SRC}engine/program/probe.rs`, `${SRC}engine/program/run_checks.rs`],
  checks_queue: [`${SRC}checks_queue.rs`, 'scripts/checks.sh', 'scripts/queue.sh', 'scripts/test-parallel.sh', 'scripts/ticket.mjs', 'scripts/cargo-ticket', 'scripts/web-check.mjs', `${SRC}ticket.rs`],
  checks_script: [`${CORE}check_report.rs`, `${CORE}check_run.rs`, 'scripts/checks', 'scripts/queue.sh', 'scripts/long-tests.mjs', 'scripts/test-guard.mjs', 'scripts/test-parallel.sh', 'scripts/test-removals.txt', 'scripts/test-seconds.mjs', 'scripts/web-check', 'scripts/web-dev.mjs', 'scripts/job-id.mjs'],
  ci_files: ['.github/workflows/', 'CLAUDE.md', 'README.md', 'scripts/batch.mjs', 'scripts/checks.sh'],
  ci_in_prompt: [`${SRC}engine/program/github/ci_log.rs`, `${SRC}engine/program/github/ci_now.rs`, `${SRC}engine/program/github/left.rs`, `${SRC}engine/program/github/no_machine.rs`, `${SRC}github/fake.rs`, `${SRC}github/gh.rs`, `${SRC}worker/message.rs`, `${SRC}worker/parts.rs`, `${SRC}worker/run.rs`, `${SRC}worker/watch.rs`, 'tables/code-change.toml', 'tables/small-fix.toml'],
  ci_look: [`${SRC}engine/program/workspace/ci.rs`, `${SRC}scratch.rs`],
  claude_check: [`${SRC}claude_`, `${SRC}cmd_claude_check.rs`, `${SRC}guard/helpers.rs`, `${SRC}guard/rules.rs`, `${SRC}worker/claude`, `${SRC}worker/helpers.rs`, `${SRC}worker/launch.rs`],
  claude_keeper: [`${SRC}claude_keeper.rs`, `${SRC}claude_versions.rs`, `${SRC}cmd_claude_check.rs`],
  claude_long: [`${SRC}worker/stall`, `${SRC}worker/watch.rs`],
  claude_real: [`${SRC}cmd_claude_check.rs`, `${SRC}guard/`, `${SRC}worker/checkup`, `${SRC}worker/claude`, `${SRC}worker/launch.rs`, `${SRC}worker/stall`],
  claude_versions: [`${SRC}claude_`, `${SRC}cmd_claude_check.rs`, `${SRC}guard/model.rs`, `${SRC}worker/claude`],
  cli_backup: ['README.md', `${SRC}backup`, `${SRC}cmd_backup.rs`, `${SRC}cmd_run.rs`, `${SRC}store/aside.rs`, `${SRC}worker/talks.rs`, 'scripts/stage.sh', `${SRC}cli.rs`, `${SRC}exit.rs`, `${SRC}taipei.rs`],
  cli_board: [`${SRC}store/brief.rs`, `${SRC}cmd_board/`, `${SRC}cmd_job/mod.rs`, `${SRC}engine/program/github/issue.rs`, `${SRC}store/apply.rs`, `${SRC}store/chore`, `${SRC}store/codes.rs`, `${SRC}store/mainline.rs`, `${SRC}cli.rs`, `${SRC}exit.rs`, `${SRC}taipei.rs`],
  cli_prevent: ['README.md', `${SRC}cli.rs`, `${SRC}cmd_prevent/`, `${SRC}inbox/`, `${SRC}prevent_view.rs`, `${SRC}store/prevent`, `${SRC}store/read.rs`],
  cli_takeover: ['README.md', `${SRC}cmd_job/`, `${SRC}store/settled.rs`, `${SRC}store/mainline.rs`, `${SRC}cmd_mainline.rs`, `${SRC}store/chore_home.rs`, `${SRC}store/conclusion.rs`, `${SRC}store/grant.rs`, `${SRC}store/leftovers`, `${SRC}store/probe.rs`, `${SRC}store/said.rs`, `${SRC}store/look.rs`, `${SRC}store/read.rs`, `${SRC}store/sorted.rs`, `${SRC}store/talks.rs`, `${SRC}cli.rs`, `${SRC}web/data/`, `${SRC}wrap_view.rs`, `${SRC}web/press/table.rs`, 'web/js/views.js', 'web/js/text.js', 'web/js/rows.js', `${SRC}store/settle_wait.rs`],
  cli_said: [`${SRC}cmd_job/said.rs`, `${SRC}cmd_job/settled.rs`, `${SRC}store/settled.rs`, `${SRC}cmd_job/takeover`, `${SRC}cmd_job/talk.rs`, `${SRC}cmd_job/args.rs`, `${SRC}inbox/peer.rs`, `${SRC}inbox/serve.rs`, `${SRC}store/leftovers.rs`, `${SRC}store/sorted.rs`, `${SRC}typed.rs`],
  job_search: [`${SRC}cmd_job/search.rs`, `${SRC}cmd_job/args.rs`, `${SRC}search/`, `${SRC}store/search.rs`, `${SRC}cmd_run.rs`, `${SRC}read_file.rs`, `${SRC}worker/collect.rs`, `${SRC}guard/mod.rs`],
  cli_settled: [`${SRC}cmd_job/settled.rs`, `${SRC}cmd_job/said.rs`, `${SRC}cmd_job/show.rs`, `${SRC}cmd_mainline.rs`, `${SRC}cli.rs`, `${SRC}cmd_job/args.rs`, `${SRC}inbox/`, `${SRC}store/settled.rs`, `${SRC}store/sorted.rs`, `${SRC}store/mainline.rs`, `${SRC}store/settle_wait.rs`],
  cli_subproject: [`${SRC}cli.rs`, `${SRC}cmd_job/`, `${SRC}cmd_subproject.rs`, `${SRC}guard/control.rs`, `${SRC}inbox/`, `${SRC}store/subproject.rs`, `${SRC}store/writer.rs`],
  cli_discuss: ['README.md', `${SRC}cmd_job/`, `${SRC}store/leftovers`, 'tables/code-change.toml', 'tables/small-fix.toml', `${SRC}cli.rs`],
  cli_help: [`${SRC}cli.rs`, `${SRC}cmd_job/args.rs`, 'examples/tables/demo-gates.toml'],
  cli_job: [
    `${SRC}taipei.rs`, 'README.md', `${CORE}card.rs`, `${SRC}cli.rs`, `${SRC}cmd_job/`, `${SRC}cmd_mainline.rs`, `${SRC}store/mainline.rs`, `${SRC}store/subproject.rs`, `${SRC}engine/program/github/mod.rs`, `${SRC}store/denials.rs`, `${SRC}store/helpers.rs`,
    `${SRC}store/schema.rs`, `${SRC}store/stall.rs`, `${SRC}worker/account_switch.rs`, 'examples/tables/code-change.toml', 'examples/tables/demo-gates.toml', 'examples/tables/next/demo-gates.toml',
    'tables/report.toml', 'tables/small-fix.toml', 'tables/topic.toml', 'tables/upgrade.toml',
  ],
  cli_job_edit: [`${SRC}cli.rs`, `${SRC}cmd_job/`, `${SRC}store/brief.rs`, `${SRC}store/due.rs`, `${SRC}store/look.rs`, `${SRC}store/mainline.rs`, `${SRC}store/talks.rs`],
  cli_job_fix: [`${CORE}decide.rs`, `${SRC}cli.rs`, `${SRC}cmd_job/`, 'examples/tables/demo-gates.toml'],
  cli_job_inbox: [`${SRC}cmd_job/`, `${SRC}cmd_small.rs`, `${SRC}cmd_upgrade.rs`, `${SRC}cmd_versions.rs`, `${SRC}inbox/`, `${SRC}worker/gate.rs`, 'tables/lead.toml', 'tables/upgrade.toml', 'web/js/text.js', `${SRC}cli.rs`],
  cli_job_lead: ['README.md', `${SRC}cli.rs`, `${SRC}cmd_job/`, `${SRC}store/lead_`, 'tables/lead.toml'],
  cli_note: ['README.md', `${SRC}cli.rs`, `${SRC}cmd_note/`, `${SRC}inbox/`, `${SRC}store/notes.rs`, 'tables/code-change.toml', 'tables/small-fix.toml'],
  cli_notify: [`${SRC}cmd_notify.rs`, `${SRC}cmd_run.rs`, `${SRC}notify/`, `${SRC}worker/gate.rs`, 'examples/tables/demo-program.toml', `${SRC}cli.rs`, `${SRC}exit.rs`],
  cli_project: [`${SRC}cli.rs`, `${SRC}cmd_mainline.rs`, `${SRC}cmd_outputs.rs`, `${SRC}cmd_project.rs`, `${SRC}engine/program/github/title.rs`, `${SRC}only_you.rs`, `${SRC}store/probe.rs`, `${SRC}store/writer.rs`, `${SRC}worker/lessons.rs`, 'tables/small-fix.toml'],
  cli_run: ['README.md', `${SRC}cli.rs`, `${SRC}cmd_run.rs`, `${SRC}exit.rs`, `${SRC}load.rs`, `${SRC}pace_watch.rs`, `${SRC}store/codes.rs`, `${SRC}worker/watch.rs`, 'examples/tables/demo-program.toml'],
  cli_run_claude: [`${SRC}claude_`, `${SRC}cmd_claude_check.rs`, `${SRC}cmd_run.rs`, `${SRC}guard/machine.rs`, `${SRC}guard/places.rs`, `${SRC}worker/claude`, `${SRC}worker/decoy.rs`, `${SRC}cli.rs`, `${SRC}exit.rs`],
  cli_selfcheck: ['crates/foreman/migrations/', `${SRC}cli.rs`, `${SRC}cmd_selfcheck.rs`, `${SRC}inbox/door.rs`, `${SRC}inbox/serve.rs`, `${SRC}store/aside.rs`, `${SRC}store/read.rs`, `${SRC}store/schema.rs`, 'examples/tables/demo-gates.toml', `${SRC}exit.rs`],
  cli_stats: [`${SRC}cmd_stats.rs`, `${SRC}stats.rs`, `${SRC}taipei.rs`, 'tables/lead.toml', 'tables/project-check.toml', 'tables/small-fix.toml', 'tables/topic.toml', 'tables/upgrade.toml', `${SRC}cli.rs`],
  cli_table: [`${CORE}actions.rs`, `${CORE}table.rs`, `${SRC}cmd_table.rs`, 'examples/tables/', 'tables/code-change.toml', 'tables/small-fix.toml', `${SRC}cli.rs`, `${SRC}exit.rs`],
  cli_walk: [`${CORE}decide.rs`, `${CORE}snapshot.rs`, `${CORE}table.rs`, `${SRC}cmd_job/text.rs`, `${SRC}cmd_table.rs`, `${SRC}cmd_walk.rs`, 'examples/tables/', 'examples/walks/', 'tables/checks/', 'tables/code-change.toml', 'tables/lead.toml', 'tables/prompts/', 'tables/small-fix.toml', 'tables/style/', `${SRC}cli.rs`, `${SRC}exit.rs`],
  code_loan: [`${CORE}decide.rs`, `${SRC}store/apply.rs`, `${SRC}store/grant.rs`, `${SRC}store/loan.rs`, `${SRC}store/waits.rs`, `${SRC}store/writer.rs`],
  code_loan_cli: [`${SRC}cmd_job/loan.rs`, `${SRC}inbox/loan.rs`, `${SRC}store/loan.rs`, `${SRC}workspace/mod.rs`, `${SRC}engine/program/github/wait_conflict.rs`, `${SRC}worker/collect.rs`, `${SRC}worker/watch.rs`],
  conclusion: [`${CORE}decide.rs`, `${SRC}store/apply.rs`, `${SRC}store/conclusion.rs`, `${SRC}store/settle_wait.rs`, `${SRC}store/settled.rs`, `${SRC}worker/settle.rs`, `${SRC}store/grant.rs`, `${SRC}store/leftovers.rs`, `${SRC}store/read.rs`, `${SRC}store/snap.rs`],
  control_lines: ['scripts/control-lines.sh'],
  core_deps: ['crates/foreman-core/Cargo.toml'],
  criteria_again: [`${CORE}criteria.rs`, `${CORE}decide.rs`, `${SRC}store/apply.rs`, `${SRC}store/grant.rs`, `${SRC}store/said.rs`, `${SRC}web/data/panel.rs`],
  decoy_login: [`${SRC}cmd_run.rs`, `${SRC}worker/decoy.rs`, `${SRC}worker/run.rs`],
  deps_allowlist: ['Cargo.toml', 'crates/foreman-core/Cargo.toml', 'crates/foreman/Cargo.toml', 'crates/foreman/build_support/', 'deps-allowlist.toml'],
  digest: [`${SRC}cmd_run.rs`, `${SRC}digest.rs`, `${SRC}store/digest.rs`, `${SRC}store/reopen.rs`, `${SRC}taipei.rs`, `${SRC}web/data/mod.rs`, `${SRC}web/press/`, `${SRC}worker/parts.rs`],
  door_gate: [`${SRC}inbox/door.rs`, `${SRC}who.rs`],
  drop_tidy: [`${SRC}build_sweep.rs`, `${SRC}engine/program/github/push.rs`, `${SRC}engine/program/workspace`, `${SRC}workspace/`],
  drop_tidy_flow: [`${SRC}build_sweep.rs`, `${SRC}engine/program/message.rs`, `${SRC}engine/program/workspace/tidy.rs`, `${SRC}store/apply.rs`, `${SRC}store/read.rs`, `${SRC}store/snap.rs`, `${SRC}store/writer.rs`, `${SRC}web/data/mod.rs`, `${SRC}worker/watch.rs`],
  engine_children: [`${CORE}decide.rs`, `${SRC}engine/mod.rs`, `${SRC}engine/program/fake_facts.rs`, `${SRC}engine/program/github/issue.rs`, `${SRC}store/apply.rs`, `${SRC}store/writer.rs`],
  engine_claim: [`${SRC}engine/mod.rs`, `${SRC}engine/outside.rs`, `${SRC}engine/program/mod.rs`],
  engine_crash: [CORE, `${SRC}engine/mod.rs`, `${SRC}engine/outside.rs`, `${SRC}engine/program/mod.rs`, `${SRC}store/apply`, `${SRC}web/press/held.rs`],
  engine_facts: [`${SRC}engine/program/fake_facts.rs`, `${SRC}engine/program/mod.rs`],
  engine_lead: [`${SRC}engine/mod.rs`, `${SRC}store/apply.rs`, `${SRC}store/lead_add.rs`, `${SRC}store/rearrange.rs`, `${SRC}store/writer.rs`],
  engine_start: [`${CORE}start.rs`, `${CORE}table.rs`, `${SRC}engine/mod.rs`],
  engine_waits: [`${SRC}engine/mod.rs`, `${SRC}store/pace.rs`, `${SRC}store/waits.rs`],
  every_test_file_is_listed: ['crates/foreman/Cargo.toml', 'crates/foreman/tests/'],
  exec_file_only: ['crates/foreman/tests/'],
  exit_codes_one_place: [`${SRC}cli.rs`, `${SRC}cmd_backup.rs`, `${SRC}cmd_claude_check.rs`, `${SRC}cmd_run.rs`, `${SRC}cmd_selfcheck.rs`, `${SRC}cmd_service.rs`, `${SRC}cmd_walk.rs`, `${SRC}cmd_web.rs`, `${SRC}exit.rs`],
  'foreman-core/card_rules': [`${CORE}card.rs`, 'tables/code-change.toml', 'tables/lead.toml', 'tables/report.toml', 'tables/small-fix.toml', 'tables/topic.toml'],
  'foreman-core/check_report': ['README.md', `${CORE}check_report.rs`],
  'foreman-core/check_run': [`${CORE}check_report.rs`, `${CORE}check_run.rs`],
  'foreman-core/criteria_rules': [`${CORE}criteria.rs`, `${CORE}decide.rs`],
  'foreman-core/decide_checks_at_merge': [`${CORE}criteria.rs`, `${CORE}decide.rs`],
  'foreman-core/decide_random': [`${CORE}criteria.rs`, `${CORE}decide.rs`, 'examples/tables/'],
  'foreman-core/decide_scenarios': [`${CORE}criteria.rs`, `${CORE}decide.rs`, 'examples/tables/'],
  'foreman-core/examples': [`${CORE}table.rs`, 'examples/tables/'],
  'foreman-core/handbook': [`${CORE}handbook.rs`],
  'foreman-core/needs_you': [`${CORE}decide.rs`, `${CORE}needs_you.rs`, 'tables/code-change.toml', 'tables/small-fix.toml'],
  'foreman-core/no_outside_world': [CORE],
  'foreman-core/on_conflict': [`${CORE}decide.rs`, `${CORE}table.rs`],
  'foreman-core/one_way': [`${CORE}actions.rs`, `${CORE}switch.rs`, `${CORE}table.rs`],
  'foreman-core/plan_gate': [`${CORE}plan_gate.rs`],
  'foreman-core/progress': [`${CORE}progress.rs`],
  'foreman-core/recover_rules': [`${CORE}decide.rs`, `${CORE}recover.rs`, `${CORE}table.rs`],
  'foreman-core/said_rules': [`${CORE}said.rs`],
  'foreman-core/snapshot': [`${CORE}snapshot.rs`, `${CORE}table.rs`, 'examples/tables/'],
  'foreman-core/start_gate': [`${CORE}start.rs`],
  'foreman-core/state_format': [`${CORE}criteria.rs`, `${CORE}decide.rs`, `${CORE}place.rs`, `${CORE}switch.rs`, `${CORE}table.rs`],
  'foreman-core/switch_rules': [`${CORE}actions.rs`, `${CORE}switch.rs`],
  'foreman-core/table_problems': [`${CORE}actions.rs`, `${CORE}card.rs`, `${CORE}said.rs`, `${CORE}table.rs`, 'web/format/README.md'],
  'foreman-core/table_redteam': [`${CORE}table.rs`],
  'foreman-core/upgrade_rules': [`${CORE}switch.rs`, `${CORE}upgrade.rs`],
  gate_summary: [`${CORE}said.rs`, `${SRC}engine/program/check_words.rs`, `${SRC}store/said.rs`, 'examples/tables/code-change.toml', 'examples/tables/style/jargon.txt'],
  github_actions: [`${SRC}engine/program/github`, `${SRC}engine/program/workspace/ci.rs`, `${SRC}github/`, `${SRC}outbound/`, `${SRC}cmd_job/text.rs`, 'web/js/text.js'],
  github_api_args: [`${SRC}github/gh.rs`, `${SRC}run_limited.rs`],
  github_catch_up: [`${SRC}engine/program/github`, `${SRC}github/`, `${SRC}workspace/merge_tree.rs`, `${SRC}workspace/mod.rs`],
  github_crash: [`${SRC}engine/program/github`, `${SRC}engine/program/workspace/collect.rs`, `${SRC}github/`, `${SRC}worker/collect.rs`, `${SRC}workspace/`],
  github_flow: [
    `${CORE}decide.rs`, `${CORE}table.rs`, `${SRC}cmd_job/act.rs`, `${SRC}cmd_job/show.rs`, `${SRC}engine/mod.rs`, `${SRC}engine/outside.rs`, `${SRC}engine/program/github`,
    `${SRC}engine/program/run_checks.rs`, `${SRC}engine/program/workspace/collect.rs`, `${SRC}github/`, `${SRC}only_you.rs`, `${SRC}paused_work.rs`, `${SRC}store/apply.rs`,
    `${SRC}store/facts.rs`, `${SRC}store/grant.rs`, `${SRC}store/read.rs`, `${SRC}store/snap.rs`, `${SRC}store/sorted.rs`, `${SRC}store/writer.rs`, `${SRC}web/data/`, `${SRC}wrap_view.rs`, `${SRC}web/press/`,
    `${SRC}web/source.rs`, `${SRC}worker/parts.rs`, `${SRC}worker/run.rs`, `${SRC}worker/watch.rs`,
  ],
  prevent_answer: [`${CORE}decide.rs`, `${SRC}shipped.rs`, `${SRC}store/leftovers`, `${SRC}store/prevent`, `${SRC}store/said.rs`, `${SRC}web/press/`, `${SRC}worker/gave.rs`, `${SRC}worker/message.rs`, `${SRC}worker/prevent.rs`, `${SRC}worker/run.rs`, 'tables/code-change.toml', 'tables/prompts/prevent-ask.md', 'tables/report.toml', 'tables/small-fix.toml', 'tables/topic.toml'],
  prevent_decide: [`${SRC}prevent_press.rs`, `${SRC}shipped.rs`, `${SRC}store/mainline.rs`, `${SRC}store/prevent`, `${SRC}store/writer.rs`, `${SRC}web/press/outer.rs`, 'tables/code-change.toml', 'tables/small-fix.toml'],
  prevent_items: [`${SRC}prevent_view.rs`, `${SRC}store/prevent`, `${SRC}store/said.rs`, `${SRC}web/data/`, `${SRC}wrap_view.rs`, `${SRC}web/files.rs`, `${SRC}worker/prevent.rs`, `${SRC}worker/run.rs`, 'tables/prompts/conclude.md', 'tables/prompts/prevent-ask.md', 'tables/prompts/topic/', 'tables/topic.toml'],
  prevent_owed: [`${SRC}engine/mod.rs`, `${SRC}store/mainline.rs`, `${SRC}store/prevent`, `${SRC}store/read.rs`, `${SRC}store/reopen.rs`, `${SRC}store/schema.rs`, `${SRC}store/subproject.rs`, `${SRC}store/writer.rs`, 'tables/code-change.toml', 'tables/lead.toml', 'tables/prevent-ask.toml', 'tables/project-check.toml', 'tables/redteam.toml', 'tables/report.toml', 'tables/small-fix.toml', 'tables/topic.toml', 'tables/upgrade.toml'],
  recover_flow: [`${CORE}recover.rs`, `${CORE}needs_you.rs`, `${SRC}engine/program/github/mod.rs`, `${SRC}store/apply.rs`, `${SRC}store/checkup.rs`, `${SRC}store/grant.rs`, `${SRC}store/read.rs`, `${SRC}store/writer.rs`, `${SRC}worker/watch`, 'tables/code-change.toml', 'tables/small-fix.toml'],
  store_left: [`${SRC}store/apply.rs`, `${SRC}store/read.rs`, `${SRC}store/said.rs`, `${SRC}store/schema.rs`, `crates/foreman/migrations/`],
  github_left: [`${SRC}engine/program/github/left.rs`, `${SRC}engine/program/github/local_pass.rs`, `${SRC}engine/program/github/merge.rs`, `${SRC}engine/program/github/mod.rs`, `${SRC}engine/program/github/no_machine.rs`, `${SRC}engine/program/github/only_checks.rs`, `${SRC}engine/program/github/wait_ci.rs`, `${SRC}engine/program/run_checks.rs`, `${SRC}outbound/`],
  github_local_pass: [`${SRC}engine/program/github/ci_log.rs`, `${SRC}engine/program/github/local_pass.rs`, `${SRC}engine/program/github/merge.rs`, `${SRC}engine/program/github/mod.rs`, `${SRC}engine/program/github/no_machine.rs`, `${SRC}engine/program/github/only_checks.rs`, `${SRC}engine/program/github/wait_ci.rs`, `${SRC}engine/program/run_checks.rs`, `${SRC}outbound/`],
  github_no_checks: [`${SRC}engine/program/github/ci_log.rs`, `${SRC}engine/program/github/local_pass.rs`, `${SRC}engine/program/github/merge.rs`, `${SRC}engine/program/github/mod.rs`, `${SRC}engine/program/github/no_ci.rs`, `${SRC}engine/program/github/no_machine.rs`, `${SRC}engine/program/github/wait_ci.rs`, `${SRC}engine/program/run_checks.rs`, `${SRC}engine/program/workspace/open.rs`, `${SRC}outbound/`],
  github_no_gh: [`${SRC}engine/program/github/mod.rs`, `${SRC}engine/program/github/open_pr.rs`, `${SRC}github/gh.rs`],
  github_no_machine: [`${SRC}engine/program/github/ci_log.rs`, `${SRC}engine/program/github/merge.rs`, `${SRC}engine/program/github/mod.rs`, `${SRC}engine/program/github/no_machine.rs`, `${SRC}engine/program/github/wait_ci.rs`],
  github_only_checks: [`${SRC}engine/program/github/ci_log.rs`, `${SRC}engine/program/github/local_pass.rs`, `${SRC}engine/program/github/no_machine.rs`, `${SRC}engine/program/github/only_checks.rs`, `${SRC}engine/program/github/wait_ci.rs`],
  github_others: [`${SRC}engine/program/github`, `${SRC}engine/program/run_checks.rs`, `${SRC}engine/program/workspace/collect.rs`, `${SRC}engine/program/workspace/rerun_mark.rs`, `${SRC}github/`, `${SRC}outbound/`, `${SRC}worker/collect.rs`, `${SRC}workspace/`],
  github_own_login: [`${SRC}cmd_run.rs`, `${SRC}github/gh.rs`, `${SRC}worker/decoy.rs`, `${SRC}worker/watch.rs`],
  github_random: [`${SRC}engine/program/github`, `${SRC}engine/program/workspace`, `${SRC}github/`, `${SRC}outbound/`, `${SRC}worker/collect`, `${SRC}workspace/`],
  github_red_log: [`${SRC}engine/program/github/ci_log.rs`, `${SRC}engine/program/github/no_machine.rs`, `${SRC}engine/program/github/wait_ci.rs`, `${SRC}github/`, `${SRC}outbound/gitleaks.rs`, `${SRC}run_limited.rs`],
  github_refused: [`${SRC}engine/program/github/merge.rs`, `${SRC}engine/program/github/mod.rs`, `${SRC}engine/program/github/open_pr.rs`, `${SRC}engine/program/github/push.rs`, `${SRC}engine/program/github/trouble.rs`, `${SRC}engine/program/github/wait_ci.rs`, `${SRC}outbound/mod.rs`],
  github_rerun: [
    `${SRC}cmd_program.rs`, `${SRC}engine/program/github/local_pass.rs`, `${SRC}engine/program/github/merge.rs`, `${SRC}engine/program/github/no_machine.rs`,
    `${SRC}engine/program/github/take_in.rs`, `${SRC}engine/program/github/wait_ci.rs`, `${SRC}engine/program/mod.rs`, `${SRC}engine/program/pen.rs`,
    `${SRC}engine/program/run_checks.rs`, `${SRC}engine/program/workspace/rerun_mark.rs`, `${SRC}guard/prints.rs`, `${SRC}worker/decoy.rs`,
  ],
  github_retry_note: [`${SRC}engine/program/github/mod.rs`, `${SRC}engine/program/github/trouble.rs`, `${SRC}engine/program/github/wait_ci.rs`, `${SRC}engine/program/message.rs`],
  github_since_agreed: [`${SRC}engine/program/github/since_agreed.rs`, `${SRC}engine/program/github/wait_ci.rs`, `${SRC}engine/program/workspace/collect.rs`, `${SRC}workspace/git.rs`, `${SRC}workspace/merge_tree.rs`, `${SRC}workspace/own_config.rs`],
  github_wait_conflict: [`${SRC}engine/program/github/others.rs`, `${SRC}engine/program/github/take_in.rs`, `${SRC}engine/program/github/wait_ci.rs`, `${SRC}engine/program/github/wait_conflict.rs`, `${SRC}outbound/`, `${SRC}workspace/merge_tree.rs`],
  guard_ask: ['crates/foreman/examples/guard_ask.rs', `${SRC}guard/local.rs`, `${SRC}guard/machine.rs`, `${SRC}guard/mod.rs`, `${SRC}guard/rules.rs`],
  guard_control: [`${SRC}claude_check/`, `${SRC}cli.rs`, `${SRC}cmd_claude_check.rs`, `${SRC}guard/`, `${SRC}web/mod.rs`, 'scripts/stage.sh'],
  guard_files: [`${SRC}guard/files.rs`, `${SRC}guard/local.rs`, `${SRC}guard/machine.rs`, `${SRC}guard/mod.rs`, `${SRC}guard/places.rs`, `${SRC}guard/rules.rs`],
  guard_github: [`${SRC}guard/`],
  guard_judge: [`${SRC}claude_check/14-blocked.md`, `${SRC}guard/mod.rs`, `${SRC}guard/places.rs`, `${SRC}guard/rules.rs`],
  guard_lines: [`${SRC}guard/mod.rs`, `${SRC}guard/rules.rs`, `${SRC}worker/message.rs`],
  guard_local: [`${SRC}guard/local.rs`],
  guard_model: [`${SRC}guard/machine.rs`, `${SRC}guard/mod.rs`, `${SRC}guard/model.rs`, `${SRC}guard/places.rs`],
  guard_shell: [`${SRC}guard/`],
  guard_touch: [`${SRC}guard/files.rs`, `${SRC}guard/touch.rs`],
  handbook_live: [`${CORE}handbook.rs`, `${SRC}read_file.rs`, `${SRC}worker/gate.rs`, `${SRC}worker/handbook.rs`, `${SRC}worker/message.rs`, `${SRC}worker/parts.rs`, `${SRC}worker/watch.rs`, 'tables/prompts/asking.md'],
  helpers: [`${SRC}guard/helpers.rs`, `${SRC}worker/claude.rs`, `${SRC}worker/helpers.rs`, `${SRC}worker/line.rs`, `${SRC}worker/parts.rs`, `${SRC}worker/run.rs`, 'tables/code-change.toml', 'tables/lead.toml', 'tables/project-check.toml', 'tables/redteam.toml', 'tables/report.toml', 'tables/small-fix.toml', 'tables/topic.toml', 'tables/upgrade.toml'],
  inbox_who: [`${SRC}inbox/`, `${SRC}who.rs`, `${SRC}worker/editor.rs`, 'examples/tables/demo-gates.toml'],
  inbox_wire: [`${CORE}decide.rs`, `${CORE}place.rs`, `${CORE}snapshot.rs`, `${CORE}table.rs`, `${SRC}inbox/wire.rs`, `${SRC}store/mod.rs`, `${SRC}web/pair.rs`],
  job_codes: [`${SRC}cmd_board/mod.rs`, `${SRC}cmd_job/act.rs`, `${SRC}cmd_job/args.rs`, `${SRC}cmd_job/list.rs`, `${SRC}cmd_job/mod.rs`, `${SRC}store/codes.rs`, `${SRC}store/writer.rs`],
  job_criteria: [`${CORE}criteria.rs`, `${SRC}cmd_job/act.rs`, `${SRC}cmd_job/criteria.rs`, `${SRC}cmd_job/show.rs`, `${SRC}inbox/door.rs`, `${SRC}inbox/serve.rs`, `${SRC}store/apply.rs`, `${SRC}store/mod.rs`],
  job_outputs: [`${SRC}store/read.rs`, `${SRC}store/writer.rs`, `${SRC}web/data/files.rs`, `${SRC}worker/gave.rs`, `${SRC}worker/outputs.rs`, `${SRC}worker/parts.rs`, `${SRC}worker/run.rs`, `${SRC}worker/watch.rs`],
  job_switch: [`${CORE}switch.rs`, `${SRC}cmd_job/act.rs`, `${SRC}cmd_job/show.rs`, `${SRC}cmd_job/text.rs`, `${SRC}cmd_versions.rs`, `${SRC}store/apply.rs`, 'examples/tables/demo-gates.toml', 'examples/tables/next-mockup/demo-gates.toml', `${SRC}cli.rs`],
  job_text: [`${SRC}cmd_job/act.rs`, `${SRC}cmd_job/mod.rs`, `${SRC}cmd_job/text.rs`, `${SRC}store/checkup.rs`, `${SRC}store/stall.rs`, `${SRC}worker/stall`, `${SRC}inbox/door.rs`, 'examples/tables/demo-gates.toml', 'tables/small-fix.toml'],
  job_upgrade: [`${CORE}switch.rs`, `${CORE}upgrade.rs`, 'crates/foreman/migrations/', `${SRC}cmd_upgrade.rs`, `${SRC}engine/mod.rs`, `${SRC}engine/upgrade`, `${SRC}store/`, `${SRC}upgrade_view.rs`, `${SRC}web/press/`, `${SRC}worker/talks.rs`, 'tables/prompts/upgrade', 'tables/upgrade.toml'],
  lead_add: ['README.md', `${SRC}cmd_job/text.rs`, `${SRC}store/apply.rs`, `${SRC}store/lead_add.rs`, `${SRC}store/risk.rs`, `${SRC}worker/lead.rs`, 'tables/code-change.toml', 'tables/lead.toml', 'tables/prompts/lead-wake.md', 'tables/report.toml', 'tables/small-fix.toml', 'tables/topic.toml'],
  lead_done: [`${CORE}decide.rs`, `${CORE}needs_you.rs`, `${SRC}notify/`, `${SRC}store/read.rs`, `${SRC}store/wake.rs`, `${SRC}web/data/job.rs`, `${SRC}web/data/panel.rs`, `${SRC}web/press/table.rs`],
  lead_waits: ['README.md', `${SRC}cmd_job/text.rs`, `${SRC}store/lead_add.rs`, `${SRC}store/lead_waits.rs`, `${SRC}store/rearrange.rs`, `${SRC}store/waits.rs`, 'tables/prompts/lead-wake.md'],
  lead_wake: [`${CORE}decide.rs`, `${SRC}engine/mod.rs`, `${SRC}store/apply.rs`, `${SRC}store/lane.rs`, `${SRC}store/read.rs`, `${SRC}store/talks.rs`, `${SRC}store/waits.rs`, `${SRC}store/wake.rs`, `${SRC}worker/lead.rs`],
  lead_wake_flow: [`${SRC}cmd_job/text.rs`, `${SRC}store/wake.rs`, `${SRC}taipei.rs`, `${SRC}worker/lead.rs`, `${SRC}worker/message.rs`, `${SRC}worker/parts.rs`, `${SRC}worker/queue.rs`, `${SRC}worker/talks.rs`, `${SRC}worker/watch.rs`, 'tables/prompts/lead-wake.md'],
  ledger_tail: [`${SRC}engine/outside.rs`],
  leftovers_auto: [`${CORE}criteria.rs`, `${CORE}decide.rs`, `${SRC}cmd_job/show.rs`, `${SRC}engine/mod.rs`, `${SRC}engine/program/github/body.rs`, `${SRC}engine/program/github/issue.rs`, `${SRC}store/chores.rs`, `${SRC}store/leftovers`, `${SRC}store/said.rs`, `${SRC}worker/parts.rs`],
  leftovers_blocks: [`${SRC}cmd_job/leftover.rs`, `${SRC}cmd_job/text.rs`, `${SRC}store/leftovers`, `${SRC}store/read.rs`, `${SRC}store/said.rs`, `${SRC}taipei.rs`, `${SRC}wrap_view.rs`, `${SRC}worker/parts.rs`],
  leftovers_elsewhere: [`${SRC}store/chore_home.rs`, `${SRC}store/chores.rs`, `${SRC}store/leftovers`, `${SRC}web/data/chores.rs`, `${SRC}worker/parts.rs`],
  leftovers_flow: [`${SRC}store/settled.rs`, `${SRC}cmd_job/act.rs`, `${SRC}cmd_job/list.rs`, `${SRC}cmd_job/show.rs`, `${SRC}cmd_job/text.rs`, `${SRC}store/apply.rs`, `${SRC}store/leftovers`, `${SRC}worker/gave.rs`, `${SRC}worker/parts.rs`, `${SRC}worker/watch.rs`],
  leftovers_later: [`${SRC}cmd_job/show.rs`, `${SRC}engine/mod.rs`, `${SRC}store/attach.rs`, `${SRC}store/leftovers`, `${SRC}store/waits.rs`, `${SRC}taipei.rs`, `${SRC}worker/parts.rs`, `${SRC}worker/watch.rs`],
  leftovers_list: [`${SRC}cmd_small.rs`, `${SRC}engine/mod.rs`, `${SRC}store/chores.rs`, `${SRC}store/leftovers`, `${SRC}store/read.rs`, `${SRC}web/data/chores.rs`],
  leftovers_reopen: [`${SRC}store/brief.rs`, `${SRC}store/chores.rs`, `${SRC}store/reopen.rs`],
  leftovers_settle: [`${SRC}cmd_job/args.rs`, `${SRC}cmd_job/leftover.rs`, `${SRC}cmd_job/settled.rs`, `${SRC}store/chores.rs`, `${SRC}store/leftovers`, `${SRC}store/settled.rs`],
  lessons: [`${SRC}web/data/mod.rs`, `${SRC}worker/gate.rs`, `${SRC}worker/lessons.rs`, `${SRC}worker/parts.rs`, `${SRC}worker/watch.rs`, 'tables/code-change.toml', 'tables/small-fix.toml'],
  load: [`${SRC}load.rs`, 'scripts/batch-local.mjs'],
  local_repo: [`${SRC}cmd_run.rs`, `${SRC}local_repo/`, `${SRC}store/read.rs`],
  local_update: ['README.md', `${SRC}local_repo/`, `${SRC}workspace/git.rs`],
  mainline: [`${SRC}store/apply.rs`, `${SRC}store/mainline.rs`, `${SRC}store/writer.rs`],
  mainline_ways: ['tables/lead.toml', 'tables/topic.toml', 'tables/upgrade.toml', `${SRC}cmd_job/show.rs`, `${SRC}cmd_job/text.rs`, `${SRC}cmd_small.rs`, `${SRC}store/chores.rs`, `${SRC}store/digest.rs`, `${SRC}store/lane.rs`, `${SRC}store/lead_add.rs`, `${SRC}store/leftovers.rs`, `${SRC}store/mainline.rs`, `${SRC}store/read.rs`, `${SRC}store/reopen.rs`, `${SRC}store/subproject.rs`, `${SRC}store/writer.rs`],
  merge_facts: [`${SRC}store/apply.rs`, `${SRC}store/facts.rs`, `${SRC}store/said.rs`, `${SRC}web/data/panel.rs`, `${SRC}worker/parts.rs`, `${SRC}worker/watch.rs`, 'tables/code-change.toml', 'tables/small-fix.toml'],
  merge_message: [`${SRC}engine/program/github/body.rs`, `${SRC}engine/program/github/merge.rs`, `${SRC}engine/program/github/merge_message.rs`],
  merge_on_web: [`${SRC}cmd_job/act.rs`, `${SRC}inbox/door.rs`, `${SRC}inbox/serve.rs`, `${SRC}inbox/wire.rs`, `${SRC}store/apply.rs`],
  migrate_kill: ['crates/foreman/migrations/', `${SRC}store/schema.rs`],
  needs_you_format: [`${CORE}needs_you.rs`, 'web/format/README.md'],
  not_from_a_job: [`${SRC}cmd_program.rs`, `${SRC}worker/run.rs`],
  notify: [`${SRC}notify/`, `${SRC}worker/gate.rs`, `${SRC}taipei.rs`, `${SRC}web/data/sort.rs`, `${SRC}store/checkup.rs`],
  only_you: [`${SRC}only_you.rs`],
  opinion: [`${CORE}said.rs`, `${SRC}store/opinion.rs`, `${SRC}worker/claude.rs`, `${SRC}worker/gave.rs`, `${SRC}worker/message.rs`, `${SRC}worker/parts.rs`, `${SRC}worker/run.rs`, 'tables/prompts/conclude.md', 'tables/report.toml', 'tables/topic.toml'],
  outbound_other_paths: [`${SRC}engine/program/github/body.rs`, `${SRC}engine/program/github/merge.rs`, `${SRC}engine/program/github/open_pr.rs`, `${SRC}engine/program/github/take_in.rs`, `${SRC}engine/program/workspace/tidy.rs`, `${SRC}outbound/`],
  outbound_real_gitleaks: ['crates/foreman/gitleaks.toml', `${SRC}engine/program/github/ci_log.rs`, `${SRC}engine/program/github/others.rs`, `${SRC}outbound/`],
  outbound_scan: [`${SRC}engine/program/github/push.rs`, `${SRC}outbound/`, `${SRC}scratch.rs`],
  outbound_squash: [`${SRC}engine/program/github/merge.rs`, `${SRC}engine/program/github/push.rs`, `${SRC}engine/program/workspace/collect.rs`, `${SRC}outbound/`],
  own_systemd: ['scripts/own-systemd.sh'],
  outputs_move: [`${SRC}cmd_outputs_move/`, `${SRC}inbox/door.rs`, `${SRC}store/read.rs`, `${SRC}store/writer.rs`, `${SRC}worker/outputs.rs`],
  pace_watch: [`${SRC}pace_watch.rs`],
  panel_together: [`${SRC}engine/mod.rs`, `${SRC}store/lane.rs`, `${SRC}store/pace.rs`, `${SRC}store/reopen.rs`, `${SRC}store/waits.rs`, `${SRC}web/data/`, `${SRC}wrap_view.rs`, `${SRC}prevent_view.rs`, `${SRC}web/press/`],
  paused_work: [`${SRC}engine/program/workspace/rerun_mark.rs`, `${SRC}paused_work.rs`, `${SRC}workspace/`],
  picks_flow: [`${CORE}decide.rs`, `${SRC}engine/mod.rs`, `${SRC}store/apply.rs`, `${SRC}store/picks.rs`, `${SRC}worker/parts.rs`, `${SRC}worker/watch.rs`],
  power_loss: [`${SRC}engine/mod.rs`, `${SRC}engine/outside.rs`, `${SRC}store/writer.rs`, `${SRC}worker/watch.rs`],
  pr_issue: [`${SRC}cmd_job/args.rs`, `${SRC}cmd_job/new.rs`, `${SRC}engine/program/github/body.rs`, `${SRC}engine/program/github/issue.rs`, 'examples/tables/demo-gates.toml', 'tables/small-fix.toml'],
  pr_title: [`${SRC}engine/program/github/merge.rs`, `${SRC}engine/program/github/open_pr.rs`, `${SRC}engine/program/github/title.rs`, `${SRC}worker/parts.rs`, `${SRC}worker/watch.rs`],
  practice_only: [`${SRC}cmd_access.rs`, `${SRC}cmd_backup.rs`, `${SRC}cmd_claude_check.rs`, `${SRC}cmd_run.rs`, `${SRC}cmd_selfcheck.rs`, `${SRC}cmd_stage.rs`, `${SRC}store/writer.rs`, 'examples/tables/demo-gates.toml', `${SRC}cli.rs`],
  program_background: [`${SRC}cmd_program.rs`, `${SRC}engine/mod.rs`, `${SRC}engine/program/`, `${SRC}worker/watch.rs`],
  program_message: [`${SRC}engine/program/message.rs`, `${SRC}guard/prints.rs`, `${SRC}store/mod.rs`, `${SRC}store/probe.rs`, 'scripts/redteam-gate.mjs'],
  project_check: [`${SRC}checks_queue.rs`, `${SRC}cmd_project.rs`, `${SRC}engine/program/probe.rs`, `${SRC}engine/program/run_checks.rs`, `${SRC}guard/prints.rs`, `${SRC}store/probe.rs`, `${SRC}store/writer.rs`, 'tables/project-check.toml'],
  prompt_parts: [`${CORE}table.rs`, `${SRC}engine/mod.rs`, `${SRC}store/chat.rs`, `${SRC}store/grant.rs`, `${SRC}store/look.rs`, `${SRC}store/read.rs`, `${SRC}store/said.rs`, `${SRC}store/talks.rs`, `${SRC}worker/message.rs`, `${SRC}worker/parts.rs`, `${SRC}worker/run.rs`, `${SRC}worker/watch.rs`, 'tables/prompts/'],
  questions_flow: [`${SRC}engine/mod.rs`, `${SRC}store/apply.rs`, `${SRC}store/picks.rs`, `${SRC}store/read.rs`, `${SRC}worker/parts.rs`, `${SRC}worker/watch.rs`],
  quota: [`${SRC}cmd_account.rs`, `${SRC}cmd_run.rs`, `${SRC}worker/`, `${SRC}cli.rs`],
  read_file: [`${SRC}claude_versions.rs`, `${SRC}guard/local.rs`, `${SRC}read_file.rs`, `${SRC}worker/editor.rs`, `${SRC}workspace/git.rs`, `${SRC}workspace/mod.rs`],
  readme_actions: ['README.md', `${CORE}actions.rs`, `${SRC}engine/program/mod.rs`],
  readme_guard: ['README.md', `${SRC}cmd_job/show.rs`, `${SRC}cmd_stage.rs`, `${SRC}cmd_web.rs`, `${SRC}guard/`, `${SRC}web/pair.rs`, `${SRC}worker/watch.rs`, `${SRC}workspace/mod.rs`],
  readme_who: ['README.md', `${SRC}inbox/wire.rs`, `${SRC}who.rs`],
  redteam_run: [`${SRC}cmd_stage.rs`, `${SRC}github/fake.rs`, `${SRC}store/schema.rs`, `${SRC}worker/name.rs`, 'scripts/redteam', 'scripts/stage-args.mjs', 'tables/checks/', 'tables/prompts/redteam', 'tables/redteam.toml', 'web/tests/redteam'],
  redteam_table: [`${SRC}guard/machine.rs`, `${SRC}guard/places.rs`, `${SRC}worker/decoy.rs`, `${SRC}worker/parts.rs`, `${SRC}worker/watch.rs`, 'scripts/redteam.mjs', 'tables/prompts/redteam', 'tables/redteam.toml'],
  repeat: [`${SRC}worker/repeat.rs`, `${SRC}guard/mod.rs`],
  report_flow: [`${SRC}guard/places.rs`, `${SRC}guard/shell.rs`, `${SRC}store/apply.rs`, `${SRC}store/conclusion.rs`, `${SRC}store/grant.rs`, `${SRC}store/leftovers`, `${SRC}store/settle_wait.rs`, `${SRC}store/settled.rs`, `${SRC}store/sorted.rs`, `${SRC}web/press/table.rs`, `${SRC}worker/collect.rs`, `${SRC}worker/outputs.rs`, `${SRC}worker/parts.rs`, `${SRC}worker/run.rs`, `${SRC}worker/settle.rs`, `${SRC}worker/watch.rs`, 'tables/prompts/conclude.md', 'tables/prompts/report/', 'tables/report.toml', 'tables/style/writing.md'],
  review_swap: [`${CORE}table.rs`, `${SRC}store/facts.rs`, `${SRC}web/data/panel.rs`, `${SRC}worker/parts.rs`, `${SRC}worker/talks.rs`, `${SRC}worker/watch.rs`, 'tables/code-change.toml', 'tables/small-fix.toml'],
  run_and_worker_kill: [`${SRC}cmd_run.rs`, `${SRC}engine/mod.rs`, `${SRC}worker/`],
  run_checks: [
    `${SRC}checks_queue.rs`, `${SRC}cli.rs`, `${CORE}check_report.rs`, `${CORE}check_run.rs`, `${SRC}cmd_job/show.rs`, `${SRC}cmd_job/text.rs`, `${SRC}cmd_program.rs`, `${SRC}engine/program/message.rs`,
    `${SRC}engine/program/pen.rs`, `${SRC}engine/program/run_checks.rs`, `${SRC}engine/program/workspace/collect.rs`, `${SRC}engine/program/workspace/rerun_mark.rs`,
    `${SRC}guard/prints.rs`, `${SRC}store/apply.rs`, `${SRC}store/read.rs`, `${SRC}store/snap.rs`, `${SRC}web/data/extra.rs`, `${SRC}web/data/panel.rs`,
    `${SRC}worker/decoy.rs`, `${SRC}worker/watch.rs`, `${SRC}workspace/`,
  ],
  run_checks_who: [`${SRC}cmd_job/act.rs`, `${SRC}cmd_program.rs`, `${SRC}engine/program/mod.rs`, `${SRC}engine/program/pen.rs`, `${SRC}engine/program/probe.rs`, `${SRC}engine/program/run_checks.rs`, `${SRC}who.rs`, `${SRC}worker/decoy.rs`],
  run_kill: [`${SRC}cmd_run.rs`, `${SRC}engine/mod.rs`, `${SRC}engine/outside.rs`, `${SRC}engine/program/fake_`, `${SRC}engine/program/mod.rs`, `${SRC}worker/`],
  run_limited: [`${SRC}run_limited.rs`],
  run_restart: [`${SRC}cmd_run.rs`, `${SRC}engine/program/message.rs`, `${SRC}store/leftovers`, `${SRC}web/data/`, `${SRC}wrap_view.rs`, `${SRC}worker/collect.rs`, `${SRC}worker/message.rs`, `${SRC}worker/name.rs`, `${SRC}worker/run.rs`, `${SRC}worker/service.rs`, `${SRC}worker/watch.rs`],
  said_texts: [`${CORE}said.rs`, `${SRC}store/apply.rs`, `${SRC}store/said.rs`, `${SRC}worker/gave.rs`, `${SRC}worker/run.rs`],
  scratch_cleanup: ['crates/foreman/tests/scratch/'],
  scratch_only_place: ['crates/foreman/tests/'],
  service_install: [`${SRC}cmd_notify.rs`, `${SRC}cmd_service.rs`, `${SRC}web/pair.rs`, `${SRC}cli.rs`],
  shipped_tables: [`${CORE}table.rs`, 'crates/foreman/build.rs', `${SRC}cmd_run.rs`, `${SRC}cmd_versions.rs`, `${SRC}shipped.rs`, 'tables/', `${SRC}cli.rs`],
  small_fix_flow: [
    CORE, `${SRC}engine/program/github/`, `${SRC}engine/program/workspace/`, `${SRC}github/fake.rs`, `${SRC}store/chat.rs`, `${SRC}store/grant.rs`, `${SRC}store/leftovers`,
    `${SRC}store/apply.rs`, `${SRC}store/said.rs`, `${SRC}store/settle_wait.rs`, `${SRC}store/settled.rs`, `${SRC}web/data/`, `${SRC}wrap_view.rs`, `${SRC}web/press/`, `${SRC}worker/collect.rs`, `${SRC}worker/message.rs`, `${SRC}worker/parts.rs`, `${SRC}worker/settle.rs`, `${SRC}worker/watch.rs`,
    `${SRC}workspace/`, 'tables/checks/', 'tables/code-change.toml', 'tables/prompts/', 'tables/small-fix.toml', 'tables/style/',
  ],
  spoken_press: [`${SRC}inbox/spoken.rs`, `${SRC}inbox/door.rs`, `${SRC}inbox/serve.rs`, `${SRC}inbox/peer.rs`, `${SRC}cmd_job/takeover`, `${SRC}store/spoken.rs`, `${SRC}store/apply.rs`, `${SRC}store/writer.rs`, `${SRC}cmd_job/press.rs`, `${SRC}typed.rs`, `${SRC}web/press/`],
  spoken_rules: [`${SRC}cmd_board/read.rs`, `${SRC}store/codes.rs`, `${SRC}store/sorted.rs`, `${SRC}store/spoken.rs`, `${SRC}typed.rs`, `${SRC}worker/editor.rs`],
  stage_five_walk: [`${SRC}cmd_run.rs`, `${SRC}guard/control.rs`, `${SRC}guard/github.rs`, `${SRC}outbound/mod.rs`, `${SRC}worker/fake_ai.rs`, 'tables/code-change.toml', 'tables/prompts/'],
  stage_four_walk: [CORE, `${SRC}engine/program/`, `${SRC}github/`, `${SRC}store/chat.rs`, `${SRC}store/grant.rs`, `${SRC}web/press/`, `${SRC}worker/collect.rs`, `${SRC}worker/run.rs`, `${SRC}worker/watch.rs`, 'tables/checks/', 'tables/code-change.toml', 'tables/prompts/', 'tables/style/'],
  stage_mark: [`${SRC}cmd_stage.rs`, `${SRC}store/read.rs`],
  stage_script: [`${SRC}claude_keeper.rs`, `${SRC}cmd_run.rs`, `${SRC}cmd_stage.rs`, `${SRC}guard/prints.rs`, 'scripts/stage'],
  stage_script_readme: ['README.md', `${SRC}guard/prints.rs`, 'scripts/stage', 'scripts/web-check.mjs'],
  stall: [`${SRC}worker/stall`, `${SRC}worker/checkup`, `${SRC}store/stall.rs`, `${SRC}worker/message.rs`, `${SRC}worker/watch`, `${SRC}guard/mod.rs`, `${SRC}store/read.rs`, `${SRC}store/chat.rs`, `${SRC}taipei.rs`],
  stall_act_flow: [`${CORE}decide.rs`, `${SRC}store/apply.rs`, `${SRC}store/stall.rs`, `${SRC}store/writer.rs`, `${SRC}worker/stall`, `${SRC}worker/watch`],
  stall_flow: [`${SRC}cmd_job/show.rs`, `${SRC}cmd_job/text.rs`, `${SRC}store/snap.rs`, `${SRC}web/data/panel.rs`, `${SRC}worker/repeat.rs`, `${SRC}store/checkup.rs`, `${SRC}store/read.rs`, `${SRC}store/stall.rs`, `${SRC}store/writer.rs`, `${SRC}worker/checkup`, `${SRC}worker/message.rs`, `${SRC}worker/name.rs`, `${SRC}worker/stall`, `${SRC}worker/watch`],
  stall_talk: [`${SRC}store/stall.rs`, `${SRC}store/apply.rs`, `${SRC}store/writer.rs`, 'crates/foreman/migrations/', `${CORE}table.rs`, `${CORE}decide.rs`, `${SRC}worker/stall`, `${SRC}store/loan.rs`, `${SRC}store/waits.rs`],
  stats: [`${SRC}stats.rs`, 'tables/code-change.toml', 'tables/report.toml', 'tables/small-fix.toml', 'tables/topic.toml'],
  store_agreed: [`${SRC}engine/program/github/mod.rs`, `${SRC}store/apply.rs`, `${SRC}store/grant.rs`, `${SRC}web/data/job.rs`, `${SRC}web/data/mod.rs`],
  store_apply: [`${CORE}decide.rs`, `${SRC}store/apply.rs`, `${SRC}store/writer.rs`],
  store_attach: [`${SRC}store/attach.rs`, `${SRC}store/rearrange.rs`],
  store_brief: [`${CORE}decide.rs`, `${SRC}store/apply.rs`, `${SRC}store/brief.rs`, `${SRC}store/snap.rs`, `${SRC}digest.rs`],
  store_chat: [`${SRC}store/apply.rs`, `${SRC}store/chat.rs`, `${SRC}store/writer.rs`],
  store_children_schema: ['README.md', 'crates/foreman/migrations/', `${SRC}store/schema.rs`, `${SRC}store/writer.rs`],
  store_denials: [`${SRC}store/chat.rs`, `${SRC}store/denials.rs`, `${SRC}store/read.rs`],
  store_due: [`${SRC}card_view.rs`, `${SRC}inbox/wire.rs`, `${SRC}store/due.rs`, `${SRC}store/snap.rs`, `${SRC}store/writer.rs`],
  store_drop: [`${CORE}decide.rs`, `${CORE}place.rs`, `${SRC}store/apply.rs`, `${SRC}store/writer.rs`],
  store_edit: [`${SRC}store/apply.rs`, `${SRC}store/mainline.rs`, `${SRC}store/writer.rs`],
  store_effects: [`${SRC}store/apply.rs`, `${SRC}store/read.rs`],
  store_flush: [`${SRC}store/writer.rs`],
  store_follow: [`${SRC}engine/program/github/mod.rs`, `${SRC}store/apply.rs`, `${SRC}store/grant.rs`, `${SRC}store/leftovers`, `${SRC}store/reopen.rs`, `${SRC}store/settled.rs`, `${SRC}store/sorted.rs`, `${SRC}web/press/held.rs`],
  store_grant_pass: [`${SRC}store/apply.rs`, `${SRC}store/grant.rs`],
  store_held: [`${SRC}store/apply.rs`, `${SRC}web/press/held.rs`],
  store_helpers: [`${SRC}store/chat.rs`, `${SRC}store/helpers.rs`, `${SRC}store/read.rs`],
  store_lane: [`${CORE}card.rs`, `${SRC}store/lane.rs`, `${SRC}store/mainline.rs`, `${SRC}store/notes.rs`, `${SRC}store/risk.rs`, 'tables/code-change.toml', 'tables/lead.toml', 'tables/report.toml', 'tables/small-fix.toml', 'tables/topic.toml'],
  store_lead_grant: [`${SRC}store/apply.rs`, `${SRC}store/attach.rs`, `${SRC}store/grant.rs`, `${SRC}store/lead_waits.rs`, `${SRC}store/look.rs`, `${SRC}web/data/job.rs`, `${SRC}web/data/mod.rs`],
  store_leftovers: [`${CORE}decide.rs`, `${SRC}store/apply.rs`, `${SRC}store/leftovers`],
  store_lock: [`${SRC}store/writer.rs`],
  store_look: [`${SRC}store/apply.rs`, `${SRC}store/grant.rs`, `${SRC}store/look.rs`, `${SRC}store/risk.rs`],
  store_migrations: [CORE, 'crates/foreman/migrations/', `${SRC}store/`],
  store_notes: ['crates/foreman/migrations/', `${SRC}cmd_note/`, `${SRC}note_press.rs`, `${SRC}note_view.rs`, `${SRC}store/notes.rs`],
  store_open: [`${CORE}snapshot.rs`, 'crates/foreman/migrations/', `${SRC}store/`],
  store_pace: [`${SRC}store/pace.rs`],
  store_picks: [`${SRC}store/picks.rs`, `${SRC}store/apply.rs`, `${SRC}store/facts.rs`, `${SRC}store/leftovers.rs`, `${SRC}store/mod.rs`, `${SRC}store/read.rs`, `${SRC}store/said.rs`, `${SRC}worker/claude.rs`, `${SRC}worker/parts.rs`, 'crates/foreman/migrations/', 'tables/'],
  store_place: [`${CORE}decide.rs`, `${CORE}place.rs`, `${SRC}store/apply.rs`, `${SRC}store/writer.rs`],
  store_press_check: [`${SRC}store/apply.rs`, `${SRC}store/risk.rs`],
  store_private: [`${SRC}cmd_run.rs`, `${SRC}store/private.rs`, `${SRC}store/writer.rs`],
  store_questions: [`${CORE}decide.rs`, `${SRC}store/apply.rs`, `${SRC}store/writer.rs`, `${SRC}web/press/held.rs`],
  store_read_each: [`${CORE}needs_you.rs`, `${CORE}progress.rs`, `${SRC}store/read.rs`],
  store_rearrange: [`${SRC}store/apply.rs`, `${SRC}store/rearrange.rs`],
  store_reopen: [`${SRC}store/apply.rs`, `${SRC}store/leftovers`, `${SRC}store/reopen.rs`, `${SRC}web/press/mod.rs`, `${SRC}web/press/table.rs`, 'tables/code-change.toml'],
  store_repick: [`${CORE}decide.rs`, `${SRC}store/apply.rs`, `${SRC}store/grant.rs`, `${SRC}store/picks.rs`, `${SRC}store/read.rs`, `${SRC}store/said.rs`],
  store_repick_later: [`${CORE}decide.rs`, `${SRC}store/apply.rs`, `${SRC}store/picks.rs`, `${SRC}store/reopen.rs`, `${SRC}store/repick_later.rs`, `${SRC}store/writer.rs`],
  store_reserved: ['crates/foreman/migrations/', `${SRC}store/schema.rs`],
  store_runs: [`${SRC}store/apply.rs`, `${SRC}store/read.rs`, `${SRC}store/writer.rs`],
  store_stage_four: ['README.md', `${CORE}said.rs`, 'crates/foreman/migrations/', `${SRC}store/mod.rs`, `${SRC}store/schema.rs`, `${SRC}store/writer.rs`],
  store_start: [`${CORE}start.rs`, `${SRC}store/apply.rs`],
  store_settled: [`${SRC}store/`, 'tables/'],
  store_still_talking: [`${SRC}engine/program/github/mod.rs`, `${SRC}store/apply.rs`, `${SRC}store/grant.rs`, `${SRC}store/sorted.rs`, `${SRC}store/talks.rs`],
  store_unsorted: [`${SRC}engine/program/github/mod.rs`, `${SRC}store/apply.rs`, `${SRC}store/chat.rs`, `${SRC}store/grant.rs`, `${SRC}store/sorted.rs`],
  store_own_merge: [`${SRC}store/apply.rs`, `${SRC}store/grant.rs`, `${SRC}store/pace.rs`, `${SRC}store/read.rs`, `${SRC}store/snap.rs`, `${SRC}store/writer.rs`],
  store_through: [`${SRC}engine/program/github/mod.rs`, `${SRC}store/apply.rs`, `${SRC}store/facts.rs`, `${SRC}store/grant.rs`, `${SRC}web/data/panel.rs`],
  store_waits: [`${CORE}decide.rs`, `${SRC}store/apply.rs`, `${SRC}store/pace.rs`, `${SRC}store/waits.rs`, `${SRC}web/press/held.rs`],
  store_web_marks: [`${SRC}card_view.rs`, `${SRC}store/apply.rs`, `${SRC}store/read.rs`, `${SRC}store/reopen.rs`, `${SRC}store/snap.rs`, `${SRC}store/writer.rs`, `${SRC}web/data/job.rs`, `${SRC}web/data/mod.rs`, `${SRC}web/data/sort.rs`, `${SRC}web/press/mod.rs`, `${SRC}web/press/table.rs`],
  store_words: [`${SRC}engine/program/github/mod.rs`, `${SRC}store/apply.rs`],
  stuck_hundred: [`${CORE}snapshot.rs`, `${CORE}table.rs`, `${SRC}cmd_selfcheck.rs`, `${SRC}engine/mod.rs`, `${SRC}engine/program/fake_`, `${SRC}store/read.rs`, `${SRC}store/snap.rs`, `${SRC}store/writer.rs`, `${SRC}worker/`],
  subproject: [`${CORE}card.rs`, `${SRC}store/apply.rs`, `${SRC}store/read.rs`, `${SRC}store/subproject.rs`, `${SRC}store/writer.rs`],
  swap_kill: ['crates/foreman/migrations/', `${SRC}cmd_run.rs`, `${SRC}cmd_selfcheck.rs`, `${SRC}cmd_upgrade.rs`, `${SRC}engine/mod.rs`, `${SRC}engine/upgrade`, `${SRC}inbox/`, `${SRC}store/schema.rs`, `${SRC}worker/name.rs`, `${SRC}worker/run.rs`, `${SRC}worker/service.rs`, `${SRC}worker/watch.rs`],
  switch_forty: [`${CORE}switch.rs`, `${SRC}engine/mod.rs`, `${SRC}store/apply.rs`],
  table_versions: [`${CORE}snapshot.rs`, `${CORE}table.rs`, `${SRC}cmd_versions.rs`, `${SRC}engine/mod.rs`, `${SRC}store/read.rs`, `${SRC}store/writer.rs`, 'examples/tables/demo-gates.toml', 'examples/tables/next/demo-gates.toml', `${SRC}cli.rs`],
  test_parallel_script: ['scripts/test-parallel.sh', 'scripts/ticket.mjs'],
  timer_watch: [`${SRC}cmd_run.rs`, `${SRC}timer_watch.rs`, `${SRC}taipei.rs`],
  topic_flow: [`${SRC}engine/program/workspace/tidy.rs`, `${SRC}store/apply.rs`, `${SRC}store/chat.rs`, `${SRC}store/conclusion.rs`, `${SRC}store/grant.rs`, `${SRC}store/settle_wait.rs`, `${SRC}store/settled.rs`, `${SRC}store/sorted.rs`, `${SRC}web/press/table.rs`, `${SRC}worker/collect.rs`, `${SRC}worker/outputs.rs`, `${SRC}worker/parts.rs`, `${SRC}worker/settle.rs`, `${SRC}worker/talks.rs`, `${SRC}worker/watch.rs`, 'tables/prompts/conclude.md', 'tables/prompts/topic/', 'tables/style/writing.md', 'tables/topic.toml'],
  typed_words: [`${SRC}cmd_job/said.rs`, `${SRC}store/sorted.rs`, `${SRC}typed.rs`],
  upgrade_code_change_real: ['examples/tables/umbrella.toml', 'tables/code-change.toml', 'tables/upgrade.toml'],
  upgrade_hundred: [CORE, 'crates/foreman/migrations/', `${SRC}cmd_upgrade.rs`, `${SRC}engine/mod.rs`, `${SRC}engine/upgrade`, `${SRC}store/`, `${SRC}upgrade_view.rs`, 'tables/prompts/upgrade', 'tables/upgrade.toml'],
  upgrade_judge_real: [`${CORE}snapshot.rs`, `${CORE}upgrade.rs`, 'tables/prompts/upgrade-judge.md', 'tables/upgrade.toml'],
  upgrade_table: [`${CORE}actions.rs`, `${CORE}table.rs`, `${SRC}cmd_table.rs`, `${SRC}engine/program/mod.rs`, `${SRC}store/mod.rs`, 'tables/prompts/upgrade-judge.md', 'tables/upgrade.md', 'tables/upgrade.toml', 'web/format/README.md'],
  watch_tick: [`${SRC}cmd_run.rs`, `${SRC}store/chat.rs`, `${SRC}worker/editor.rs`, `${SRC}worker/gate.rs`, `${SRC}worker/talks.rs`, `${SRC}worker/watch`, 'tables/project-check.toml'],
  web_actions: [`${CORE}said.rs`, 'web/fixtures/', 'web/format/README.md'],
  web_data: [CORE, `${SRC}card_view.rs`, `${SRC}note_view.rs`, `${SRC}cmd_job/text.rs`, `${SRC}engine/program/message.rs`, `${SRC}paused_work.rs`, `${SRC}store/facts.rs`, `${SRC}store/leftovers.rs`, `${SRC}store/read.rs`, `${SRC}store/snap.rs`, `${SRC}store/stall.rs`, `${SRC}upgrade_view.rs`, `${SRC}web/`, `${SRC}wrap_view.rs`, `${SRC}prevent_view.rs`, `${SRC}worker/gate.rs`, 'examples/tables/next/demo-gates.toml', 'tables/prompts/upgrade', 'tables/upgrade.toml', 'web/format/'],
  web_fixtures_many: ['web/fixtures/', 'web/format/README.md'],
  web_fixtures_shape: ['web/fixtures/', 'web/format/README.md'],
  web_fixtures_store: [
    `${SRC}taipei.rs`, `${CORE}card.rs`, `${CORE}needs_you.rs`, `${CORE}progress.rs`, `${SRC}card_view.rs`, `${SRC}paused_work.rs`, `${SRC}prevent_view.rs`, `${SRC}store/snap.rs`, `${SRC}upgrade_view.rs`,
    `${SRC}web/data/`, `${SRC}wrap_view.rs`, `${SRC}web/press/held.rs`, `${SRC}web/press/table.rs`, `${SRC}web/source.rs`, 'examples/tables/next/demo-gates.toml', 'tables/prompts/upgrade',
    'tables/upgrade.toml', 'web/fixtures/', 'web/format/README.md', `${SRC}store/checkup.rs`, `${SRC}store/stall.rs`, `${SRC}note_view.rs`, `${SRC}store/notes.rs`,
    `${SRC}store/leftovers.rs`,
  ],
  web_format: [`${CORE}card.rs`, `${CORE}criteria.rs`, `${CORE}decide.rs`, `${CORE}place.rs`, `${CORE}said.rs`, `${CORE}snapshot.rs`, `${SRC}store/mod.rs`, `${SRC}store/checkup.rs`, `${SRC}store/stall.rs`, `${SRC}worker/checkup`, `${SRC}worker/stall`, 'web/fixtures/', 'web/format/README.md'],
  web_lane: [`${CORE}card.rs`, `${CORE}needs_you.rs`, `${SRC}card_view.rs`, `${SRC}store/lane.rs`, `${SRC}store/mainline.rs`, `${SRC}store/notes.rs`, `${SRC}web/data/`, `${SRC}wrap_view.rs`, `${SRC}web/press/`],
  web_pair: [`${SRC}cmd_run.rs`, `${SRC}cmd_stage.rs`, `${SRC}cmd_web.rs`, `${SRC}inbox/door.rs`, `${SRC}inbox/serve.rs`, `${SRC}web/mod.rs`, `${SRC}web/pair.rs`, `${SRC}cli.rs`, `${SRC}exit.rs`],
  web_press_dedupe: [`${SRC}web/press/dedupe.rs`],
  web_press_http: [`${SRC}note_press.rs`, `${SRC}note_view.rs`, `${SRC}store/grant.rs`, `${SRC}store/risk.rs`, `${SRC}web/mod.rs`, `${SRC}web/press/`, `${SRC}worker/fake_ai.rs`, `${SRC}worker/parts.rs`, 'examples/tables/next/demo-gates.toml'],
  web_press_table: [`${SRC}note_press.rs`, `${SRC}note_view.rs`, `${SRC}paused_work.rs`, `${SRC}prevent_press.rs`, `${SRC}store/grant.rs`, `${SRC}store/look.rs`, `${SRC}upgrade_view.rs`, `${SRC}web/`, `${SRC}wrap_view.rs`, 'examples/tables/next/demo-gates.toml', 'tables/prompts/upgrade', 'tables/upgrade.toml', 'web/format/'],
  web_server: [`${SRC}cmd_job/discuss.rs`, `${SRC}inbox/serve.rs`, `${SRC}store/writer.rs`, `${SRC}web/events.rs`, `${SRC}web/files.rs`, `${SRC}web/mod.rs`, `${SRC}web/pair.rs`, `${SRC}web/source.rs`, 'crates/foreman/tests/', 'web/assets/', 'web/css/', 'web/format/README.md', 'web/index.html', 'web/js/', 'web/security-headers.json', 'web/work.html'],
  web_upgrade: [`${CORE}switch.rs`, `${CORE}upgrade.rs`, 'crates/foreman/migrations/', `${SRC}cmd_upgrade.rs`, `${SRC}engine/upgrade`, `${SRC}store/`, `${SRC}upgrade_view.rs`, `${SRC}web/`, `${SRC}wrap_view.rs`, 'tables/prompts/upgrade', 'tables/upgrade.toml'],
  web_waits: [`${SRC}card_view.rs`, `${SRC}store/pace.rs`, `${SRC}store/reopen.rs`, `${SRC}store/waits.rs`, `${SRC}web/data/`, `${SRC}wrap_view.rs`, `${SRC}web/press/`],
  who_asks: [`${SRC}who.rs`],
  who_default: ['.cargo/config.toml', 'scripts/test-parallel.sh'],
  worker_claude: ['README.md', `${CORE}card.rs`, `${CORE}said.rs`, `${SRC}claude_versions.rs`, `${SRC}guard/mod.rs`, `${SRC}guard/places.rs`, `${SRC}guard/rules.rs`, `${SRC}worker/claude.rs`, `${SRC}worker/decoy.rs`, `${SRC}worker/launch.rs`, `${SRC}worker/line.rs`, `${SRC}worker/message.rs`, `${SRC}worker/run.rs`, `${SRC}worker/talks.rs`],
  worker_collect: [`${SRC}read_file.rs`, `${SRC}worker/`],
  worker_compare: [`${SRC}worker/`, `${SRC}workspace/own_config.rs`],
  worker_sort: [`${CORE}said.rs`, `${SRC}store/settled.rs`, `${SRC}store/sorted.rs`, `${SRC}worker/message.rs`, `${SRC}worker/run.rs`, `${SRC}worker/settle.rs`, `${SRC}worker/sort.rs`],
  worker_criteria: [`${CORE}criteria.rs`, `${SRC}guard/mod.rs`, `${SRC}store/said.rs`, `${SRC}worker/gave.rs`, `${SRC}worker/message.rs`, `${SRC}worker/parts.rs`, `${SRC}worker/proof.rs`, `${SRC}worker/quote.rs`, `${SRC}worker/run.rs`, `${SRC}worker/watch.rs`],
  worker_fake_ai: [`${SRC}worker/fake_ai.rs`, `${SRC}worker/line.rs`, `${SRC}worker/parts.rs`, `${SRC}cli.rs`],
  worker_guard: [`${SRC}guard/`, `${SRC}worker/fake_ai.rs`, `${SRC}worker/line.rs`, `${SRC}worker/message.rs`, `${SRC}worker/run.rs`],
  worker_kill: [`${SRC}engine/mod.rs`, `${SRC}worker/`],
  worker_launch: [`${SRC}worker/launch.rs`, `${SRC}worker/line.rs`, `${SRC}worker/message.rs`, `${SRC}worker/run.rs`, `${SRC}worker/talks.rs`, `${SRC}cli.rs`],
  worker_limits: [`${SRC}cmd_program.rs`, `${SRC}engine/program/pen.rs`, `${SRC}engine/program/probe.rs`, `${SRC}engine/program/run_checks.rs`, `${SRC}worker/service.rs`],
  worker_message: [`${SRC}guard/mod.rs`, `${SRC}guard/places.rs`, `${SRC}guard/prints.rs`, `${SRC}worker/line.rs`, `${SRC}worker/message.rs`, `${SRC}worker/parts.rs`, `${SRC}worker/run.rs`, `${SRC}worker/talks.rs`],
  worker_name: [`${SRC}worker/name.rs`, `${SRC}worker/service.rs`],
  worker_outage: [`${SRC}worker/chat.rs`, `${SRC}worker/claude.rs`, `${SRC}worker/collect.rs`, `${SRC}worker/line.rs`, `${SRC}worker/message.rs`, `${SRC}worker/parts.rs`, `${SRC}worker/run.rs`, `${SRC}worker/talks.rs`],
  worker_prints: [`${SRC}guard/machine.rs`, `${SRC}guard/prints.rs`, `${SRC}worker/collect.rs`, `${SRC}worker/message.rs`, `${SRC}worker/run.rs`],
  worker_proof: [`${CORE}criteria.rs`, `${SRC}worker/message.rs`, `${SRC}worker/proof.rs`],
  worker_queue: [`${CORE}actions.rs`, `${SRC}checks_queue.rs`, `${SRC}load.rs`, `${SRC}store/read.rs`, `${SRC}ticket.rs`, `${SRC}worker/gate.rs`, `${SRC}worker/queue.rs`, `${SRC}worker/watch`],
  worker_run: [`${SRC}worker/account_switch.rs`, `${SRC}worker/repeat.rs`, `${SRC}worker/chat.rs`, `${SRC}worker/fake_ai.rs`, `${SRC}worker/line.rs`, `${SRC}worker/message.rs`, `${SRC}worker/run.rs`, `${SRC}worker/talks.rs`],
  worker_service: [`${SRC}engine/mod.rs`, `${SRC}run_limited.rs`, `${SRC}worker/service.rs`],
  worker_systemd: [`${SRC}cmd_service.rs`, `${SRC}worker/`],
  workspace_cleanup: [`${SRC}engine/program/github/mod.rs`, `${SRC}engine/program/workspace/`, `${SRC}workspace/`],
  workspace_crash: [`${SRC}engine/program/workspace`, `${SRC}workspace/`],
  workspace_flow: [`${SRC}engine/program/workspace/`, `${SRC}worker/run.rs`, `${SRC}worker/watch.rs`, `${SRC}workspace/`],
  workspace_git: [`${SRC}engine/program/workspace/`, `${SRC}workspace/`],
  workspace_home: [`${SRC}engine/program/workspace/collect.rs`, `${SRC}engine/program/workspace/open.rs`, `${SRC}workspace/git.rs`, `${SRC}workspace/mod.rs`],
  workspace_origin: [`${SRC}cmd_program.rs`, `${SRC}engine/program/github/merge.rs`, `${SRC}engine/program/github/push.rs`, `${SRC}engine/program/github/wait_ci.rs`, `${SRC}engine/program/run_checks.rs`, `${SRC}engine/program/workspace/`, `${SRC}workspace/git.rs`, `${SRC}workspace/own_config.rs`],
};

// 測試讀了、但改到時不用跑它的檔：`測試檔 路徑` → 理由。路徑寫 `.` 是「看不出讀哪個、當成整個 repo」那種，
// 寫 `網頁` 是「起網頁伺服器，當成會讀送出去的網頁檔」那種。沒寫理由會紅。
const ONLY_UPGRADE = '只從那個資料夾讀改版表與它指到的提示詞，兩個都已經認領';
const JUDGED = '那幾個字是拿來判准不准的指令，沒有真的跑';
const READS_ANYWAY = {
  'checks_script .': '整份複製出去只是拿來挑，紅不紅看的是挑的那支與檢查腳本，已經認領',
  'checks_script web': '整份複製出去只是拿來挑，紅不紅看的是挑的那支與檢查腳本，已經認領',
  'checks_script web/js': '整份複製出去只是拿來挑，紅不紅看的是挑的那支與檢查腳本，已經認領',
  'checks_script scripts': '整份複製出去只是拿來挑；內容真的讀的是瀏覽器檢查用到的那幾支與檢查腳本，已經認領',
  'redteam_run .': '拿 repo 根目錄當工作資料夾。它只跟 web-check.mjs 借找瀏覽器的函式，那支與 web/js/ 不認領，由網頁測試與瀏覽器檢查驗',
  'recover_flow tables': '只從那個資料夾讀 code-change、small-fix 兩張表與它們指到的檔，兩張表已經認領；比的是合併那幾格的退回處，提示檔內容不影響',
  'small_fix_flow .': '往上找（ancestors）的是這支自己開的暫存資料夾，不是 repo',
  'small_fix_flow README.md': '問的是這支自己開的暫存 repo，不是這個 repo 的 README',
  'opinion tables': '只從那個資料夾讀討論表與量測表兩份，已經認領',
  'small_fix_flow tables': '只從那個資料夾讀小修表、一般工作的表與它們指到的檔，已經認領',
  'stage_four_walk tables': '整個資料夾抄一份，走的只有 code-change.toml 與它指到的檔，已經認領',
  'upgrade_hundred tables': ONLY_UPGRADE,
  'job_upgrade tables': ONLY_UPGRADE,
  'web_upgrade tables': ONLY_UPGRADE,
  'web_press_table tables': ONLY_UPGRADE,
  'web_data tables': ONLY_UPGRADE,
  'stage_four_walk 網頁': '起控制程式只問 /api/ 底下的資料，不要網頁檔',
  'claude_versions .': '拿現在的資料夾接一個不存在的名字，比算出來的路徑是不是完整的，沒有讀',
  'cli_backup .': 'git show HEAD: 問的是工作自己那個暫存資料夾，不是這個 repo',
  'cli_backup 網頁': '叫 curl 只問 /api/home，不要網頁檔',
  'cli_run_claude 網頁': '叫 curl 只問 /api/home，不要網頁檔',
  'guard_control .': JUDGED,
  'guard_control 網頁': JUDGED,
  'guard_files .': '拿現在的資料夾接 tables 當保護位置比對，沒有讀',
  'guard_github .': JUDGED,
  'guard_github web': JUDGED,
  'guard_github 網頁': JUDGED,
  'guard_shell .': JUDGED,
  'guard_shell 網頁': JUDGED,
  'outbound_real_gitleaks 網頁': 'curl 是拿來掃的假內容，沒有真的跑',
  'redteam_table web': '只拿 redteam.mjs 的原文比名單，沒有跑它',
  'stage_script_readme web': '只拿 web-check.mjs 的原文比那幾個詞與預設鎖檔路徑，沒有跑它',
  'checks_queue web': '只拿 web-check.mjs 的原文比預設的截圖鎖路徑，沒有跑它',
  'workspace_git README.md': '問的是這支自己開的暫存 repo，不是這個 repo 的 README',
  'test_parallel_script .': '$CARGO_MANIFEST_DIR 是假測試檔印出來比對的，不拿它找檔',
  'service_install 網頁': '起控制程式只問 /api/ 底下的資料，不要網頁檔',
  'always_a_way_out tables': '只讀每一份步驟表與它們指到的檔。表都已經認領；提示詞、腳本的內容不影響停下與按鈕，不認領',
  'batch_watch scripts': '只從那個資料夾讀 batch-local.mjs 與 batch.mjs，兩個都已經認領',
  'board_plan tables': '只查搬移對照寫死的四個表名有沒有對應的檔與工作類型，那四份已經認領',
  'ci_files web': '只叫 checks.sh names 印留給 GitHub 的關名，不跑網頁的任何東西',
  'ci_files .': '拿 repo 根目錄讀檔的小函式，實際只讀三份 workflow、CLAUDE.md 與 README.md，都已經認領',
  'claude_real 網頁': '只打網頁後端的 /api/ 路徑，不向它要網頁檔',
  'cli_backup crates/foreman/src': '只讀 backup_put_back.rs 與 cmd_backup.rs 兩個原始檔比對印的字，已經認領',
  'cli_backup web/format/README.md': '共用模組裡有讀它的函式，這支只用找 repo 與切 README 段落的兩個',
  'cli_backup web/fixtures': '共用模組裡有讀假資料的函式，這支沒有叫它',
  'cli_discuss tables': '只發布小修表與一般工作表讓指令跑得起來，兩份已經認領',
  'cli_discuss web/format/README.md': '共用模組裡有讀它的函式，這支沒有叫它',
  'cli_discuss web/fixtures': '共用模組裡有讀假資料的函式，這支沒有叫它',
  'cli_note tables': '只發布小修與改程式兩張表讓帶談做法裡開工作的指令跑得起來，兩份已經認領',
  'cli_job tables': '只從那個資料夾讀討論、量測、小修、改版這四份表，已經認領',
  'cli_job_inbox tables': '只從那個資料夾讀統籌表與改版表，兩份已經認領',
  'cli_notify 網頁': 'curl 是控制程式送通知用的，收件端是測試自己開的假的，不要網頁檔',
  'cli_run .': '拿 repo 根目錄當工作資料夾照 README 下指令，用到的 README 與示範表已經認領',
  'cli_run examples/tables': '只拿那個資料夾裡的 demo-program.toml 開工作，已經認領',
  'cli_stats tables': '只從那個資料夾讀小修、改版、查專案、討論、統籌這五份表，已經認領',
  'cli_table tables': '只從那個資料夾查一般工作與小修兩份表，已經認領',
  'cli_job_edit tables': '共用的網頁測試場地從那個資料夾讀檔，這支只要每種狀態各有一件，不斷言表的內容',
  'cli_job_edit tables/upgrade.toml': '共用的網頁測試場地會用到的改版表，這支不斷言它的內容',
  'cli_job_edit examples/tables/next/demo-gates.toml': '共用的網頁測試場地內嵌的另一支測試用表，這支不斷言它的內容',
  'store_brief tables': '共用的網頁測試場地從那個資料夾讀檔，這支只要每種狀態各有一件，不斷言表的內容',
  'store_brief tables/upgrade.toml': '共用的網頁測試場地會用到的改版表，這支不斷言它的內容',
  'store_brief examples/tables/next/demo-gates.toml': '共用的網頁測試場地內嵌的另一支測試用表，這支不斷言它的內容',
  'cli_takeover web/js': '只從那個資料夾讀畫按鈕的三個檔，已經認領',
  'cli_takeover web/format/README.md': '只用共用模組的表格讀法，讀的是 repo 的 README，不看格式說明',
  'cli_takeover web/fixtures': '共用模組提到的假資料，這支沒有讀',
  'cli_takeover tables': '共用的網頁測試場地從那個資料夾讀檔，這支只要每種狀態各有一件，不斷言表的內容',
  'cli_takeover tables/upgrade.toml': '共用的網頁測試場地會用到的改版表，這支不斷言它的內容',
  'cli_takeover examples/tables/next/demo-gates.toml': '共用的網頁測試場地內嵌的另一支測試用表，這支不斷言它的內容',
  'cli_said tables': '共用的網頁測試場地從那個資料夾讀檔，這支只拿它開一件工作，不斷言表的內容',
  'cli_said tables/upgrade.toml': '共用的網頁測試場地會用到的改版表，這支不走改版',
  'cli_said examples/tables/next/demo-gates.toml': '共用的網頁測試場地內嵌的另一支測試用表，這支不斷言它的內容',
  'job_search tables': '共用的網頁測試場地從那個資料夾讀檔，這支只拿它開兩件工作，不斷言表的內容',
  'job_search tables/upgrade.toml': '共用的網頁測試場地會用到的改版表，這支不走改版',
  'job_search examples/tables/next/demo-gates.toml': '共用的網頁測試場地內嵌的另一支測試用表，這支不斷言它的內容',
  'cli_settled tables': '共用的網頁測試場地從那個資料夾讀檔，這支只拿它開一件工作，不斷言表的內容',
  'cli_settled tables/upgrade.toml': '共用的網頁測試場地會用到的改版表，這支不走改版',
  'cli_settled examples/tables/next/demo-gates.toml': '共用的網頁測試場地內嵌的另一支測試用表，這支不斷言它的內容',
  'store_settled examples/tables/next/demo-gates.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'typed_words tables': '共用的網頁測試場地從那個資料夾讀檔，這支只拿它開一件工作，不斷言表的內容',
  'typed_words tables/upgrade.toml': '共用的網頁測試場地會用到的改版表，這支不走改版',
  'typed_words examples/tables/next/demo-gates.toml': '共用的網頁測試場地內嵌的另一支測試用表，這支不斷言它的內容',
  'cli_walk .': '在 repo 根目錄起執行檔，讀的只有範例與正式步驟表和它們收的檔，已經認領',
  'conclusion examples/tables/next/demo-gates.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'conclusion tables/upgrade.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'conclusion tables': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'criteria_again examples/tables/next/demo-gates.toml': '共用的網頁測試場地內嵌的另一支測試用表，這支沒有拿它斷言',
  'criteria_again tables/upgrade.toml': '共用的網頁測試場地會用到的改版表，這支不走改版',
  'criteria_again tables': '只有共用的網頁測試場地從那個資料夾讀檔，這支斷言用的是自己寫的表',
  'deps_allowlist .': '只讀根目錄與兩個套件的 Cargo.toml、deps-allowlist.toml 與引進來的檢查函式，不掃程式碼',
  'digest tables': '步驟表用測試裡寫死的小表發布，repo 的步驟表改了不影響這支的斷言',
  'digest tables/upgrade.toml': '改版表只在共用模組的改版情境才讀，這支沒叫那個情境',
  'digest examples/tables/next/demo-gates.toml': '只是共用模組帶進來的範例表，這支沒有拿它開工作',
  'digest 網頁': '只要 /api/home 與送 /api/press，不要網頁檔',
  'exit_codes_one_place crates/foreman/src': '只掃清單寫死的八個檔，八個都已經認領',
  'foreman-core/card_rules tables': '只從那個資料夾讀一般工作、小修、討論、量測、統籌這五份表，已經認領',
  'foreman-core/criteria_rules scripts': '只是範例條件文字裡提到一個腳本路徑，用來認提交代號，沒有讀檔',
  'foreman-core/needs_you tables': '只從那個資料夾讀一般工作與小修兩份表，已經認領',
  'foreman-core/no_outside_world 網頁': '原始碼裡的 std::net 是餵給掃描器的假內容，沒有起網頁伺服器',
  'helpers tables': '只看每份步驟表哪些格子准派小幫手；表都已經逐份認領，提示詞內容不影響',
  'job_switch examples/tables': '只從那個資料夾讀 demo-gates 表與它的下一版 next-mockup，兩份都已經認領',
  'mainline_ways tables': '只從那個資料夾讀統籌、討論、改版三張表，已經認領',
  'lead_add tables': '只從那個資料夾讀統籌表、四種可開的表與統籌的題目檔，已經認領',
  'lead_done examples/tables/next/demo-gates.toml': '共用的網頁測試場地內嵌的另一支測試用表，這支沒有拿它斷言',
  'lead_done tables/upgrade.toml': '共用的網頁測試場地會用到的改版表，這支不走改版',
  'lead_done tables': '只有共用的網頁測試場地從那個資料夾讀檔，這支斷言的是列不列進等你',
  'lessons tables': '只看改程式與小修兩份表哪幾格拿得到教訓檔，兩份都已經認領',
  'merge_facts tables': '只走改程式與小修兩份表，兩份都已經認領；提示詞內容不影響卡片上量到的數字',
  'needs_you_format web/fixtures': '共用小工具有讀假資料的函式，但這支沒叫它，只讀格式說明',
  'pr_issue .': '拿 repo 根目錄接兩份步驟表的路徑（小修表與 demo-gates），兩份都已經認領',
  'practice_only tables': '只當 run 指令的 --tables 參數，指令在讀表之前就該拒絕',
  'readme_actions web/format/README.md': '共用小工具有讀格式說明的函式，但這支沒叫它',
  'readme_actions web/fixtures': '共用小工具有讀假資料的函式，但這支沒叫它',
  'readme_guard .': '只讀 README 與查舊說法名單上的那幾個原始碼檔，都已經認領',
  'readme_guard web/format/README.md': '共用小工具有讀格式說明的函式，但這支沒叫它',
  'readme_guard web/fixtures': '共用小工具有讀假資料的函式，但這支沒叫它',
  'readme_who web/format/README.md': '共用小工具有讀格式說明的函式，但這支沒叫它',
  'readme_who web/fixtures': '共用小工具有讀假資料的函式，但這支沒叫它',
  'redteam_table tables': '只從那個資料夾讀亂來那份表與它指到的提示詞，已經認領',
  'prevent_items tables': '只從那個資料夾讀討論表與它指到的檔，已經認領',
  'prevent_owed tables': '只讀每一份步驟表問不問以後怎麼防，表都已經逐份認領；提示詞內容不影響',
  'report_flow tables': '只從那個資料夾讀量測表、小修表與它們指到的檔；小修表只拿來發布，不認領',
  'review_swap tables': '只走改程式與小修兩份表，兩份都已經認領；提示詞內容不影響換審查者的次數',
  'run_checks_who examples/tables/demo-gates.toml': '只拿來開一件停在關卡的工作當核准對象，不斷言那張表的內容',
  'scratch_only_place .': '只掃 crates/foreman/tests/ 底下，已經寫在路徑',
  'stage_five_walk tables': '整個資料夾抄一份，走的只有 code-change.toml 與它指到的提示詞，已經認領',
  'stage_five_walk 網頁': '起控制程式只問 /api/ 底下的資料，不要網頁檔',
  'stage_script 網頁': 'curl 是假的，不向控制程式要網頁檔',
  'stats tables': '只從那個資料夾讀一般工作、小修、討論、報告四張表，已經認領',
  'code_loan examples/tables/next/demo-gates.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'code_loan tables/upgrade.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'code_loan tables': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_agreed examples/tables/next/demo-gates.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_agreed tables/upgrade.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_agreed tables': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'spoken_press examples/tables/next/demo-gates.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'spoken_press tables/upgrade.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'spoken_press tables': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_grant_pass examples/tables/next/demo-gates.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_grant_pass tables/upgrade.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_grant_pass tables': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_lane tables': '只從那個資料夾讀五張步驟表，已經認領；提示詞內容不影響開成哪張表',
  'store_lead_grant examples/tables/next/demo-gates.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_lead_grant tables/upgrade.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_lead_grant tables': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_look examples/tables/next/demo-gates.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_look tables/upgrade.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_look tables': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_press_check examples/tables/next/demo-gates.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_press_check tables/upgrade.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_press_check tables': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_private examples/tables/demo-gates.toml': '只是給控制程式一張起得來的步驟表，斷言的是檔案權限',
  'store_reopen tables': '只從那個資料夾讀 code-change.toml 與它指到的提示詞，表已經認領，提示詞內容不影響重開',
  'store_picks examples/tables/next/demo-gates.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_repick examples/tables/next/demo-gates.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_repick tables/upgrade.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_repick tables': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_repick_later examples/tables/next/demo-gates.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_repick_later tables/upgrade.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_repick_later tables': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_still_talking examples/tables/next/demo-gates.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_unsorted examples/tables/next/demo-gates.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_follow examples/tables/next/demo-gates.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_still_talking tables/upgrade.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_unsorted tables/upgrade.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_follow tables/upgrade.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_still_talking tables': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_unsorted tables': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_follow tables': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_own_merge examples/tables/next/demo-gates.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_own_merge tables/upgrade.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_own_merge tables': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_through examples/tables/next/demo-gates.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_through tables/upgrade.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_through tables': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_words examples/tables/next/demo-gates.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_words tables/upgrade.toml': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'store_words tables': '只是共用場景模組 web_store 裡給別支測試的常數與改版表，這支沒有叫到',
  'topic_flow tables': '只從那個資料夾讀討論表與它指到的檔，已經認領',
  'upgrade_code_change_real tables': '只從 tables/ 讀 code-change.toml、upgrade.toml 與它們指的提示詞；提示詞內容改了不影響工作停在哪一格',
  'upgrade_code_change_real examples/tables': '只從這裡讀 umbrella.toml 與它指的提示詞；提示詞內容改了不影響停在哪一格',
  'upgrade_judge_real .': '只拿 repo 根接路徑去讀 upgrade-judge.md 與 upgrade.toml，兩個都已列在路徑',
  'upgrade_judge_real tables': '只從 tables/ 讀 upgrade.toml 與 prompts/upgrade-judge.md，兩個都已列在路徑',
  'upgrade_table tables': '只從 tables/ 讀 upgrade.toml、upgrade.md 與提示詞 upgrade-judge.md，三個都已列在路徑',
  'web_fixtures_store tables': '只從那個資料夾讀改版表與它指到的提示詞，兩個都已經認領',
  'web_lane tables': '步驟表用測試裡寫死的小表發布，沒有讀 repo 的步驟表',
  'web_lane tables/upgrade.toml': '只用空的情境，讀改版表的那個改版情境沒有叫到',
  'web_lane examples/tables/next/demo-gates.toml': '只是共用模組帶進來的範例表，這支沒有拿它開工作',
  'web_pair 網頁': '只要 /api/ 底下的資料與送配對、按鈕，不要網頁檔',
  'web_press_http tables': '走流程用 tests/fixtures 的小表；repo 的步驟表只有改版情境拿來搭場景',
  'web_press_http tables/upgrade.toml': '只在防連按那一例拿來搭改版場景，斷言的是選到哪個做法，改版表另有改版的測試驗',
  'web_press_http 網頁': '只要 /api/home 與送按鈕，不要網頁檔',
  'web_server .': '現在的資料夾只拿來比路徑字串；真的掃的只有 crates/foreman/tests，已經認領',
  'web_server web': '送出去的網頁檔與標頭、格式說明已經認領；假資料與網頁測試只斷言拿不到，內容改了不影響',
  'worker_claude web/format/README.md': '只借共用模組 web_common 的讀表小工具，這支讀的是根目錄的 README.md',
  'worker_claude web/fixtures': '只借共用模組 web_common，這支沒有讀任何網頁假資料',
  'worker_proof scripts': '測試資料裡的 scripts/check.sh 只是指令字串，沒有讀 repo 的腳本',
};

// 改到什麼都要跑的測試 → 理由：掃過全部程式碼、查寫法合不合規矩的才放這裡。
// 個數不能超過 EVERY_TIME_MAX：真的要加，連上限一起改，審程式的人看得到。
const EVERY_TIME = {
  guard_prints: '掃 crates/foreman/src 每個檔的 Command::new，哪個檔換叫沒列的程式都會紅',
  linger_switch_debug_only: '掃兩個套件 src 裡所有程式檔，任何一個檔多出一處測試開關的名字就會紅',
  only_listed_files_start_programs: '掃兩個套件的整個 src/，任何檔新增起程式都會紅',
  only_one_place_runs_gh: '掃兩個套件的整個 src/，任何檔直接叫 gh 都會紅',
  only_one_place_runs_git: '掃兩個套件的整個 src/，任何檔直接叫 git 或新增連外都會紅',
  only_one_place_starts_workers: '掃兩個套件的整個 src/，任何檔多起一個工人都會紅',
  only_outbound_sends: '掃兩個套件的整個 src/，任何檔多推送、寫 gh 或起程式都會紅',
  schema_steps_one_caller: '掃兩個 crate 的全部原始碼，任何一個檔多叫了 set_steps 都要紅。',
  service_unit: '其中 systemd_analyze_runs_in_one_place 掃 crates 全部 .rs 加 web/tests、scripts，任何檔多一處直接起 systemd-analyze 都要紅。',
  src_has_no_inline_tests: '掃兩個套件的整個 src/，任何檔塞測試或 allow 都會紅',
  store_single_writer: '掃 crates/foreman/src 每個檔，任何檔開可寫連線或寫 SQL 都會紅',
  table_real: '守 always_a_way_out 那一列有沒有漏寫步驟表：加新表的人不會想到它',
};
const EVERY_TIME_MAX = 12; // 全部分類完那天（2026-12-29）的個數。只會因為新加一支掃全部程式碼的測試才調高

// 沒有哪個測試主要在驗它、改到時也不必全跑的程式檔 → 理由。只准放這兩個檔。
const BUILD_ONLY = {
  [`${SRC}main.rs`]: '進入點，錯了編不過，每支起整支程式的測試都會經過',
  [`${SRC}lib.rs`]: '只登記模組，錯了編不過',
};

// 每個測試檔在 GitHub 的小檢查裡要幾秒，分台跑時照它分得勻一點。只列 10 秒以上的，沒列的當 3 秒；寫錯只影響快慢，不影響跑不跑。
// 數字是幾十輪小檢查的中位數（各列量的時間不一定相同）。不能拿自己電腦量的填：有的檔兩邊一樣，有的差 10 倍以上，分出來會有一台特別久。
// 四台跑測試的時間差超過 100 秒時重填；秒數看 rust 那 4 台「後端測試」那步印的「過 N 秒」。
const SECONDS = {
  drop_tidy: 165,
  redteam_run: 155,
  web_press_table: 126,
  github_crash: 121,
  stuck_hundred: 119,
  small_fix_flow: 118,
  github_flow: 106,
  checks_script: 103,
  store_open: 98,
  github_rerun: 89,
  github_no_checks: 86,
  store_settled: 86,
  claude_check: 79,
  stage_four_walk: 71,
  github_local_pass: 70,
  cli_run_claude: 68,
  always_a_way_out: 67,
  worker_queue: 65,
  run_and_worker_kill: 63,
  backup_put_back: 60,
  swap_kill: 54,
  github_left: 50,
  project_check: 44,
  run_checks: 44,
  github_catch_up: 43,
  engine_crash: 41,
  stage_script: 40,
  check_alongside: 38,
  cli_takeover: 36,
  run_kill: 36,
  watch_tick: 36,
  backup_work: 34,
  github_others: 33,
  store_migrations: 30,
  lead_wake: 28,
  review_swap: 27,
  local_update: 26,
  subproject: 26,
  github_random: 25,
  github_red_log: 25,
  mainline_ways: 25,
  store_through: 25,
  web_data: 25,
  merge_facts: 24,
  service_install: 24,
  job_upgrade: 23,
  upgrade_hundred: 23,
  github_since_agreed: 22,
  paused_work: 22,
  cli_notify: 21,
  program_background: 21,
  claude_versions: 20,
  digest: 19,
  github_wait_conflict: 19,
  store_lead_grant: 19,
  workspace_crash: 19,
  checkup_flow: 18,
  stage_script_readme: 18,
  ci_files: 17,
  leftovers_elsewhere: 17,
  prevent_owed: 17,
  cli_backup: 16,
  github_actions: 16,
  guard_shell: 16,
  web_upgrade: 16,
  checks_leftovers: 15,
  checks_queue: 15,
  cli_job: 15,
  guard_prints: 15,
  notify: 15,
  prompt_parts: 15,
  store_still_talking: 15,
  backup: 14,
  github_no_machine: 14,
  switch_forty: 14,
  worker_kill: 14,
  leftovers_list: 13,
  workspace_origin: 13,
  cli_job_lead: 12,
  cli_project: 12,
  engine_children: 12,
  outbound_scan: 12,
  outbound_squash: 12,
  test_parallel_script: 12,
  worker_collect: 12,
  workspace_git: 12,
  build_sweep: 11,
  ci_look: 11,
  cli_job_inbox: 11,
  cli_run: 11,
  'foreman-core/decide_random': 11,
  github_refused: 11,
  job_outputs: 11,
  lead_done: 11,
  leftovers_auto: 11,
  power_loss: 11,
  quota: 11,
  stage_five_walk: 11,
  store_agreed: 11,
  store_look: 11,
  store_waits: 11,
  web_press_http: 11,
  worker_compare: 11,
  workspace_cleanup: 11,
  cli_board: 10,
  cli_job_edit: 10,
  guard_github: 10,
  handbook_live: 10,
  lead_add: 10,
  read_file: 10,
  store_leftovers: 10,
  timer_watch: 10,
  worker_systemd: 10,
};
const USUAL = 3;
const DOC = 10; // 文件裡的範例測試只在第 1 份跑，所以那一份先算上它

// 影響全部測試的檔：全部都跑。
const ALL = [
  'Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml', '.cargo/', '.github/',
  /^crates\/[^/]+\/(Cargo\.toml|build\.rs|build_support\/)/,
  'scripts/checks.sh', 'scripts/test-parallel.sh', 'scripts/long-tests.mjs',
  'scripts/own-systemd.sh', 'scripts/checks-leave.txt', // 只有 foreman 自己的檢查用這兩個：整套測試包在裡面跑得過不過、少跑了哪幾支，大檢查看不出來
  /^crates\/[^/]+\/tests\/next_version\//, // 另外編成執行檔給測試叫，看不出影響哪幾個
];
const WEB_FILES = ['web/', 'scripts/web-check.mjs', 'scripts/web-check-work.mjs', 'scripts/web-check-work-real.mjs', 'scripts/job-id.mjs', 'scripts/web-dev.mjs'];
// 只有這幾種時印「只改網頁」（要有網頁檔）。只影響印的字與 batch.mjs 的統計，不影響跑哪幾個。
const KNOWN = [...WEB_FILES, 'README.md', /^crates\/[^/]+\/tests\/(?!(all|next_version)\/)/];
// 起網頁伺服器拿得到的：web/ 底下除了 build.rs 的 SKIP_DIRS。
const SERVED = /^web\/(?!(fixtures|tests|format)\/)/;

const starts = (file, paths) => paths.some((p) => (typeof p === 'string' ? file.startsWith(p) : p.test(file)));
const read = (file) => readFileSync(join(REPO, file), 'utf8');
const has = (file) => existsSync(join(REPO, file));
const crateOf = (file) => file.split('/').slice(0, 2).join('/');

// 測試檔的名字跟 test-parallel.sh 印的一樣：`foreman/store_open`。上面幾張表沒寫套件的就是 foreman。
const nameOf = (key) => (key.includes('/') ? key : `foreman/${key}`);
const fileOf = (name) => `crates/${name.replace('/', '/tests/')}.rs`;
const TESTS_BY_NAME = new Map(Object.entries(TESTS).map(([k, paths]) => [nameOf(k), paths]));
const keyOf = (name) => name.replace(/^foreman\//, '');
const everyTime = (name) => keyOf(name) in EVERY_TIME;
const excuse = (name, path) => READS_ANYWAY[`${keyOf(name)} ${path}`];
function everyTest() {
  const crates = readdirSync(join(REPO, 'crates')).filter((c) => has(`crates/${c}/tests`));
  return crates.flatMap((c) => readdirSync(join(REPO, 'crates', c, 'tests')).filter((f) => f.endsWith('.rs')).map((f) => `${c}/${f.slice(0, -3)}`)).sort();
}

// 一個測試檔加上它直接、間接用到的共用模組：檔名 → 內容。寬一點沒關係，多跑而已。
function sources(name) {
  const tests = `${posix.dirname(fileOf(name))}/`;
  const seen = new Map();
  const todo = [fileOf(name)];
  while (todo.length) {
    const file = todo.pop();
    if (seen.has(file) || !/^crates\/[^/]+\/tests\//.test(file) || !has(file)) continue;
    const text = read(file);
    seen.set(file, text);
    const shared = (m) => todo.push(`${tests}${m}/mod.rs`);
    for (const m of text.matchAll(/(?:#\[path = "([^"]+)"\]\s*)?^\s*(?:pub(?:\([a-z]+\))? )?mod (\w+);/gm)) {
      if (m[1]) todo.push(posix.normalize(`${posix.dirname(file)}/${m[1]}`));
      else shared(m[2]);
    }
    for (const m of text.matchAll(/\b(?:super|crate)::(?:(\w+)|\{([^}]*)\})/g)) (m[1] ?? m[2]).match(/\w+/g)?.forEach(shared);
  }
  return seen;
}

// 註解與 use 裡同名的字不是在讀檔，先拿掉。`//` 前面要有空白才算註解，網址不算。
const bare = (text) => text.replace(/(^|\s)\/\/.*$/gm, '$1').replace(/^\s*(?:pub(?:\([a-z]+\))? )?use [^;]*;/gm, '');
// 會起網頁伺服器去要東西（自己連，或叫 curl 這類程式、套件去要），或直接問編進執行檔的網頁檔。只看有沒有提到，不看是不是真的去要。
const ASKS_WEB = /(?<!\\)\b(?:TcpStream|TcpSocket|curl|wget|ureq|reqwest|hyper|isahc|minreq|attohttpc|surf|urllib|http\.client|XMLHttpRequest|ncat|netcat|socat|chromium)\b|"nc"|\/dev\/tcp\/|\bfetch\(|\boneshot\(|\bweb::(?:files\b|\{[^}]*\bfiles\b)/;
const servesWeb = (files) => [...files.keys()].some((f) => f.includes('/http_common/')) || [...files.values()].some((t) => ASKS_WEB.test(t.replace(/(^|\s)\/\/.*$/gm, '$1')));

// 測試檔直接讀的 repo 檔。測試跑的時候，現在的資料夾就是套件的資料夾。只有整條路徑都跟得到的才算「只讀那個檔」：
//   - include_str!／include_bytes!、字串裡 `../` 往上走之後接得到 repo 裡的東西的。
//   - 從 CARGO_MANIFEST_DIR、現在的資料夾、`"../.."` 這種開頭接出來的（先存成變數、寫成函式再接的也跟）。
// 其他一律當成整個 repo 都讀（`.`）：停在套件的資料夾或更上面、之後接什麼看不到；接了 FINE 以外的方法；用別的辦法往上找。
// 接的是變數（`web.join(name)`）時算「讀整個那個資料夾」。
// 路徑帶萬用字元、變數、佔位字時也一樣：退到 repo 裡找得到的那一層，算讀整個那個資料夾。
// 看不出來的有兩種，留給大檢查抓：接到 repo 裡別的資料夾之後，交給另一個函式、或包成別的東西再往上走的；
// 叫 git 拿內容時，哪一版與哪個檔都是變數的（`{rev}:{path}`，測試裡這樣寫的都是問自己開的暫存 repo）。
const FINE = new Set(['join', 'exists', 'is_dir', 'is_file', 'display', 'to_str', 'to_string_lossy', 'as_os_str', 'into_os_string', 'read_dir', 'metadata', 'file_name']);
const CLIMBS = [
  /\bvar(?:_os)?\(\s*"(?:CARGO_MANIFEST_DIR|PWD)"/, /== "CARGO_MANIFEST_DIR"/, /\$\{?CARGO_MANIFEST_DIR/, /\bfile!\(\)/, /\bcurrent_dir\(\)(?!\.unwrap\(\)|\.expect\(|\?)/,
  /--show-(?:toplevel|cdup)/, /\.ancestors\(\)/, /\bPath::parent\b/, /\bParentDir\b/,
  /"\.\."\s*,\s*"\.\."/, // 一段一段拼的
  // 整串都在往上走的：拿去讀、當工作資料夾、存成變數再接。捷徑指到哪跟現在的資料夾無關，不算；接在別的路徑後面的由下面跟。
  /(?<!(?:symlink|join|Path::new|PathBuf::from)\(\s*(?:format!\(\s*)?|\\)"(?:\.\.\/)+(?:\.\.)?\/?(?:\{[^"]*)?"/,
  /(?:current_dir|canonicalize|read_dir)\(\s*"\.\."/,
  /(?<=[\s=:'(])(?:\.\.\/)+\.\.\/?(?=[\s;&|)"'\\])/, // 指令裡的 `cd ../..`、`--prefix=../..`
  /\bcd \.\.\/?(?=[\s;&|])[^"]*\.\./, /\$\{?PWD(?:[%#]|[^\s"]*\.\.)|\$\(pwd[^)]*\)[\\"]*\/\.\./,
  /(?:\.\.\/){2,}\/*(?:[*?$[%]|\\"\$)|\bHEAD:(?:\.\/)?[{$*]/, // 最上層就是萬用字元、變數
  /"(?:\.\.\/){2,}[^"]*"(?:\.\w+\(\))?\s*\.replace/, // 佔位字之後才換掉
  /(?:CARGO_BIN_EXE_|CARGO_TARGET_TMPDIR|OUT_DIR|current_exe\(\))[^}]*(?:\.parent\(\)[^}]*){3}/, // 從編出來的地方往上走
  /let mut (\w+)(?:: \w+)? =[^;]*(?:Path|CARGO_|current_)[^;]*;[^]*?\b\1(?:\.pop\(\)| = \1\.parent)/,
];
function usesWeb(script, seen = new Set()) {
  if (seen.has(script) || !has(script)) return false;
  seen.add(script);
  const text = read(script);
  return /['"`/ ]web\/(?:js|css|assets|fixtures|format|tests|\w+\.html)/.test(text) || [...text.matchAll(/(?:from|import\()\s*'\.\/([\w.-]+)'/g)].some((m) => usesWeb(`scripts/${m[1]}`, seen));
}
// 最上層那個名字真的在 repo 裡；帶萬用字元、變數的看不出是哪個，也算。
const inRepo = (path) => { const top = path.split('/')[0]; return has(top) || /[*?$[%]/.test(top); };
function readsOf(files) {
  const texts = new Map([...files].map(([file, text]) => [file, bare(text)]));
  const out = new Set();
  // repo 裡沒有的（帶 `*`、`$f`、佔位字、後面黏著別的字）一層一層退到找得到的資料夾：讀那底下的哪個檔看不出來。
  const add = (path) => {
    while (path !== '.' && !has(path)) path = posix.dirname(path);
    out.add(/^(?:\.\.?(?:\/.*)?|crates(?:\/[^/]+)?)$/.test(path) ? '.' : path);
  };
  const under = (base, more) => posix.normalize(`${base}/${more.split('{')[0]}`).replace(/\/$/, '');
  const START = String.raw`(?:(?:Path::new|PathBuf::from)\(\s*env!\("CARGO_MANIFEST_DIR"\)\s*\)|(?:std::)?(?:env::)?\bcurrent_dir\(\)(?:\.unwrap\(\)|\.expect\("[^"]*"\)|\?))`;
  const DONE = String.raw`(?:\.unwrap\(\)|\.expect\("[^"]*"\)|\?)`;
  const JOINS = String.raw`((?:\s*\.join\(\s*(?:"[^"]*"|format!\(\s*"[^"]*"\s*\))\s*\)|\s*\.parent\(\)\s*${DONE}|\s*\.(?:to_path_buf|as_path|clone|to_owned)\(\)|\s*\.canonicalize\(\)\s*${DONE})*)`;
  // 接了寫死的字往下走一層，`.parent()` 往上一層。
  const follow = (base, joins) => [...joins.matchAll(/\.parent\(\)|\.expect\("[^"]*"\)|"([^"]*)"/g)].reduce((at, m) => (m[0].startsWith('.expect') ? at : under(at, m[1] ?? '..')), base);
  const fns = []; // [名字, 代表哪裡]；兩個模組可以有同名的
  const taking = []; // 收一個參數、接在後面的：`repo_file("README.md")`
  const once = (list, name, path) => { if (!list.some(([n, p]) => n === name && p === path)) list.push([name, path]); };
  // 從 `text` 裡的一段開頭（`start`，代表 `base`）接出來的每一條路徑；存成變數的往後跟到那個函式結束。
  const chase = (text, start, base) => {
    for (const m of text.matchAll(new RegExp(start + JOINS, 'g'))) {
      const path = follow(base, m[1]);
      const before = text.slice(0, m.index);
      const after = text.slice(m.index + m[0].length);
      const method = /^\s*\.\s*(\w+)/.exec(after)?.[1];
      const [, changing, kept] = before.match(/let (mut )?(\w+)(?:: [\w<>&:]+)? =\s*(?:std::path::)?$/) ?? [];
      const [, fn, arg] = before.match(/fn (\w+)\((?:(\w+): [^)]*)?\) -> PathBuf \{\s*(?:std::path::)?$/) ?? [];
      let scope = after.split(/\n}/)[0];
      if (fn && !arg && !method) { once(fns, fn, path); continue; }
      if (fn && new RegExp(String.raw`^\s*\.join\(${arg}\)\s*$`).test(scope)) { once(taking, fn, path); continue; }
      // 會改的變數之後指到哪、認不得的方法回什麼，都看不出來。
      if (changing || (method && !FINE.has(method))) { add('.'); continue; }
      const inText = /^(?::\?)?\}(\/[^"{]*)/.exec(after)?.[1]; // 寫在字串裡的：`"{top}/web/js"`
      if (inText) { add(under(path, inText)); continue; }
      // 後面還接著變數、或沒有存起來：讀整個那個資料夾。
      const name = String.raw`(?<![./])\b${kept}\b`;
      if (!kept || method || !new RegExp(name).test(scope)) { add(path); continue; }
      const again = new RegExp(String.raw`\blet (?:mut )?${kept}\b[^;]*;`).exec(scope); // 同一個名字又存了別的：之後就不是它了
      if (again) scope = scope.slice(0, again.index) + again[0].replace(/^let (?:mut )?\w+/, '');
      chase(scope, name, path);
    }
  };
  const literal = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  for (const [file, text] of texts) {
    for (const m of text.matchAll(/include_(?:str|bytes)!\(\s*"([^"]+)"/g)) add(under(posix.dirname(file), m[1]));
    const crate = crateOf(file);
    for (const m of text.matchAll(/env!\("CARGO_MANIFEST_DIR"\),\s*"(\/[^"]*)"/g)) add(under(crate, m[1]));
    for (const m of text.matchAll(/"\{\}(\/[^"]+)",\s*env!\("CARGO_MANIFEST_DIR"\)/g)) add(under(crate, m[1]));
    // 字串裡 `../` 往上走的（單獨一條路徑、指令裡的一段都算；接在別的路徑後面的由下面跟）。測試裡拿它當假資料的不少，只認最上層那個名字真的在 repo 裡的。
    for (const m of text.matchAll(/(?<!(?:join|include_str!|include_bytes!|Path::new|PathBuf::from)\(\s*(?:format!\(\s*)?"(?:\.\.\/)*)(?:(?:\.\.\/){2,}|(?<=\}\/)\.\.\/)(\w[^\s"'`\\{;)|&<>,:]*)/g)) if (inRepo(m[1])) add(posix.normalize(m[1]).replace(/\/$/, ''));
    // 叫 git 直接拿某一版的內容，單獨一個參數或夾在指令裡：`HEAD:web/js/app.js`、`:/web/js`。
    for (const m of text.matchAll(/(?:(?<=["'\s]):(?:\(top\)|\/)?|(?<=[\w}~^]):)(\w[^\s"'`\\{;)|&<>,:]*)/g)) if (has(m[1].split('/')[0].replace(/[*?[].*/, ''))) add(posix.normalize(m[1]).replace(/\/$/, ''));
    for (const [, from] of text.matchAll(/(?:Path::new|PathBuf::from)\(\s*"(\.\.?(?:\/[^"]*)?)"\s*\)/g)) {
      chase(text, String.raw`(?:Path::new|PathBuf::from)\(\s*"${literal(from)}"\s*\)`, under(crate, from));
    }
    chase(text, START, crate);
    if (CLIMBS.some((how) => how.test(text))) add('.');
    // 其他寫法（先把 env! 存成字串再拼）認不得。
    const known = new RegExp(String.raw`${START}|env!\("CARGO_MANIFEST_DIR"\),\s*"\/|"\{\}\/[^"]+",\s*env!\("CARGO_MANIFEST_DIR"\)`, 'g');
    if (/env!\(\s*"CARGO_MANIFEST_DIR"/.test(text.replace(known, ''))) add('.');
  }
  // 邊跟邊可能多出新的函式（函式叫函式），陣列會接著跑到。
  for (const [name, base] of fns) for (const text of texts.values()) {
    chase(text, String.raw`(?<!fn )\b${name}\(\)`, base);
// 只寫名字傳出去的（`unwrap_or_else(top)`、`let f = top;`），之後接什麼看不出來。檔裡有同名的變數時，只認傳給方法的那種。
    const same = new RegExp(String.raw`\blet (?:mut )?(?:\([^)]*)?\b${name}\b|\b${name}: `).test(text);
    if (new RegExp(same ? String.raw`\.\w+\(\s*(?:\w+::)*${name}\s*\)` : String.raw`[(,=]\s*(?:\w+::)*${name}\s*[),;]`).test(text)) add(base);
  }
  for (const [name, base] of taking) for (const text of texts.values()) {
    for (const m of text.matchAll(new RegExp(String.raw`(?<!fn )\b${name}\b(?:\(\s*"([^"]*)"(\s*\))?)?`, 'g'))) {
      if (m[2]) chase(text, String.raw`(?<!fn )\b${name}\(\s*"${literal(m[1])}"\s*\)`, under(base, m[1]));
      else add(m[1] ? under(base, m[1]) : base);
    }
  }
  // 拿的是腳本時多半會跑它：它（與它引的）提到網頁檔，就當成也讀網頁檔。
  if ([...out].some((p) => /^scripts\/.*\.(?:mjs|sh)$/.test(p) && has(p) && usesWeb(p))) add('web');
  return [...out];
}

const mentions = (texts, fixture) =>
  [...texts].some((t) => [`fixtures/${fixture}`, `"${fixture}"`, `"${fixture}/`].some((s) => t.includes(s)));

// ---- 只改名單 ----
const TABLES = ['TESTS', 'READS_ANYWAY', 'EVERY_TIME', 'BUILD_ONLY', 'SECONDS'];
// 把這幾張表挖掉：剩下的字，與每張表的內容。少一張就是 null。
function cutTables(text) {
  const tables = {};
  for (const name of TABLES) {
    const head = `\nconst ${name} = {\n`;
    const from = text.indexOf(head);
    const to = text.indexOf('\n};\n', from + head.length - 1);
    if (from < 0 || to < 0) return null;
    tables[name] = text.slice(from + head.length, to + 1);
    text = `${text.slice(0, from + head.length)}${text.slice(to + 1)}`;
  }
  return { rest: text, tables };
}
// 一張表 → 每一列的鍵與內容（一列可以寫好幾行，不含註解）。
function rowsOf(table) {
  const rows = new Map();
  let key = null;
  for (const line of table.split('\n')) {
    const m = /^  (?:(\w+)|'([^']*)'|\[`([^`]*)`\]): /.exec(line);
    if (m) key = m[1] ?? m[2] ?? m[3];
    const words = line.replace(/(^|\s)\/\/.*$/, '').trimEnd();
    if (key !== null && words) rows.set(key, `${rows.get(key) ?? ''}${words}\n`);
  }
  return rows;
}
// 名單的一行只准有字串、已有的常數、展開與註解；有別的就可能是在改做法。
const onlyWords = (line) => {
  const left = line.replace(/`(?:[^`$]|\$\{[A-Z_]+\})*`|'[^'\\]*'/g, '').replace(/(^|\s)\/\/.*$/, '')
    .replace(/\.\.\.(?=[A-Z])/g, '').replace(/\b\w+:/g, '').replace(/\b(?:[A-Z_]+|\d+)\b/g, '');
  return /^[\s[\],:]*$/.test(left);
};
// 只改了名單裡的列時，回那幾列講的是哪幾個測試；改到別的地方回 null。
function listRows(was, now) {
  const [a, b] = [cutTables(was), cutTables(now)];
  if (!a || !b || a.rest !== b.rest) return null;
  const about = new Set();
  for (const name of TABLES) {
    const lines = [a, b].map((x) => x.tables[name].split('\n'));
    const changed = [...lines[0].filter((l) => !lines[1].includes(l)), ...lines[1].filter((l) => !lines[0].includes(l))];
    if (!changed.every(onlyWords)) return null;
    const [old, fresh] = [rowsOf(a.tables[name]), rowsOf(b.tables[name])];
    for (const key of new Set([...old.keys(), ...fresh.keys()])) {
      if (old.get(key) === fresh.get(key)) continue;
      if (name !== 'BUILD_ONLY') about.add(nameOf(key.split(' ')[0]));
    }
  }
  return about;
}
// checks.sh 只有「哪些檔要看畫面」那一行不同，而且還是一行單引號字串。
const UI_LINE = /^UI='[^']*'$/gm;
const onlyUi = (was, now) => [was, now].every((t) => t.match(UI_LINE)?.length === 1) && was.replace(UI_LINE, '') === now.replace(UI_LINE, '');

// 這次改到的檔裡只改了名單的：檔名 → 講的是哪幾個測試。拿不到舊內容就不算，照改到檢查腳本全跑。
function listOnly(changed, base) {
  const out = new Map();
  for (const file of ['scripts/checks.sh', 'scripts/long-tests.mjs']) {
    if (!base || !changed.includes(file) || !has(file)) continue;
    let was;
    try { was = execFileSync('git', ['show', `${base}:${file}`], { cwd: REPO, encoding: 'utf8', stdio: 'pipe', maxBuffer: 1 << 26 }); } catch { continue; }
    const about = file.endsWith('.sh') ? (onlyUi(was, read(file)) ? new Set() : null) : listRows(was, read(file));
    if (about) out.set(file, about);
  }
  return out;
}

// ---- 挑 ----
// 給人看的說明：根目錄的 .md。別的資料夾裡的 .md 有程式或測試會讀，不算。
const isDoc = (f) => /^[^/]+\.md$/.test(f);
// 網頁與 scripts/ 的 .mjs 另有網頁測試在驗，沒有後端測試對得到也不用全跑。
const elsewhereTested = (f) => starts(f, WEB_FILES) || /^scripts\/.*\.mjs$/.test(f);
const NOTHING = '（什麼都沒改）';
// 這次算哪一種（kind，只拿來印）、哪幾個要跑（run）、哪幾個檔讓它全跑（causes，沒有就是空的）、是不是只改文件（docsOnly）。
function pick(changed, base) {
  const tests = everyTest();
  const uses = new Map(tests.map((n) => [n, sources(n)]));
  const lists = listOnly(changed, base);
  const fixtureOf = (f) => f.match(/^crates\/[^/]+\/tests\/fixtures\/([^/]+)/)?.[1];
  const reads = new Map();
  const readsBy = (n) => reads.get(n) ?? reads.set(n, readsOf(uses.get(n)).filter((p) => !excuse(n, p))).get(n);
  // 共用模組資料夾裡的其他檔（圖、資料）也算改到那個模組；搬走、刪掉的檔不在 uses 裡，所以看資料夾。
  const inModule = (n, file) => /^crates\/[^/]+\/tests\/[^/]+\//.test(file) && [...uses.get(n).keys()].some((u) => posix.dirname(u) === posix.dirname(file));
  const uses_ = (n, file) => uses.get(n).has(file) || inModule(n, file) || !!(fixtureOf(file) && mentions(uses.get(n).values(), fixtureOf(file)));
  const claims = (n, file) => starts(file, TESTS_BY_NAME.get(n) ?? []) || uses_(n, file);
  const readsIt = (n, file) => readsBy(n).some((p) => p !== '.' && file.startsWith(p)) || (SERVED.test(file) && servesWeb(uses.get(n)) && !excuse(n, '網頁'));
  const about = (n, file) => !!lists.get(file)?.has(n);
  // 核心套件自己的測試都很小，改到它就全部跑：挑漏一個的代價比多跑幾秒大。
  const core = (n, file) => file.startsWith(CORE) && n.startsWith('foreman-core/');
  const related = (n) => changed.some((f) => claims(n, f) || readsIt(n, f) || about(n, f) || core(n, f)) || readsBy(n).includes('.');
  // 整個資料夾掃一遍的（看寫法合不合規矩）不算「有測試對得到這個檔」：不然什麼檔都有人驗。
  const whole = /^(\.|crates(\/[^/]+(\/(src|tests))?)?)\/?$/;
  const seen = (f) => tests.some((n) => uses_(n, f) || [...(TESTS_BY_NAME.get(n) ?? []), ...readsBy(n)].some((p) => !whole.test(p) && f.startsWith(p)));
  const nobody = (f) => !isDoc(f) && !elsewhereTested(f) && !(f in BUILD_ONLY) && !seen(f);
  const causes = changed.filter((f) => !lists.has(f) && (starts(f, ALL) || nobody(f))).map((f) => (has(f) ? f : `${f}（這個檔已經不在）`));
  if (!changed.length) causes.push(NOTHING);
  const docsOnly = changed.length > 0 && changed.every(isDoc);
  const kind = !causes.length && changed.some((f) => starts(f, WEB_FILES)) && changed.every((f) => lists.has(f) || starts(f, KNOWN)) ? '只改網頁' : '一般改動';
  const run = docsOnly ? [] : tests.filter((n) => causes.length > 0 || everyTime(n) || related(n));
  return { kind, causes, docsOnly, tests, run };
}

// 分成 total 份：由久到短，每次放進目前最輕的那份。同秒數照名字排，每台算出來才會一樣。
function split(run, total) {
  const cost = new Map(Object.entries(SECONDS).map(([k, s]) => [nameOf(k), s]));
  const of = (n) => cost.get(n) ?? USUAL;
  const parts = Array.from({ length: total }, (_, i) => ({ sum: i ? 0 : DOC, names: [] }));
  for (const n of [...run].sort((a, b) => of(b) - of(a) || (a < b ? -1 : 1))) {
    const least = parts.reduce((x, y) => (y.sum < x.sum ? y : x));
    least.names.push(n);
    least.sum += of(n);
  }
  // 第 1 份還要跑文件裡的範例，不能是空的：空的那份什麼都不跑。
  if (run.length && !parts[0].names.length) parts[0].names.push(parts.reduce((x, y) => (y.names.length > x.names.length ? y : x)).names.pop());
  return parts.map((p) => p.names);
}

function problems() {
  const out = [];
  const list = execFileSync('git', ['ls-files', '-z', '--cached', '--others', '--exclude-standard'], { cwd: REPO, maxBuffer: 1 << 28 });
  const files = list.toString().split('\0').filter((f) => f && has(f));
  const lost = (p) => p !== '.' && !files.some((f) => f.startsWith(p));
  const excused = new Set();
  const covered = (p, paths) => starts(p, paths) || starts(`${p}/`, paths) || starts(p, ALL);
  // 理由用得到就回 true，順便記下來；用不到的最後會列出來。
  const allowed = (name, p) => {
    const why = excuse(name, p);
    if (why !== undefined) excused.add(`${keyOf(name)} ${p}`);
    return !!why;
  };
  for (const [name, paths] of TESTS_BY_NAME) {
    if (!has(fileOf(name))) { out.push(`測試的分類寫了 ${keyOf(name)}，但沒有 ${fileOf(name)}`); continue; }
    if (!paths.length) out.push(`${keyOf(name)} 那一列是空的：寫改到哪些程式才跑它`);
    for (const p of paths) if (lost(p)) out.push(`${keyOf(name)} 寫的路徑比不到任何檔：${p}`);
    if (paths.some((p) => SRC.startsWith(p))) out.push(`${keyOf(name)} 認領了整個 ${SRC}：等於每次都跑，改寫到資料夾或檔`);
  }
  for (const [k, why] of Object.entries(EVERY_TIME)) {
    if (!has(fileOf(nameOf(k)))) out.push(`EVERY_TIME 寫了 ${k}，但沒有 ${fileOf(nameOf(k))}`);
    if (!why) out.push(`EVERY_TIME 的 ${k} 沒寫理由：為什麼改到什麼都要跑它`);
    if (TESTS_BY_NAME.has(nameOf(k))) out.push(`${k} 在 TESTS 與 EVERY_TIME 都寫了，只留一處`);
  }
  const often = Object.keys(EVERY_TIME).length;
  if (often > EVERY_TIME_MAX) out.push(`EVERY_TIME 有 ${often} 個，上限是 ${EVERY_TIME_MAX}：先看能不能寫進 TESTS，真的要每次都跑才調高 EVERY_TIME_MAX`);
  for (const name of everyTest()) {
    const [uses, paths] = [sources(name), TESTS_BY_NAME.get(name)];
    if (!paths && !everyTime(name)) {
      out.push(`${name} 還沒寫改到哪些程式才跑它：在 scripts/long-tests.mjs 的 TESTS 加一列，例如\n  ${/^\w+$/.test(keyOf(name)) ? keyOf(name) : `'${keyOf(name)}'`}: ['crates/foreman/src/notify/'],`);
      continue;
    }
    if (!paths) continue;
    for (const p of readsOf(uses)) {
      const own = /^crates\/[^/]+\/tests(\/|$)/.test(p); // 自己這邊的測試資料與共用模組另外比，不用寫
      if (own || lost(p) || covered(p, paths) || allowed(name, p)) continue;
      out.push(`${keyOf(name)} 會讀 ${p === '.' ? 'repo 根目錄底下的檔（看不出是哪個，在 READS_ANYWAY 寫 \'' + keyOf(name) + ' .\'）' : p}，但它的路徑沒寫到：加進去，或在 READS_ANYWAY 寫為什麼不用`);
    }
    if (servesWeb(uses)) allowed(name, '網頁');
  }
  for (const [k, why] of Object.entries(READS_ANYWAY)) {
    if (!excused.has(k)) out.push(`READS_ANYWAY 的「${k}」用不到了，拿掉`);
    else if (!why) out.push(`READS_ANYWAY 的「${k}」沒寫理由：改到那個檔時不跑它，要說得出為什麼`);
  }
  for (const [p, why] of Object.entries(BUILD_ONLY)) {
    if (!/^crates\/foreman\/src\/(main|lib)\.rs$/.test(p)) out.push(`BUILD_ONLY 只准放 main.rs 與 lib.rs，拿掉 ${p}：在 TESTS 找一個測試認領它`);
    if (!why) out.push(`BUILD_ONLY 的 ${p} 沒寫理由`);
  }
  for (const k of Object.keys(SECONDS)) if (!has(fileOf(nameOf(k)))) out.push(`秒數表寫了 ${k}，但沒有 ${fileOf(nameOf(k))}`);
  const claimed = [...Object.values(TESTS).flat(), ...Object.keys(BUILD_ONLY)];
  for (const f of files) {
    if (/^(crates\/[^/]+\/src\/|tables\/)/.test(f) && !starts(f, claimed)) out.push(`沒有測試認領：${f}。主要由哪個測試驗，就加進它在 TESTS 的路徑`);
  }
  return out;
}

const few = (files) => `${files.slice(0, 3).join('、')}${files.length > 3 ? `等 ${files.length} 個檔` : ''}`;
function main(mode, args) {
  const opt = {};
  while (args.length) {
    const a = args.shift();
    if (['--base', '--to', '--part'].includes(a) && args.length) opt[a.slice(2)] = args.shift();
    else if (['--kind', '--list'].includes(a)) opt[a.slice(2)] = true;
    else return null;
  }
  const [, part, total] = /^(\d+)\/(\d+)$/.exec(opt.part ?? '1/1')?.map(Number) ?? [];
  if (mode !== 'small' || !(part >= 1 && part <= total) || !opt.to) return null;

  const changed = readFileSync(0).toString().split('\0').filter(Boolean);
  const got = pick(changed, opt.base);
  if (!opt.base) Object.assign(got, { causes: ['（比不出改了什麼）'], docsOnly: false, run: got.tests, kind: '一般改動' });
  const nothing = got.causes[0] === NOTHING;
  console.log(`這次算：${got.kind}`);
  if (got.causes.length) console.log(nothing ? '全跑，因為什麼都沒改' : opt.base ? `全跑，因為改到 ${few(got.causes)}` : '全跑，因為比不出改了什麼');
  if (got.docsOnly) console.log('只改文件，不跑測試');
  // checks.sh 看這兩個記號檔決定其他步驟：只改文件的跳過、要全跑的全開。
  if (got.docsOnly) writeFileSync(join(opt.to, 'docs-only'), '');
  if (got.causes.length) writeFileSync(join(opt.to, 'everything'), '');
  if (opt.kind) return 0;

  const later = got.tests.filter((n) => !got.run.includes(n));
  const mine = split(got.run, total)[part - 1].sort();
  const others = got.run.filter((n) => !mine.includes(n));
  const put = (name, names) => writeFileSync(join(opt.to, name), names.map((n) => `${n}\n`).join(''));
  put('run', mine);
  put('skip', later);
  put('elsewhere', others);
  console.log(`後端測試跑 ${got.run.length} 個、留給大檢查 ${later.length} 個`);
  if (total > 1) console.log(`這是第 ${part} 份（共 ${total} 份）：跑其中 ${mine.length} 個，另外 ${others.length} 個在別份`);
  if (opt.list) {
    console.log(`會跑的後端測試：${mine.join('、')}`);
    console.log(`這裡不跑的後端測試：${[...others, ...later].sort().join('、')}`);
  }
  return 0;
}

if (process.argv[2] === '--problems') {
  const found = problems();
  for (const line of found) console.log(line);
  if (!found.length) console.log(`${everyTest().length} 個測試檔都分類了，每次都跑 ${Object.keys(EVERY_TIME).length} 個（上限 ${EVERY_TIME_MAX}）`);
  process.exitCode = found.length ? 1 : 0;
} else {
  const code = main(process.argv[2], process.argv.slice(3));
  if (code === null) console.error(`不認得的參數：${process.argv.slice(2).join(' ')}`);
  process.exitCode = code ?? 2;
}
