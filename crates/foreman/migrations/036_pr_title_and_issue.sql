-- 資料檔第 36 版：專案登記「PR 標題用哪種格式」，工作記「對應哪張 GitHub 工作單」（engine/program/github/title.rs、body.rs）。
-- 只加欄位、不補舊資料：升級前登記的專案都是「沒登記格式」（標題照舊是工作標題），升級前開的工作都是「沒有單號」。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

-- 格式的名字（現在只有 conventional）；空的是沒登記。認不認得由登記指令查，這裡只擋空白：多一種格式時不用再升版。
ALTER TABLE projects ADD COLUMN pr_title TEXT CHECK (pr_title IS NULL OR trim(pr_title) <> '');

-- 同一個專案的工作單號碼；空的是沒有。
ALTER TABLE jobs ADD COLUMN issue INTEGER CHECK (issue IS NULL OR issue > 0);
