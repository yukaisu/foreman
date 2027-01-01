-- 資料檔第 68 版：避免再犯。每件工作結束前交的「以後怎麼防」：一種事一筆（prevent_items）、每次發生（prevent_seen）、
-- 哪件答過了（prevent_answers）、哪件結束了還沒答到（prevent_owed）。規則與寫入在 store/prevent.rs。
-- 不補舊資料：升級前就結束的工作不補問，所以沒有欠答的列。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

CREATE TABLE prevent_items (
  id            INTEGER PRIMARY KEY AUTOINCREMENT,
  title         TEXT NOT NULL CHECK (title <> ''),
  -- 下面四樣照最近一次發生寫的
  make          TEXT NOT NULL CHECK (make IN ('check', 'rule')),
  scope         TEXT NOT NULL CHECK (scope IN ('project', 'all')),
  again         TEXT NOT NULL,
  proposal      TEXT NOT NULL,
  -- open 等你決定、job 開成的工作還在做、closed 檢查擋得住已結案、rule 規則寫好了、no 不要
  state         TEXT NOT NULL CHECK (state IN ('open', 'job', 'closed', 'rule', 'no')),
  rev           INTEGER NOT NULL DEFAULT 1,          -- 每改一次加一，按鈕帶著它比
  waiting_since INTEGER,                             -- 從什麼時候開始等你
  note          TEXT,                                -- 為什麼回到等你決定
  decided_at    INTEGER,
  actor         TEXT CHECK (actor IN ('web', 'cli', 'program')),
  by_editor     INTEGER NOT NULL DEFAULT 0 CHECK (by_editor IN (0, 1)),
  said          TEXT,                                -- 使用者的原話；編輯器裡的 AI 代記時一定有
  text          TEXT,                                -- 規則那一句，或不要的理由
  rule_at       TEXT CHECK (rule_at IN ('project', 'all')),
  project       TEXT,                                -- 檢查、只跟一個專案有關的規則做在哪個專案
  became_job    INTEGER REFERENCES jobs(id),
  must          TEXT,                                -- 那件工作一定要有的完成條件，一字不差
  proof         TEXT,                                -- 擋得住的證據
  merged_into   INTEGER REFERENCES prevent_items(id),
  CHECK ((state = 'open') = (waiting_since IS NOT NULL)),
  CHECK (state = 'open' OR (decided_at IS NOT NULL AND actor IS NOT NULL)),
  CHECK (state NOT IN ('job', 'closed') OR became_job IS NOT NULL),
  CHECK (state <> 'job' OR must IS NOT NULL),
  CHECK (state NOT IN ('no', 'rule') OR text IS NOT NULL),
  CHECK (state <> 'rule' OR rule_at IS NOT NULL),
  CHECK (by_editor = 0 OR said IS NOT NULL)
) STRICT;
CREATE INDEX prevent_items_job ON prevent_items(became_job) WHERE state = 'job';

-- 每一次發生。job_id 是哪件工作（從檔案送進來的沒有）；from_code 是舊看板的編號。
CREATE TABLE prevent_seen (
  id        INTEGER PRIMARY KEY AUTOINCREMENT,
  item_id   INTEGER NOT NULL REFERENCES prevent_items(id),
  job_id    INTEGER REFERENCES jobs(id),
  from_code TEXT,
  project   TEXT,                                    -- 空的是跨專案
  at        INTEGER NOT NULL,
  title     TEXT NOT NULL CHECK (title <> ''),
  happened  TEXT NOT NULL CHECK (happened <> ''),
  again     TEXT NOT NULL CHECK (again <> ''),
  proposal  TEXT NOT NULL CHECK (proposal <> ''),
  make      TEXT NOT NULL CHECK (make IN ('check', 'rule')),
  scope     TEXT NOT NULL CHECK (scope IN ('project', 'all')),
  evidence  TEXT NOT NULL,                           -- JSON，長相見 store/prevent.rs 的 Evidence
  CHECK (job_id IS NULL OR from_code IS NULL)
) STRICT;
CREATE INDEX prevent_seen_item ON prevent_seen(item_id);
CREATE INDEX prevent_seen_job ON prevent_seen(job_id) WHERE job_id IS NOT NULL;
CREATE UNIQUE INDEX prevent_seen_code ON prevent_seen(from_code, title) WHERE from_code IS NOT NULL;

-- 哪件答過了、怎麼答的。step 自己在交接（結論）那格答、asked 背景補答、never 沒開始過不用答、
-- with 併進別件由那件一起答、waived 你按了不用補。
CREATE TABLE prevent_answers (
  job_id      INTEGER PRIMARY KEY REFERENCES jobs(id),
  run         INTEGER,                               -- 哪次執行交的；asked 是補答那件的執行
  at          INTEGER NOT NULL,
  how         TEXT NOT NULL CHECK (how IN ('step', 'asked', 'never', 'with', 'waived')),
  none_why    TEXT,                                  -- 沒有值得防的事：為什麼
  passed_over TEXT,                                  -- JSON：途中出過、不值得防的每一項與理由
  with_job    INTEGER REFERENCES jobs(id)
) STRICT;

-- 結束了還沒答到的。with 跟著接手那件、todo 等著開補答、running 補答中、failed 補不到，等你決定。
CREATE TABLE prevent_owed (
  job_id   INTEGER PRIMARY KEY REFERENCES jobs(id),
  state    TEXT NOT NULL CHECK (state IN ('with', 'todo', 'running', 'failed')),
  with_job INTEGER REFERENCES jobs(id),
  ask_job  INTEGER REFERENCES jobs(id),
  why      TEXT,                                     -- 補不到的原因
  at       INTEGER NOT NULL,
  CHECK ((state = 'with') = (with_job IS NOT NULL)),
  CHECK ((state = 'running') = (ask_job IS NOT NULL) OR state = 'failed')
) STRICT;
CREATE INDEX prevent_owed_with ON prevent_owed(with_job) WHERE state = 'with';
