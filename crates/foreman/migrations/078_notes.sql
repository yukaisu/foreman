-- 資料檔第 78 版：記下的事（想到、還沒決定要不要做的一句話；規則與寫入在 store/notes.rs）。
-- 新面板〔還沒開成工作的事〕列的就是這張表：網頁記一句、劃掉、三天內拿回來。
-- title：一句看得懂的；親手記的是空的（原文就是一句），從舊看板帶過來的那批才寫。
-- project：屬於哪個專案；空的是不分專案。
-- source：mine＝在 foreman 親手記的；stream＝從舊看板主線底下「還沒開線的事」帶過來的。
-- origin：帶過來那條在舊看板的「<線>:<指紋>:<第幾次>」，重帶同一條不會多一筆；親手記的是空的。
-- actor：誰記的，照 history.actor 的寫法（web、cli、program）。
-- state：open＝還在清單上；dropped＝劃掉了；opened＝開成工作了（job_id 是哪件）。
-- closed_*：劃掉或開成工作的時間、誰、原因；restored_*：最後一次拿回來的時間與誰。
-- 這一版先建好之後〔開成工作〕、帶舊看板那批要用的欄位（title、origin、opened、job_id），到時不用再升版。
-- 只加一張空表，不動其他資料。舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）。
-- 合併之後這個檔不能再改。

CREATE TABLE notes (
  id          INTEGER PRIMARY KEY,
  text        TEXT NOT NULL CHECK (trim(text) <> ''),
  title       TEXT CHECK (title IS NULL OR trim(title) <> ''),
  project     TEXT REFERENCES projects(name),
  source      TEXT NOT NULL CHECK (source IN ('mine', 'stream')),
  origin      TEXT UNIQUE,
  actor       TEXT NOT NULL CHECK (actor IN ('web', 'cli', 'program')),
  at          INTEGER NOT NULL,
  state       TEXT NOT NULL DEFAULT 'open' CHECK (state IN ('open', 'dropped', 'opened')),
  closed_at   INTEGER,
  closed_by   TEXT CHECK (closed_by IS NULL OR closed_by IN ('web', 'cli', 'program')),
  closed_why  TEXT,
  restored_at INTEGER,
  restored_by TEXT CHECK (restored_by IS NULL OR restored_by IN ('web', 'cli', 'program')),
  job_id      INTEGER REFERENCES jobs(id),
  CHECK ((state = 'open') = (closed_at IS NULL)),
  CHECK ((closed_at IS NULL) = (closed_by IS NULL) AND (closed_at IS NULL) = (closed_why IS NULL)),
  CHECK ((state = 'opened') = (job_id IS NOT NULL)),
  CHECK ((restored_at IS NULL) = (restored_by IS NULL))
) STRICT;
-- 清單只列還開著的、「最近劃掉的」只列三天內劃掉的：兩種都照狀態找。
CREATE INDEX notes_state ON notes(state, at);
