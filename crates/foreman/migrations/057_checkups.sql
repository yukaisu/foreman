-- 資料檔第 57 版：工作出錯停下時，派另一個只讀不改的 AI 查原因，查到哪記在這裡。停下一次一列。
-- 排進來：某格停下（有 Note::Stopped、原因是沒過或沒做完）的那一筆寫入，同一筆交易寫一列 todo（store/apply.rs 的 write）。
-- run：停下那次的編號（停下時另發的新編號，沒有執行資料夾）；同一次停只查一次。
-- ran：要整理的那次（同一格、編號比 run 小的最後一次）；找不到是空的，巡查記 gave_up。
-- state：todo＝等巡查派、running＝查的 AI 在查、done＝查完、gave_up＝沒查出來（why 寫原因）、
--        skipped＝工作已經不停在這次（按了重試、放棄），或只差你按〔合併〕。
-- verdict：查完才有，again＝再跑一次多半會過、fixable＝做事的 AI 改得了、you＝要你決定（store/checkup.rs 的 verdict_code）。
-- found：查到的原因；沒查出來時放它中途寫過的發現。advice：建議怎麼做。why：沒查出來或跳過的原因。
-- at：停下的時間；滿 30 分鐘還沒派出去就放手。started_at：開始查的時間，查太久從這裡算。
-- 不放 jobs：查到什麼不該讓工作的版本號動（002 的規矩）。這一版之前就停著的工作不補列。
-- 只建一張新表、不動既有表。舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）。
-- 合併之後這個檔不能再改。

CREATE TABLE checkups (
  job_id     INTEGER NOT NULL REFERENCES jobs(id),
  run        INTEGER NOT NULL,
  ran        INTEGER,
  state      TEXT NOT NULL CHECK (state IN ('todo', 'running', 'done', 'gave_up', 'skipped')),
  verdict    TEXT CHECK (verdict IN ('again', 'fixable', 'you')),
  found      TEXT,
  advice     TEXT,
  why        TEXT,
  at         INTEGER NOT NULL,
  started_at INTEGER,
  PRIMARY KEY (job_id, run)
) STRICT;
-- 巡查每秒找還沒查完的。
CREATE INDEX checkups_open ON checkups(job_id, run) WHERE state IN ('todo', 'running');
