-- 資料檔第 44 版：哪幾件工作的計畫要使用者本人看（plan_looks 表），誰標的、為什麼。
-- 一件最多一列，拿掉就刪列，經過看歷史（plan_look_set、plan_look_cleared）。規則與寫入在 store/look.rs；
-- 有這一列時核准計畫那關哪一種授權都過不了（store/grant.rs 的 pass_one）。
-- 不補舊資料：升級前的工作都沒標。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

CREATE TABLE plan_looks (
  job_id     INTEGER PRIMARY KEY REFERENCES jobs(id),
  who        TEXT NOT NULL CHECK (who IN ('you', 'editor', 'review')),  -- 使用者本人、編輯器裡的 AI、審計畫的 AI
  why        TEXT,           -- 只有使用者標的可以空
  review_why TEXT,           -- 別人先標了、審計畫的 AI 也說要先看時，它的原因
  at         INTEGER NOT NULL,
  CHECK (who = 'you' OR why IS NOT NULL)
) STRICT;
