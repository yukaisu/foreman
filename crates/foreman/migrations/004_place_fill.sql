-- 資料檔第 4 版：替第 3 版以前就在的工作補去處與按過開始。只補資料，不改結構。
-- 合併之後這個檔不能再改。
-- 照升級前的狀態推：取消的是放棄；等開始的是還沒決定；其他是本週。
-- 在跑、等你、等子工作、做完的算按過開始（它們已經在走了）；其他沒按過。
-- 去處的時間給建立時間（沒有真的時間可寫）。只動 place_since 還是 0 的列，也就是升級前的舊列。
-- 改 jobs 一定要同一句把版本號加 1（jobs_write_bumps_version 擋）；updated_at 不動。
UPDATE jobs SET
  place = CASE json_extract(state, '$.status.kind')
    WHEN 'cancelled' THEN 'dropped'
    WHEN 'pending' THEN 'undecided'
    ELSE 'this_week'
  END,
  started = CASE WHEN json_extract(state, '$.status.kind')
    IN ('running', 'waiting_you', 'waiting_children', 'done') THEN 1 ELSE 0 END,
  place_since = created_at,
  version = version + 1
WHERE place_since = 0;
