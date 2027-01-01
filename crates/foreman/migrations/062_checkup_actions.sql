-- 資料檔第 62 版：查停下原因的 AI 查完之後，程式照答案做了什麼、為什麼沒做（store/checkup.rs 的 act）。
-- hold：停下那一筆就知道、不管查到什麼都要等使用者的原因；tools_changed＝這一格跑的時候不該動的檔變了（store/apply.rs 填）。
-- action：查完之後做了什麼；空的＝還沒判（查完那一輪判，資料檔暫時寫不進去的下一輪再判）。
--         again＝程式重跑了停下那一格、fix＝退回去修（之後的線才會寫）、wait＝等使用者（action_why 寫原因）、
--         moved＝判的時候工作已經不停在這次（使用者先按了）、before＝這一版之前就查完的，不補判。
-- action_why：等使用者的原因代號（foreman-core 的 recover::Hold::code），被拒時是拒絕的原因。acted_at：判的時間。
-- 只加欄位、補剛加的那一欄，不動既有資料；加欄位不重寫整張表、不鎖別的表。舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）。
-- 合併之後這個檔不能再改。

ALTER TABLE checkups ADD COLUMN hold TEXT CHECK (hold IN ('tools_changed'));
ALTER TABLE checkups ADD COLUMN action TEXT CHECK (action IN ('again', 'fix', 'wait', 'moved', 'before'));
ALTER TABLE checkups ADD COLUMN action_why TEXT;
ALTER TABLE checkups ADD COLUMN acted_at INTEGER;
UPDATE checkups SET action = 'before', acted_at = at WHERE state = 'done';
-- 巡查每輪找查完還沒判的。
CREATE INDEX checkups_unacted ON checkups(job_id, run) WHERE state = 'done' AND action IS NULL;
