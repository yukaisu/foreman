-- 資料檔第 82 版：AI 問的每一題多記兩樣，給「改得回來又不用你動手的題當場照建議答」用。
-- auto_at：交題目當下由程式答掉的時間（照建議答或沿用你之前選的，store/apply.rs 的 write_asked）；空的是到期答、人答或還沒答。
-- kept_from：沿用的是哪一題的答案（questions.id）；有值而且 was 是空的，就是「沿用你之前選的」、之後沒改選過。
-- 不補舊資料：升級前就存著的題兩欄都空，照原本的規則走（還沒答的到期照預設答）。
-- 要退：舊版程式讀不到這兩欄也照常答題，但舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。
ALTER TABLE questions ADD COLUMN auto_at INTEGER;
ALTER TABLE questions ADD COLUMN kept_from INTEGER REFERENCES questions(id);
