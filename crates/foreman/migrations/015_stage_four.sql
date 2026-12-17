-- 資料檔第 15 版：第 4 關（走完一條真的流程）要存的東西一次加好。只有結構，還沒有程式寫；哪條線寫哪張表見 README「資料檔」。
-- 除了 runs 整張重建（要多收兩種結束），其餘只加欄位與新表。要退回舊版程式：用升級前的備份。
-- 合併之後這個檔不能再改。
-- 會再長的代號（文字種類、哪一句、提醒從哪來、用量算哪一段）不寫 CHECK，由 foreman-core 的 said.rs 那份清單擋：
-- 多一種只改程式，不用整張表重建。固定的（0/1、兩三選一）寫 CHECK。

-- 工作：目標、說明、風險的理由、使用者現在懂多少與要懂到多深（只存，不影響流程）。改這幾欄跟改標題一樣版本號加 1。
ALTER TABLE jobs ADD COLUMN purpose TEXT CHECK (purpose IS NULL OR purpose <> '');   -- 目標；web 的 goal 是「掛到哪個週目標」，不同一件事
ALTER TABLE jobs ADD COLUMN about TEXT;                                              -- 說明
ALTER TABLE jobs ADD COLUMN risk_why TEXT;                                           -- 風險為什麼標成這樣（風險本身是步驟表的事實）
ALTER TABLE jobs ADD COLUMN know TEXT CHECK (know IN ('none', 'some', 'full'));      -- 不太懂、懂一些、懂
ALTER TABLE jobs ADD COLUMN depth TEXT CHECK (depth IN ('skip', 'gist', 'edit', 'deep')); -- 不用管、抓重點、要能自己改、懂透

-- 專案：jobs.project 那個字查到 repo 在哪。沒登記的專案照樣開得了工作（舊工作都沒登記），所以不設外鍵。
CREATE TABLE projects (
  name       TEXT PRIMARY KEY CHECK (name <> ''),
  path       TEXT NOT NULL CHECK (path LIKE '/%'),    -- repo 在本機的絕對路徑
  remote     TEXT,                                    -- 遠端網址；只留本機的是空的
  branch     TEXT NOT NULL CHECK (branch <> ''),      -- 主分支
  checks     TEXT,                                    -- 檢查腳本，相對於 repo；空的用步驟表那份
  updated_at INTEGER NOT NULL
) STRICT;

-- AI 交的整份文字：方向確認、計畫、審查、PR 說明、交接。每次執行每種一份，不覆蓋。
CREATE TABLE texts (
  job_id INTEGER NOT NULL REFERENCES jobs(id),
  run    INTEGER NOT NULL,
  kind   TEXT NOT NULL,
  step   TEXT NOT NULL,                               -- 格子名（換版後序號會動，名字不會）
  entry  INTEGER NOT NULL,                            -- 第幾次進這一格
  body   TEXT NOT NULL CHECK (body <> ''),
  sha    TEXT NOT NULL CHECK (length(sha) = 64),      -- body 的 SHA-256；核准時比的就是它
  at     INTEGER NOT NULL,
  PRIMARY KEY (job_id, run, kind)
) STRICT, WITHOUT ROWID;

-- 給人看的短句（面板摘要、在問什麼、做了什麼、刪了哪些測試）。每次執行每句一列；畫面取最後一次有交的。
CREATE TABLE lines (
  job_id INTEGER NOT NULL REFERENCES jobs(id),
  run    INTEGER NOT NULL,
  name   TEXT NOT NULL,
  value  TEXT NOT NULL CHECK (json_valid(value)),     -- 一句是 JSON 字串，怎麼做是字串陣列，刪掉的測試是 [{test, why}]
  at     INTEGER NOT NULL,
  PRIMARY KEY (job_id, run, name)
) STRICT, WITHOUT ROWID;

-- 示意圖：第幾版、這一版有哪幾張。sha 是整版的指紋（每張指紋照順序接起來再算一次），〔可以〕比的就是它。
CREATE TABLE mockups (
  job_id INTEGER NOT NULL REFERENCES jobs(id),
  n      INTEGER NOT NULL CHECK (n >= 1),
  run    INTEGER NOT NULL,
  images TEXT NOT NULL CHECK (json_valid(images)),    -- [{name, sha, w, h}]，照順序
  sha    TEXT NOT NULL CHECK (length(sha) = 64),
  at     INTEGER NOT NULL,
  PRIMARY KEY (job_id, n)
) STRICT, WITHOUT ROWID;

