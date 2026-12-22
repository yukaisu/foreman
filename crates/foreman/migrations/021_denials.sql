-- 資料檔第 21 版：AI 的動作被擋下的紀錄（denials 表）。
-- 工人每次回答「准不准」都接一行在執行資料夾的 asks.jsonl；巡查每輪把新的「不准」那幾行寫進這張表，准的不進來。
-- 不寫進 history：那張表一筆就讓工作的版本號加一，你在網頁按按鈕會一直被說畫面過期。所以它沒有序號，`job show` 照時間插進歷史。
-- n 是 asks.jsonl 的第幾行（巡查自己數，不抄檔裡寫的數字：AI 改得到那個檔）；同一行重讀只寫一次（INSERT OR IGNORE）。
-- layer 是誰擋的：list（控制程式的清單）、claude_code（Claude Code 自己擋的）；之後會再長，不用 CHECK 限死。
-- by 把 claude_code 再細分：auto_mode 是它的模型判斷；空的是不知道。
-- 只加一張表。舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

CREATE TABLE denials (
  job_id INTEGER NOT NULL REFERENCES jobs(id),
  run    INTEGER NOT NULL,
  n      INTEGER NOT NULL CHECK (n >= 1),
  at     INTEGER NOT NULL,
  tool   TEXT NOT NULL,
  what   TEXT NOT NULL,
  layer  TEXT NOT NULL,
  by     TEXT,
  rule   TEXT,
  why    TEXT,
  PRIMARY KEY (job_id, run, n)
) STRICT, WITHOUT ROWID;
