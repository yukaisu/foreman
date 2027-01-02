-- 資料檔第 85 版：補上第 84 版之前就收回過合併同意的工作，總開關打開時才不會把它們合掉。
-- 兩個算自己的工具的專案（own_tool = 1）裡還沒結束的工作，grants 有 merge 或 through 那格、而且 given = 0
-- （以前勾過又取消、按過〔停〕、在合併那關退回過），補一列 own_off，at 用那格的 at（兩格都有取晚的）。
-- 只在合併那關退回過、沒勾過任何格的，grants 沒有列：另從 history 找。有 PR（prs 有列）、退回或改選
-- （kind = rejected、redone，現在的程式在合併那關改選也記不要自己合）的那格，不比那次之後通過過的最後一格前面
-- （退回在方向、之後走得更遠的不算；只跟之後的比，換表前照舊表編號的通過不混進來），補一列，at 用最晚那次。
-- 退回之後換過步驟表的也補：換表後的格子照新表重編號，跟退回那格比不出前後。
-- 會多補的（同樣多停、不會多合）：有 PR 的工作只要退回過、之後又換過表就補，不分哪一關、在 PR 前或後；
-- PR 之後別的關卡的退回、使用者回一句（也記成退回）也算。
-- 程式自己收回的（改完成條件、還在談的事動了也會把 merge 那格改成 given = 0，分不出是誰收的）也會被補上：
-- 那幾件之後要你按〔合併〕，多停、不會多合。第 85 版之後同樣情況只清 prs.own_head，不寫 own_off。
-- 補資料跟改結構分開（第 84 版）：這支壞了不必連結構一起退。
-- 合併之後這個檔不能再改。
INSERT OR IGNORE INTO own_off (job_id, at)
SELECT g.job_id, max(g.at) FROM grants g
JOIN jobs j ON j.id = g.job_id
JOIN projects p ON p.name = j.project
WHERE p.own_tool = 1 AND j.status NOT IN ('done', 'cancelled')
  AND g.what IN ('merge', 'through') AND g.given = 0
GROUP BY g.job_id;
INSERT OR IGNORE INTO own_off (job_id, at)
SELECT h.job_id, max(h.at) FROM history h
JOIN jobs j ON j.id = h.job_id
JOIN projects p ON p.name = j.project
WHERE p.own_tool = 1 AND j.status NOT IN ('done', 'cancelled')
  AND EXISTS (SELECT 1 FROM prs r WHERE r.job_id = h.job_id)
  AND json_extract(h.note, '$.kind') IN ('rejected', 'redone')
  AND (json_extract(h.note, '$.step') >= coalesce(
      (SELECT max(json_extract(x.note, '$.step')) FROM history x
       WHERE x.job_id = h.job_id AND x.seq > h.seq AND json_extract(x.note, '$.kind') = 'passed'), -1)
    OR EXISTS (SELECT 1 FROM history s WHERE s.job_id = h.job_id AND s.seq > h.seq
               AND json_extract(s.note, '$.kind') = 'table_switched'))
GROUP BY h.job_id;
