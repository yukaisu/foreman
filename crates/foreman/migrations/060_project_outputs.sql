-- 資料檔第 60 版：每個專案的產出（截圖、報告、示意圖）放哪個資料夾。設過的，新工作的產出資料夾開在 <dir>/lines/ 底下，
-- 跟舊看板同一處；沒設的照舊開在 foreman run --outputs 那個上層（worker/watch.rs 的 outputs_home）。
-- project：專案名，跟 jobs.project 寫的一樣。不綁 projects 表：「不分專案」沒有登記 repo，也要能設。
-- dir：絕對路徑，不含結尾的 lines/。設的時候試寫過、試建過硬連結才收（worker/outputs.rs 的 try_home，cmd_outputs.rs 叫）。
-- at：設的時間。改設整列換掉，`foreman project outputs <專案> --none` 刪掉那一列。
-- 已經開好的產出資料夾不跟著搬：一件工作記過的 outputs.dir 不變。
-- 只建一張新表、不動既有表。舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）。
-- 合併之後這個檔不能再改。

CREATE TABLE project_outputs (
  project TEXT PRIMARY KEY CHECK (project <> ''),
  dir     TEXT NOT NULL CHECK (dir <> ''),
  at      INTEGER NOT NULL
) STRICT;
