-- 資料檔第 80 版：看 AI 有沒有卡住「可能漏抓」的那幾次（store/stall.rs 的 note_miss）。一次執行最多一列。
-- 什麼時候記：使用者親手（網頁、指令、編輯器裡替他按的 AI）把一件正在跑、有人看的 AI 格子移出本週或放棄，
-- 那次交給工人已經滿 15 分鐘，看的 AI 一次都沒判它卡住；跟停掉同一筆寫入記，停掉沒寫成就不記。
-- 併進別件、換回舊版、拿到編輯器改、標成在等外面的事、程式自己停的（逾時、出錯、撞額度）、程式格子、統籌工作起來看那格、紅隊練習不記。
-- 寫「可能」：使用者停掉不一定是因為卡住。這張表只給談標準時列出來，不動工作。
-- run：被停掉的那次執行。at：停掉的時間。how：halted＝移出本週、cancelled＝放棄（是 runs.result 的其中兩種）。
-- worked_ms：交給工人到停掉。quiet_ms：最後一次有動作（沒有過動作用交給工人的時刻）到停掉。
-- 只建一張空表、不動既有資料。舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）。
-- 合併之後這個檔不能再改。

CREATE TABLE stall_misses (
  job_id    INTEGER NOT NULL REFERENCES jobs(id),
  run       INTEGER NOT NULL CHECK (run >= 1),
  at        INTEGER NOT NULL,
  how       TEXT NOT NULL CHECK (how IN ('halted', 'cancelled')),
  worked_ms INTEGER NOT NULL CHECK (worked_ms >= 0),
  quiet_ms  INTEGER NOT NULL CHECK (quiet_ms >= 0),
  PRIMARY KEY (job_id, run)
) STRICT, WITHOUT ROWID;
