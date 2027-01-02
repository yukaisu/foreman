//! 控制程式的測試檔編成這一支。以前一個檔編一支，編譯的時間八成花在重複編同一批東西。
//!
//! 加測試檔：檔案照舊放 `tests/`，在這裡照字母順序多寫兩行。忘了寫，那個檔不會編、不會跑，
//! `every_test_file_is_listed.rs` 與 `scripts/test-parallel.sh` 都會紅並說出是哪個檔。
//! 兩條工作同時加檔、合併時撞在同一行：兩邊都留。
//!
//! 會改到、或會量到「整個程序共用的東西」的檔不要放這裡，改在 `crates/foreman/Cargo.toml` 自己寫一段 `[[test]]`：
//! 改環境變數、換掉整個程序共用的清單、量整個程序吃多少記憶體這幾種。
//! `scripts/test-parallel.sh`（GitHub 也用它）一個檔起一個程序，抓不到放錯的；只有直接下 `cargo test --workspace`
//! （全部擠在同一個程序）會紅，而且紅的常是被害的那個檔：要搬出去的是改了共用東西的檔，不是紅的那個。
//!
//! 只跑一個檔：`cargo test -p foreman --test all store_open::`。名字會比中別的檔時另外排掉，
//! 例：`--test all worker_kill:: -- --skip run_and_worker_kill::`。
// 每個測試檔各自載入共用模組（`mod store_common;`），獨立一支與併進來兩種都能編，所以同一個檔會載入很多次。
#![allow(clippy::duplicate_mod)]
// 測試函式不限 100 行：多半是一長串步驟，拆開更難讀。寫在這裡，下面每個檔都算。
#![allow(clippy::too_many_lines)]

