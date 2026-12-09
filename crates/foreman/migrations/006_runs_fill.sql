-- 資料檔第 6 版：替升級前就在「在跑」「在等子工作」的工作補一列每次執行。只補資料，不改結構。
-- 合併之後這個檔不能再改。
-- 這兩種狀態都有一次執行還沒結束；不補的話，記帳找不到那一列會被當成「這次已經結束」，
-- 之後收尾也找不到。補的列照工作現在的格子與執行編號；第幾次進這一格取狀態裡記的，
-- 狀態裡沒記這一格的給 1（手造的舊資料會這樣），不為這個讓升級失敗；開始時間取工作最後更新的時間（沒有真的時間可寫）。
-- 狀態被手改壞的（執行編號不是正整數、沒有格子、進格次數不是整數）會讓這一號整筆退回、資料檔停在第 5 版：
-- 那種狀態程式本來也讀不回來，不硬補一列假的；退法是修好那一件或刪掉資料檔重建（第 6 關之前裡面只有假工作）。
-- 已經有列的不重補（用新程式寫出來的資料檔本來就有）；不用 INSERT OR IGNORE，免得連別種衝突一起吞掉。
-- 只寫 runs，不碰 jobs。
INSERT INTO runs (job_id, run, step, entry, started_at)
SELECT id, run, step,
  coalesce(json_extract(state, '$.entries."' || step || '"'), 1),
  updated_at
FROM jobs
WHERE status IN ('running', 'waiting_children')
  AND NOT EXISTS (SELECT 1 FROM runs r WHERE r.job_id = jobs.id AND r.run = jobs.run);
