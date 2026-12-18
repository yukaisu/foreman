-- 資料檔第 19 版：對話（chat 表）的 AI 那幾句記是第幾段。
-- AI 說的話由工人一段一行接在執行資料夾的 ai-said.jsonl（從 1 數），巡查每輪讀新的幾行寫進 chat；
-- 控制程式重開、或同一行讀到兩次時，靠（工作、執行、seq）這個唯一索引只寫一次（寫入那句用 INSERT OR IGNORE）。
-- 你說的那幾句 seq 是空的，不受這個索引管（索引只看 who = 'ai'）。
-- 只加一欄與一個索引、不動既有欄。舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。

ALTER TABLE chat ADD COLUMN seq INTEGER;
CREATE UNIQUE INDEX chat_ai_seq ON chat(job_id, run, seq) WHERE who = 'ai';