-- AI 問你的題（第 1 版就有的表）補欄位。default_answer 存選項的 key；answered_by 存誰按的（web、cli），照預設到期是 program。
ALTER TABLE questions ADD COLUMN options TEXT CHECK (options IS NULL OR json_valid(options)); -- [{key, text, outcome, recommended}]
ALTER TABLE questions ADD COLUMN context TEXT;                                                -- 背景那句
ALTER TABLE questions ADD COLUMN rediscuss_at INTEGER;                                        -- 按了〔再討論〕的時間；有值時到期不會自己答
ALTER TABLE questions ADD COLUMN answered_as TEXT CHECK (answered_as IN ('chosen', 'default')); -- 人選的、照預設到期

-- 授權四格。沒有列＝還不知道。merge 的 head 是勾的那一刻 PR 在哪一版，之後又推新的就不算數
-- （程式自己併主分支的那一版照樣算，見 prs）。
CREATE TABLE grants (
  job_id INTEGER NOT NULL REFERENCES jobs(id),
  what   TEXT NOT NULL CHECK (what IN ('plan', 'merge', 'children_plan', 'children_merge')),
  given  INTEGER NOT NULL CHECK (given IN (0, 1)),
  head   TEXT,
  actor  TEXT NOT NULL CHECK (actor IN ('web', 'cli', 'program')), -- 跟 history.actor 同一組字；授權只有人給，program 不會出現
  at     INTEGER NOT NULL,
  PRIMARY KEY (job_id, what),
  CHECK (what <> 'merge' OR given = 0 OR head IS NOT NULL)
) STRICT, WITHOUT ROWID;

-- 晚點提醒、上次看過：使用者自己的事，不讓工作的版本號動，所以不放 jobs。
CREATE TABLE snoozes (
  job_id     INTEGER PRIMARY KEY REFERENCES jobs(id),
  until      INTEGER,
  on_news    INTEGER NOT NULL CHECK (on_news IN (0, 1)),
  pressed_at INTEGER NOT NULL,                        -- 「有新動靜再說」比的是這一刻之後有沒有變
  CHECK ((until IS NULL) = (on_news = 1))
) STRICT;
CREATE TABLE seen (
  job_id INTEGER PRIMARY KEY REFERENCES jobs(id),
  at     INTEGER NOT NULL
) STRICT;

-- PR：一件工作最多一張。head 是現在這一版；approved_head 是你按〔合併〕時看到的那一版；
-- carried_head 是程式自己把主分支併進來（沒有衝突、AI 沒動手）再推的那一版。
-- 能不能合只看一句：head 等於 approved_head、grants 的 merge 那格的 head（還勾著）、carried_head 其中一個就合，
-- 交給 GitHub 比的就是 head；都不等＝之後有你沒看過的改動，不合、重新等你。
-- 程式併之前那一版也符合這句，才把併完的新版寫進 carried_head；不符合的不寫。
-- 取消勾〔先同意合併〕的同一筆寫入要清空 carried_head：不清的話，併過主分支之後收回同意會沒有用。
-- 同時也按過〔合併〕的會跟著要再按一次，刻意的：寧可多問一次。
CREATE TABLE prs (
  job_id        INTEGER PRIMARY KEY REFERENCES jobs(id),
  number        INTEGER NOT NULL CHECK (number >= 1),
  url           TEXT NOT NULL CHECK (url LIKE 'https://github.com/%'),
  head          TEXT NOT NULL,
  state         TEXT NOT NULL CHECK (state IN ('checking', 'mergeable', 'merged', 'draft', 'closed')),
  approved_head TEXT,
  approved_at   INTEGER,
  carried_head  TEXT,
  updated_at    INTEGER NOT NULL,
  CHECK ((approved_head IS NULL) = (approved_at IS NULL))
) STRICT;

-- 檢查結果：本機跑的與 GitHub 上跑的各一列。三個清單是測試名的 JSON 陣列；不穩＝第一次紅、單獨重跑過了。
CREATE TABLE checks (
  job_id  INTEGER NOT NULL REFERENCES jobs(id),
  run     INTEGER NOT NULL,
  place   TEXT NOT NULL CHECK (place IN ('local', 'ci')),
  total   INTEGER NOT NULL CHECK (total >= 0),
  red     TEXT NOT NULL CHECK (json_valid(red)),
  skipped TEXT NOT NULL CHECK (json_valid(skipped)),
  flaky   TEXT NOT NULL CHECK (json_valid(flaky)),
  at      INTEGER NOT NULL,
  PRIMARY KEY (job_id, run, place)
) STRICT, WITHOUT ROWID;

