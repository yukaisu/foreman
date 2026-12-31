-- 資料檔第 59 版：子專案，同一個專案底下長期存在的分類（規則與寫入在 store/subproject.rs）。
-- subprojects：每個專案有哪些子專案。rest：1＝標題都沒對到的算這個；2＝同 1，但用指令開工作時要自己選（cmd_job/new.rs 擋）；
--   一個專案最多一個非 0（下面的部分唯一索引）。
-- subproject_rules：怎麼分。kind＝scope 是標題括號裡的字（結尾 * 比開頭），kind＝project 是整個別的專案都算這個子專案；
--   一個專案最多被一個專案涵蓋（one_home）。成串、成圈由寫入那層在寫之前擋，不靠表。
-- jobs.sub：人或 AI 挑過的才存；空的照規則現算，分法改了舊工作跟著變。刻意不加外鍵：名字由寫入那層驗。
-- 兩張都從空的開始，不補舊資料。舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）。合併之後這個檔不能再改。
CREATE TABLE subprojects (
  project TEXT NOT NULL CHECK (trim(project) <> ''),
  name    TEXT NOT NULL CHECK (trim(name) <> ''),
  rest    INTEGER NOT NULL DEFAULT 0 CHECK (rest IN (0, 1, 2)),
  PRIMARY KEY (project, name)
) STRICT;
CREATE UNIQUE INDEX one_rest ON subprojects (project) WHERE rest > 0;
CREATE TABLE subproject_rules (
  project TEXT NOT NULL,
  kind    TEXT NOT NULL CHECK (kind IN ('scope', 'project')),
  word    TEXT NOT NULL CHECK (trim(word) <> ''),
  name    TEXT NOT NULL,
  PRIMARY KEY (project, kind, word),
  FOREIGN KEY (project, name) REFERENCES subprojects (project, name)
) STRICT;
CREATE UNIQUE INDEX one_home ON subproject_rules (word) WHERE kind = 'project';
ALTER TABLE jobs ADD COLUMN sub TEXT;
