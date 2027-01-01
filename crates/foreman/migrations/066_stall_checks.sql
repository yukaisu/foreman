-- 資料檔第 66 版：AI 還在跑、但看起來卡住時，派另一個只讀不改的 AI 去看，看到什麼記在這裡。響一次一列。
-- 排進來：巡查每輪看在跑的 AI 格子，響了就寫一列 todo（worker/watch/stall_round.rs 的 ring_stalls）；同一列已經有就不動。
-- run：在跑的那次執行的編號（有執行資料夾，跟停下那種不同）。
-- ring：為什麼響。quiet＝滿 15 分鐘沒有新動作、long＝一格做太久、repeat＝一直做同一個動作（後兩種之後的改動才會產生）。
-- mark：同一種訊號的第幾回。quiet 是那段安靜開始的時刻（最後一次有動作，沒有過動作用交給工人的時刻）。
-- state：todo＝等巡查派、running＝查的 AI 在看、done＝看完、gave_up＝沒看成（why 寫原因）、
--        skipped＝不用看了（那次執行已經結束，或派之前又有新動作）、capped＝同一次執行已經看完 3 次，不再派。
-- look：看完才有，stuck＝卡住了、fine＝沒卡住、unsure＝看不出來（worker/stall.rs 的 look_code）。
-- found：查到的；沒看成時放它中途寫過的發現。advice：建議怎麼做。why：沒看成、不用看了、滿 3 次的原因。
-- at：響的時間；滿 30 分鐘還沒派出去就放手。started_at：開始看的時間，看太久從這裡算。ended_at：走到最後那一刻。
-- 不放 jobs：看到什麼不該讓工作的版本號動（002 的規矩）。
-- 只建一張新表、不動既有表。舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）。
-- 合併之後這個檔不能再改。

CREATE TABLE stall_checks (
  job_id     INTEGER NOT NULL REFERENCES jobs(id),
  run        INTEGER NOT NULL,
  ring       TEXT NOT NULL CHECK (ring IN ('quiet', 'long', 'repeat')),
  mark       INTEGER NOT NULL,
  state      TEXT NOT NULL CHECK (state IN ('todo', 'running', 'done', 'gave_up', 'skipped', 'capped')),
  look       TEXT CHECK (look IN ('stuck', 'fine', 'unsure')),
  found      TEXT,
  advice     TEXT,
  why        TEXT,
  at         INTEGER NOT NULL,
  started_at INTEGER,
  ended_at   INTEGER,
  PRIMARY KEY (job_id, run, ring, mark)
) STRICT;
-- 巡查每秒找還沒看完的、數在看的。
CREATE INDEX stall_checks_open ON stall_checks(state) WHERE state IN ('todo', 'running');
