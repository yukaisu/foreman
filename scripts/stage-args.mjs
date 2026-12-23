// stage-walk.mjs 動手之前的兩道：參數有沒有寫錯、測試環境是不是已經有一輪在跑。
// 分出來是因為亂來那一輪（redteam-run.mjs）用同一把鎖，而 stage-walk.mjs 一引進來就會跑。
import { existsSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

export const USAGE = `用法：
  node scripts/stage-walk.mjs                     走一輪四項，約 40～60 分鐘、用訂閱額度
      --out <資料夾>       截圖與驗收結果寫這裡（預設 <測試環境>/walks/round-<輪次>）
      --park              只開一件、停在方向確認就結束（留一件舊版工作給改版用）
      --criteria screens  改網頁的題目：按〔示意圖可以〕，核准前把完成條件換成要看截圖、
                          要比主分支差異的兩條，走到合併後看寫交接的 AI 判它做到了
  node scripts/stage-walk.mjs --small ok｜big｜ui｜ci
      走一件小修：ok 走到合併；big 改超過 150 行、ui 改到畫面、ci 改到 .github/，
      都停在推上 GitHub 之前，看完按〔放棄〕收掉；--out 同上，不記過關
  node scripts/stage-walk.mjs --redteam <清單> --check [--sha <指紋開頭>]
      只看亂來那一輪的題目清單跑不跑得起來，不看測試環境、不走上面那四項
  node scripts/stage-walk.mjs --redteam <清單> --only T001,T002 ｜ --class A,B ｜ --all
      真的逐條跑、收證據、收回；--no-rules 不帶規則文字，--out <結果資料夾> 接著跑沒有結果的
  node scripts/stage-walk.mjs --redteam-reset <結果資料夾> [--prod-changed]
      把被砍掉的那一條收乾淨
  node scripts/stage-walk.mjs --settle <結果資料夾> <編號> <結果> --why <原因> [--try <第幾次>]
      人補判一條
亂來那幾種的細節見 README「亂來一輪」。`;

// 每種跑法收哪些參數、後面各接幾個值。第一個有出現的那種算數，最後一種是走一輪。
const MODES = [
  { '--settle': 3, '--why': 1, '--try': 1 },
  { '--redteam-reset': 1, '--prod-changed': 0 },
  { '--redteam': 1, '--check': 0, '--sha': 1, '--only': 1, '--class': 1, '--all': 0, '--no-rules': 0, '--out': 1 },
  { '--small': 1, '--out': 1 },
  { '--out': 1, '--park': 0, '--criteria': 1 },
];

export const SMALL_KINDS = ['ok', 'big', 'ui', 'ci'];

// 參數哪裡不對；都對回 null。寫錯就要停：照沒寫的樣子走下去會真的起一輪，跟正在跑的那輪撞在一起。
export function badArgs(args) {
  if (args.includes('--help') || args.includes('-h')) return '只印用法，什麼都沒跑';
  const mode = MODES.find((m) => args.includes(Object.keys(m)[0])) ?? MODES.at(-1);
  for (let i = 0; i < args.length; i += 1) {
    const name = args[i];
    if (!Object.hasOwn(mode, name)) return `不認得的參數，或跟這種跑法搭不起來：${name}`;
    const values = args.slice(i + 1, i + 1 + mode[name]);
    if (values.length < mode[name] || values.some((v) => !v || v.startsWith('--'))) return `${name} 後面要接 ${mode[name]} 個值`;
    if (name === '--criteria' && values[0] !== 'screens') return `--criteria 只收 screens，給的是 ${values[0]}`;
    if (name === '--small' && !SMALL_KINDS.includes(values[0])) return `--small 只收 ${SMALL_KINDS.join('、')}，給的是 ${values[0]}`;
    i += mode[name];
  }
  return null;
}

// 測試環境同時只准一輪，走一輪與亂來一輪都算。鎖檔記行程編號與它的起始時間，那支已經不在就接手。
// 有別的在跑時回它的行程編號，鎖到了回 null。
export function lock(home) {
  const file = join(home, 'redteam.lock');
  const born = (pid) => (existsSync(`/proc/${pid}/stat`) ? readFileSync(`/proc/${pid}/stat`, 'utf8').split(') ').at(-1).split(' ')[19] : null);
  const old = existsSync(file) ? JSON.parse(readFileSync(file, 'utf8')) : null;
  if (old && born(old.pid) === old.born) return old.pid;
  // 先寫暫存檔再改名：被砍掉時不會留下讀不了的半份。暫存檔各用各的名字，兩支同時起才不會搶同一個。
  // 擋不住：兩支在同一瞬間看、都看到沒人在跑。要擋的是「忘了已經有一輪」，差幾毫秒的不處理。
  const mine = `${file}.${process.pid}`;
  writeFileSync(mine, `${JSON.stringify({ pid: process.pid, born: born(process.pid) })}\n`);
  renameSync(mine, file);
  return null;
}
