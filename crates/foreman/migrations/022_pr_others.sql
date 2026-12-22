-- 資料檔第 22 版：PR 裡有哪些提交不是控制程式推的（prs.others）。
-- 這些提交沒經過程式審查，也沒經過推上 GitHub 前那道金鑰檢查；合併卡照這一欄寫「有幾個沒審過」，合併前照這一欄查金鑰。
-- 內容是 JSON 陣列 [{"sha", "title"}]，舊的在前；怎麼認見 engine/program/github/others.rs。
-- 等檢查與合併那兩格交回時整份換掉；推分支、開 PR、已合併時不動。
-- 只加一欄、有預設值，不補舊資料：這一版之前就停著的工作是空的，等檢查或合併那格下次跑到才會重算。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

ALTER TABLE prs ADD COLUMN others TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(others));
