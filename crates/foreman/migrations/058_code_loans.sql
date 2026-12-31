-- 資料檔第 58 版：使用者在編輯器把工作的程式拿去直接改，改完交還、或不改了。拿一次一列。
-- 寫入都在 store/loan.rs，跟它動到的工作同一筆交易。
-- n：同一件第幾次拿，從 1 數起。talk：拿走的那個編輯器分頁；別的分頁明說要換過來時改成新的那個。
-- taken_at：拿走的時間。was_going：拿走前能不能往下走（本週、按過開始）；不改了的時候照它放回去。
-- dropping_at：不改了、正在還原資料夾的時間；有值時不收交還，只收再一次還原。
-- ended_at、how：結束的時間與怎麼結束的：handed_back＝交還、dropped＝不改了、job_ended＝工作放棄或取消時跟著關。
-- note：交還時編輯器的 AI 寫的「改了什麼、為什麼」，給後面寫程式、審程式的 AI 看；其他結束法是空的。
-- handed_run：交還那一刻、接著走之前這件最大的執行編號；之後的取回過了，才算把改的收走（worker/watch.rs 的 restore_for）。
-- 不放 jobs：一件同時最多一列沒結束（下面的部分唯一索引），不跟著工作的版本號走。
-- 只建一張新表、不動既有表。舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）。
-- 合併之後這個檔不能再改。

CREATE TABLE code_loans (
  job_id      INTEGER NOT NULL REFERENCES jobs(id),
  n           INTEGER NOT NULL CHECK (n >= 1),
  talk        TEXT NOT NULL CHECK (length(talk) > 0),
  taken_at    INTEGER NOT NULL,
  was_going   INTEGER NOT NULL CHECK (was_going IN (0, 1)),
  dropping_at INTEGER,
  ended_at    INTEGER,
  how         TEXT CHECK (how IN ('handed_back', 'dropped', 'job_ended')),
  note        TEXT,
  handed_run  INTEGER,
  PRIMARY KEY (job_id, n),
  CHECK ((ended_at IS NULL) = (how IS NULL)),
  CHECK ((how = 'handed_back') = (handed_run IS NOT NULL AND note IS NOT NULL))
) STRICT;
-- 一件最多一列沒結束。
CREATE UNIQUE INDEX code_loans_open ON code_loans(job_id) WHERE ended_at IS NULL;
