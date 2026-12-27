-- 資料檔第 40 版：專案登記「換檔時不用等的程式」，合併後更新你電腦上那份時，這些開著也照換（local_repo/update.rs 的 unused）。
-- 只加欄位、不補舊資料：升級前登記的專案都是「沒登記」，有 python 或 uv 在跑裡面的程式就照舊等。
-- 改了它不清 check_*：查專案查的是跑不跑得起來，跟換檔時等不等無關。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

-- JSON 陣列 ["bin/", "tools/serve.py"]；空的是沒登記。
ALTER TABLE projects ADD COLUMN keep_running TEXT CHECK (keep_running IS NULL OR json_valid(keep_running));
