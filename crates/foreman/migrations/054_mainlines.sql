-- 有哪些主線、哪個專案屬於哪條、舊看板的主線現在算哪條（規則與寫入在 store/mainline.rs）。
-- 工作掛在哪條照舊寫在 jobs.stream，存的是 mainlines.name；刻意不加外鍵：舊工作寫著名單外的字，還沒登記過主線的資料檔也什麼字都收。
-- 三張都從空的開始，不補舊資料。合併之後這個檔不能再改。
CREATE TABLE mainlines (
  name       TEXT PRIMARY KEY CHECK (trim(name) <> ''),
  created_at INTEGER NOT NULL
) STRICT;
CREATE TABLE mainline_projects (
  project  TEXT PRIMARY KEY CHECK (trim(project) <> ''),   -- 一個專案最多一條
  mainline TEXT NOT NULL REFERENCES mainlines(name)
) STRICT;
CREATE TABLE mainline_olds (
  code     TEXT PRIMARY KEY CHECK (trim(code) <> ''),      -- 舊看板的代號，好幾個可以指到同一條
  label    TEXT NOT NULL UNIQUE CHECK (trim(label) <> ''), -- 它原本的名字
  mainline TEXT NOT NULL REFERENCES mainlines(name)
) STRICT;
