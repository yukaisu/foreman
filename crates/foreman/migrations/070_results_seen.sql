-- 資料檔第 70 版：新面板〔收尾〕裡做完的結果看過了沒有（網頁的〔看完了〕），與從什麼時候起算。
-- 只建表、不補資料：起點那一列由寫入的執行緒開檔、升完版後用程式自己的時鐘寫一次（現在減 3 天，store/writer.rs），
-- 所以換上這版那一刻，三天以前做完的一律當看過；寫在這裡的話每版樣本逐列傾印會帶進真實時間。
-- 看過的紀錄由 store/apply.rs 的 result_seen 寫；讀的那側在 store/snap.rs 的 results。
-- 要退：刪掉這兩張表（看過的紀錄跟著沒了，結果回到三天後自己消失要舊版程式）。
-- 舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）；要退回舊版程式，用升級前的備份。
-- 合併之後這個檔不能再改。
CREATE TABLE results_seen (
  job_id INTEGER PRIMARY KEY REFERENCES jobs(id),
  at     INTEGER NOT NULL,
  actor  TEXT NOT NULL CHECK (actor IN ('web', 'cli', 'program'))
) STRICT;

CREATE TABLE results_start (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  at INTEGER NOT NULL
) STRICT;
