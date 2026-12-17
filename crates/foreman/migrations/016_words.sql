-- 資料檔第 16 版：AI 交的文字與短句查過黑話沒有。空的＝後面沒有查詞的格子，不用查；waiting＝還沒查；passed、failed＝查過了。
-- 給網頁的讀法只給空的與 passed（store/read.rs 的 texts_shown、lines_shown）。
-- 只加兩欄、不補舊資料：第 15 版加了這兩張表之後，還沒有程式寫過它們。要退回舊版程式：用升級前的備份。
-- 合併之後這個檔不能再改。

ALTER TABLE texts ADD COLUMN words TEXT CHECK (words IN ('waiting', 'passed', 'failed'));
ALTER TABLE lines ADD COLUMN words TEXT CHECK (words IN ('waiting', 'passed', 'failed'));
