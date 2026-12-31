-- 資料檔第 58 版：產出資料夾最上層每一個放好的檔記一列，看得出使用者改過沒有，AI 重交同名檔時才不會蓋掉他改的那份。
-- 一份檔一列，主鍵 (job_id, name)：name 是產出資料夾裡真的檔名（例 草稿-2.md）。
-- base：AI 交的原名（例 草稿.md）；n：這個原名的第幾份，原名本身是 1，另存的接 2、3（worker/outputs.rs 的 named）。
-- size、mtime_us：放好那一刻量的大小與修改時間（微秒；奈秒會超過 JavaScript 能精確表示的整數）；硬碟上跟這兩個不一樣，就當成使用者改過。
-- run：放這份的那次執行；at：記的時間。同一個檔名被 AI 重交、蓋掉時整列換成新的。
-- 寫的人：巡查放好檔之後（store/writer.rs 的 Ledger::OutputFiles）。這一版之前就放好的檔不補列：沒有紀錄的同名檔一律不蓋。
-- 只建一張新表、不動既有表。舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）。
-- 合併之後這個檔不能再改。

CREATE TABLE output_files (
  job_id   INTEGER NOT NULL REFERENCES jobs(id),
  name     TEXT NOT NULL CHECK (name <> ''),
  base     TEXT NOT NULL CHECK (base <> ''),
  n        INTEGER NOT NULL CHECK (n >= 1),
  size     INTEGER NOT NULL,
  mtime_us INTEGER NOT NULL,
  run      INTEGER NOT NULL,
  at       INTEGER NOT NULL,
  PRIMARY KEY (job_id, name)
) STRICT;
