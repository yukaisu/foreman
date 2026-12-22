-- 資料檔第 22 版：每次執行實際用的模型。
-- runs.model：Claude Code 開場那行寫的模型（例如 claude-opus-5-6）；工人放進回報與結果檔，巡查寫進來。一次執行只記第一次，之後不改。
-- runs.model_asked：那一格步驟表寫的模型（例如 opus，原樣）；步驟表沒寫是空的。只跟著 model 一起寫，拿來找「同一個寫法上一次用哪一版」。
-- 兩欄都空的：還沒回報、Claude Code 沒寫、AI 沒起來、不叫 AI 的格子，或這一版之前的執行（不補舊資料）。
-- 只加可空的欄位、不重寫表。舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

ALTER TABLE runs ADD COLUMN model TEXT;
ALTER TABLE runs ADD COLUMN model_asked TEXT;
