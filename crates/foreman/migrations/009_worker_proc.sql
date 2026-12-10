-- 資料檔第 9 版：每次執行多記「借給的那個工人，主程序是哪一支」，控制程式重開後拿來核對是不是同一支。
-- 兩欄都是記帳（只有控制程式寫、不加版本號、不發通知），跟借出同一筆寫；沒記過是空的。
-- 合併之後這個檔不能再改。
ALTER TABLE runs ADD COLUMN worker_pid INTEGER;      -- 工人主程序的程序編號
ALTER TABLE runs ADD COLUMN worker_started INTEGER;  -- 系統記的啟動時間（開機後第幾微秒）
