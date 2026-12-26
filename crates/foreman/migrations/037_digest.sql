-- 資料檔第 37 版：每日整理的哪一則開成了哪件工作（store/digest.rs），畫面靠它寫「已變成工作」，同一則才不會開兩件。
-- 反應不存這裡：照舊寫進日報資料夾的 feedback.jsonl，每天產生日報的程式要讀。
-- 只加一張表。舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

-- key 是日報裡那一則的代號，只在同一天裡不重複；url 沒有是空字串。
-- 不設唯一：那件放棄了可以再開一件，舊的那列留著。
CREATE TABLE digest_jobs (
  job_id INTEGER PRIMARY KEY REFERENCES jobs(id),
  date   TEXT NOT NULL,
  key    TEXT NOT NULL CHECK (key <> ''),
  url    TEXT NOT NULL
) STRICT;