-- 每件工作的產出資料夾。AI 的資料夾與控制程式那份照編號算得出來，不存。
CREATE TABLE outputs (
  job_id INTEGER PRIMARY KEY REFERENCES jobs(id),
  dir    TEXT NOT NULL CHECK (dir LIKE '/%'),
  at     INTEGER NOT NULL
) STRICT;

-- 訂閱帳號：停了沒、停到幾點、各段用了幾成。stopped_until 空的＝不知道到幾點（沒見過的狀態），要人看過才放開。
CREATE TABLE accounts (
  account       TEXT PRIMARY KEY CHECK (account <> ''),
  stopped_at    INTEGER,
  stopped_until INTEGER,
  stopped_raw   TEXT,                                 -- Claude Code 給的狀態原文
  read_at       INTEGER,                              -- 用量最後一次讀到的時間
  CHECK (stopped_until IS NULL OR stopped_at IS NOT NULL),
  CHECK ((stopped_at IS NULL) = (stopped_raw IS NULL))
) STRICT;
CREATE TABLE account_usage (
  account   TEXT NOT NULL REFERENCES accounts(account),
  span      TEXT NOT NULL,                            -- five_hour、seven_day；Claude Code 多給別段時照存
  used      INTEGER NOT NULL CHECK (used >= 0),       -- 用了百分之幾（Claude Code 給 0.23，存 23）
  resets_at INTEGER,
  PRIMARY KEY (account, span)
) STRICT, WITHOUT ROWID;

-- 系統提醒（升版檢查沒過、換新版沒換成、帳號停了）。同一種、同一個對象同時只有一則開著；兩個帳號都停了是兩則。
CREATE TABLE alerts (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  kind       TEXT NOT NULL CHECK (kind <> ''),
  subject    TEXT NOT NULL DEFAULT '',               -- 講哪一個（帳號、版本）；不用分的是空字串
  raw        TEXT NOT NULL,
  since      INTEGER NOT NULL,
  cleared_at INTEGER
) STRICT;
CREATE UNIQUE INDEX alerts_one_open ON alerts(kind, subject) WHERE cleared_at IS NULL;

-- 看回報（第 4 關只有「第四次起改版做完」那種，job_id 是空的）。
CREATE TABLE reports (
  id      INTEGER PRIMARY KEY AUTOINCREMENT,
  job_id  INTEGER REFERENCES jobs(id),
  title   TEXT NOT NULL,
  gist    TEXT,
  body    TEXT NOT NULL,
  at      INTEGER NOT NULL,
  seen_at INTEGER
) STRICT;

-- 對話：你在網頁說的與 AI 說的，一句一列。你說的先存、送到那次執行才填 run 與 delivered_at，
-- 控制程式剛好重開時不丟也不送兩次；失敗停下時說的等你按送出後那次重做帶走。
CREATE TABLE chat (
  id           INTEGER PRIMARY KEY AUTOINCREMENT,
  job_id       INTEGER NOT NULL REFERENCES jobs(id),
  who          TEXT NOT NULL CHECK (who IN ('you', 'ai')),
  text         TEXT NOT NULL CHECK (text <> ''),
  at           INTEGER NOT NULL,
  run          INTEGER,
  delivered_at INTEGER,
  CHECK (who = 'you' OR run IS NOT NULL),
  CHECK (delivered_at IS NULL OR run IS NOT NULL)
) STRICT;
CREATE INDEX chat_job ON chat(job_id, id);
CREATE INDEX chat_waiting ON chat(job_id) WHERE who = 'you' AND delivered_at IS NULL;

