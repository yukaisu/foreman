-- 資料檔第 27 版：剩下的事由程式自己開成工作（store/leftovers.rs）要記的四欄。
-- 只加欄位、不補舊資料：升級前就停著的剩事照新規則處理；專案一律先算「等你按〔開始〕」。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

ALTER TABLE leftovers ADD COLUMN yours INTEGER NOT NULL DEFAULT 0 CHECK (yours IN (0, 1)); -- 1：程式不自動開，交給使用者
ALTER TABLE leftovers ADD COLUMN note TEXT;                       -- 為什麼還沒自動開、拿回來的理由，或開成的工作為什麼停在〔開始〕
ALTER TABLE leftovers ADD COLUMN go INTEGER CHECK (go IN (0, 1)); -- 開成的工作動手前說 AI 能不能自己做；空的是還沒說
ALTER TABLE projects ADD COLUMN auto_start INTEGER NOT NULL DEFAULT 0 CHECK (auto_start IN (0, 1)); -- 1：自動開的小修不用等你按〔開始〕
