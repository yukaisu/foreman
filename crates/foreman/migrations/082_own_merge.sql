-- 資料檔第 82 版：面板的〔工具自己合〕總開關（store/grant.rs 的 own_covers）。
-- 總開關本身存在 switches 的 own_merge 那列，沒有那列＝關（store/pace.rs 的 switch_on），這裡不插。
-- projects.own_tool：這個專案算「自己的工具」，總開關開著時審過、檢查過就自己合。沒有指令打得開；
--   換 repo 位置或遠端時跟 auto_start 一起清掉（store/writer.rs 的 set_project）。
--   這裡標 foreman、claude-config 兩個：使用者核准的計畫點名這兩個，之後改名要另寫一支改版檔，不改這裡。
-- prs.own_head：總開關讓這件過合併那關時 PR 那一版；合併那格只合這一版（store/read.rs 的 approved_heads）。
--   關開關、改完成條件、還在談的事動了、在合併那關退回都清掉。
-- own_off：這件不要自己合（在合併那關退回、按〔停〕、取消勾〔檢查過了就自己合〕）。只加不刪：記了之後這件只等你按〔合併〕。
-- 只加欄與表、不鎖表太久（資料檔很小）。舊版程式讀到新欄照舊能跑（都有預設值），但舊版程式碰到這一版會拒開
-- （schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。
ALTER TABLE projects ADD COLUMN own_tool INTEGER NOT NULL DEFAULT 0 CHECK (own_tool IN (0, 1)); -- 1：算自己的工具
UPDATE projects SET own_tool = 1 WHERE name IN ('foreman', 'claude-config');
ALTER TABLE prs ADD COLUMN own_head TEXT;
CREATE TABLE own_off (
  job_id INTEGER PRIMARY KEY REFERENCES jobs(id),
  at     INTEGER NOT NULL
) STRICT;
