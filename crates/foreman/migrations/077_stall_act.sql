-- 資料檔第 77 版：看 AI 有沒有卡住的 AI 看完之後，程式照答案做了什麼（store/stall.rs 的 act）。
-- action：看完之後做了什麼；空的＝還沒判（看完那一輪判，資料檔暫時寫不進去、做事那支的工人這一輪不在的下一輪再判）。
--         again＝叫停那支 AI、同一格換一次執行重做；stop＝停下等使用者（卡住第二次、看不出來、沒看成、看過 3 次又響）；
--         none＝判沒卡住，不打斷；resumed＝看的這段時間那支 AI 又有新動作，不打斷；
--         unseen＝看的 AI 沒派出去或自己撞到額度，不打斷；moved＝判的時候工作已經不在那次執行；
--         before＝這一版之前就看完的，不補動手。
-- acted_at：判的時間。
-- no_fault：沒看成（gave_up）是額度的事、不是那件工作的事（排了 30 分鐘沒派出去、看的 AI 自己撞到額度）＝1，其他＝0。
-- 只加欄位、補剛加的那一欄（已經看完、沒看成、滿 3 次的列記 before），不動其他資料；加欄位不重寫整張表、不鎖別的表。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）。
-- 合併之後這個檔不能再改。

ALTER TABLE stall_checks ADD COLUMN action TEXT CHECK (action IN ('again', 'stop', 'none', 'resumed', 'unseen', 'moved', 'before'));
ALTER TABLE stall_checks ADD COLUMN acted_at INTEGER;
ALTER TABLE stall_checks ADD COLUMN no_fault INTEGER NOT NULL DEFAULT 0 CHECK (no_fault IN (0, 1));
UPDATE stall_checks SET action = 'before', acted_at = ended_at WHERE state IN ('done', 'gave_up', 'capped');
-- 巡查每輪找看完還沒判的。
CREATE INDEX stall_checks_unacted ON stall_checks(at) WHERE state IN ('done', 'gave_up', 'capped') AND action IS NULL;
