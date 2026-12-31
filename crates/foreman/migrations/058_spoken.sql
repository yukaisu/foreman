-- 資料檔第 58 版：使用者在編輯器親口說了、那段對話的 AI 替他按的那一下（README〈誰下的指令收不收〉的 `job press`）。
-- 控制程式核對過那句話（store/spoken.rs 的六件檢查）才記一列，接著按下去；寫入那一筆（store/apply.rs 的 `write`）
-- 要找得到這一列、還沒用過、是同一件、60 秒內記的，才寫，同一筆記下用掉的時間。
-- said_id 是那則在對話紀錄裡的編號：同一則只能用一次，寫了好幾件的編號才能各用一次（第六件檢查讀這張表）。
-- 只加新表、不補舊資料。合併之後這個檔不能再改。
CREATE TABLE spoken (
  id       INTEGER PRIMARY KEY,
  job_id   INTEGER NOT NULL REFERENCES jobs(id),
  action   TEXT NOT NULL CHECK (action <> ''),     -- 按哪一顆（網頁按鈕表的 action）
  said_id  TEXT NOT NULL CHECK (said_id <> ''),
  said     TEXT NOT NULL CHECK (said <> ''),       -- 他打的整則，拿掉編輯器塞的標記
  said_at  INTEGER NOT NULL,                       -- 他按下送出的時間
  at       INTEGER NOT NULL,                       -- 核對完記下的時間
  used_at  INTEGER                                 -- 按下去那筆寫入的時間；空的是還沒用
) STRICT;
CREATE INDEX spoken_said ON spoken (said_id);
