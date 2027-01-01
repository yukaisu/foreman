-- 資料檔第 70 版：工作的截止日（`foreman job new --due`、`foreman job edit --due`，store/due.rs）。
-- 只增不改：每改一次記一列，現在的截止日是那件 id 最大那列的 due；due 是空的表示拿掉了。
-- 改前改後、為什麼改（why）、誰改的（who：you 是本人在終端機，editor 是編輯器裡的 AI）都留在這張表，不另寫歷史。
-- 開工作時就填的那列 why 是空的：開工作的通道分不出是本人還是編輯器裡的 AI，who 一律記 you。
-- 刻意不動 jobs：改截止日不加那件的版本號、不換 updated_at，「有新動靜再說」的晚點提醒、面板「停了幾天」不受影響。
-- 只建新表，瞬間完成、不鎖別的表。舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；
-- 要退回舊版程式，用升級前的備份，升級後填的截止日會不見。
-- 合併之後這個檔不能再改。
CREATE TABLE dues (
  id      INTEGER PRIMARY KEY,
  job_id  INTEGER NOT NULL REFERENCES jobs(id),
  due     TEXT CHECK (due IS NULL OR due GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'), -- 台北日期
  at      INTEGER NOT NULL,
  why     TEXT CHECK (why IS NULL OR why <> ''), -- 空的是開工作時就填的
  who     TEXT NOT NULL CHECK (who IN ('you', 'editor'))
) STRICT;
CREATE INDEX dues_job ON dues (job_id);
