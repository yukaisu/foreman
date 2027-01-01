-- 資料檔第 76 版：看 AI 有沒有卡住那一列多一欄 detail，記這一列為什麼響的細節，派查的 AI 時原樣帶給它。
-- 現在只有 repeat（一直做同一個動作、得到同樣結果）那種寫：一行白話，寫出現幾次、最近一次幾點、是什麼動作、回來的開頭
-- （worker/watch/stall_round.rs 的 repeat_detail）。quiet 那種不寫，留空。
-- 只在一張表加一欄可以是空的，不動資料、不補舊列（舊列都是 quiet，本來就沒有細節）。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

ALTER TABLE stall_checks ADD COLUMN detail TEXT;