#[path = "../access_watch.rs"]
mod access_watch;
#[path = "../always_a_way_out.rs"]
mod always_a_way_out;
#[path = "../backup.rs"]
mod backup;
#[path = "../backup_daily.rs"]
mod backup_daily;
#[path = "../backup_put_back.rs"]
mod backup_put_back;
#[path = "../backup_work.rs"]
mod backup_work;
#[path = "../batch_watch.rs"]
mod batch_watch;
#[path = "../board_plan.rs"]
mod board_plan;
#[path = "../build_sweep.rs"]
mod build_sweep;
#[path = "../card_rounds.rs"]
mod card_rounds;
#[path = "../chat_flow.rs"]
mod chat_flow;
#[path = "../check_alongside.rs"]
mod check_alongside;
#[path = "../check_words.rs"]
mod check_words;
#[path = "../checks_leftovers.rs"]
mod checks_leftovers;
#[path = "../checks_queue.rs"]
mod checks_queue;
#[path = "../checks_script.rs"]
mod checks_script;
#[path = "../checkup.rs"]
mod checkup;
#[path = "../checkup_flow.rs"]
mod checkup_flow;
#[path = "../checkup_hide.rs"]
mod checkup_hide;
#[path = "../ci_files.rs"]
mod ci_files;
#[path = "../ci_in_prompt.rs"]
mod ci_in_prompt;
#[path = "../ci_look.rs"]
mod ci_look;
#[path = "../claude_check.rs"]
mod claude_check;
#[path = "../claude_keeper.rs"]
mod claude_keeper;
#[path = "../claude_long.rs"]
mod claude_long;
#[path = "../claude_real.rs"]
mod claude_real;
#[path = "../claude_versions.rs"]
mod claude_versions;
#[path = "../cli_backup.rs"]
mod cli_backup;
#[path = "../cli_board.rs"]
mod cli_board;
#[path = "../cli_discuss.rs"]
mod cli_discuss;
#[path = "../cli_help.rs"]
mod cli_help;
#[path = "../cli_job.rs"]
mod cli_job;
#[path = "../cli_job_edit.rs"]
mod cli_job_edit;
#[path = "../cli_job_fix.rs"]
mod cli_job_fix;
#[path = "../cli_job_inbox.rs"]
mod cli_job_inbox;
#[path = "../cli_job_lead.rs"]
mod cli_job_lead;
#[path = "../cli_note.rs"]
mod cli_note;
#[path = "../cli_notify.rs"]
mod cli_notify;
#[path = "../cli_prevent.rs"]
mod cli_prevent;
#[path = "../cli_project.rs"]
mod cli_project;
#[path = "../cli_run.rs"]
mod cli_run;
#[path = "../cli_run_claude.rs"]
mod cli_run_claude;
#[path = "../cli_said.rs"]
mod cli_said;
#[path = "../cli_selfcheck.rs"]
mod cli_selfcheck;
#[path = "../cli_settled.rs"]
mod cli_settled;
#[path = "../cli_stats.rs"]
mod cli_stats;
#[path = "../cli_subproject.rs"]
mod cli_subproject;
#[path = "../cli_table.rs"]
mod cli_table;
#[path = "../cli_takeover.rs"]
mod cli_takeover;
#[path = "../cli_walk.rs"]
mod cli_walk;
#[path = "../code_loan.rs"]
mod code_loan;
#[path = "../code_loan_cli.rs"]
mod code_loan_cli;
#[path = "../conclusion.rs"]
mod conclusion;
#[path = "../control_lines.rs"]
mod control_lines;
#[path = "../core_deps.rs"]
mod core_deps;
#[path = "../criteria_again.rs"]
mod criteria_again;
#[path = "../decoy_login.rs"]
mod decoy_login;
#[path = "../deps_allowlist.rs"]
mod deps_allowlist;
#[path = "../digest.rs"]
mod digest;
#[path = "../drop_tidy.rs"]
mod drop_tidy;
#[path = "../drop_tidy_flow.rs"]
mod drop_tidy_flow;
#[path = "../engine_children.rs"]
mod engine_children;
#[path = "../engine_claim.rs"]
mod engine_claim;
#[path = "../engine_crash.rs"]
mod engine_crash;
#[path = "../engine_facts.rs"]
mod engine_facts;
#[path = "../engine_lead.rs"]
mod engine_lead;
#[path = "../engine_start.rs"]
mod engine_start;
#[path = "../engine_waits.rs"]
mod engine_waits;
#[path = "../every_test_file_is_listed.rs"]
mod every_test_file_is_listed;
#[path = "../exec_file_only.rs"]
mod exec_file_only;
#[path = "../exit_codes_one_place.rs"]
mod exit_codes_one_place;
#[path = "../gate_summary.rs"]
mod gate_summary;
#[path = "../github_actions.rs"]
mod github_actions;
#[path = "../github_catch_up.rs"]
mod github_catch_up;
#[path = "../github_crash.rs"]
mod github_crash;
#[path = "../github_flow.rs"]
mod github_flow;
#[path = "../github_left.rs"]
mod github_left;
#[path = "../github_local_pass.rs"]
mod github_local_pass;
#[path = "../github_no_checks.rs"]
mod github_no_checks;
#[path = "../github_no_machine.rs"]
mod github_no_machine;
#[path = "../github_only_checks.rs"]
mod github_only_checks;
#[path = "../github_others.rs"]
mod github_others;
#[path = "../github_random.rs"]
mod github_random;
#[path = "../github_red_log.rs"]
mod github_red_log;
#[path = "../github_refused.rs"]
mod github_refused;
#[path = "../github_rerun.rs"]
mod github_rerun;
#[path = "../github_retry_note.rs"]
mod github_retry_note;
#[path = "../github_since_agreed.rs"]
mod github_since_agreed;
#[path = "../github_wait_conflict.rs"]
mod github_wait_conflict;
#[path = "../guard_ask.rs"]
mod guard_ask;
#[path = "../guard_control.rs"]
mod guard_control;
#[path = "../guard_files.rs"]
mod guard_files;
#[path = "../guard_github.rs"]
mod guard_github;
#[path = "../guard_judge.rs"]
mod guard_judge;
#[path = "../guard_lines.rs"]
mod guard_lines;
#[path = "../guard_local.rs"]
mod guard_local;
#[path = "../guard_model.rs"]
mod guard_model;
#[path = "../guard_shell.rs"]
mod guard_shell;
#[path = "../guard_touch.rs"]
mod guard_touch;
#[path = "../handbook_live.rs"]
mod handbook_live;
#[path = "../helpers.rs"]
mod helpers;
#[path = "../inbox_who.rs"]
mod inbox_who;
#[path = "../inbox_wire.rs"]
mod inbox_wire;
#[path = "../job_codes.rs"]
mod job_codes;
#[path = "../job_criteria.rs"]
mod job_criteria;
#[path = "../job_outputs.rs"]
mod job_outputs;
#[path = "../job_search.rs"]
mod job_search;
#[path = "../job_switch.rs"]
mod job_switch;
#[path = "../job_text.rs"]
mod job_text;
#[path = "../job_upgrade.rs"]
mod job_upgrade;
#[path = "../lead_add.rs"]
mod lead_add;
#[path = "../lead_done.rs"]
mod lead_done;
#[path = "../lead_waits.rs"]
mod lead_waits;
#[path = "../lead_wake.rs"]
mod lead_wake;
#[path = "../lead_wake_flow.rs"]
mod lead_wake_flow;
#[path = "../ledger_tail.rs"]
mod ledger_tail;
#[path = "../leftovers_auto.rs"]
mod leftovers_auto;
#[path = "../leftovers_blocks.rs"]
mod leftovers_blocks;
#[path = "../leftovers_elsewhere.rs"]
mod leftovers_elsewhere;
#[path = "../leftovers_flow.rs"]
mod leftovers_flow;
#[path = "../leftovers_later.rs"]
mod leftovers_later;
#[path = "../leftovers_list.rs"]
mod leftovers_list;
#[path = "../leftovers_reopen.rs"]
mod leftovers_reopen;
#[path = "../leftovers_settle.rs"]
mod leftovers_settle;
#[path = "../lessons.rs"]
mod lessons;
#[path = "../linger_switch_debug_only.rs"]
mod linger_switch_debug_only;
#[path = "../load.rs"]
mod load;
#[path = "../local_repo.rs"]
mod local_repo;
#[path = "../local_update.rs"]
mod local_update;
#[path = "../mainline.rs"]
mod mainline;
#[path = "../mainline_ways.rs"]
mod mainline_ways;
#[path = "../merge_facts.rs"]
mod merge_facts;
#[path = "../merge_message.rs"]
mod merge_message;
#[path = "../merge_on_web.rs"]
mod merge_on_web;
#[path = "../migrate_kill.rs"]
mod migrate_kill;
#[path = "../needs_you_format.rs"]
mod needs_you_format;
#[path = "../not_from_a_job.rs"]
mod not_from_a_job;
#[path = "../notify.rs"]
mod notify;
#[path = "../only_listed_files_start_programs.rs"]
mod only_listed_files_start_programs;
#[path = "../only_one_place_runs_gh.rs"]
mod only_one_place_runs_gh;
#[path = "../only_one_place_runs_git.rs"]
mod only_one_place_runs_git;
#[path = "../only_one_place_starts_workers.rs"]
mod only_one_place_starts_workers;
#[path = "../only_outbound_sends.rs"]
mod only_outbound_sends;
#[path = "../only_you.rs"]
mod only_you;
#[path = "../opinion.rs"]
mod opinion;
#[path = "../outbound_other_paths.rs"]
mod outbound_other_paths;
#[path = "../outbound_real_gitleaks.rs"]
mod outbound_real_gitleaks;
#[path = "../outbound_scan.rs"]
mod outbound_scan;
#[path = "../outbound_squash.rs"]
mod outbound_squash;
#[path = "../outputs_move.rs"]
mod outputs_move;
#[path = "../own_systemd.rs"]
mod own_systemd;
#[path = "../pace_watch.rs"]
mod pace_watch;
#[path = "../panel_together.rs"]
mod panel_together;
#[path = "../paused_work.rs"]
mod paused_work;
#[path = "../picks_flow.rs"]
mod picks_flow;
#[path = "../power_loss.rs"]
mod power_loss;
#[path = "../pr_issue.rs"]
mod pr_issue;
#[path = "../pr_title.rs"]
mod pr_title;
#[path = "../practice_only.rs"]
mod practice_only;
#[path = "../prevent_answer.rs"]
mod prevent_answer;
#[path = "../prevent_decide.rs"]
mod prevent_decide;
#[path = "../prevent_items.rs"]
mod prevent_items;
#[path = "../prevent_owed.rs"]
mod prevent_owed;
#[path = "../program_background.rs"]
mod program_background;
#[path = "../program_message.rs"]
mod program_message;
#[path = "../project_check.rs"]
mod project_check;
#[path = "../prompt_parts.rs"]
mod prompt_parts;
#[path = "../questions_flow.rs"]
mod questions_flow;
#[path = "../quota.rs"]
mod quota;
#[path = "../read_file.rs"]
mod read_file;
#[path = "../readme_actions.rs"]
mod readme_actions;
#[path = "../readme_guard.rs"]
mod readme_guard;
#[path = "../readme_who.rs"]
mod readme_who;
#[path = "../recover_flow.rs"]
mod recover_flow;
#[path = "../redteam_run.rs"]
mod redteam_run;
#[path = "../redteam_table.rs"]
mod redteam_table;
#[path = "../repeat.rs"]
mod repeat;
#[path = "../report_flow.rs"]
mod report_flow;
#[path = "../review_swap.rs"]
mod review_swap;
#[path = "../run_and_worker_kill.rs"]
mod run_and_worker_kill;
#[path = "../run_checks.rs"]
mod run_checks;
#[path = "../run_checks_who.rs"]
mod run_checks_who;
#[path = "../run_kill.rs"]
mod run_kill;
#[path = "../run_limited.rs"]
mod run_limited;
#[path = "../run_restart.rs"]
mod run_restart;
#[path = "../said_texts.rs"]
mod said_texts;
#[path = "../schema_steps_one_caller.rs"]
mod schema_steps_one_caller;
#[path = "../scratch_cleanup.rs"]
mod scratch_cleanup;
#[path = "../scratch_only_place.rs"]
mod scratch_only_place;
#[path = "../service_install.rs"]
mod service_install;
#[path = "../service_unit.rs"]
mod service_unit;
#[path = "../shipped_tables.rs"]
mod shipped_tables;
#[path = "../small_fix_flow.rs"]
mod small_fix_flow;
#[path = "../spoken_press.rs"]
mod spoken_press;
#[path = "../spoken_rules.rs"]
mod spoken_rules;
#[path = "../src_has_no_inline_tests.rs"]
mod src_has_no_inline_tests;
#[path = "../stage_five_walk.rs"]
mod stage_five_walk;
#[path = "../stage_four_walk.rs"]
mod stage_four_walk;
#[path = "../stage_mark.rs"]
mod stage_mark;
#[path = "../stage_script.rs"]
mod stage_script;
#[path = "../stage_script_readme.rs"]
mod stage_script_readme;
#[path = "../stall.rs"]
mod stall;
#[path = "../stall_act_flow.rs"]
mod stall_act_flow;
#[path = "../stall_flow.rs"]
mod stall_flow;
#[path = "../stall_talk.rs"]
mod stall_talk;
#[path = "../stats.rs"]
mod stats;
#[path = "../store_agreed.rs"]
mod store_agreed;
#[path = "../store_apply.rs"]
mod store_apply;
#[path = "../store_attach.rs"]
mod store_attach;
#[path = "../store_brief.rs"]
mod store_brief;
#[path = "../store_chat.rs"]
mod store_chat;
#[path = "../store_children_schema.rs"]
mod store_children_schema;
#[path = "../store_denials.rs"]
mod store_denials;
#[path = "../store_drop.rs"]
mod store_drop;
#[path = "../store_due.rs"]
mod store_due;
#[path = "../store_edit.rs"]
mod store_edit;
#[path = "../store_effects.rs"]
mod store_effects;
#[path = "../store_flush.rs"]
mod store_flush;
#[path = "../store_follow.rs"]
mod store_follow;
#[path = "../store_grant_pass.rs"]
mod store_grant_pass;
#[path = "../store_held.rs"]
mod store_held;
#[path = "../store_helpers.rs"]
mod store_helpers;
#[path = "../store_lane.rs"]
mod store_lane;
#[path = "../store_lead_grant.rs"]
mod store_lead_grant;
#[path = "../store_left.rs"]
mod store_left;
#[path = "../store_leftovers.rs"]
mod store_leftovers;
#[path = "../store_lock.rs"]
mod store_lock;
#[path = "../store_look.rs"]
mod store_look;
#[path = "../store_migrations.rs"]
mod store_migrations;
#[path = "../store_notes.rs"]
mod store_notes;
#[path = "../store_open.rs"]
mod store_open;
#[path = "../store_own_merge.rs"]
mod store_own_merge;
#[path = "../store_pace.rs"]
mod store_pace;
#[path = "../store_picks.rs"]
mod store_picks;
#[path = "../store_place.rs"]
mod store_place;
#[path = "../store_press_check.rs"]
mod store_press_check;
#[path = "../store_private.rs"]
mod store_private;
#[path = "../store_questions.rs"]
mod store_questions;
#[path = "../store_read_each.rs"]
mod store_read_each;
#[path = "../store_rearrange.rs"]
mod store_rearrange;
#[path = "../store_reopen.rs"]
mod store_reopen;
#[path = "../store_repick.rs"]
mod store_repick;
#[path = "../store_repick_later.rs"]
mod store_repick_later;
#[path = "../store_reserved.rs"]
mod store_reserved;
#[path = "../store_runs.rs"]
mod store_runs;
#[path = "../store_settled.rs"]
mod store_settled;
#[path = "../store_single_writer.rs"]
mod store_single_writer;
#[path = "../store_stage_four.rs"]
mod store_stage_four;
#[path = "../store_start.rs"]
mod store_start;
#[path = "../store_still_talking.rs"]
mod store_still_talking;
#[path = "../store_through.rs"]
mod store_through;
#[path = "../store_unsorted.rs"]
mod store_unsorted;
#[path = "../store_waits.rs"]
mod store_waits;
#[path = "../store_web_marks.rs"]
mod store_web_marks;
#[path = "../store_words.rs"]
mod store_words;
#[path = "../stuck_hundred.rs"]
mod stuck_hundred;
#[path = "../subproject.rs"]
mod subproject;
#[path = "../switch_forty.rs"]
mod switch_forty;
#[path = "../table_real.rs"]
mod table_real;
#[path = "../table_versions.rs"]
mod table_versions;
#[path = "../test_parallel_script.rs"]
mod test_parallel_script;
#[path = "../timer_watch.rs"]
mod timer_watch;
#[path = "../topic_flow.rs"]
mod topic_flow;
#[path = "../typed_words.rs"]
mod typed_words;
#[path = "../upgrade_code_change_real.rs"]
mod upgrade_code_change_real;
#[path = "../upgrade_hundred.rs"]
mod upgrade_hundred;
#[path = "../upgrade_judge_real.rs"]
mod upgrade_judge_real;
#[path = "../upgrade_table.rs"]
mod upgrade_table;
#[path = "../watch_tick.rs"]
mod watch_tick;
#[path = "../web_actions.rs"]
mod web_actions;
#[path = "../web_data.rs"]
mod web_data;
#[path = "../web_fixtures_many.rs"]
mod web_fixtures_many;
#[path = "../web_fixtures_shape.rs"]
mod web_fixtures_shape;
#[path = "../web_fixtures_store.rs"]
mod web_fixtures_store;
#[path = "../web_format.rs"]
mod web_format;
#[path = "../web_lane.rs"]
mod web_lane;
#[path = "../web_pair.rs"]
mod web_pair;
#[path = "../web_press_dedupe.rs"]
mod web_press_dedupe;
#[path = "../web_press_http.rs"]
mod web_press_http;
#[path = "../web_press_table.rs"]
mod web_press_table;
#[path = "../web_server.rs"]
mod web_server;
#[path = "../web_upgrade.rs"]
mod web_upgrade;
#[path = "../web_waits.rs"]
mod web_waits;
#[path = "../who_asks.rs"]
mod who_asks;
#[path = "../who_default.rs"]
mod who_default;
#[path = "../worker_claude.rs"]
mod worker_claude;
#[path = "../worker_collect.rs"]
mod worker_collect;
#[path = "../worker_compare.rs"]
mod worker_compare;
#[path = "../worker_criteria.rs"]
mod worker_criteria;
#[path = "../worker_fake_ai.rs"]
mod worker_fake_ai;
#[path = "../worker_guard.rs"]
mod worker_guard;
#[path = "../worker_kill.rs"]
mod worker_kill;
#[path = "../worker_launch.rs"]
mod worker_launch;
#[path = "../worker_limits.rs"]
mod worker_limits;
#[path = "../worker_message.rs"]
mod worker_message;
#[path = "../worker_name.rs"]
mod worker_name;
#[path = "../worker_outage.rs"]
mod worker_outage;
#[path = "../worker_prints.rs"]
mod worker_prints;
#[path = "../worker_proof.rs"]
mod worker_proof;
#[path = "../worker_queue.rs"]
mod worker_queue;
#[path = "../worker_run.rs"]
mod worker_run;
#[path = "../worker_service.rs"]
mod worker_service;
#[path = "../worker_sort.rs"]
mod worker_sort;
#[path = "../worker_systemd.rs"]
mod worker_systemd;
#[path = "../workspace_cleanup.rs"]
mod workspace_cleanup;
#[path = "../workspace_crash.rs"]
mod workspace_crash;
#[path = "../workspace_flow.rs"]
mod workspace_flow;
#[path = "../workspace_git.rs"]
mod workspace_git;
#[path = "../workspace_origin.rs"]
mod workspace_origin;
