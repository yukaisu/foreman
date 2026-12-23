-- 資料檔第 28 版：「時候沒到」的剩事自己排時間、還沒到就換日子（store/leftovers.rs）要記的三欄，與「要等哪件」那張表放寬一條規定。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

ALTER TABLE leftovers ADD COLUMN wait_job INTEGER;  -- 時候沒到：等哪件工作做完；AI 寫的、程式查過才存
ALTER TABLE leftovers ADD COLUMN look_on TEXT;      -- 時候沒到：哪天再看（YYYY-MM-DD，台北時間）
ALTER TABLE leftovers ADD COLUMN looks INTEGER NOT NULL DEFAULT 0 CHECK (looks >= 0); -- 到了那天看過、還沒到的次數
-- 升級前就停著的沒寫在等什麼，程式排不了時間：交給使用者。
UPDATE leftovers SET yours = 1, note = '沒寫在等什麼，交給你看' WHERE kind = 'later' AND state = 'open' AND yours = 0;

-- 換日子是另開一件接手，在等舊那件的要改等新的，新的編號比較大：原本「只能等編號比自己小的」放寬成「不能等自己」。
-- 照樣排不出循環：開工作時只能等已經有的；改指只指向換日子開的那件，它只等日子、不等任何工作。
CREATE TABLE job_waits_new (
  job_id    INTEGER NOT NULL REFERENCES jobs(id),
  waits_for INTEGER NOT NULL REFERENCES jobs(id),
  PRIMARY KEY (job_id, waits_for),
  CHECK (waits_for <> job_id)
) STRICT, WITHOUT ROWID;
INSERT INTO job_waits_new SELECT job_id, waits_for FROM job_waits;
DROP TABLE job_waits;
ALTER TABLE job_waits_new RENAME TO job_waits;
