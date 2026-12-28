// `foreman job new` 印的那句（「開好了：工作 C1004「…」」）是哪一件：回內部的數字，網頁與資料夾名用它。認不出來是 NaN。
// 開著的控制程式會給 `C1004` 這種編號，還沒編到的印數字；兩種都要認得。
import { DatabaseSync } from 'node:sqlite';

export function openedJob(said, db) {
  const [, letter, num] = /工作 ([CTMP]?)(\d+)/.exec(said) ?? [];
  if (!letter) return Number(num);
  const d = new DatabaseSync(db, { readOnly: true });
  try {
    return Number(d.prepare('SELECT job_id FROM job_codes WHERE letter = ? AND num = ?').get(letter, Number(num))?.job_id);
  } finally {
    d.close();
  }
}
