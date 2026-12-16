-- 資料檔第 12 版：改版工作（步驟表發布新版後，AI 逐件判斷舊工作怎麼換）的紀錄。
-- 只加兩張新表，不動既有的表。要退回舊版程式：用升級前的備份。
-- 合併之後這個檔不能再改。

-- 每件改版工作一筆，跟它那件工作同一個編號。table_name、to_version 是要把哪張表的舊工作換到第幾版；
-- preview 是這次判完要不要先停下給你看（list 那格算一次存起來，之後照它；還沒算是 NULL）；
-- summary 是 AI 寫的「這次改了什麼」一句話（或程式寫的「被第 N 版取代」），還沒有是 NULL。
CREATE TABLE upgrades (
  job_id     INTEGER PRIMARY KEY REFERENCES jobs(id),
  table_name TEXT NOT NULL CHECK (table_name <> ''),
  to_version INTEGER NOT NULL CHECK (to_version >= 1),
  preview    INTEGER CHECK (preview IN (0, 1)),
  summary    TEXT,
  at         INTEGER NOT NULL
) STRICT;
CREATE INDEX upgrades_table ON upgrades(table_name, job_id);

-- 改版工作列出的每件舊工作一筆，不刪。listed 是列出那一刻那件工作的整份狀態（判斷的依據）；
-- cell 是那時停的格子名；verdict 是 AI 的判斷（四個代號）、back_to 是退回哪格、reason 是理由、
-- choices 是拿不準時列的做法（JSON 陣列）；failed_at 是哪幾次進 check 那格時這件判斷做不到（JSON 陣列，
-- 每次進格只記一次）、problem 是最後一次做不到的原因；
-- outcome：listed（列出、還沒判）、running（列出時 AI 正在跑，不給 AI 判）、applied（換了）、kept（照舊做完）、
-- unsure（拿不準，照舊）、moved（判斷後動過或換不過去，沒換）、switched_by_hand（判斷後你手動換過）；
-- switch_id 是換的那一筆換版紀錄。
CREATE TABLE upgrade_items (
  upgrade      INTEGER NOT NULL REFERENCES upgrades(job_id),
  target       INTEGER NOT NULL REFERENCES jobs(id),
  from_version INTEGER NOT NULL,
  from_fp      TEXT NOT NULL REFERENCES snapshots(fingerprint),
  listed       TEXT NOT NULL CHECK (json_valid(listed)),
  cell         TEXT,
  verdict      TEXT CHECK (verdict IN ('keep_old', 'move_on', 'move_back', 'unsure')),
  back_to      TEXT,
  reason       TEXT,
  choices      TEXT CHECK (choices IS NULL OR json_valid(choices)),
  failed_at    TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(failed_at)),
  problem      TEXT,
  outcome      TEXT NOT NULL CHECK (outcome IN ('listed', 'running', 'applied', 'kept', 'unsure', 'moved', 'switched_by_hand')),
  switch_id    INTEGER REFERENCES job_switches(id),
  PRIMARY KEY (upgrade, target)
) STRICT;
