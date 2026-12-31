-- 資料檔第 56 版：檢查結果多記腳本留給 GitHub 跑的關名（JSON 字串陣列）。
-- left_to：跑檢查那格寫，`[]` 是什麼都沒留，有名字就要在 PR 上逐台核對（engine/program/github/left.rs）。
-- 空的（這版之前的列、合併那格在這台重跑的列）不當名單。
-- 只加可空欄位、不補舊資料。合併之後這個檔不能再改。

ALTER TABLE checks ADD COLUMN left_to TEXT CHECK (left_to IS NULL OR json_type(left_to) = 'array');
