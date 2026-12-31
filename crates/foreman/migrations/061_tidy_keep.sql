-- 資料檔第 61 版：放棄的工作先存好、資料夾留一段時間再刪（store/writer.rs 的 tidy_write、worker/watch.rs 的 tidy_round）。
-- saved：存好之後那句（關了哪張 PR、程式存在哪、怎麼拿回來）；空的＝還沒存好。之後的狀態（刪完、卡住）照留，job show 印在最前面。
-- delete_at：存好之後幾點可以刪；空的＝還沒存好，收尾從第一段（關 PR、存）走起，有值＝第二段（比過才刪）。
-- 不改 state 收的六個字：改 CHECK 要整張表重建。這版之前排進收尾的列兩欄都是空的，從第一段走起，等於多留一段時間。
-- 只加可空欄位、不補舊資料。合併之後這個檔不能再改。

ALTER TABLE tidies ADD COLUMN saved TEXT;
ALTER TABLE tidies ADD COLUMN delete_at INTEGER;
