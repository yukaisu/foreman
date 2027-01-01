-- 資料檔第 61 版：最後一格（寫交接、寫結論那格）的 AI 交的「談定的事去了哪裡」，一次執行一列（store/settle_wait.rs）。
-- 先記在這裡，再照步驟表寫進 mainline_settled／settled_to：沒有看結論那一關的（改程式、小修）同一筆當場寫，
-- 有的（討論、量測）等使用者按〔收掉〕才寫。沒收掉就放棄的不寫；退回重寫的舊列永遠不寫。
-- lines：SettledLine 的 JSON 陣列（store/settled.rs，型別與指令通道格式都不動），S 編號已經換好。
-- seqs：{S 編號: 交件時那條的最後一列 said_sorted.seq}。寫入時那條的最後一列不是它，就是他之後改了內容，引它的整行跳過。
-- since：這一格開始做的時間（runs.started_at）。之後才在編輯器交代過的條、從這件寫過的主題，引到的整行跳過。
-- done_at：寫過了（整份都被跳過也算）；還沒寫是 NULL。
-- refused：寫的時候主線那邊不收（例如別件剛把同一個主題寫成別的）的原因；結論、剩下的事照收，只有這份沒存進去。
-- 只建一張新表、不動既有表。舊版程式碰到這一版會拒開（schema.rs 的 refuse_newer）。
-- 合併之後這個檔不能再改。

CREATE TABLE settled_wait (
  job_id  INTEGER NOT NULL REFERENCES jobs(id),
  run     INTEGER NOT NULL,
  lines   TEXT NOT NULL,
  seqs    TEXT NOT NULL,
  at      INTEGER NOT NULL,
  since   INTEGER NOT NULL,
  done_at INTEGER,
  refused TEXT,
  PRIMARY KEY (job_id, run)
) STRICT;