-- 按了先等 10 秒、還能復原的按鈕。press 是畫面送來的整份內容；到 due_at 沒復原才照做一次。
-- slot 是在等的那件事（例如「question:7」）：同一件事同時只有一筆在等，10 秒內改選就把舊的收成 replaced、重新算 10 秒；
-- 不同題各等各的。按下那刻比過版本號；到時不再比版本號，只比那題還沒答、題目原文沒變（連答兩題時，第一題送出就會讓版本號加一）。
-- 那題有一筆在等時，期限到了不照預設走，以你選的為準；這時按〔再討論〕就把在等的收成 undone。
CREATE TABLE held (
  id      INTEGER PRIMARY KEY AUTOINCREMENT,
  job_id  INTEGER REFERENCES jobs(id),
  slot    TEXT NOT NULL CHECK (slot <> ''),
  press   TEXT NOT NULL CHECK (json_valid(press)),
  at      INTEGER NOT NULL,
  due_at  INTEGER NOT NULL,
  ended   TEXT CHECK (ended IN ('sent', 'undone', 'replaced', 'refused')),
  ended_at INTEGER,
  CHECK ((ended IS NULL) = (ended_at IS NULL))
) STRICT;
CREATE INDEX held_open ON held(due_at) WHERE ended IS NULL;
CREATE UNIQUE INDEX held_one ON held(slot) WHERE ended IS NULL;

-- 網頁：整頁只有一列。配對的鑰匙只存指紋；關掉按鈕時全部作廢。
CREATE TABLE web_state (
  id             INTEGER PRIMARY KEY CHECK (id = 1),
  buttons_open   INTEGER NOT NULL CHECK (buttons_open IN (0, 1)),
  buttons_at     INTEGER NOT NULL,
  seen_all_at    INTEGER
) STRICT;
CREATE TABLE pair_keys (
  sha        TEXT PRIMARY KEY CHECK (length(sha) = 64),
  at         INTEGER NOT NULL,
  revoked_at INTEGER
) STRICT;

-- 網頁按鈕每天按了幾次、幾次回「畫面過期」：超過 5% 要回頭調版本號的比法。
CREATE TABLE press_days (
  day   TEXT PRIMARY KEY,                             -- 台北時間，2026-12-17
  total INTEGER NOT NULL CHECK (total >= 0),
  stale INTEGER NOT NULL CHECK (stale >= 0 AND stale <= total)
) STRICT;

-- 改版工作：讀不回來、被跳過的舊工作（JSON：[{job, title, raw}]）；核准前你單獨留在舊版的那件。
ALTER TABLE upgrades ADD COLUMN skipped TEXT CHECK (skipped IS NULL OR json_valid(skipped));
ALTER TABLE upgrade_items ADD COLUMN kept_by_you INTEGER NOT NULL DEFAULT 0 CHECK (kept_by_you IN (0, 1));

-- 每次執行整張重建：結束多收兩種，都不算失敗、不算工人不見。
-- asked：AI 停下來問你。等你答的期間這次執行不結束、工作照樣是在跑（題目靠執行編號認出是這次問的）；
--   題目都答完那一刻才收尾成 asked、換新的執行編號、接回同一段對話。
-- limited：額度用完。當場收尾、換新的執行編號，等帳號放開才叫 AI（跟工人不見的走法一樣，只是不計次）。
-- 多一欄 doing（現在在做什麼，記帳，不加版本號）。
CREATE TABLE runs_new (
  job_id      INTEGER NOT NULL REFERENCES jobs(id),
  run         INTEGER NOT NULL CHECK (run >= 1),
  step        INTEGER NOT NULL,
  entry       INTEGER NOT NULL,
  started_at  INTEGER NOT NULL,
  ended_at    INTEGER,
  result      TEXT CHECK (result IN ('passed', 'failed', 'broken', 'children_done', 'cancelled', 'lost', 'halted', 'asked', 'limited')),
  reason      TEXT,
  returned    TEXT CHECK (returned IS NULL OR json_valid(returned)),
  account     TEXT,
  reported_by TEXT,
  worker      TEXT,
  lease_until INTEGER,
  beat_at     INTEGER,
  last_output_at INTEGER,
  present     INTEGER CHECK (present IN (0, 1)),
  present_changed_at INTEGER,
  worker_pid  INTEGER,
  worker_started INTEGER,
  doing       TEXT,
  PRIMARY KEY (job_id, run)
) STRICT, WITHOUT ROWID;
INSERT INTO runs_new (job_id, run, step, entry, started_at, ended_at, result, reason, returned, account, reported_by,
  worker, lease_until, beat_at, last_output_at, present, present_changed_at, worker_pid, worker_started)
SELECT job_id, run, step, entry, started_at, ended_at, result, reason, returned, account, reported_by,
  worker, lease_until, beat_at, last_output_at, present, present_changed_at, worker_pid, worker_started FROM runs;
DROP TABLE runs;
ALTER TABLE runs_new RENAME TO runs;
CREATE INDEX runs_open ON runs(job_id, run) WHERE ended_at IS NULL;
