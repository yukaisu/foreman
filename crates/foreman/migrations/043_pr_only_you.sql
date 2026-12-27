-- 資料檔第 43 版：PR 現在那一版改到哪幾個「一定要使用者本人按〔合併〕」的檔，與本人按過的那一下蓋不蓋得到它。
-- 等檢查那格判綠時算（engine/program/github/merge.rs 的 only_you_in），合併那關照它停（store/grant.rs 的 waits_for_your_press）。
-- 只加欄位、不補舊資料：升級前就停在合併那關的，這一項是空的，照舊由合併那一步擋。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

-- JSON {"files": ["hooks/a.py"], "total": 1, "pressed": "<版本號>"}；空的是沒改到、沒登記或還沒算過。
ALTER TABLE prs ADD COLUMN only_you TEXT CHECK (only_you IS NULL OR json_valid(only_you));
