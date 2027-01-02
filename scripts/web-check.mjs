#!/usr/bin/env node
// 新首頁的真瀏覽器檢查：每份假資料 × 寬 1000、500 打開一次，查
//   橫向捲動、主控台錯誤、安全設定攔截、看得到的字小於 14px、字對背景對比不到 4.5:1，
//   以及頁頂（連線燈、配對、〔記下〕能不能按、系統橫條）、左欄與本週總表跟假資料原文算出來的對不對得上：
//   按〔全部攤開〕後每件該出現的工作恰好一次（依狀態、依主線各數一次）、分頁標題與件數、黃點、等你組的順序、
//   模式標示、按鈕停不停用、搜尋框逐字打。剛打開與全部攤開後各量一次字級與對比、各截一張圖。
// 右側面板：每列按〔檢視摘要〕查面板標題、分頁、選中那列、底部按鈕停不停用、手機寬度的〔← 回總表〕，每種類別量一次五項、截一張圖；
//   連不上與沒有面板資料的情境查「拿不到內容」那行。
// 按鈕送出（只在寬 1000）：兩次確認、原因框、連按只送一次、每種回應的字、斷線再重按，送了幾次數假後端收到的 api/press；
//   打到一半的字：回應回來重畫後，對話框的字與游標、搜尋框的字與過濾後的列都還在。
// 〔做到好〕（寬 1000、500，checkThrough）：第一下的確認句、連點不送、送出後原位置再點按不到〔停止〕、停在合併的原因；統籌工作底下的小列也走一次；--foreman 那種在方向確認那張卡上真的按一次再按〔停止〕。
// 按到一半剛好收到新資料（checkHeld，滑鼠、手指、空白鍵）：按住時不重畫、放開後那一下照算；同意類的按鈕內容剛換過就不送、寫一句；那句寬 1000、500 各截一張 held-changed-*.png。
// 原地按兩下（寬 1000、1280、1920、390，checkInPlace）：要按兩下的每一種，用真的滑鼠座標按第一下，按鈕的位置與大小不變、原地第二下還是同一顆；
//   旁邊已經有上一次的字、上一列的框還開著、字最長時也一樣。act.js 的 TWICE 有任何一項沒按到就紅。
// 版面不跑位（寬 1280、390，checkSteady）：〔稍後提醒〕都貼齊右邊；別件進到「等你」時指著的那列（沒指就是畫面裡第一列）不動；
//   沒寫原因按第二下、取消、再按，按鈕不動；開著原因框時收到別件，按鈕與框都不動（後兩樣只在寬 1280）。
// 面板的複製（只在寬 1000，checkPanelCopy）：〔複製路徑〕〔複製原文〕的結果字重畫後還在、不帶到別件。
// 暫停的卡（寬 1000、500，checkPausedCopy）：程式在哪、抓回來那行不撐寬，〔複製給編輯器的 AI〕真的複製到整段；各截一張 paused-*.png。
// 收尾（只在寬 1000，checkWrap）：〔引導討論〕〔討論結果〕複製到什麼、複製不了時怎麼辦、〔合併〕按兩下才送；--foreman 那種把複製到的指令真的拿去跑。
// 試用時找到的畫面錯誤（只在寬 1000，checkFixes）：配對列、左欄與面板各自捲動、按了沒反應的鈕寫得出原因這些，每件一條。
// 試用後的修正（只在寬 1000，checkTryout）：窄條兩個字、點目標只看那個目標、長文排版、示意圖原尺寸、沒配對只寫一次這些，
//   每件一條，每條截一張 tryout-<英文短名>.png。
// 結尾印一行總數；任一項不是 0 就結束碼 1。
//
// 新面板（work.html，寬 845、1200、1920）：另一支 web-check-work.mjs，這裡一起叫。
// 避免再犯（prevent.html，桌機 1280、手機 390）：另一支 web-check-prevent.mjs，也在這裡一起叫，截圖 prevent-*.png。
//   node scripts/web-check.mjs                     全部情境，截圖寫到 target/web-shots/
//   node scripts/web-check.mjs --out <資料夾>       截圖改寫到別處
//   node scripts/web-check.mjs --part 2/3          只跑第 2 份（共 3 份），三份合起來剛好是全部；GitHub 上一台跑一份。怎麼分見 splitChecks
//   node scripts/web-check.mjs --mockups <資料夾>   另把資料夾裡的示意圖各跟實作截圖左右並排，寫到 --out 的資料夾「並排-<組>-<寬>.png」：
//                                                   面板那組（approve、chat、trouble、gaps-panels、gaps-home、planning、review，檔名含「組名-寬度」）、
//                                                   左欄清單那組（檔名結尾「-<清單名>-<寬度>.png」，見 LIST_MOCKUPS）；資料夾裡有哪組的圖就比哪組
//   node scripts/web-check.mjs --url <網址或檔案>   只查那一頁的字級與對比（拿示意圖原稿校算法用）
//   node scripts/web-check.mjs --foreman <執行檔>   改打真的控制程式：起一支（暫存資料檔、隨便挑的埠、假 AI），寬 1000 查橫向捲動、主控台錯誤、
//                                                   安全設定攔截、字級、對比，另查通知與配對走得通；跟假資料比對的那些不跑
//                                                   再走完整條流程：在那份暫存資料檔寫一把鑰匙、打開按鈕，用走流程小表
//                                                   （crates/foreman/tests/fixtures/web-flow/）開一件，從方向確認按到合併頁，每步不重新整理
//                                                   （核准計畫頁改完成條件草稿、勾〔計畫審查通過後直接執行〕，合併頁看逐條結果、改成第 2 版）；
//                                                   再用改版小表（crates/foreman/tests/fixtures/web-upgrade/）連發四版：前三次有拿不準的，在改版報告上
//                                                   選做法、關掉面板再打開、退回一件、〔套用新版〕，第四次全判得出來、不停，等你組出一則系統通知、按〔標示已讀〕；
//                                                   再用答題小表（crates/foreman/tests/fixtures/web-ask/）開一件，假 AI 問兩題：選第一題、
//                                                   同一位置換成第二題、〔再討論〕、再選，10 秒後兩題送出、AI 接回做完；
//                                                   再用對話小表（crates/foreman/tests/fixtures/web-chat/）開一件，AI 做事時在〔對話〕打一句送出：
//                                                   那句下面寫「已送到…」，AI 讀到後重開面板那行不見、看得到 AI 說的話
//                                                   上面這些在走的同時，另外走整關驗收那段（walkStageFour：正式步驟表接 crates/foreman/tests/fixtures/stage-four/ 的劇本，
//                                                   另起一支假 GitHub 的控制程式，按到合併、中途砍控制程式同一埠重起、另一件合併一直回錯後〔再試〕，
//                                                   停在合併時卡上看得到改完的手機、桌機畫面，
//                                                   每個停下等你的地方寬 1000、500 各截一張 stage4-*.png，乙類 25 件結果寫 stage4-乙類25件.md）
//                                                   暫存資料放 /dev/shm（沒有那個資料夾才放系統暫存區），硬碟忙不忙不影響
//                                                   改到畫面、或送資料給畫面的後端時，GitHub 在合併前跑這一種（ci.yml 的 browser (real)），合併後的大檢查與換正式版時 promote 也跑
//                                                   同時走的還有新面板那段（web-check-work-real.mjs，自己另起一支）：從選延後按到自己開始，截圖 work-real-*.png
//   node scripts/web-check.mjs --stage-four <執行檔>  只走整關驗收那段（截圖寫到 --out 或 target/web-shots-real/）
//   node scripts/web-check.mjs --work-real <執行檔>   只走新面板那段
//   node scripts/web-check.mjs --self-test         開 web/tests/pages/bad-contrast.html，五類壞示範都要報得出來；另查請求還沒回來時不再攔、關頁不會讓整支當掉、停時鐘時頁面不會讀到 1970 年
//
// 要 playwright：先找一般 import 找得到的，再找環境變數 FOREMAN_PLAYWRIGHT（playwright 套件資料夾），
// 再找家目錄 npm 快取（~/.npm/_npx/*/node_modules/playwright）裡最新一份。
//
// 這台一次只跑一份（takeTurn）：不管誰叫（編輯器裡的 AI 單獨截圖、checks.sh 的瀏覽器步驟、大檢查、stage.sh promote），
// 開瀏覽器之前先拿 /tmp/foreman-browser.lock（FOREMAN_BROWSER_LOCK 可以換，測試用），前面有人就排隊、每分鐘在 stderr 印前面是誰。
// 不用自己包 scripts/queue.sh。GitHub 上（GITHUB_ACTIONS=true）不排。一份裡面同時開幾個瀏覽器（runTogether）不受這個限制。
// 鎖的先後：本機檢查那把（/tmp/foreman-checks.lock，checks.sh 握著）→ 號碼牌（scripts/ticket.mjs）→ 這把。握著這把的（這支與它起的程式）
// 不准再去拿本機檢查那把，不然兩邊互等。web/tests/web-check-lock.test.mjs 掃 scripts/web-check*.mjs 守這條。
// 號碼牌也是先拿才拿這把：外層（checks.sh、stage.sh promote）已經有牌就直接排這把；單獨跑的先排到這把、放開、拿牌、再排一次，
// 不拿著牌空等前面那份。
import { execFile, execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import { cp, mkdir, readFile, readdir, rm, writeFile } from 'node:fs/promises';
import { closeSync, existsSync, mkdtempSync, openSync, readFileSync, readdirSync, readlinkSync, realpathSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { homedir, tmpdir } from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { promisify } from 'node:util';
import { start, fixtureNames, PAIR_BAD, PAIR_CODE, WEB_ROOT } from './web-dev.mjs';
import { workCheck } from './web-check-work.mjs';
import { preventCheck } from './web-check-prevent.mjs';
import { walkWork } from './web-check-work-real.mjs';
import { LOCAL_ONLY, pressable } from '../web/js/rules.js';
import { CONFIRM_GAP_MS, NEXT_QUESTION_MS, TWICE } from '../web/js/act.js';
import { CHECKING_SAY, stoppedBecause } from '../web/js/text.js';
import { NEEDS_PANEL } from '../web/js/views.js';
import { openedJob } from './job-id.mjs';

const REPO = resolve(dirname(fileURLToPath(import.meta.url)), '..');
// 寬度：已點頭的示意圖量的就是桌機 1000、手機 500（版面在 640 換排法），兩邊各開一次。
// 要多量更窄的手機（例如 360）就加進來；拿掉任一種要先有新的示意圖寬度取代它。
const WIDTHS = [1000, 500];
const HEIGHT = 900;
// 字級下限：使用者定的「字都不小於 14px」（交付規格第 3 節內文 14px），要放寬先改規格。
const MIN_PX = 14;
// 對比下限：WCAG AA 一般字 4.5:1；規格第 1 節規定每段字都照這個，不用大字的 3:1。
const MIN_RATIO = 4.5;
// 不存在的情境名：頁面要寫「拿不到資料」、〔記下〕不畫，按 Enter 也送不出去。
const MISSING = 'no-such-scenario';

function arg(name) {
  const i = process.argv.indexOf(name);
  return i > 0 ? process.argv[i + 1] : undefined;
}

function versionKey(v) {
  return v.split('.').map((n) => Number.parseInt(n, 10) || 0);
}

// 截圖都走這支。機器忙、好幾個瀏覽器同時開時，瀏覽器偶爾回「截不到」，畫面本身沒事：隔半秒再截，最多 3 次。其他錯照丟。
// 2026-12-24 兩種檢查同時起 8 次有 2 次截不到。隔半秒連三次都截不到就不是一時忙，是真的壞了；一輪裡常常要再截才調這兩個數字。
export async function snap(on, opts, gapMs = 500) {
  for (let n = 1; ; n++) {
    try {
      return await on.screenshot(opts);
    } catch (e) {
      if (n === 3 || !String(e?.message).includes('Unable to capture screenshot')) throw e;
      console.error(`截圖失敗，再截一次（${opts?.path ?? '沒存檔'}）`);
      await new Promise((r) => setTimeout(r, gapMs));
    }
  }
}

// 走到一半不再攔請求都走這支：等手上那幾筆回完才收。用 page.unroute 的話，還沒回的那筆之後再回會丟錯，沒人接、整支當掉。
export const stopRoutes = (page) => page.unrouteAll({ behavior: 'wait' });

// 關頁時還在路上的請求會丟錯，沒人接的話整支當掉、後面幾段都看不到：先說好那些錯不管，再關。
export function closeQuietly(page) {
  const close = page.close.bind(page);
  page.close = async (...a) => {
    await page.unrouteAll({ behavior: 'ignoreErrors' }).catch(() => {}); // 瀏覽器已經不在了：不丟錯，免得蓋掉真正的原因
    return close(...a);
  };
  return page;
}

// 被中途砍掉時要收的：每一份是一個暫存資料夾與在裡面跑的程式。
const leftBehind = new Set();
const SIGNALS = { SIGTERM: 143, SIGINT: 130 };

// 收拾全用不必等的寫法：瀏覽器那套工具自己也接這兩個訊號，收完就結束，要等的會做到一半。
// 結束碼一定自己帶：不帶是 0，換版時（stage.sh 的 web_passed）只看結束碼，會當成檢查過了。
function onSignal(name) {
  // 還在排隊：那支 flock 一起收掉，不然它之後拿到鎖、又馬上結束，白白佔一下。
  turn.waiting?.kill('SIGKILL');
  for (const { dir, kids } of leftBehind) {
    killInside(dir, kids);
    try {
      rmSync(dir, { recursive: true, force: true, maxRetries: 5 });
    } catch (e) {
      console.error(`暫存資料夾沒刪乾淨：${dir}（${e.code}）`);
    }
  }
  process.exit(SIGNALS[name]);
}

// 收掉還在暫存資料夾裡跑的程式（被停掉、走完收尾都先叫這支再刪）。
// 控制程式起的工人不是它的子程式，砍不到，控制程式收掉之後還會多活幾秒、往資料夾裡寫，不先收掉，刪到一半撞到 ENOTEMPTY；
// 走流程時叫的那幾支指令（開工作、發布步驟表）也沒有 own。它們的指令列都帶著暫存資料夾，照這個找。沒找到也是結束碼 1，不管。
function killInside(dir, kids) {
  for (const kid of kids) kid.kill('SIGKILL');
  try {
    execFileSync('pkill', ['-KILL', '-f', dir]);
  } catch {}
}

// 開始接停止訊號。這支自己跑時一開始就接（配假資料那種沒有東西要收，結束碼照樣要對）；
// 別支叫 startForeman 時，開暫存資料夾那刻才接：stage-walk.mjs、redteam-run.mjs 也載入這個檔，不能一載入就改掉它們的。
function catchSignals() {
  for (const name of Object.keys(SIGNALS)) if (!process.listeners(name).includes(onSignal)) process.on(name, onSignal);
}

// 開一個暫存資料夾並記下來。
// 回 { dir, own(子程式), drop() }：在裡面跑的程式，指令列沒帶這個資料夾的一定要 own（帶的由 onSignal 照資料夾找），不然資料夾刪掉後它又寫回來；自己收完叫 drop。
export function tempHome(prefix) {
  catchSignals();
  const one = { dir: mkdtempSync(join(tmpdir(), prefix)), kids: new Set() };
  leftBehind.add(one);
  const own = (kid) => {
    one.kids.add(kid);
    kid.once('exit', () => one.kids.delete(kid));
    return kid;
  };
  const drop = async () => {
    killInside(one.dir, one.kids);
    // 先收掉工人之後照理不會再撞；重試只防收掉前最後一筆寫入還沒落地。常常要靠重試才刪得掉，是還有漏收的程式，先查漏收、不加次數。
    // 5 次：Node 每次多等 100 毫秒（100、200…500），合計約 1.5 秒，夠最後一筆寫入落地；要放開只在確認工人都收乾淨、仍偶爾撞到時。
    await rm(one.dir, { recursive: true, force: true, maxRetries: 5 });
    leftBehind.delete(one);
  };
  return { dir: one.dir, own, drop };
}

// ── 這台一次只跑一份（見檔頭）──
// 做法沿用 scripts/queue.sh：會擋住等的 flock（作業系統看得到誰在排）、握著的寫 <鎖檔>.who（pid、dir、what、since 一行一欄）、
// 認握著的看 /proc 的 fdinfo。鎖是這支自己開著的那份檔：flock 子程式鎖的是同一份，它結束後鎖還在這支手上，這支結束時作業系統放開。
// 這支起的瀏覽器、控制程式不會把鎖帶走：node 自己開的檔帶 close-on-exec，從 stage.sh 繼承來的代號 node 也不往下傳
// （兩種 web-check-lock.test.mjs 都驗）。
const BROWSER_LOCK = '/tmp/foreman-browser.lock';
// 自己排滿 2 小時還沒輪到就不帶鎖照樣開始：寧可跟前面那份重疊，也不讓檢查因為排隊變紅、讓人以為畫面壞了。
// 2 小時：前面卡住時 30 分鐘就改排備用位置，正常排到第三、四份也等得到；常常排滿才輪到時先查為什麼一直有人握著，不是拉長。
const GIVE_UP_S = 7200;
// 正在排隊的那支 flock：被停掉時 onSignal 一起收。
const turn = { waiting: null };

const nowS = () => Math.floor(Date.now() / 1000);
const span = (s) => (s >= 3600 ? `${Math.floor(s / 3600)} 小時 ${Math.floor((s % 3600) / 60)} 分鐘` : s >= 60 ? `${Math.floor(s / 60)} 分鐘` : `${s} 秒`);

// 程序 pid 有沒有握著 file（實際路徑）：有開著它、而且系統記它拿到了；還在排隊的不算，不看程式叫什麼名字。
function holds(pid, file) {
  let fds;
  try {
    fds = readdirSync(`/proc/${pid}/fd`);
  } catch {
    return false;
  }
  return fds.some((fd) => {
    try {
      return readlinkSync(`/proc/${pid}/fd/${fd}`) === file && /^lock:/m.test(readFileSync(`/proc/${pid}/fdinfo/${fd}`, 'utf8'));
    } catch {
      return false;
    }
  });
}

// /proc/<pid>/stat 第 3 欄起（第二欄是程式名，裡面可能有空白與括號：從最後一個「) 」之後才切）。讀不到回 null。
function procStat(pid) {
  try {
    const text = readFileSync(`/proc/${pid}/stat`, 'utf8');
    return text.slice(text.lastIndexOf(') ') + 2).split(' ');
  } catch {
    return null;
  }
}

function readWho(file) {
  try {
    const lines = readFileSync(`${file}.who`, 'utf8').split('\n').filter((l) => l.includes('='));
    return Object.fromEntries(lines.map((l) => [l.slice(0, l.indexOf('=')), l.slice(l.indexOf('=') + 1)]));
  } catch {
    return {};
  }
}

// 握著的是哪一支：取最上層那支（它的上一層沒握著）。stage.sh 換版時 bash 與它起的兩份 node 都握著，要認成 bash。沒人握著回 null。
// 不看 /proc/locks 的程序編號：那是拿鎖時起的 flock，早就結束了。
function holder(file) {
  const top = (pid) => holds(pid, file) && !holds(procStat(pid)?.[1], file);
  const { pid } = readWho(file);
  if (/^\d+$/.test(pid ?? '') && top(pid)) return pid;
  let procs = [];
  try {
    procs = readdirSync('/proc').filter((p) => /^\d+$/.test(p));
  } catch {}
  return procs.find(top) ?? null;
}

// 握了幾秒：.who 寫的正是握著的那支才算得出；對不上回 null。
function heldFor(pid, file) {
  const who = readWho(file);
  // 時鐘往回調過時 since 會在未來：當成剛拿到，不印負的。
  return pid && who.pid === pid && /^\d+$/.test(who.since ?? '') ? Math.max(0, nowS() - Number(who.since)) : null;
}

// 一行說明握著的那支：.who 對得上寫它在哪份工作樹、是什麼、握了多久；對不上寫程序編號、資料夾、程序跑了多久。
function describe(pid, file) {
  if (!pid) return '看不出是哪一支（可能剛放開）';
  const held = heldFor(pid, file);
  if (held !== null) {
    const who = readWho(file);
    return `程序 ${pid}（${basename(who.dir ?? '') || '看不到資料夾'} 那份工作樹），${who.what || '看不出在跑什麼'}，握了 ${span(held)}`;
  }
  let dir = '';
  let ran = '';
  try {
    dir = readlinkSync(`/proc/${pid}/cwd`);
    // 第 22 欄：開機後第幾個時脈開始跑，Linux 一秒 100 個。
    const up = Number(readFileSync('/proc/uptime', 'utf8').split(' ')[0]);
    const started = Number(procStat(pid)?.[19]) / 100;
    if (Number.isFinite(up) && Number.isFinite(started)) ran = `，跑了 ${span(Math.max(0, Math.floor(up - started)))}`;
  } catch {}
  return `程序 ${pid}（${dir || '看不到資料夾'}）${ran}`;
}

// 先寫暫存檔再換上去，讀的人不會讀到寫一半的。寫不成不算錯，排隊的人只是少看到幾個字。
function writeWho(file) {
  const tmp = `${file}.who.${process.pid}`;
  const what = ['node', 'scripts/web-check.mjs', ...process.argv.slice(2)].join(' ').replaceAll('\n', ' ');
  try {
    writeFileSync(tmp, `pid=${process.pid}\ndir=${process.cwd()}\nwhat=${what}\nsince=${nowS()}\n`);
    renameSync(tmp, `${file}.who`);
  } catch {
    rmSync(tmp, { force: true });
  }
}

// 起一支 flock 鎖代號 fd 那份檔。回 0 拿到、1 沒拿到（-n 有人握著，或 -w 等滿），其他數字是 flock 的結束碼；
// 'missing'：flock 跑不起來；'SIGTERM' 這類：flock 被外面停掉。
function flock(fd, args) {
  return new Promise((done) => {
    const kid = spawn('flock', [...args, '3'], { stdio: ['ignore', 'ignore', 'inherit', fd] });
    turn.waiting = kid;
    const end = (code) => {
      turn.waiting = null;
      done(code);
    };
    kid.once('error', () => end('missing'));
    kid.once('exit', (code, signal) => end(code ?? signal));
  });
}

// 自己或往上哪一層已經握著（外面用 `flock <鎖檔> node scripts/web-check.mjs` 包起來、stage.sh promote 起的兩份）：
// 不再拿，不然會排自己。stage.sh 那種隔著 & 起的 node 也繼承了代號，這裡就認得；FOREMAN_BROWSER_HELD_BY 是多一道。
function heldAbove(file) {
  for (let pid = String(process.pid); pid && pid !== '0'; pid = procStat(pid)?.[1]) if (holds(pid, file)) return true;
  return false;
}

// 開鎖檔，回 { fd, file（實際路徑）}；開不了回 null 並印原因。
function openLock(file) {
  try {
    const fd = openSync(file, 'a');
    return { fd, file: realpathSync(file) };
  } catch (e) {
    console.error(`截圖檢查排隊出錯，直接跑：開不了鎖檔 ${file}（${e.code}）`);
    return null;
  }
}

// 輪到這一份才回；拿到的鎖留在這支手上到結束。出錯（開不了鎖檔、沒有 flock）印一行照樣跑，不當掉、不空轉。
// 前面那份握超過 FOREMAN_BROWSER_STUCK 秒（1800）多半卡住了：改排備用位置 <鎖檔>.over，拿到就跑。看的是前面握了多久、
// 不是自己等了多久：卡住時後面來的不用各等 30 分鐘，也不會全部一起衝（第二份拿備用位置，第三份照樣等）。
// 正常一份最多約 10 分鐘，30 分鐘是三倍。FOREMAN_BROWSER_TICK（60）是幾秒印一次前面是誰，只給測試縮短。
export async function takeTurn() {
  const env = process.env;
  if (env.GITHUB_ACTIONS === 'true') return;
  catchSignals();
  // 正常一份最多約 10 分鐘，30 分鐘是三倍；正常的一份常跑超過 15 分鐘時跟著放寬，不然會被誤認成卡住。
  const stuckS = Number(env.FOREMAN_BROWSER_STUCK) || 1800;
  const tickS = Number(env.FOREMAN_BROWSER_TICK) || 60;
  let lock = openLock(resolve(env.FOREMAN_BROWSER_LOCK || BROWSER_LOCK));
  if (!lock) return;
  // 外面已經握著（stage.sh promote 替兩份先拿）：只認真的握著的那支，寫一個沒握著的編號照樣排。
  const by = env.FOREMAN_BROWSER_HELD_BY ?? '';
  if (heldAbove(lock.file) || (/^\d+$/.test(by) && holds(by, lock.file))) {
    closeSync(lock.fd);
    return;
  }
  const say = (text) => console.error(text);
  const start = nowS();
  let over = false;
  let said = false;
  // 排到截圖鎖（握在 lock.fd 上）回 true；出錯、排滿不等了回 false（不帶鎖照樣跑）。
  const queue = async () => {
    for (let code = await flock(lock.fd, ['-n']); code !== 0; ) {
      if (code !== 1) {
        const why = code === 'missing' ? '找不到 flock 指令' : typeof code === 'string' ? `排隊那支 flock 被停掉（${code}）` : `flock 結束碼 ${code}`;
        say(`截圖檢查排隊出錯，直接跑：${why}`);
        closeSync(lock.fd);
        return false;
      }
      const pid = holder(lock.file);
      const held = over ? null : heldFor(pid, lock.file);
      if (held !== null && held > stuckS) {
        say(`前面那份已經握了 ${span(held)}，多半卡住了：${describe(pid, lock.file)}；改排備用位置，拿到就開始（會跟卡住那份同時用處理器）`);
        closeSync(lock.fd);
        lock = openLock(`${lock.file}.over`);
        if (!lock) return false;
        over = true;
        code = await flock(lock.fd, ['-n']);
        continue;
      }
      const waited = nowS() - start;
      if (!said) {
        say(over ? '備用位置也有人在用，輪到就開始' : '截圖檢查排隊：這台一次只跑一份真瀏覽器檢查，前面有一份在跑，輪到就開始');
        say(`  在跑的：${describe(pid, lock.file)}`);
        said = true;
      } else say(`  排了 ${span(waited)}；在跑的：${describe(pid, lock.file)}`);
      if (waited >= GIVE_UP_S) {
        say(`排了 ${span(waited)} 還沒輪到，不等了、照樣開始（會跟前面那份同時用處理器）`);
        closeSync(lock.fd);
        return false;
      }
      code = await flock(lock.fd, ['-w', String(Math.min(tickS, GIVE_UP_S - waited))]);
    }
    return true;
  };
  // 號碼牌（scripts/ticket.mjs，這台同時最多幾件重活）：先拿牌再拿截圖鎖（先後見檔頭）。外層已經有牌（checks.sh、stage.sh promote）
  // 就不用拿。要拿的話先照上面排到截圖鎖、馬上放開、拿牌、再排一次：不拿著牌空等前面那份截圖。號碼牌程式載入不了或出錯都照跑。
  let ticket = null;
  try {
    ticket = await import('./ticket.mjs');
    if (!ticket.needed(process.pid)) ticket = null;
  } catch (err) {
    say(`號碼牌出錯，這次直接跑（${err.message}）`);
    ticket = null;
  }
  if (ticket) {
    if (!(await queue())) return;
    await flock(lock.fd, ['-u']);
    await ticket.take({ forPid: process.pid, what: 'web-check' });
  }
  if (!(await queue())) return;
  if (said || over) say(`輪到這一份（排了 ${span(nowS() - start)}）`);
  writeWho(lock.file);
}

// 子程式還在不在：被砍掉的 exitCode 是 null、signalCode 才有值，兩個都空才是還活著。
const alive = (child) => child.exitCode === null && child.signalCode === null;

export async function loadPlaywright() {
  try {
    return await import('playwright');
  } catch {}
  const dirs = [];
  if (process.env.FOREMAN_PLAYWRIGHT) dirs.push(process.env.FOREMAN_PLAYWRIGHT);
  const npx = join(homedir(), '.npm', '_npx');
  if (existsSync(npx)) {
    const found = [];
    for (const d of await readdir(npx)) {
      const pkg = join(npx, d, 'node_modules', 'playwright');
      if (!existsSync(join(pkg, 'package.json'))) continue;
      const { version } = JSON.parse(await readFile(join(pkg, 'package.json'), 'utf8'));
      found.push({ pkg, key: versionKey(version) });
    }
    found.sort((a, b) => {
      for (let i = 0; i < 3; i++) if (a.key[i] !== b.key[i]) return b.key[i] - a.key[i];
      return 0;
    });
    dirs.push(...found.map((f) => f.pkg));
  }
  for (const d of dirs) {
    try {
      return await import(pathToFileURL(join(d, 'index.mjs')).href);
    } catch {}
  }
  console.error('找不到 playwright。裝法：npx -y playwright@latest install chromium（會放進家目錄 npm 快取，這支會自己找到）；');
  console.error('或把 playwright 套件資料夾放在環境變數 FOREMAN_PLAYWRIGHT。');
  process.exit(2);
}

// 在頁面裡跑：找出每個看得到的字，量字級與它對實際背景的對比。
// 背景照 WCAG 的算法：從最外層往內把每一層背景色（含半透明）疊起來，字色有透明度也疊上去。
function measureInPage({ minPx, minRatio }) {
  const parse = (c) => {
    const m = c.match(/^rgba?\(([\d.]+),\s*([\d.]+),\s*([\d.]+)(?:,\s*([\d.]+))?\)$/);
    return m ? [Number(m[1]), Number(m[2]), Number(m[3]), m[4] === undefined ? 1 : Number(m[4])] : null;
  };
  const over = (top, under) => {
    const a = top[3];
    return [0, 1, 2].map((i) => top[i] * a + under[i] * (1 - a)).concat(1);
  };
  const lum = (c) => {
    const ch = c.slice(0, 3).map((v) => {
      const s = v / 255;
      return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * ch[0] + 0.7152 * ch[1] + 0.0722 * ch[2];
  };
  const ratio = (a, b) => {
    const [hi, lo] = [lum(a), lum(b)].sort((x, y) => y - x);
    return (hi + 0.05) / (lo + 0.05);
  };
  const background = (el) => {
    const layers = [];
    for (let n = el; n; n = n.parentElement) layers.push(getComputedStyle(n).backgroundColor);
    let bg = [255, 255, 255, 1];
    for (const c of layers.reverse()) {
      const p = parse(c);
      if (p && p[3] > 0) bg = over(p, bg);
    }
    return bg;
  };
  const visible = (el) => {
    if (!el.getClientRects().length) return false;
    const r = el.getBoundingClientRect();
    if (r.width === 0 || r.height === 0) return false;
    for (let n = el; n; n = n.parentElement) {
      const s = getComputedStyle(n);
      if (s.visibility === 'hidden' || Number(s.opacity) === 0) return false;
    }
    return true;
  };
  const findings = [];
  let checked = 0;
  for (const el of document.body.querySelectorAll('*')) {
    if (el.closest('svg, script, style, title')) continue;
    let text = '';
    let colorText;
    if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) {
      text = el.value || el.placeholder;
      colorText = el.value ? getComputedStyle(el).color : getComputedStyle(el, '::placeholder').color;
    } else if (el instanceof HTMLSelectElement) {
      // 下拉收著時 option 沒有版面位置，量 select 自己：字是選中那項、字色是 select 的字色。
      text = el.selectedOptions[0]?.textContent ?? '';
      colorText = getComputedStyle(el).color;
    } else if (el instanceof HTMLOptionElement) {
      continue;
    } else {
      for (const n of el.childNodes) if (n.nodeType === Node.TEXT_NODE) text += n.textContent;
      colorText = getComputedStyle(el).color;
    }
    text = text.trim();
    if (!text || !visible(el)) continue;
    checked++;
    const where = el.closest('[data-expect]')?.dataset.expect ?? null;
    const label = `${el.tagName.toLowerCase()}${el.id ? '#' + el.id : ''}「${text.slice(0, 24)}」`;
    const px = Number.parseFloat(getComputedStyle(el).fontSize);
    if (px < minPx) findings.push({ type: 'small', where, label, detail: `${px}px` });
    const fg = parse(colorText);
    if (!fg) {
      findings.push({ type: 'contrast', where, label, detail: `看不懂的字色 ${colorText}` });
      continue;
    }
    const bg = background(el);
    const r = ratio(over(fg, bg), bg);
    if (r < minRatio) findings.push({ type: 'contrast', where, label, detail: `${r.toFixed(2)}:1` });
  }
  return { findings, checked };
}

// 要停住頁面時鐘的頁：打開網址之前先裝好（openPage 帶 clock: true），之後只用 setClock 改時間。
// 頁面開著才第一次停的話，Playwright 分兩步做，中間頁面讀到的是 1970 年；剛好在那時重抓整包，畫面上的「現在」就差了 56 年，
// 之後再重抓一次又跳回來，跟著時間走的字換了長短、按鈕跟著移。GitHub 上 2026-12-31 紅過一次。
const clocked = new WeakSet();
export async function setClock(page, ms) {
  if (!clocked.has(page)) throw new Error('要停時鐘的頁，openPage 要帶 clock: true');
  await page.clock.setFixedTime(ms);
}

// expectNet：這一頁故意讓請求失敗（中斷送出、要不存在的面板），瀏覽器自己印的「Failed to load resource」不算主控台錯誤。
// before：開網址之前要先裝的（攔請求、換掉頁面裡的東西）。
// clock：這一頁之後要停時鐘，先裝好假時鐘；時間照常走，用 setClock 才會停。
export async function openPage(browser, width, url, { expectNet = false, touch = false, clock = false, before = async () => {} } = {}) {
  const page = closeQuietly(await browser.newPage({ viewport: { width, height: HEIGHT }, hasTouch: touch }));
  const consoleErrors = [];
  page.on('console', (m) => m.type() === 'error' && !(expectNet && m.text().startsWith('Failed to load resource')) && consoleErrors.push(m.text()));
  page.on('pageerror', (e) => consoleErrors.push(String(e)));
  // 數假後端收到幾次按鈕送出：「停用的不送」「按一下不送、按兩下送一次」都靠這個數，不看畫面上的字。
  // page.route 攔下、中斷的也算（request 在攔之前就發出）。
  // 打開每日整理自動送的「看過」不算：不是人按的，什麼時候送看內容什麼時候拿到。
  const presses = { n: 0 };
  page.on('request', (r) => {
    if (r.method() === 'POST' && new URL(r.url()).pathname.endsWith('/api/press') && r.postDataJSON()?.action !== 'digest_seen') presses.n++;
  });
  await page.addInitScript(() => {
    window.__cspHits = [];
    document.addEventListener('securitypolicyviolation', (e) => window.__cspHits.push(`${e.violatedDirective} ${e.blockedURI}`));
  });
  if (clock) {
    await page.clock.install();
    clocked.add(page);
  }
  await before(page);
  await page.goto(url, { waitUntil: 'load' });
  return { page, consoleErrors, presses };
}

// 要按兩下的鈕：第一下之後要隔 CONFIRM_GAP_MS 才算第二下，多等 0.1 秒再按。
const gap = (page) => page.waitForTimeout(CONFIRM_GAP_MS + 100);
// 頁面畫好：平常不到 1 秒。這裡只防卡死，電腦忙時超過 5 秒的有過；打開多慢另外量，不靠這個數字抓；常常等滿還紅，先看畫面是不是真的壞了，不再放寬。
const waitReady = (page) => page.waitForSelector('body[data-ready="yes"]', { timeout: 20_000 }).then(() => true, () => false);
// 平常 1 秒內就到、只有機器很忙才慢的回應，最多等這麼久：這幾處驗的是回來之後對不對，不驗多快。
// 量過回應慢 5 秒的都等得到；常常等滿還紅才放寬，畫面真的變慢要另外量，不靠這個數字抓。
const SLOW_MS = 10_000;
// 電腦很忙時本機假後端的連線偶爾被切：重試一次，還是不行就放掉這個請求、回 null。
// 沒接住的話整支檢查當掉。放掉的不能靠那一項自己紅（有些頁故意不算主控台錯誤，會默默變綠）：網址記進 dropped，結尾整支算錯。
const dropped = [];
export const refetch = async (r, into = dropped) => {
  try {
    return await r.fetch({ maxRetries: 1 }); // 只在連線被切時重試
  } catch (e) {
    if (!/Failed after/.test(e.message)) throw e;
    into.push(r.request().url());
    await r.abort().catch(() => {});
    return null;
  }
};
// 放掉的每一筆印一行，前面空兩格：換正式版時 stage.sh 只印這樣開頭的原因。要在 throwFailed 之前叫：別的段同時丟錯時，才看得到是連線斷了。
const sayDropped = () => {
  for (const url of dropped) console.log(`  連線斷了兩次，沒查到：${url}`);
};
// 整支算不算過：每一項的對不上都是 0，而且沒有放掉的請求。
export const allClear = (counts, lost = dropped) => Object.values(counts).every((n) => n === 0) && lost.length === 0;
// 等一個選擇器出現：出現回 true，逾時回 false（逾時就是對不上，由呼叫端寫原因）。
const appear = (page, sel, timeout = 3000) => page.waitForSelector(sel, { timeout, state: 'attached' }).then(() => true, () => false);

export async function measure(page, minPx = MIN_PX) {
  const hscroll = await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth);
  const csp = await page.evaluate(() => window.__cspHits ?? []);
  const { findings, checked } = await page.evaluate(measureInPage, { minPx, minRatio: MIN_RATIO });
  return { hscroll, csp, findings, checked };
}

// 頁頂該長什麼樣：從假資料原文算。系統橫條與連線、配對自己算，不經過畫面的 text.js；
// 〔記下〕能不能按照計畫直接用畫面同一支 rules.js（那支的四個條件另有 rules.test.mjs 逐一拿掉驗）。
function expectedTop(fx) {
  const s = fx.snapshot;
  const sys = [];
  const stalled = fx.transport === 'up' && 'stalled_since' in s;
  if (fx.transport !== 'up') sys.push('stale');
  if (stalled) sys.push('stalled');
  if (s.buttons_open !== true) sys.push('buttons_off');
  if (s.upgrade_raw !== null) sys.push('upgrade');
  for (const _ of s.health) sys.push('health');
  const b01 = pressable({ up: fx.transport === 'up', snapshot: s, button: s.buttons.B01 });
  const staleMin = Math.max(0, Math.floor((fx.now - s.at) / 60000));
  // 沒配對、連不上：記一句的輸入框一起停用，原因寫在框裡（頁頂那條說過一次，旁邊不再寫）。
  // 整包沒有 notes 那欄＝後端還沒接上：〔記下〕照樣畫、停用，旁邊寫「還沒接上」，框裡不寫別的原因。
  const wired = 'notes' in s;
  const locked = wired && b01 && !b01.can && (b01.why === 'unpaired' || b01.why === 'offline') ? b01.why : null;
  return {
    conn: fx.transport === 'up' ? 'ok' : 'unstable',
    connText: fx.transport !== 'up' ? '連線中斷' : stalled ? '系統沒有回應' : '連線正常',
    paired: s.paired === true ? 'yes' : 'no',
    sys,
    wired,
    b01: !wired ? 'off' : b01 === null ? 'none' : b01.can ? 'on' : 'off',
    staleText: fx.transport !== 'up' && staleMin < 60 ? `（${staleMin} 分鐘前）` : null,
    capLocked: locked,
    // 頁頂那條只寫一次：連不上寫在 stale 橫條、沒配對（按鈕開著）寫在配對那條。
    lockedAt: fx.transport !== 'up' ? 'stale' : s.paired !== true && s.buttons_open === true ? 'pair' : null,
  };
}

// 連不上、沒配對時頁頂那條補的那句（畫面 text.js 的 LOCKED_TEXT；這裡照規格原句另寫一份，不 import）。
const LOCKED_SAY = '變更類按鈕暫時停用，仍可檢視內容。';
const CAP_LOCKED = { unpaired: '尚未配對，暫時無法記錄', offline: '連線中斷，暫時無法記錄' };

async function shownTop(page, presses) {
  // 先讀狀態再按 Enter：〔記下〕能按時按了會送出、處理中暫時停用，按完再讀就讀成停用。
  const got = await page.evaluate(() => {
    const btn = document.getElementById('cap-btn');
    const stale = document.querySelector('[data-sys="stale"]');
    return {
      conn: document.getElementById('conn').dataset.conn,
      connText: document.getElementById('conn-text').textContent,
      paired: document.getElementById('pair').dataset.paired,
      sys: [...document.querySelectorAll('[data-sys]')].map((e) => e.dataset.sys),
      b01: btn.hidden ? 'none' : btn.disabled ? 'off' : 'on',
      staleText: stale ? stale.textContent : null,
      capDisabled: document.getElementById('cap-text').disabled,
      capHolder: document.getElementById('cap-text').placeholder,
      capRes: document.getElementById('cap-res').textContent,
      capTitle: btn.getAttribute('title'),
      pairText: document.querySelector('#pairbar [data-pair="strip"]')?.textContent ?? null,
    };
  });
  // 在輸入框按 Enter，數假後端收到幾次 api/press：停用或沒畫要是 0，能按要是 1。
  // 輸入框停用時打不進字：改成硬把字塞進去再按 Enter（照樣不該送出），數法不變。
  const before = presses.n;
  if (got.capDisabled) {
    await page.evaluate(() => {
      const box = document.getElementById('cap-text');
      box.value = '測一句';
      document.getElementById('cap').requestSubmit();
    });
  } else {
    await page.fill('#cap-text', '測一句');
    await page.press('#cap-text', 'Enter');
  }
  await page.waitForTimeout(150);
  got.sent = presses.n - before;
  // 送出去了就等它回來，後面的檢查才不會碰上重畫到一半。
  if (got.sent) await page.waitForFunction(() => !document.getElementById('cap-btn').disabled, null, { timeout: 3000 }).catch(() => {});
  return got;
}

function compareTop(want, got) {
  const bad = [];
  for (const k of ['conn', 'connText', 'paired', 'b01']) if (want[k] !== got[k]) bad.push(`${k} 該是 ${want[k]}，畫面是 ${got[k]}`);
  if (want.sys.join(',') !== got.sys.join(',')) bad.push(`系統橫條該是 [${want.sys}]，畫面是 [${got.sys}]`);
  if (want.staleText && !got.staleText?.includes(want.staleText)) bad.push(`系統橫條該有「${want.staleText}」，畫面是「${got.staleText}」`);
  if (got.b01 !== 'on' && got.sent !== 0) bad.push(`〔記下〕停用或沒畫，按 Enter 卻送出去 ${got.sent} 次`);
  if (got.b01 === 'on' && got.sent !== 1) bad.push(`〔記下〕能按，按 Enter 送出 ${got.sent} 次，該是 1 次`);
  const lock = want.capLocked ?? null;
  const off = !!lock || want.wired === false;
  if (want.wired === false && got.capRes !== '尚未支援') bad.push(`後端尚未支援記下：〔記下〕旁邊該寫「尚未支援」，畫面寫「${got.capRes}」`);
  if (got.capDisabled !== off) bad.push(`記一句的輸入框該${off ? '停用' : '能打字'}，畫面${got.capDisabled ? '停用' : '能打字'}`);
  if (lock && got.capHolder !== CAP_LOCKED[lock]) bad.push(`記一句的輸入框停用時框裡該寫「${CAP_LOCKED[lock]}」，畫面是「${got.capHolder}」`);
  if (lock && got.capRes.trim() !== '') bad.push(`記一句停用（${lock}）時〔記下〕旁邊不該再寫原因，畫面寫「${got.capRes}」`);
  if (lock && !got.capTitle) bad.push(`記一句停用（${lock}）時〔記下〕滑過該看得到原因（title），畫面沒有`);
  const lockedAt = want.lockedAt ?? null;
  if (lockedAt === 'stale' && !got.staleText?.includes(LOCKED_SAY)) bad.push(`連不上時系統橫條該有「${LOCKED_SAY}」，畫面是「${got.staleText}」`);
  if (lockedAt === 'pair' && !got.pairText?.includes(`尚未配對。${LOCKED_SAY}`.replace('。', '。 '))) bad.push(`沒配對時頁頂那條該寫「尚未配對。${LOCKED_SAY}」，畫面是「${got.pairText}」`);
  if (lockedAt !== 'pair' && got.pairText !== null) bad.push(`不是沒配對（或網頁按鈕未啟用）卻畫了配對那條「${got.pairText}」`);
  return bad;
}

// 等你組由上到下的類別順序：自己從格式說明 `you.kind` 表讀，不 import 畫面的 board.js。
async function kindOrderFromDoc() {
  const doc = await readFile(join(WEB_ROOT, 'format', 'README.md'), 'utf8');
  const sec = doc.split('**`you.kind` 等你的哪一類**')[1]?.split('\n\n')[1] ?? '';
  const codes = [...sec.matchAll(/^\| `([a-z_]+)` \|/gm)].map((m) => m[1]);
  if (codes.length < 14) throw new Error(`格式說明的 you.kind 表只讀到 ${codes.length} 個代號`);
  return codes;
}

const FIVE = ['undecided', 'later', 'paused', 'done', 'dropped'];
const unreadable = (j) => j.state === 'failed' && j.you?.kind === 'unreadable';
// 左欄五個去處各列哪幾件：「做完」除了去處是做完的，還有本週已做完、還沒收工的（清單最上面那段，件數也算）。
const placeJobs = (s, p) => s.jobs.filter((j) => j.place === p || (p === 'done' && j.place === 'this_week' && j.state === 'finished'));

// 左欄與總表該長什麼樣：只讀假資料原文，不經過畫面的 board.js。
function expectedBoard(fx) {
  const s = fx.snapshot;
  const should = new Set(s.jobs.filter((j) => j.place === 'this_week' || j.place === 'undecided' || unreadable(j)).map((j) => j.id));
  const waiting = new Set(s.jobs.filter((j) => (j.place === 'this_week' && ['needs_you', 'failed'].includes(j.state)) || unreadable(j)).map((j) => j.id));
  // 沒有所屬工作、還沒看的系統通知也排進等你組（格式說明「等你組」那段）。
  const notes = (s.reports ?? []).filter((r) => r && r.job === null && r.seen === false).length;
  // 收尾裡要你的：後端說要你，而且沒變成工作、放棄了，或那件在等你組。已經在等你組的那幾件只搬到上面，不多算。
  const inWrap = new Set();
  let talkOnly = 0;
  for (const l of (s.wrap_up?.blocks ?? []).flatMap((b) => b.items).filter((x) => x.you)) {
    if (waiting.has(l.job?.id)) inWrap.add(l.job.id);
    else if (!l.job || s.jobs.find((j) => j.id === l.job.id)?.place === 'dropped') talkOnly++;
  }
  const rows = waiting.size + s.revisions.length + notes;
  const tab = rows + talkOnly;
  const count = s.jobs.filter((j) => j.place === 'this_week' || unreadable(j)).length;
  const fresh = (j) => {
    const marks = [j.seen_at, s.last_seen_all_at].filter((v) => v !== null && v !== undefined);
    return marks.length === 0 || j.changed_at > Math.max(...marks);
  };
  // 黃點照舊只看去處本身（本週做完的那幾件在總表上看得到，不算左欄的新東西）。
  const places = Object.fromEntries(FIVE.map((p) => [p, { n: placeJobs(s, p).length, dot: s.jobs.some((j) => j.place === p && fresh(j)) }]));
  // 等你組每一列該標的類別：讀不出來就是 unreadable；格式說明表裡沒有的（或 revision）照 other。
  const kindOf = new Map([...waiting].map((id) => {
    const j = s.jobs.find((x) => x.id === id);
    const k = unreadable(j) ? 'unreadable' : j.you?.kind;
    return [id, k];
  }));
  return {
    kindOf, waitingRows: rows - inWrap.size, wrap: s.wrap_up ? { jobs: [...inWrap], you: inWrap.size + talkOnly } : null,
    should, revs: s.revisions.length, notes, title: tab ? `${tab} 件需要處理 · now` : 'now', count: `${count} 件`, places,
    // 〔選單〕黃點：五個去處、記下的事、檢討與試行、回報、每日整理、考題有新的，或今天該做週規劃、週回顧。
    menuDot: FIVE.some((p) => places[p].dot) || (s.notes ?? []).some((n) => n.at > (s.last_seen_all_at ?? -Infinity))
      || (s.checks ?? []).some((c) => c.since > (s.last_seen_all_at ?? -Infinity)) || Object.values(expectedListDots(s)).some(Boolean) || ['plan', 'review'].includes(s.week?.nudge),
    mode: s.mode,
    // 回顧中預設攤開的做完組：收在本週指揮線攤開處的子工作不算（要按〔展開子工作〕）。
    finished: s.jobs.filter((j) => j.place === 'this_week' && j.state === 'finished' && !(j.parent && s.jobs.some((p) => p.id === j.parent.id && p.place === 'this_week'))).map((j) => j.id),
  };
}

// 數畫面上每件 data-job 出現幾次、data-rev 幾個，跟該出現的比。
async function countBoard(page, want, label) {
  const got = await page.evaluate(() => ({
    jobs: [...document.querySelectorAll('#board [data-job]')].map((e) => Number(e.dataset.job)),
    revs: document.querySelectorAll('#board [data-rev]').length,
    notes: document.querySelectorAll('#board [data-report]').length,
  }));
  const bad = [];
  const times = new Map();
  for (const id of got.jobs) times.set(id, (times.get(id) ?? 0) + 1);
  for (const id of want.should) if (times.get(id) !== 1) bad.push(`${label}：#${id} 出現 ${times.get(id) ?? 0} 次，該是 1 次`);
  for (const [id, n] of times) if (!want.should.has(id)) bad.push(`${label}：#${id} 不該出現，出現 ${n} 次`);
  seen.jobs += got.jobs.length;
  if (got.revs !== want.revs) bad.push(`${label}：改版報告 ${got.revs} 份，該是 ${want.revs} 份`);
  if (got.notes !== want.notes) bad.push(`${label}：系統通知 ${got.notes} 則，該是 ${want.notes} 則`);
  return bad;
}

// 剛打開時：分頁標題、總表件數、左欄件數與黃點、〔選單〕黃點、等你組順序、模式標示。
// 各項比了幾筆，印在結尾那行：數字是 0 就代表那項檢查空轉。
// 「這一份情境有沒有比到」不能拿它的前後差來看：好幾份同時跑，別份比到的也會加進來。要看單獨一份的，像 week、pick 那樣各份自己數再加進來。
const seen = { work: 0, drawn: '沒量到', lists: 0, listJumps: 0, listPresses: 0, menu: 0, week: 0, pick: 0, youRows: 0, jobs: 0, buttons: 0, panels: 0, panelButtons: 0, panelCats: new Set(), replies: 0, replyKinds: new Set(), typing: 0, held: 0, placed: 0, placedOf: '' };

async function checkFresh(page, want, width, order) {
  const got = await page.evaluate(() => ({
    title: document.title,
    count: document.querySelector('#board .bh .n')?.textContent ?? null,
    places: Object.fromEntries([...document.querySelectorAll('#side [data-place]')].map((e) => [e.dataset.place, { n: e.querySelector('.n').textContent, dot: !!e.querySelector('.dot') }])),
    menuDot: !!document.querySelector('#menu .dot'),
    kinds: [...document.querySelectorAll('[data-group="you"] > [data-kind]')].map((e) => e.dataset.kind),
    youRows: [...document.querySelectorAll('[data-group="you"] > [data-job], [data-group="you"] > [data-rev], [data-group="you"] > [data-report]')].map((e) => ({ job: e.dataset.job ?? null, note: e.dataset.report ?? null, kind: e.dataset.kind ?? null })),
    modeEntry: document.querySelector('#side [data-mode]')?.dataset.mode ?? null,
    modeSum: !!document.querySelector('[data-sum="mode"]'),
    wrapJobs: [...document.querySelectorAll('#wrap [data-job]')].map((e) => Number(e.dataset.job)),
    wrapHead: document.querySelector('[data-wrap="blocks"] .gh .n')?.textContent ?? '',
    jobs: [...document.querySelectorAll('#board [data-job]')].map((e) => Number(e.dataset.job)),
  }));
  const bad = [];
  if (got.title !== want.title) bad.push(`分頁標題是「${got.title}」，該是「${want.title}」`);
  if (got.count !== want.count) bad.push(`總表件數是「${got.count}」，該是「${want.count}」`);
  if (width >= 1000) {
    for (const p of FIVE) {
      const g = got.places[p];
      if (!g) bad.push(`左欄沒有「${p}」`);
      else if (g.n !== String(want.places[p].n) || g.dot !== want.places[p].dot) bad.push(`左欄「${p}」是 ${g.n}${g.dot ? '＋黃點' : ''}，該是 ${want.places[p].n}${want.places[p].dot ? '＋黃點' : ''}`);
    }
  } else if (got.menuDot !== want.menuDot) {
    bad.push(`〔選單〕黃點${got.menuDot ? '有' : '沒有'}，該${want.menuDot ? '有' : '沒有'}`);
  }
  // 等你組：列數要對（不然拿掉標記也會空過）、每列標的類別要等於原文、由上到下不倒退。
  if (got.youRows.length !== want.waitingRows) bad.push(`等你組有 ${got.youRows.length} 列，該是 ${want.waitingRows} 列`);
  for (const r of got.youRows) {
    const raw = r.job === null ? 'revision' : want.kindOf.get(Number(r.job));
    // 工作的 you.kind 寫 revision（格式外）也算 other：revision 只給改版報告那列用；系統通知是看回報。
    const wantKind = r.note !== null ? 'report' : r.job === null ? 'revision' : order.includes(raw) && raw !== 'revision' ? raw : 'other';
    const who = r.note !== null ? `系統通知 ${r.note}` : r.job === null ? '改版報告' : `#${r.job}`;
    if (r.kind !== wantKind) bad.push(`等你組 ${who} 標成 ${r.kind}，原文是 ${wantKind}`);
  }
  // 收尾：要你的工作剛好搬上去那幾件，表頭的件數照原文算；沒有這欄就沒有這區。
  if (got.wrapJobs.sort().join() !== (want.wrap?.jobs ?? []).sort().join()) bad.push(`收尾列了工作 [${got.wrapJobs}]，該是 [${want.wrap?.jobs ?? []}]`);
  if (want.wrap?.you && !got.wrapHead.endsWith(`共 ${want.wrap.you} 件需要處理`)) bad.push(`收尾表頭是「${got.wrapHead}」，該是共 ${want.wrap.you} 件需要處理`);
  const rank = got.kinds.map((k) => order.indexOf(k));
  for (let i = 0; i < rank.length; i++) {
    if (rank[i] < 0) bad.push(`等你組第 ${i + 1} 列的類別 ${got.kinds[i]} 不在格式說明的表裡`);
    else if (i > 0 && rank[i] < rank[i - 1]) bad.push(`等你組第 ${i + 1} 列是 ${got.kinds[i]}，排在 ${got.kinds[i - 1]} 後面不對`);
  }
  seen.youRows += got.youRows.length;
  const inMode = want.mode === 'planning' || want.mode === 'review';
  if (inMode && (got.modeEntry !== want.mode || !got.modeSum)) bad.push(`${want.mode} 模式：左欄標示 ${got.modeEntry}、摘要行多一行 ${got.modeSum}`);
  if (!inMode && (got.modeEntry || got.modeSum)) bad.push('平常模式卻有模式標示');
  if (want.mode === 'review') for (const id of want.finished) if (!got.jobs.includes(id)) bad.push(`回顧中沒按攤開就該看得到做完的 #${id}`);
  return bad;
}

// 會改東西的按鈕停不停用：跟 pressable 對原文算的比；平常那份按一顆能按的選項，那一列先出現處理中再變成「完成」，
// 沒配對那份硬按停用的，假後端收到 0 次。
async function checkButtons(page, fx, name, presses, doc) {
  const s = fx.snapshot;
  const up = fx.transport === 'up';
  const shown = await page.evaluate(() => [...document.querySelectorAll('#board button[data-button], #board input[data-button]')].map((e) => ({
    code: e.dataset.button, job: e.closest('[data-job]')?.dataset.job ?? null, note: e.closest('[data-report]')?.dataset.report ?? null, disabled: e.disabled,
  })));
  const byId = new Map(s.jobs.map((j) => [String(j.id), j]));
  const bad = [];
  let checked = 0;
  for (const b of shown) {
    if (LOCAL_ONLY.has(b.code)) {
      if (b.disabled) bad.push(`${b.code}（#${b.job}）只在畫面上動，不該停用`);
      continue;
    }
    const list = b.job ? byId.get(b.job)?.buttons ?? {} : b.note ? (s.reports ?? []).find((r) => String(r.id) === b.note)?.buttons ?? {} : s.buttons;
    const st = pressable({ up, snapshot: s, button: list[b.code] });
    checked++;
    if (st === null) bad.push(`${b.code}（#${b.job}）後端沒列，不該畫`);
    else if (st.can === b.disabled) bad.push(`${b.code}（#${b.job ?? '頁面'}）該${st.can ? '能按' : '停用'}，畫面${b.disabled ? '停用' : '能按'}`);
  }
  if (checked === 0) bad.push('一顆會改東西的按鈕都沒找到');
  seen.buttons += checked;
  if (name === 'normal') {
    const btn = page.locator('#board [data-job] button[data-button="B12"]:not([disabled])').first();
    const { id, option } = await btn.evaluate((e) => ({ id: e.closest('[data-job]').dataset.job, option: e.dataset.option }));
    const res = (phase) => `#board [data-job="${id}"] .res[data-result="${phase}"]`;
    // 選一個成功後把話說完：「完成：已選擇「那個選項的字」」，選項的字從假資料原文找。
    const optText = byId.get(id)?.you?.detail?.questions?.[0]?.options?.find((o) => o.key === option)?.text;
    const okText = `${doc.ok}：已選擇「${optText}」`;
    await btn.click();
    if (!(await appear(page, res('pending')))) bad.push(`按了 #${id} 能按的選項鈕，那一列沒先出現處理中的結果字`);
    if (!(await appear(page, res('ok')))) bad.push(`按了 #${id} 能按的選項鈕，那一列沒變成成功`);
    else {
      const text = await page.locator(res('ok')).first().textContent();
      if (text !== okText) bad.push(`按了 #${id} 能按的選項鈕，那一列寫「${text}」，該是「${okText}」`);
    }
  }
  if (name === 'unpaired') {
    const btn = page.locator('#board [data-job] button[data-button][disabled]').first();
    const before = presses.n;
    await btn.click({ force: true });
    await page.waitForTimeout(300);
    if (presses.n !== before) bad.push(`硬按停用的按鈕，假後端卻收到 ${presses.n - before} 次`);
  }
  return bad;
}

// 搜尋框一個字一個字打：打完框裡是整串字、游標還在框裡、分頁標題不變，只剩符合的列；清掉回原樣。
async function checkSearch(page, fx, before) {
  const s = fx.snapshot;
  const q = '搜尋結果加上庫存';
  const bad = [];
  const title = await page.title();
  const box = page.locator('#board input.search');
  await box.click();
  await box.pressSequentially(q);
  const got = await page.evaluate(() => ({
    value: document.querySelector('#board input.search').value,
    focused: document.activeElement?.matches('#board input.search') ?? false,
    title: document.title,
    jobs: [...new Set([...document.querySelectorAll('#board [data-job]')].map((e) => Number(e.dataset.job)))].sort((a, b) => a - b),
  }));
  const hit = (j) => [j.title, j.you?.asks, j.stream, j.project].some((v) => typeof v === 'string' && v.toLowerCase().includes(q.toLowerCase()));
  const want = s.jobs.filter((j) => before.should.has(j.id) && hit(j)).map((j) => j.id).sort((a, b) => a - b);
  if (got.value !== q) bad.push(`搜尋框逐字打完是「${got.value}」，該是「${q}」`);
  if (!got.focused) bad.push('搜尋框打字時游標跑掉了');
  if (got.title !== title) bad.push(`搜尋時分頁標題變成「${got.title}」`);
  if (got.jobs.join(',') !== want.join(',')) bad.push(`搜尋後剩 [${got.jobs}]，該是 [${want}]`);
  await box.fill('');
  bad.push(...(await countBoard(page, before, '清掉搜尋字')));
  return bad;
}

// 按鈕送出後旁邊該寫的字：從格式說明「送出與回應」表的「畫面」欄讀「」括起來的那句，「### 做不了」表讀六種原因的「意思」。
async function replyTextsFromDoc() {
  const doc = await readFile(join(WEB_ROOT, 'format', 'README.md'), 'utf8');
  const sec = doc.split('## 送出與回應')[1]?.split('\n## ')[0] ?? '';
  const quoted = (label) => {
    const row = sec.split('\n').find((l) => l.startsWith(`| ${label} |`));
    return row?.split('|').map((c) => c.trim())[3]?.match(/「(.+?)」/)?.[1] ?? null;
  };
  // 表頭兩行（欄名、分隔線）不算。
  const table = (sec.split('### 做不了')[1]?.split('`reason` 六種：')[1]?.split('\n\n')[1] ?? '').split('\n').slice(2).join('\n');
  const reasons = Object.fromEntries([...table.matchAll(/^\| `([a-z_]+)` \| (.+?) \|$/gm)].map((m) => [m[1], m[2]]));
  const out = { ok: quoted('成功'), stale: quoted('畫面過期'), unpaired: quoted('沒配對'), refused: quoted('做不了'), server: quoted('後端出錯'), down: quoted('斷線'), reasons };
  for (const [k, v] of Object.entries(out)) if (!v) throw new Error(`格式說明「送出與回應」表讀不到 ${k} 那句`);
  if (Object.keys(reasons).length !== 6) throw new Error(`格式說明「### 做不了」表只讀到 ${Object.keys(reasons).length} 種原因`);
  return out;
}

// 一筆回應該寫的字。failed 的那句格式說明沒有原文，這裡自己寫。
function expectedReplyText(reply, doc) {
  const raw = typeof reply.raw === 'string' ? reply.raw : '';
  if (reply.ok === true) return doc.ok;
  if (reply.error === 'stale') return doc.stale;
  if (reply.error === 'not_paired') return doc.unpaired;
  if (reply.error === 'refused' && reply.reason === 'told') return `${doc.refused}${raw}`;
  if (reply.error === 'refused') return reply.reason === 'failed' ? `${doc.refused}依步驟表無法執行：${raw}` : `${doc.refused}${doc.reasons[reply.reason]}`;
  if (reply.error === 'server') return `${doc.server}：${raw}`;
  throw new Error(`act-replies 有格式外的回應：${JSON.stringify(reply)}`);
}

// ---- 右側面板 ----

const YOU_STATES = ['needs_you', 'snoozed', 'failed'];
const onBoardJob = (j) => j.place === 'this_week' || unreadable(j);
// 落在等你組或晚點提醒（不會收進指揮線的攤開處）。
const waitsYou = (j) => unreadable(j) || (YOU_STATES.includes(j.state) && typeof j.you?.kind === 'string');
const catOf = (j) => (unreadable(j) ? 'unreadable' : waitsYou(j) ? j.you.kind : 'general');
// 面板的欄位名 → 分頁的鍵；沒寫的兩個同名。
const PANEL_TABS = ['explain', 'plan', 'review', 'ci_files', 'mockup', 'tests', 'outputs'];
const TAB_KEY = { ci_files: 'ci' };

// 每列〔檢視摘要〕打開的面板該長什麼樣：只讀假資料與面板假資料原文。
// 列：本週（加讀不出來的）有 B10 的工作，收進指揮線攤開處的子工作沒有〔檢視摘要〕不算；改版報告每份一列。
function expectedPanels(fx, panels) {
  const s = fx.snapshot;
  const board = new Set(s.jobs.filter(onBoardJob).map((j) => j.id));
  const rows = [];
  for (const j of s.jobs) {
    if (!onBoardJob(j) || !j.buttons?.B10) continue;
    if (j.parent && board.has(j.parent.id) && !waitsYou(j)) continue;
    const p = panels?.jobs && Object.hasOwn(panels.jobs, String(j.id)) ? panels.jobs[String(j.id)] : null;
    const tabs = p ? ['sum', ...PANEL_TABS.filter((k) => p[k] !== null && p[k] !== undefined && (k !== 'explain' || p.explain.text)).flatMap((k) => [TAB_KEY[k] ?? k, ...(k === 'plan' && /^# 實作細節$/m.test(p.plan.text) ? ['how'] : [])]), ...(p.chat !== null && p.chat !== undefined ? ['chat'] : [])] : ['sum'];
    rows.push({ kind: 'job', id: j.id, key: `job:${j.id}`, title: j.title, tabs, cat: catOf(j), list: j.buttons, panel: p });
  }
  for (const r of s.revisions) {
    const p = panels?.revisions && Object.hasOwn(panels.revisions, String(r.id)) ? panels.revisions[String(r.id)] : null;
    rows.push({ kind: 'rev', id: r.id, key: `rev:${r.id}`, title: `步驟表「${r.title ?? r.table}」更新`, tabs: ['sum', 'cells'], cat: 'revision', list: p?.buttons ?? {}, panel: p });
  }
  return rows;
}

// 在頁面裡跑：面板現在長什麼樣。
function readPanel() {
  const p = document.getElementById('panel');
  const shown = (el) => !!el && el.getClientRects().length > 0 && getComputedStyle(el).visibility !== 'hidden';
  const btns = (root) => (root ? [...root.querySelectorAll('button[data-button], input[data-button]')].map((e) => ({ code: e.dataset.button, disabled: e.disabled })) : []);
  return {
    open: document.getElementById('lay').classList.contains('open') && !p.hidden,
    key: p.dataset.panel ?? null,
    tl: p.querySelector('.ph .tl')?.textContent ?? '',
    tabs: [...p.querySelectorAll('[data-tab]')].map((e) => e.dataset.tab),
    sel: [...document.querySelectorAll('#board .row.sel, #board .it li.on')].map((e) => (e.dataset.job ? `job:${e.dataset.job}` : `rev:${e.dataset.rev}`)),
    foot: btns(p.querySelector('.pf')),
    cards: [...p.querySelectorAll('[data-rev-job]')].map((c) => ({ job: Number(c.dataset.revJob), btns: btns(c) })),
    miss: p.querySelector('.miss')?.textContent ?? null,
    back: shown(p.querySelector('.ph .back')),
    close: shown(p.querySelector('.ph .close')),
    board: shown(document.getElementById('board')),
  };
}

// 等面板換成這一件、讀完內容（不再寫「讀取中…」）。
function panelLoaded(page, key, timeout = 3000) {
  return page.waitForFunction((k) => {
    const p = document.getElementById('panel');
    return p && !p.hidden && p.dataset.panel === k && !p.textContent.includes('讀取中…');
  }, key, { timeout }).then(() => true, () => false);
}

const rowSel = (w) => `#board [data-${w.kind}="${w.id}"] button[data-button="B10"]`;

function comparePanel(w, got, fx, narrow) {
  const bad = [];
  const up = fx.transport === 'up';
  const s = fx.snapshot;
  if (!got.open) bad.push('面板沒打開（#lay 沒有 open 或 #panel 藏著）');
  if (got.key !== w.key) bad.push(`面板是 ${got.key}，該是 ${w.key}`);
  if (!w.panel) bad.push('面板假資料沒有這件');
  if (got.miss) bad.push(`面板寫「${got.miss}」`);
  if (!got.tl.includes(w.title)) bad.push(`表頭是「${got.tl}」，該含「${w.title}」`);
  // 只有摘要一種時不畫分頁列。
  const tabs = (got.tabs.length ? got.tabs : ['sum']).slice().sort().join(',');
  if (tabs !== w.tabs.slice().sort().join(',')) bad.push(`分頁是 [${tabs}]，該是 [${w.tabs}]`);
  if (got.sel.join(',') !== w.key) bad.push(`選中的列是 [${got.sel}]，該只有 ${w.key}`);
  if (narrow && (!got.back || got.close)) bad.push(`寬 640 以下該只看得到〔← 回總表〕：回總表 ${got.back}、關閉 ${got.close}`);
  if (!narrow && (got.back || !got.close)) bad.push(`寬的時候該只看得到〔關閉〕：回總表 ${got.back}、關閉 ${got.close}`);
  if (narrow && got.board) bad.push('面板打開時總表還看得到');
  const one = (b, list, where, onlyOff = false) => {
    if (LOCAL_ONLY.has(b.code)) return;
    const st = pressable({ up, snapshot: s, button: list?.[b.code] });
    seen.panelButtons++;
    if (st === null) bad.push(`${where}的 ${b.code} 後端沒列，不該畫`);
    else if (onlyOff ? !st.can && !b.disabled : st.can === b.disabled) bad.push(`${where}的 ${b.code} 該${st.can ? '能按' : '停用'}，畫面${b.disabled ? '停用' : '能按'}`);
  };
  // 〔套用新版〕還有拿不準的沒選時畫面一定停用，這裡只比「pressable 說不能按的一定停用」。
  for (const b of got.foot) one(b, w.list, '底部', w.kind === 'rev' && b.code === 'B62');
  for (const c of got.cards) {
    const item = (w.panel?.items ?? []).find((it) => it.job === c.job);
    for (const b of c.btns) one(b, item?.buttons ?? {}, `改版報告 #${c.job} 那張`);
  }
  return bad;
}

// 一份情境一種寬度：〔全部攤開〕後每列按〔檢視摘要〕；每種類別第一件量五項、截圖。
async function checkPanels(browser, url, fx, panels, name, width, out) {
  const { page, consoleErrors } = await openPage(browser, width, url);
  const bad = [];
  const measures = [];
  const narrow = width <= 640;
  try {
    if (!(await waitReady(page))) return { bad: ['頁面沒畫完（body 沒有 data-ready）'], measures, consoleErrors };
    // 規劃中寬 500 一打開是全寬挑選欄：先按〔← 回總表〕再逐列按。
    if (narrow && fx.snapshot.mode === 'planning') await page.click('#panel .ph .back');
    await page.click('#board button[data-button="B09"]');
    const want = expectedPanels(fx, panels);
    const shown = await page.evaluate(() => [...document.querySelectorAll('#board [data-job] button[data-button="B10"], #board [data-rev] button[data-button="B10"]')]
      .map((b) => {
        const r = b.closest('[data-job], [data-rev]');
        return r.dataset.job ? `job:${r.dataset.job}` : `rev:${r.dataset.rev}`;
      }));
    for (const w of want) {
      const n = shown.filter((k) => k === w.key).length;
      if (n !== 1) bad.push(`${w.key} 的〔檢視摘要〕出現 ${n} 次，該是 1 次`);
    }
    for (const k of new Set(shown)) if (!want.some((w) => w.key === k)) bad.push(`${k} 不該有〔檢視摘要〕`);
    // 只有 prevent 那份一件工作都沒有：它是給「避免再犯」那一頁看的。
    if (!want.length && fx.snapshot.jobs.length) bad.push('一列有〔檢視摘要〕的都沒有');
    const cats = new Set();
    for (const w of want) {
      if (!shown.includes(w.key)) continue;
      await page.click(rowSel(w));
      if (!(await panelLoaded(page, w.key))) {
        bad.push(`${w.key}：按〔檢視摘要〕後面板沒出現或一直在讀取`);
        if (narrow) await page.click('#panel .ph .back').catch(() => {});
        continue;
      }
      seen.panels++;
      bad.push(...comparePanel(w, await page.evaluate(readPanel), fx, narrow).map((b) => `${w.key}：${b}`));
      if (!cats.has(w.cat)) {
        cats.add(w.cat);
        seen.panelCats.add(w.cat);
        measures.push({ cat: w.cat, ...(await measure(page)) });
        // 點〔檢視摘要〕時頁面捲到那一列；整頁截圖前捲回頂端，黏在上面的頁頂與面板才不會截在半中間。
        await page.evaluate(() => window.scrollTo(0, 0));
        await snap(page, { path: join(out, `${name}-${width}-panel-${w.cat}.png`), fullPage: true });
      }
      if (narrow) {
        await page.click('#panel .ph .back');
        if (!(await page.isVisible('#board'))) bad.push(`${w.key}：按〔← 回總表〕後總表還是看不到`);
      }
    }
  } finally {
    await page.close();
  }
  return { bad, measures, consoleErrors };
}

// 沒有面板假資料的情境（連不上、件數接近真實）：打開第一件，面板寫拿不到內容的那行。
async function checkPanelMiss(browser, url, fx, width) {
  const { page, consoleErrors } = await openPage(browser, width, url, { expectNet: true });
  const bad = [];
  try {
    if (!(await waitReady(page))) return { bad: ['頁面沒畫完（body 沒有 data-ready）'], consoleErrors };
    // 規劃中寬 500 一打開是全寬挑選欄：先按〔← 回總表〕。
    if (width <= 640 && fx.snapshot.mode === 'planning') await page.click('#panel .ph .back');
    await page.click('#board [data-job] button[data-button="B10"] >> nth=0');
    if (!(await appear(page, '#panel .miss'))) return { bad: ['打開一件，面板沒寫拿不到內容'], consoleErrors };
    const got = await page.evaluate(() => ({
      text: document.querySelector('#panel .miss').textContent,
      retry: [...document.querySelectorAll('#panel .miss button')].some((b) => b.textContent === '重試'),
    }));
    seen.panels++;
    if (fx.transport !== 'up' && !got.text.includes('連線中斷')) bad.push(`連不上時面板寫「${got.text}」，該有「連線中斷」`);
    if (fx.transport === 'up' && !got.text.includes('無法取得內容')) bad.push(`沒有面板資料時寫「${got.text}」，該有「無法取得內容」`);
    if (!got.retry) bad.push('拿不到內容那行沒有〔重試〕');
  } finally {
    await page.close();
  }
  return { bad, consoleErrors };
}

// ---- 左欄清單：從假資料原文自己算，不 import 畫面的 lists.js ----

// 左欄各類的名字（面板標題第一段）；寫死一份，對回畫面靠下面逐項比。
const LIST_NAME = { undecided: '未決定', later: '延後', paused: '暫停', done: '已完成', dropped: '放棄', notes: '記下的事', reports: '回報', digest: '每日整理', quiz: '考題', course: '可以上的課', checks: '檢討與試行' };

// 每類該怎麼比：{key: {n: 左欄件數, ids: 第一頁該列的編號（null＝面板內容拿不到，只比左欄與原文）, tab: 第一頁分頁的字或 null,
// jump: 點進第一列的按鈕與標題}}。整包沒有那一欄的類不列。
function expectedLists(fx, panels) {
  const s = fx.snapshot;
  const out = {};
  const ids = (arr) => arr.map((x) => String(x.id));
  if (Array.isArray(s.jobs)) {
    for (const p of FIVE) {
      const list = placeJobs(s, p);
      out[p] = { n: list.length, ids: ids(list), tab: null, jump: (id) => ({ sel: 'button[data-button="B10"]', title: s.jobs.find((j) => String(j.id) === id)?.title, must: !!s.jobs.find((j) => String(j.id) === id)?.buttons?.B10 }) };
    }
  }
  if ('notes' in s) out.notes = { n: s.notes.length, ids: ids(s.notes), tab: null, jump: null };
  if ('checks' in s) out.checks = { n: s.checks.length, ids: ids(s.checks), tab: null, jump: null };
  if ('reports' in s) {
    const list = s.reports.filter((r) => r.seen !== true);
    out.reports = { n: list.length, ids: ids(list), tab: `還沒看 ${list.length}`, jump: (id) => ({ sel: `[data-item="${id}-full"]`, title: s.reports.find((r) => String(r.id) === id)?.title, must: true }) };
  }
  if ('quizzes' in s) {
    const list = s.quizzes.filter((q) => q.state !== 'done');
    out.quiz = { n: list.length, ids: ids(list), tab: `還沒答 ${list.length}`, jump: null };
  }
  if ('courses' in s) out.course = { n: s.courses.length, ids: ids(s.courses), tab: null, jump: null };
  if ('digest' in s) {
    const d = s.digest;
    // 每日整理內文點開才抓：連不上、沒有面板假資料（件數很多那份）時清單拿不到，只比左欄與原文。
    const day = d && fx.transport === 'up' ? panels?.digests?.[d.date] : undefined;
    out.digest = { n: d ? d.count : 0, ids: !d ? [] : day ? ids(day.items) : null, tab: null, jump: null };
  }
  return out;
}

// 左欄回報、每日整理、考題三項的黃點（照原文算）：回報、考題有還沒看（答）的而且比上次〔全部看過〕新；每日整理那天還沒看。
function expectedListDots(s) {
  const seen = s.last_seen_all_at ?? -Infinity;
  return {
    reports: Array.isArray(s.reports) && s.reports.some((r) => r.seen !== true && r.at > seen),
    quiz: Array.isArray(s.quizzes) && s.quizzes.some((q) => q.state !== 'done' && q.at > seen),
    digest: s.digest?.seen === false,
  };
}

// 面板內容是點開才抓的（每日整理）：等到列出來、寫「沒有」或「拿不到」。
const listSettled = (page) => page.waitForFunction(() => {
  const p = document.getElementById('panel');
  return p && !p.hidden && !p.textContent.includes('讀取中…');
}, null, { timeout: 3000 }).then(() => true, () => false);

// 寬 1000 逐項點左欄：左欄件數＝面板第一頁的列數＝從原文算的數；每件恰好一次；黃點照原文；
// 點第一列（工作的〔檢視摘要〕、回報的〔檢視全文〕）標題是「那類 › 那件」，點那類回到同一份清單、同一個分頁，再點進去〔關閉〕焦點回左欄。
// 每類量一次字級與對比、截一張圖。
async function checkLists(browser, url, fx, panels, name, out) {
  // 點進一件會向後端要面板：沒有面板假資料的情境（件數很多、規劃好了）要不到，瀏覽器自己印的載入失敗不算錯。
  const { page, consoleErrors } = await openPage(browser, WIDTHS[0], url, { expectNet: true });
  const bad = [];
  const measures = [];
  let slowest = 0;
  try {
    if (!(await waitReady(page))) return { bad: ['頁面沒畫完（body 沒有 data-ready）'], measures, consoleErrors, slowest };
    const dots = expectedListDots(fx.snapshot);
    const gotDots = await page.evaluate(() => Object.fromEntries(['reports', 'quiz', 'digest'].map((k) => [k, !!document.querySelector(`#side [data-entry="${k}"] .dot`)])));
    for (const [k, v] of Object.entries(dots)) if (gotDots[k] !== v) bad.push(`左欄「${LIST_NAME[k]}」黃點${gotDots[k] ? '有' : '沒有'}，該${v ? '有' : '沒有'}`);
    const want = expectedLists(fx, panels);
    for (const [key, w] of Object.entries(want)) {
      const label = LIST_NAME[key];
      // 從按下到面板畫好的時間（畫面是同步畫的，量 click() 前後）。
      const ms = await page.evaluate((k) => {
        const el = document.querySelector(`#side [data-entry="${k}"]`);
        if (!el) return null;
        const t = performance.now();
        el.click();
        return performance.now() - t;
      }, key);
      if (ms === null) {
        bad.push(`左欄沒有「${label}」`);
        continue;
      }
      slowest = Math.max(slowest, ms);
      if (!(await listSettled(page))) bad.push(`「${label}」面板一直在讀取中`);
      const got = await page.evaluate((k) => ({
        panel: document.getElementById('panel').dataset.panel ?? null,
        title: document.getElementById('panel-title')?.textContent ?? null,
        side: document.querySelector(`#side [data-entry="${k}"] .n`)?.textContent ?? null,
        current: document.querySelector(`#side [data-entry="${k}"]`)?.getAttribute('aria-current') ?? null,
        rows: [...document.querySelectorAll(`#panel [data-row^="${k}:"]`)].map((e) => e.dataset.row.slice(k.length + 1)),
        tab: document.querySelector('#panel [role="tab"][aria-selected="true"]')?.dataset.tab ?? null,
        tabText: document.querySelector('#panel [role="tab"][aria-selected="true"]')?.textContent ?? null,
      }), key);
      seen.lists++;
      if (got.panel !== `list:${key}`) bad.push(`點「${label}」面板是 ${got.panel}，該是 list:${key}`);
      if (got.title !== label) bad.push(`「${label}」面板標題是「${got.title}」`);
      if (got.current !== 'true') bad.push(`「${label}」打開時左欄那一項沒標成選中`);
      if (got.side !== String(w.n)) bad.push(`「${label}」左欄寫 ${got.side}，假資料原文算是 ${w.n} 件`);
      if (w.tab !== null && got.tabText !== w.tab) bad.push(`「${label}」第一個分頁寫「${got.tabText}」，該是「${w.tab}」`);
      if (w.ids !== null) {
        if (got.rows.length !== w.ids.length) bad.push(`「${label}」面板 ${got.rows.length} 列，假資料原文算是 ${w.ids.length} 件`);
        const times = new Map();
        for (const id of got.rows) times.set(id, (times.get(id) ?? 0) + 1);
        for (const id of w.ids) if (times.get(id) !== 1) bad.push(`「${label}」#${id} 出現 ${times.get(id) ?? 0} 次，該是 1 次`);
        for (const id of times.keys()) if (!w.ids.includes(id)) bad.push(`「${label}」不該有 #${id}`);
      }
      measures.push({ cat: `清單 ${label}`, ...(await measure(page)) });
      await snap(page, { path: join(out, `${name}-${WIDTHS[0]}-list-${key}.png`), fullPage: false });
      // 點進第一列再點回來。那件有那顆鈕（工作列了 B10、回報一律有〔檢視全文〕）卻找不到，算錯，不靜默跳過。
      const first = got.rows[0];
      if (first === undefined || !w.jump) continue;
      const j = w.jump(first);
      const sel = `#panel [data-row="${key}:${first}"] ${j.sel}`;
      if (!(await page.$(sel))) {
        if (j.must) bad.push(`「${label}」#${first} 該有點進去的鈕，清單那列找不到`);
        continue;
      }
      seen.listJumps++;
      await page.click(sel);
      const inner = await page.evaluate((k) => ({
        title: document.getElementById('panel-title')?.textContent ?? '',
        crumb: document.querySelector('#panel-title [data-crumb]')?.textContent ?? null,
        current: document.querySelector(`#side [data-entry="${k}"]`)?.getAttribute('aria-current') ?? null,
      }), key);
      if (inner.crumb !== label || inner.title !== `${label} › ${j.title}`) bad.push(`「${label}」點進 #${first} 標題是「${inner.title}」，該是「${label} › ${j.title}」（「${label}」點得回去）`);
      if (inner.current !== 'true') bad.push(`「${label}」點進 #${first} 後左欄那一項沒標成選中`);
      if (inner.crumb === label) {
        await page.click('#panel-title [data-crumb]');
        const back = await page.evaluate(() => ({
          panel: document.getElementById('panel').dataset.panel ?? null,
          tab: document.querySelector('#panel [role="tab"][aria-selected="true"]')?.dataset.tab ?? null,
          top: document.querySelector('#panel .pb')?.scrollTop ?? null,
        }));
        if (back.panel !== `list:${key}` || back.tab !== got.tab || back.top !== 0) bad.push(`「${label}」點回清單後是 ${back.panel}、分頁 ${back.tab}、捲在 ${back.top}，該是 list:${key}、分頁 ${got.tab}、捲在頂`);
        // 再點進去一次按〔關閉〕：焦點還給左欄那一項（鍵盤使用者不掉到頁首）。
        await page.click(sel);
        await page.click('#panel .ph .close');
        const focus = await page.evaluate(() => document.activeElement?.dataset?.entry ?? document.activeElement?.tagName ?? null);
        if (focus !== key) bad.push(`「${label}」從清單點進一件再〔關閉〕，焦點在 ${focus}，該回左欄「${label}」`);
      }
    }
    // 回報第三頁「每天的早會稿」：每份恰好一列，點第一份〔檢視全文〕標題「回報 › 12/8 的早會稿」、句數對得上，點「回報」回到第三頁。
    const past = fx.snapshot.standups_past ?? [];
    if (Array.isArray(past) && past.length && fx.transport === 'up' && panels) {
      await page.click('#side [data-entry="reports"]');
      await page.click('#panel [data-tab="past"]');
      const rows = await page.evaluate(() => [...document.querySelectorAll('#panel [data-row^="standup:"]')].map((e) => e.dataset.row.slice(8)));
      if (rows.join() !== past.map((p) => String(p.id)).join()) bad.push(`「每天的早會稿」列的是 ${rows.join('、')}，該是 ${past.map((p) => p.id).join('、')}`);
      const p = past[0];
      await page.click(`#panel [data-item="${p.id}-standup"]`);
      await panelLoaded(page, `standup:${p.id}`);
      const got = await page.evaluate(() => ({ title: document.getElementById('panel-title')?.textContent ?? '', lines: [...document.querySelectorAll('#panel .sup .tx')].length }));
      const md = p.date.slice(5).split('-').map(Number).join('/');
      const lines = panels.standups[String(p.id)].lines.filter((l) => !l.dropped).length;
      if (got.title !== `回報 › ${md} 的早會稿` || got.lines !== lines) bad.push(`早會稿 ${p.id} 是「${got.title}」${got.lines} 句，該是「回報 › ${md} 的早會稿」${lines} 句`);
      await page.click('#panel-title [data-crumb]');
      if ((await page.evaluate(() => document.querySelector('#panel [role="tab"][aria-selected="true"]')?.dataset.tab)) !== 'past') bad.push('早會稿點「回報」沒回到「每天的早會稿」那頁');
      seen.listJumps++;
    }
  } finally {
    await page.close();
  }
  return { bad, measures, consoleErrors, slowest };
}

// 寬 500：〔選單〕打開佔滿全寬、每一類與件數都在；點一項換成那類清單，標題「選單 › 那類」，點「選單」回去。
// 每類清單在寬 500 也量一次字級與對比、截一張圖。
async function checkMenu(browser, url, fx, panels, name, out) {
  const { page, consoleErrors } = await openPage(browser, WIDTHS[1], url, { expectNet: true });
  const bad = [];
  const measures = [];
  try {
    if (!(await waitReady(page))) return { bad: ['頁面沒畫完（body 沒有 data-ready）'], measures, consoleErrors };
    await page.click('#menu');
    const shown = await page.evaluate(() => {
      const p = document.getElementById('panel');
      return {
        panel: p.dataset.panel ?? null, width: p.getBoundingClientRect().width, title: document.getElementById('panel-title')?.textContent ?? null,
        n: Object.fromEntries([...p.querySelectorAll('[data-entry]')].map((e) => [e.dataset.entry, e.querySelector('.n')?.textContent ?? null])),
      };
    });
    if (shown.panel !== 'menu' || shown.title !== '選單') bad.push(`〔選單〕打開是 ${shown.panel}「${shown.title}」，該是 menu「選單」`);
    if (shown.width < WIDTHS[1] - 40) bad.push(`〔選單〕面板寬 ${Math.round(shown.width)}，該佔滿全寬`);
    measures.push({ cat: '選單', ...(await measure(page)) });
    await snap(page, { path: join(out, `${name}-${WIDTHS[1]}-menu.png`), fullPage: true });
    for (const [key, w] of Object.entries(expectedLists(fx, panels))) {
      const label = LIST_NAME[key];
      seen.menu++;
      if (shown.n[key] !== String(w.n)) bad.push(`〔選單〕裡「${label}」寫 ${shown.n[key]}，假資料原文算是 ${w.n} 件`);
      if (!(await page.$(`#panel [data-entry="${key}"]`))) continue;
      await page.click(`#panel [data-entry="${key}"]`);
      await listSettled(page);
      const got = await page.evaluate(() => ({ panel: document.getElementById('panel').dataset.panel ?? null, title: document.getElementById('panel-title')?.textContent ?? '' }));
      if (got.panel !== `list:${key}` || got.title !== `選單 › ${label}`) bad.push(`〔選單〕點「${label}」是 ${got.panel}「${got.title}」，該是 list:${key}「選單 › ${label}」`);
      measures.push({ cat: `清單 ${label}（寬 ${WIDTHS[1]}）`, ...(await measure(page)) });
      await snap(page, { path: join(out, `${name}-${WIDTHS[1]}-list-${key}.png`), fullPage: true });
      if (!(await page.$('#panel-title [data-crumb]'))) {
        bad.push(`「選單 › ${label}」的「選單」點不了`);
        await page.click('#menu');
        continue;
      }
      await page.click('#panel-title [data-crumb]');
      if ((await page.evaluate(() => document.getElementById('panel').dataset.panel)) !== 'menu') bad.push(`「選單 › ${label}」點「選單」沒回到選單`);
    }
  } finally {
    await page.close();
  }
  return { bad, measures, consoleErrors };
}

// normal 寬 1000：清單上會改東西的按鈕照假資料回應。離開清單的結果字寫在清單最上面、焦點移過去，左欄件數跟著變；
// 留在清單的（考題答了、每日整理反應）結果字寫在那一列；沒成功（假資料寫好的做不了）那列寫「沒成功」。
async function checkListPresses(browser, url) {
  const { page, consoleErrors, presses } = await openPage(browser, WIDTHS[0], url);
  const bad = [];
  const sideN = (k) => page.evaluate((x) => document.querySelector(`#side [data-entry="${x}"] .n`)?.textContent ?? null, k);
  const resOf = () => page.evaluate(() => ({ text: document.getElementById('list-res')?.textContent ?? '', focus: document.activeElement?.id ?? null }));
  try {
    if (!(await waitReady(page))) return { bad: ['頁面沒畫完'], consoleErrors };
    const step = async (title, fn) => {
      const before = presses.n;
      try {
        await fn();
      } catch (e) {
        bad.push(`${title}：${String(e?.message ?? e).split('\n')[0]}`);
      }
      if (presses.n !== before + 1) bad.push(`${title}：假後端收到 ${presses.n - before} 次送出，該是 1 次`);
      seen.listPresses++;
    };
    await step('以後 #442 按〔移至本週〕', async () => {
      await page.click('#side [data-entry="later"]');
      await page.click('#panel [data-row="later:442"] button[data-button="B39"]');
      await page.waitForSelector('#list-res[data-result="ok"]', { timeout: 3000 });
      const r = await resOf();
      if (r.text !== '完成：「影像辨識換 GPU 版」移到本週') bad.push(`以後 #442 按〔移至本週〕清單最上面寫「${r.text}」`);
      if (r.focus !== 'list-res') bad.push(`以後 #442 按〔移至本週〕後焦點在 ${r.focus}，該在清單最上面那行`);
      if ((await sideN('later')) !== '0' || (await page.$('#panel [data-row="later:442"]'))) bad.push('以後 #442 按〔移至本週〕後還在以後清單或左欄件數沒變 0');
    });
    await step('回報 31 按〔標示已讀〕', async () => {
      await page.click('#side [data-entry="reports"]');
      await page.click('#panel [data-row="reports:31"] [data-item="31-seen"]');
      await page.waitForSelector('#list-res[data-result="ok"]', { timeout: 3000 });
      await page.waitForFunction(() => !document.querySelector('#panel [data-row="reports:31"]'), null, { timeout: 3000 });
      if ((await sideN('reports')) !== '1') bad.push(`回報 31 看完後左欄寫 ${await sideN('reports')}，該是 1`);
      await page.click('#panel [data-tab="seen"]');
      if (!(await page.$('#panel [data-row="reports:31"]'))) bad.push('回報 31 看完後「看過的」那頁沒有它');
    });
    await step('回報 32（系統通知）開全文按〔標示已讀〕', async () => {
      await page.click('#panel [data-tab="new"]');
      await page.click('#panel [data-row="reports:32"] [data-item="32-full"]');
      await page.click('#panel .pf [data-item="32-seen"]');
      await page.waitForSelector('#panel .pf .res.ok', { timeout: 3000 });
      const f = await page.evaluate(() => document.activeElement?.id ?? document.activeElement?.tagName);
      if (f !== 'panel-title') bad.push(`回報 32 全文按〔標示已讀〕後焦點在 ${f}，該在面板標題（那顆不見了）`);
    });
    await step('考題 31 打字送出', async () => {
      await page.click('#side [data-entry="quiz"]');
      await page.fill('#panel [data-row="quiz:31"] textarea', '查詢時刪會拖慢查詢，凌晨沒人用');
      await page.click('#panel [data-row="quiz:31"] [data-item="31-quiz_answer"]');
      await page.waitForSelector('#panel [data-row="quiz:31"] .res.ok', { timeout: 3000 });
      const t = await page.textContent('#panel [data-row="quiz:31"]');
      if (!t.includes('已作答，等待 AI 判定') || !t.includes('作答：查詢時刪會拖慢查詢')) bad.push(`考題 31 送出後那列沒寫在等 AI 判與你答的：${t}`);
    });
    await step('每日整理 901 按〔現在就想試〕', async () => {
      await page.click('#side [data-entry="digest"]');
      await page.waitForSelector('#panel [data-row="digest:901"]', { timeout: 3000 });
      await page.click('#panel [data-item="901-now"]');
      await page.waitForSelector('#panel [data-item="901-now"][aria-pressed="true"]', { timeout: 3000 });
    });
    await step('每日整理 902 按〔變成工作〕（假資料寫好做不了）', async () => {
      await page.click('#panel [data-item="902-job"]');
      await page.waitForSelector('#panel [data-row="digest:902"] .res.bad', { timeout: 3000 });
      const t = await page.textContent('#panel [data-row="digest:902"] .res.bad');
      if (!t.startsWith('操作失敗')) bad.push(`每日整理 902 沒成功那列寫「${t}」`);
    });
    // 每日整理關掉再從左欄打開：重抓最新那天一次（後端可能又補了幾則），抓回來前上次的列照樣在。
    {
      let asked = 0;
      const count = (r) => r.url().includes('api/panel?digest=') && asked++;
      page.on('request', count);
      await page.click('#panel .ph .close');
      await page.click('#side [data-entry="digest"]');
      const kept = await page.$('#panel [data-row="digest:901"]');
      await page.waitForFunction(() => !document.getElementById('panel').textContent.includes('讀取中…'), null, { timeout: 3000 }).catch(() => {});
      await page.waitForTimeout(400);
      page.off('request', count);
      if (asked !== 1 || !kept) bad.push(`每日整理關掉再打開：向後端要了 ${asked} 次（該 1 次），重抓中上次的列${kept ? '在' : '不見了'}`);
      seen.listPresses++;
    }
    await step('試行 #62 按〔再記錄〕（還留在清單）', async () => {
      await page.click('#side [data-entry="checks"]');
      await page.click('#panel [data-row="checks:62"] button[data-button="B47"]:has-text("再記錄")');
      await page.waitForSelector('#panel [data-row="checks:62"] .res.ok', { timeout: 3000 });
      const r = await resOf();
      if (r.text !== '') bad.push(`試行 #62 按〔再記錄〕後還在清單，最上面卻寫「${r.text}」`);
    });
    // 假後端不會讓記下的事消失：這一步讓重抓的整包少掉 #51，看那則離開清單時結果字寫在最上面、焦點移過去。
    await step('記下的事 #51 按〔刪掉〕、那則離開清單', async () => {
      await page.route('**/api/home*', async (route) => {
        const res = await refetch(route);
        if (!res) return;
        const snap = await res.json();
        snap.notes = snap.notes.filter((x) => x.id !== 51);
        await route.fulfill({ response: res, json: snap });
      });
      await page.click('#side [data-entry="notes"]');
      await page.click('#panel [data-item="51-note_delete"]');
      await page.waitForSelector('#list-res[data-result="ok"]', { timeout: 3000 });
      const r = await resOf();
      if (r.text !== '完成：「書目頁的出版社也要能點」刪掉了' || r.focus !== 'list-res') bad.push(`記下的事 #51 刪掉後最上面寫「${r.text}」、焦點在 ${r.focus}`);
      if ((await page.$('#panel [data-row="notes:51"]')) || (await sideN('notes')) !== '2') bad.push('記下的事 #51 刪掉後還在清單或左欄件數沒變 2');
      await page.unrouteAll({ behavior: 'ignoreErrors' });
    });
  } finally {
    await page.close();
  }
  return { bad, consoleErrors };
}

// 內文裡的產出檔名：460 的 AI 回覆與產出清單換成下面這份、讀檔也在這裡回，不改假資料。outputs: false 只換回覆、不給清單。
// 清單裡有一個打不開的（其他）、一個比寬 390 一行還長的檔名；回覆另提到一個清單上沒有的。
const REF_LONG = `${'很長的檔名'.repeat(8)}.csv`;
const REF_TEXT = `長表在 \`搜尋秒數.csv\`，怎麼讀在 \`說明.md\`。\n\n- 打不開的 \`封存.zip\`、清單上沒有的 \`舊表.csv\`\n- \`${REF_LONG}\``;
const REF_NAMES = ['搜尋秒數.csv', '說明.md', REF_LONG];
const REF_FILES = { '搜尋秒數.csv': '頁面,秒數\n首頁,1.9\n', '說明.md': '## 怎麼讀\n\n數字在 `搜尋秒數.csv`。' };
export async function fileRefRoutes(page, { outputs = true } = {}) {
  await page.route('**/api/panel?*', async (r) => {
    const res = await refetch(r);
    if (!res) return;
    const body = await res.json();
    const panel = body.panel ?? body;
    panel.summary.take = REF_TEXT;
    panel.chat[0].text = REF_TEXT;
    const file = (name, kind) => ({ name, kind, size: 60, rows: null, modified_at: panel.chat[0].at });
    if (outputs) panel.outputs = { dir: 'outputs/lines/搜尋/', files: [...REF_NAMES.map((n) => file(n, n.endsWith('.md') ? 'text' : 'table')), file('封存.zip', 'other')] };
    await r.fulfill({ response: res, json: body });
  });
  await page.route('**/api/file?*', async (r) => {
    const text = REF_FILES[new URL(r.request().url()).searchParams.get('name')];
    await r.fulfill({ json: { format: 4, ok: true, kind: 'text', text: text ?? '', cut: false } });
  });
}
const refSel = (name, where = '#panel .pb') => `${where} .fref[data-file="${name}"]`;

// 按到一半剛好收到新資料（checkHeld）：按住時不重畫、放開後那一下照算；同意類的只送看到的那一版。
// 「有變了」的通知、面板內容什麼時候回都由這裡決定；要算 0.6 秒的先把頁面的時鐘停住再往前撥，不受電腦快慢影響。
const CHANGED_SAY = '未送出：內容已更新，請重新確認';
// 一個瀏覽器裡同時開幾頁：同時 6 頁一輪約 4 秒，跟著整套一起跑也在 15 秒內。電腦換了、開始有頁等到逾時才調小。
const HELD_AT_ONCE = 6;
const footBtn = (code) => `#panel .pf [data-button="${code}"]`;
const openBtn = (id) => `#board [data-job="${id}"] [data-button="B10"]`;

async function openHeld(browser, base, { f = 'normal', width = WIDTHS[0], touch = false, expectNet = false, tweak = () => {} } = {}) {
  const st = { n: 0, jobs: [], down: false, sent: [], panelBad: false, panelGate: null, homeGate: null };
  const got = await openPage(browser, width, `${base}?f=${f}`, {
    touch, expectNet, clock: true,
    before: async (page) => {
      page.setDefaultTimeout(SLOW_MS);
      page.on('request', (r) => {
        if (r.method() !== 'POST' || !new URL(r.url()).pathname.endsWith('/api/press')) return;
        const b = r.postDataJSON();
        if (b.action !== 'job_seen') st.sent.push(`${b.action} v${b.version}`);
      });
      await page.addInitScript(() => {
        window.EventSource = class extends EventTarget {
          constructor() { super(); window.__events = this; }
        };
        // 每 30 秒換字的那個，留著自己叫。
        const every = window.setInterval;
        window.setInterval = (fn, ms, ...a) => { if (ms === 30_000) window.__tick = fn; return every(fn, ms, ...a); };
        // 頁面真的收下第幾包、收下幾份面板內容：讀完那刻起，該重畫的都排在這個計時器前面做完了。
        window.__got = { home: -1, panels: 0, late: false };
        for (const how of ['json', 'text']) {
          const read = Response.prototype[how];
          Response.prototype[how] = async function got() {
            const v = await read.call(this);
            setTimeout(() => {
              if (v?.jobs) window.__got.home = Number(v.health.at(-1).raw.match(/\d+/)[0]);
              if (new URL(this.url).pathname.endsWith('/api/panel')) window.__got.panels++;
              if (typeof v === 'string' && v.includes('"late":true')) window.__got.late = true;
            }, 0);
            return v;
          };
        }
      });
      await page.route('**/api/home*', async (r) => {
        await st.homeGate;
        if (st.down) return r.abort();
        const res = await refetch(r);
        if (!res) return;
        const snap = await res.json();
        for (const j of snap.jobs) j.version += st.n;
        tweak(snap);
        st.jobs = snap.jobs;
        snap.health = [{ raw: '一直都在', since: snap.at }, { raw: `第 ${st.n} 包`, since: snap.at }];
        // 不說自己是假後端：畫面才不會把按過的結果疊回去，換版看得到。
        const headers = { ...res.headers() };
        delete headers['x-fake-backend'];
        await r.fulfill({ response: res, headers, json: snap });
      });
      // 打開面板自動送的「看過這件」不收：不多重畫、也不跟這裡要看的那筆疊在一起。
      await page.route('**/api/press*', (r) => (r.request().postDataJSON().action === 'job_seen' ? r.fulfill({ json: { format: 4, ok: false, error: 'refused', reason: 'not_now' } }) : r.fallback()));
      await page.route('**/api/panel?*', async (r) => {
        await st.panelGate;
        if (st.panelBad) return r.fulfill({ json: { format: 4, ok: false, error: 'server', raw: '壞了' } });
        await r.continue();
      });
    },
  });
  const { page } = got;
  const at = { ms: 0 };
  const t = {
    page, st,
    // 換一版，等頁面收下。
    turn: async () => {
      const n = ++st.n;
      await page.evaluate(() => window.__events.dispatchEvent(new Event('changed')));
      await page.waitForFunction((x) => window.__got.home >= x, n);
    },
    drawn: () => page.evaluate((n) => document.getElementById('sys').textContent.includes(`第 ${n} 包`), st.n),
    // 壓住某個動作的回應，回放行的那一下：等到頁面讀完、照著做完才回來。
    late: async (action) => {
      let free;
      const wait = new Promise((ok) => { free = ok; });
      await page.route('**/api/press*', async (r) => {
        const sent = r.request().postDataJSON();
        if (sent.action !== action) return r.fallback();
        await wait;
        // 帶著那件回來：畫面不用再抓一次整包，讀完就接著做成功之後的事。
        await r.fulfill({ json: { format: 4, ok: true, job: st.jobs.find((j) => j.id === sent.job), late: true } });
      });
      return async () => {
        free();
        await page.waitForFunction(() => window.__got.late);
      };
    },
    // 停住頁面的時鐘；之後 pass 往前撥。
    freeze: async () => {
      at.ms = await page.evaluate(() => Date.now());
      await setClock(page, at.ms);
    },
    pass: async (ms) => setClock(page, (at.ms += ms)),
    // 壓住一種回應，回放行的那一下。
    gate: (key) => {
      let free;
      const mine = new Promise((ok) => { free = ok; });
      st[key] = mine;
      // 只放行自己壓住的：後來又壓了一道的不動它。
      return () => { if (st[key] === mine) st[key] = null; free(); };
    },
    panels: () => page.evaluate(() => window.__got.panels),
    panelsTo: (n) => page.waitForFunction((x) => window.__got.panels >= x, n),
    open: async (id, code) => {
      await page.click(openBtn(id));
      await page.waitForSelector(`${footBtn(code)}:not([disabled])`);
      await page.waitForFunction(() => !document.getElementById('panel').textContent.includes('讀取中…'));
    },
    // 那顆現在寫什麼；旁邊那句在不在（面板底部、或給的那一塊）。
    label: (sel) => page.textContent(sel),
    told: (where = '#panel .pf') => page.evaluate(([w, s]) => !!document.querySelector(w)?.textContent.includes(s), [where, CHANGED_SAY]),
    hold: async (sel) => {
      await page.locator(sel).first().hover();
      await page.mouse.down();
    },
    // 手指按住，回「放開」與「被取消」。
    finger: async (sel) => {
      const box = await page.locator(sel).first().boundingBox();
      const c = await page.context().newCDPSession(page);
      await c.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x: box.x + 8, y: box.y + 8 }] });
      return (type = 'touchEnd') => c.send('Input.dispatchTouchEvent', { type, touchPoints: [] });
    },
    // 數那顆收到幾次 click；按住之前叫。
    count: (sel) => page.evaluate((s) => {
      window.__hits = 0;
      document.addEventListener('click', (e) => e.target.closest?.(s) && window.__hits++, true);
    }, sel),
    hits: () => page.evaluate(() => window.__hits),
    // 放開後該補畫的都畫了：等到畫出最新那包。
    settled: () => page.waitForFunction((n) => document.getElementById('sys').textContent.includes(`第 ${n} 包`), st.n),
  };
  return { ...got, t };
}

async function checkHeld(browser, base, out) {
  const bad = [];
  const consoleErrors = [];
  const list = [];
  const add = (name, go, opts) => list.push({ name, go, opts });
  const same = (no, got, want, what) => JSON.stringify(got) === JSON.stringify(want) || no(`${what}是 ${JSON.stringify(got)}，該是 ${JSON.stringify(want)}`);

  // 〔標示已讀〕按住時全文到了：滑鼠、手指、空白鍵放開後各送一次；手指滑走的不送、畫面照樣補上。
  for (const [how, n] of [['滑鼠', 1], ['手指', 1], ['空白鍵', 1], ['手指滑走', 0]]) {
    add(`按住〔標示已讀〕時全文到了（${how}）`, async ({ page, t, st }, no) => {
      await page.click('#side [data-entry="reports"]');
      const before = await t.panels();
      const free = t.gate('panelGate');
      await page.click('#panel [data-row="reports:32"] [data-item="32-full"]');
      const sel = '#panel .pf [data-item="32-seen"]';
      await page.waitForSelector(sel);
      let up;
      if (how === '滑鼠') {
        await t.hold(sel);
        up = () => page.mouse.up();
      } else if (how === '空白鍵') {
        await page.focus(sel);
        await page.keyboard.down('Space');
        up = () => page.keyboard.up('Space');
      } else {
        const end = await t.finger(sel);
        up = () => end(how === '手指' ? 'touchEnd' : 'touchCancel');
      }
      free();
      await t.panelsTo(before + 1);
      if (await page.$('#panel .pb .doc')) no('按著時就把全文畫上去了');
      await up();
      if (!(await appear(page, '#panel .pb .doc'))) no('放開後沒補上全文');
      if (n) await page.waitForSelector('#panel .pf .res.ok').catch(() => {});
      same(no, st.sent.length, n, '送出次數');
    }, { touch: how.startsWith('手指') });
  }

  // 每一塊各挑一顆：按住、換一版、放開，按得到；按著時沒換、放開後換了。
  const places = [
    ['頁頂〔收起〕', '#sys [data-fold]'],
    ['左欄〔回報〕', '#side [data-entry="reports"]'],
    ['總表〔檢視摘要〕', openBtn(412)],
    ['總表〔全部看過〕', '#board .bh [data-button="B08"]'],
    ['清單〔檢視全文〕', '#panel [data-item="32-full"]', '#side [data-entry="reports"]'],
    ['面板分頁', '#panel [data-tab="plan"]', openBtn(412)],
    ['勾選框', '#panel label.chk', openBtn(412)],
    ['「收尾」的摺疊標題', '#wrap details[data-fold] > summary', null, 'wrap-up'],
  ];
  for (const [what, sel, first, f] of places) {
    add(`按住${what}時換了一版`, async ({ page, t }, no) => {
      if (first) await page.click(first);
      await page.waitForSelector(sel);
      // 內容到了會把底下的往下推：等它到了再按，不然會按到旁邊。
      await page.waitForFunction(() => !document.getElementById('panel').textContent.includes('讀取中…'));
      const isOpen = () => page.evaluate((s) => document.querySelector(s)?.closest('details')?.open ?? null, sel);
      const was = await isOpen();
      await t.count(sel);
      await t.hold(sel);
      await t.turn();
      if (await t.drawn()) no('按著時就重畫了');
      await page.mouse.up();
      await t.settled().catch(() => no('放開後沒補畫'));
      if (!(await t.hits())) no('放開後那一下沒算');
      if (was !== null && (await isOpen()) === was) no('補畫之後又變回按之前的樣子');
    }, { f });
  }

  for (const how of ['滑鼠', '空白鍵']) {
    add(`按住內文的產出檔名時換了一版（${how}）`, async ({ page, t }, no) => {
      await fileRefRoutes(page);
      await page.click(openBtn(460));
      const sel = refSel('搜尋秒數.csv');
      await page.waitForSelector(sel);
      await t.count(sel);
      if (how === '滑鼠') await t.hold(sel);
      else {
        await page.focus(sel);
        await page.keyboard.down('Space');
      }
      await t.turn();
      if (await t.drawn()) no('按著時就重畫了');
      await (how === '滑鼠' ? page.mouse.up() : page.keyboard.up('Space'));
      if (!(await appear(page, '#panel [data-tab="outputs"][aria-selected="true"]'))) no('放開後沒打開');
      same(no, await t.hits(), 1, '那個檔名收到的 click 次數');
    }, { f: 'review' });
  }

  // 不經過整頁重畫的那幾個入口。
  add('按住〔收起〕時每 30 秒換字', async ({ page, t }, no) => {
    const sel = '#sys [data-fold]';
    await t.count(sel);
    await t.hold(sel);
    await t.turn();
    await page.evaluate(() => window.__tick());
    if (await t.drawn()) no('按著時換字把整條重畫了');
    await page.mouse.up();
    await t.settled().catch(() => no('放開後沒補畫'));
    if (!(await t.hits())) no('放開後那一下沒算');
  });
  add('按住〔收起〕時〔重新整理〕有了結果', async ({ page, t, st }, no) => {
    const sel = '#sys [data-fold]';
    st.down = true;
    await page.evaluate(() => window.__events.dispatchEvent(new Event('changed')));
    await page.waitForSelector('[data-sys="stale"] [data-button="B02"]');
    const free = t.gate('homeGate');
    await page.click('[data-sys="stale"] [data-button="B02"]');
    await page.waitForFunction(() => document.querySelector('[data-refresh="note"]')?.textContent === '處理中…');
    await t.count(sel);
    await t.hold(sel);
    const failed = page.waitForEvent('requestfailed', (r) => r.url().includes('api/home'));
    free();
    await failed;
    const note = () => page.evaluate(() => document.querySelector('[data-refresh="note"]')?.textContent ?? null);
    await page.evaluate(() => new Promise((ok) => { setTimeout(ok, 50); }));
    if ((await note()) !== '處理中…') no('按著時就把頁頂重畫了');
    await page.mouse.up();
    if (!(await page.waitForFunction(() => document.querySelector('[data-refresh="note"]')?.textContent === '仍無法連線', null, { timeout: 3000 }).then(() => true, () => false))) no(`放開後寫「${await note()}」`);
    if (!(await t.hits())) no('放開後那一下沒算');
  }, { expectNet: true });
  // 選好晚點提醒，面板會自己關、總表那行亮一下：按著的那顆照樣算；按了之後打開的面板不會被關掉。
  for (const [what, sel, want] of [['左欄〔回報〕', '#side [data-entry="reports"]', 'list:reports'], ['同一件的〔檢視摘要〕', openBtn(412), 'job:412'], ['按住後拖開', openBtn(412), null]]) {
    add(`面板要自己關時按著${what}`, async ({ page, t }, no) => {
      await t.open(412, 'B14');
      const free = await t.late('snooze_set');
      await page.click(footBtn('B11'));
      await page.click('#panel .pf .pick [data-button="B11"]');
      await t.hold(sel);
      // 按住之後才做記號：打開面板時自動送的那筆回來也會重畫一次。
      await page.locator(sel).first().evaluate((e) => { e.dataset.mine = 'yes'; });
      await free();
      const panel = () => page.evaluate(() => { const e = document.getElementById('panel'); return e.hidden ? null : e.dataset.panel; });
      if ((await panel()) !== 'job:412') no('按著時面板就關了');
      if ((await page.locator(sel).first().getAttribute('data-mine')) !== 'yes') no('按著時那顆被換掉了');
      if (!want) await page.mouse.move(5, 5);
      await page.mouse.up();
      if (!(await page.waitForFunction((k) => { const e = document.getElementById('panel'); return (e.hidden ? null : e.dataset.panel) === k; }, want, { timeout: 3000 }).then(() => true, () => false))) no(`放開後面板是 ${await panel()}，該是 ${want}`);
      await page.evaluate(() => new Promise((ok) => { setTimeout(ok, 50); }));
      same(no, await panel(), want, '補畫之後的面板');
    });
  }
  // 送意見成功後畫面自己切到「對話」：按〔關閉〕的照樣關；按了又拖開的，放開後從對話的最上面開始。
  for (const [what, sel, drag] of [['按住〔關閉〕', '#panel .ph .close', false], ['按住〔檢視摘要〕又拖開', openBtn(412), true]]) {
    add(`${what}時意見送出去了`, async ({ page, t }, no) => {
      await t.open(414, 'B18');
      const free = await t.late('mockup_comment');
      await page.fill('#panel .pf textarea', '改一下');
      await page.click(footBtn('B18'));
      if (drag) {
        // 內容框壓矮，兩個分頁都捲得動。
        await page.evaluate(() => {
          const css = new CSSStyleSheet();
          css.replaceSync('#panel .pb{height:60px!important;flex:none!important;overflow:auto!important}');
          document.adoptedStyleSheets = [css];
          document.querySelector('#panel .pb').scrollTop = 50;
        });
      }
      await t.hold(sel);
      await free();
      const tab = () => page.textContent('#panel [role="tab"].on');
      if ((await tab()) !== '摘要') no(`按著時就切到「${await tab()}」`);
      if (drag) await page.mouse.move(5, 5);
      await page.mouse.up();
      if (drag) {
        await page.waitForFunction(() => document.querySelector('#panel [role="tab"].on')?.textContent === '對話', null, { timeout: 3000 }).catch(() => no('放開後沒切到「對話」'));
        // 找到與讀出在同一刻做完：分開做，中間重畫就會讀到換下來的那塊。
        const top = () => page.evaluate(() => document.querySelector('#panel .pb').scrollTop);
        same(no, await top(), 0, '捲動位置');
        await page.evaluate(() => { document.querySelector('#panel .pb').scrollTop = 30; });
        await t.turn();
        await t.settled();
        same(no, await top(), 30, '自己捲過、又收到新資料之後，捲動位置');
      } else if (!(await page.waitForFunction(() => document.getElementById('panel').hidden, null, { timeout: 3000 }).then(() => true, () => false))) no('放開後面板沒關');
    });
  }

  // 要按兩下的〔核准〕。
  const B14 = footBtn('B14');
  const refused = async (t, no, what, sel = B14, where) => {
    same(no, t.st.sent, [], `${what}送出`);
    if (!(await t.told(where))) no(`${what}沒寫「${CHANGED_SAY}」`);
    const label = await t.label(sel);
    if (label.startsWith('確定')) no(`${what}按鈕還停在「${label}」`);
  };
  add('〔核准〕沒換版', async ({ page, t, st }, no) => {
    await t.open(412, 'B14');
    await t.freeze();
    await page.click(B14);
    await t.pass(700);
    await page.click(B14);
    await page.waitForSelector('#panel .pf .res.ok').catch(() => no('沒寫完成'));
    same(no, st.sent, ['plan_approve v7'], '送出');
  });
  for (const nth of ['第一下', '第二下']) {
    add(`〔核准〕${nth}按住時換版`, async ({ page, t }, no) => {
      await t.open(412, 'B14');
      await t.freeze();
      if (nth === '第二下') {
        await page.click(B14);
        await t.pass(700);
      }
      await t.hold(B14);
      await t.turn();
      await page.mouse.up();
      await t.settled();
      await refused(t, no, '放開後');
    });
  }
  for (const width of WIDTHS) {
    add(`〔核准〕兩下之間換版（寬 ${width}）`, async ({ page, t, st }, no) => {
      await t.open(412, 'B14');
      await t.freeze();
      await page.click(B14);
      await page.waitForFunction((s) => document.querySelector(s)?.textContent === '確定核准？', B14);
      await t.turn();
      await refused(t, no, '什麼都不按，');
      await page.waitForSelector(`${B14}:not([disabled])`);
      await page.$eval('#panel .pf', (e) => e.scrollIntoView({ block: 'end' }));
      if ((await measure(page)).hscroll) no('有橫向捲動');
      await snap(page, { path: join(out, `held-changed-${width}.png`) });
      if (width !== WIDTHS[0]) return;
      await page.click(B14);
      await refused(t, no, '剛換上來就按');
      await t.pass(700);
      await page.click(B14);
      if (await t.told()) no('看過再按第一下，那句還在');
      await t.pass(700);
      await page.click(B14);
      await page.waitForSelector('#panel .pf .res.ok, #panel .pf .res.bad').catch(() => {});
      same(no, st.sent, ['plan_approve v8'], '看過再按兩下，送出');
    }, { width });
  }

  // 按一下就送的兩顆。
  for (const [code, id, action, v] of [['B57', 470, 'direction_ok', 3], ['B17', 414, 'mockup_accept', 5]]) {
    const sel = footBtn(code);
    const name = code === 'B57' ? '〔確認方向〕' : '〔示意圖確認，繼續〕';
    add(`${name}平常按`, async ({ page, t, st }, no) => {
      await t.open(id, code);
      await t.freeze();
      await page.click(sel);
      await page.waitForSelector('#panel .pf .res.ok, #panel .pf .res.bad').catch(() => {});
      same(no, st.sent, [`${action} v${v}`], '送出');
    });
    add(`${name}手指按住時換版`, async ({ t }, no) => {
      await t.open(id, code);
      const end = await t.finger(sel);
      await t.turn();
      await end();
      await t.settled();
      await refused(t, no, '放開後', sel);
    }, { touch: true });
    add(`${name}剛換上來就按、滿 0.6 秒再按`, async ({ page, t, st }, no) => {
      await t.open(id, code);
      await t.freeze();
      await t.turn();
      await page.click(sel);
      await refused(t, no, '剛換上來就按', sel);
      await t.pass(CONFIRM_GAP_MS - 1);
      await page.click(sel);
      same(no, st.sent, [], '差 1 毫秒滿 0.6 秒，送出');
      await t.pass(1);
      await page.click(sel);
      await reach(page, () => st.sent.length > 0);
      same(no, st.sent, [`${action} v${v + 1}`], '滿 0.6 秒，送出');
    });
    add(`${name}關掉再打開、內容晚到時馬上按`, async ({ page, t }, no) => {
      await t.open(id, code);
      await t.freeze();
      await page.click('#panel .ph .close');
      const free = t.gate('panelGate');
      await t.turn();
      await page.click(openBtn(id));
      await page.waitForSelector(`${sel}[disabled]`);
      await t.pass(5000); // 換版已經過很久，只剩「內容剛畫上來」擋得住
      free();
      await page.click(sel);
      await refused(t, no, '內容一到就按', sel);
    });
  }
  // 第一次打開、內容還在路上就換版：先畫上來的是舊的那版，新的到了一樣是剛換上來。
  for (const [code, id] of [['B57', 470], ['B17', 414]]) {
    const sel = footBtn(code);
    add(`${code === 'B57' ? '〔確認方向〕' : '〔示意圖確認，繼續〕'}第一次打開途中換版、新內容一到就按`, async ({ page, t }, no) => {
      await t.freeze();
      const n = await t.panels();
      const free1 = t.gate('panelGate');
      await page.click(openBtn(id));
      await t.turn();
      const free2 = t.gate('panelGate');
      free1();
      await t.panelsTo(n + 1);
      await t.pass(5000);
      free2();
      await page.click(sel);
      await refused(t, no, '新內容一到就按', sel);
    });
  }
  // 同時欠整頁與面板兩筆、新內容又晚到：補畫會連著畫兩次，舊內容不能當成新版。
  add('按住〔關閉〕時兩種重畫都欠著，內容晚到馬上按〔確認方向〕', async ({ page, t }, no) => {
    const sel = footBtn('B57');
    await t.open(470, 'B57');
    await t.freeze();
    const first = await t.panels();
    const free1 = t.gate('panelGate');
    await t.turn();
    await t.hold('#panel .ph .close');
    free1();
    await t.panelsTo(first + 1);
    const free2 = t.gate('panelGate');
    await t.turn();
    await page.mouse.move(5, 400);
    await page.mouse.up();
    await t.settled();
    await t.pass(5000);
    free2();
    await t.panelsTo(first + 2);
    await page.click(sel);
    await refused(t, no, '內容一到就按', sel);
  });

  // 要按兩下的其他幾顆：剛換上來就按第一下也不算。
  const others = [
    ['〔核准〕', 'normal', 412, B14],
    ['「收尾」的〔合併〕', 'wrap-up', null, '#wrap [data-job="611"] [data-button="B24"]', '#wrap [data-job="611"]'],
    ['總表〔做到好〕', 'normal', null, '#board [data-job="414"] [data-button="B83"]', '#board [data-job="414"]'],
    ['〔檢查通過後自動合併〕', 'trouble', 458, '#panel .pf input[data-button="B25"]', '#panel .pf', '#panel button.confirm[data-button="B25"]'],
  ];
  for (const [what, f, id, sel, where, red = sel] of others) {
    add(`${what}剛換上來就按第一下`, async ({ page, t, st }, no) => {
      if (id) await t.open(id, sel.match(/"(B\d+)"/)[1]);
      await t.freeze();
      await t.turn();
      await page.click(sel);
      same(no, st.sent, [], '送出');
      if (!(await t.told(where))) no(`沒寫「${CHANGED_SAY}」`);
      const armed = () => page.evaluate((s) => document.querySelector(s)?.textContent.startsWith('確定') ?? false, red);
      if (await armed()) no('變成在等第二下');
      await t.pass(700);
      await page.click(sel);
      if (!(await armed())) no('隔 0.7 秒再按，沒變成等第二下');
      same(no, st.sent, [], '隔 0.7 秒按第一下，送出');
    }, { f });
  }
  // 總表與「收尾」列上的：兩下之間換版，不必再按就變回原字、寫那句。
  for (const [what, f, , sel, where] of others.filter((x) => x[2] === null)) {
    add(`${what}兩下之間換版`, async ({ page, t, st }, no) => {
      await t.freeze();
      await page.click(sel);
      if (!(await t.label(sel)).startsWith('確定')) no('第一下沒變成等第二下');
      await t.turn();
      await refused(t, no, '什麼都不按，', sel, where);
    }, { f });
  }
  // 第一次打開、內容還沒到就按得動的：剛換版那一下一樣不算，過了照常。
  add('〔併回 main〕第一次打開、內容還沒到就按', async ({ page, t, st }, no) => {
    const sel = footBtn('B51');
    await t.freeze();
    const free = t.gate('panelGate');
    await page.click(openBtn(433));
    await page.waitForSelector(sel);
    await t.turn();
    await page.click(sel);
    await refused(t, no, '剛換版就按', sel);
    await t.pass(700);
    await page.click(sel);
    if (!(await t.label(sel)).startsWith('確定')) no('隔 0.7 秒再按，沒變成等第二下');
    same(no, st.sent, [], '送出');
    free();
  });
  // 同一版關掉再打開不是換版：馬上按就算。
  add('〔確認方向〕沒換版、關掉再打開馬上按', async ({ page, t, st }, no) => {
    await t.open(470, 'B57');
    await t.freeze();
    await page.click('#panel .ph .close');
    await page.click(openBtn(470));
    await page.click(footBtn('B57'));
    await reach(page, () => st.sent.length > 0);
    same(no, st.sent, ['direction_ok v3'], '送出');
  });
  // 取消勾是往安全的方向：面板上還是上一版也照樣按得動。
  add('面板上還是上一版時取消勾〔檢查通過後自動合併〕', async ({ page, t, st }, no) => {
    const sel = '#panel .pf input[data-button="B25"]';
    await t.open(458, 'B25');
    const free = t.gate('panelGate');
    await t.turn();
    if (await page.evaluate((x) => document.querySelector(x).disabled, sel)) no('按不動');
    else {
      await page.click(sel);
      await reach(page, () => st.sent.length > 0);
      same(no, st.sent, ['pr_merge_agree v14'], '送出');
    }
    free();
  }, { f: 'trouble', tweak: (snap) => { snap.jobs.find((j) => j.id === 458).grants.merge = true; } });
  // 換版後新內容晚到、抓不到：面板上還是上一版的字，要看過才同意的都按不動；內容一到就按也不算。
  const olds = [
    ['〔併回 main〕', 'normal', 433, footBtn('B51')],
    ['〔檢查通過後自動合併〕', 'trouble', 458, '#panel .pf input[data-button="B25"]', '#panel button.confirm[data-button="B25"]'],
    ['〔放行〕', 'trouble', 452, footBtn('B73')],
    ['〔仍要開始〕', 'trouble', 460, footBtn('B72')],
    ['〔跳過〕', 'trouble', 467, footBtn('B82')],
  ];
  for (const [what, f, id, sel, red = sel] of olds) {
    add(`${what}面板上還是上一版`, async ({ page, t, st }, no) => {
      await t.open(id, sel.match(/"(B\d+)"/)[1]);
      await t.freeze();
      const can = () => page.evaluate((s) => document.querySelector(s)?.disabled === false, sel);
      // 沒換版、只是重開時這次抓不到：字已經看過了，照樣按得動。
      let n = await t.panels();
      st.panelBad = true;
      await page.click('#panel .ph .close');
      await page.click(openBtn(id));
      await t.panelsTo(++n);
      if (!(await can())) no('沒換版、只是重抓失敗，就按不動了');
      st.panelBad = false;
      await page.click('#panel .ph .close');
      await page.click(openBtn(id));
      await t.panelsTo(++n);
      const free = t.gate('panelGate');
      await t.turn();
      await t.pass(5000); // 換版已經過很久
      if (await can()) no('新內容還沒到就按得動');
      free();
      await t.panelsTo(n + 1);
      await page.click(sel);
      if (!(await t.told())) no(`內容一到就按，沒寫「${CHANGED_SAY}」`);
      if (await page.evaluate((s) => document.querySelector(s)?.textContent.startsWith('確定') ?? false, red)) no('內容一到就按，變成在等第二下');
      st.panelBad = true;
      await t.turn();
      await t.panelsTo(n + 2);
      if (await can()) no('抓不到新內容，照樣按得動');
      if (!(await page.textContent('#panel .pf')).includes('無法取得內容')) no('抓不到時沒寫為什麼按不動');
      same(no, st.sent, [], '送出');
    }, { f });
  }
  // 退回不是同意：寫到一半換了一版照樣送得出去。
  add('〔退回重寫〕兩下之間換版', async ({ page, t, st }, no) => {
    const sel = footBtn('B70');
    await t.open(412, 'B70');
    await t.freeze();
    await page.locator('#panel .pf textarea').first().fill('太長');
    await page.click(sel);
    await t.turn();
    if ((await page.locator('#panel .pf textarea').first().inputValue()) !== '太長') no('寫到一半的字不見了');
    await t.pass(700);
    await page.click(sel);
    await page.waitForSelector('#panel .pf .res.ok, #panel .pf .res.bad').catch(() => {});
    same(no, st.sent, ['plan_return v8'], '送出');
  });

  const left = [...list];
  await Promise.all(Array.from({ length: HELD_AT_ONCE }, async () => {
    while (left.length) {
      const { name, go, opts } = left.shift();
      const no = (s) => bad.push(`${name}：${s}`);
      const h = await openHeld(browser, base, opts);
      try {
        if (await waitReady(h.page)) await go({ page: h.page, t: h.t, st: h.t.st }, no);
        else no('頁面沒畫完');
      } catch (e) {
        no(String(e?.message ?? e).split('\n')[0]);
      }
      consoleErrors.push(...h.consoleErrors.map((e) => `${name}：${e}`));
      await h.page.close();
    }
  }));
  seen.held = list.length;
  return { bad, consoleErrors };
}

// 要按兩下的按鈕，按完第一下手不用動，原地再按就是同一顆（checkInPlace）。
// 用真的滑鼠座標按，不用 locator.click：它會自己找到移走的按鈕，位移就看不出來。頁面的時鐘停住再往前撥，不等真的 0.7 秒。
// 1280、1920 是電腦常見寬度，1000 是版面收窄前，390 是手機：按鈕擠不擠得下、面板往上還是往下長都跟寬度有關。
const PLACE_WIDTHS = [1000, 1280, 1920, 390];
// 一個瀏覽器裡同時開幾頁：2026-12-26 單獨跑 8 頁約 18 秒、6 頁約 28 秒。電腦換了、開始有頁等到逾時才調小。
const PLACE_AT_ONCE = 8;
const HINT_SAY = '請輸入內容';
const LONG_BAD = '控制程式說這件剛剛被另一個動作改過，請先重新整理再看一次，還是不行就到終端機看紀錄再決定';
// 沒寫字就送不出去的；〔退回修改〕看原因框是不是已經先填好。其他的原地按兩下剛好送一次。
const NEEDS_WORDS = new Set(['B23', 'B44 放棄', 'B70']);
// 原地第二下是收起、不送的：取消勾跳出確認後，再點勾選框等於不改了。真的送出由「改成低」那條按紅色那顆守。
const FOLDS = new Set(['B76 降為低風險', 'B76 移除標記']);

async function openPlace(browser, base, f, width, tweak = null) {
  const got = await openPage(browser, width, `${base}?f=${f}`, {
    expectNet: true, // 有幾份假資料沒有面板內容，打開會是 404
    clock: true,
    before: async (page) => {
      page.setDefaultTimeout(SLOW_MS);
      // 送出在頁面裡就攔下：按下去的那一刻就數得到，不必等網路。給了 __answer 照它回，沒給當成斷線。
      await page.addInitScript(() => {
        const real = window.fetch;
        window.__sent = [];
        window.__reading = 0; // 還有幾份面板內容沒讀完
        window.__answer = null;
        window.fetch = async (url, init) => {
          const path = new URL(url, location.href).pathname;
          if (path.endsWith('/api/home')) {
            const res = await real(url, init);
            window.__jobs = (await res.clone().json()).jobs;
            return res;
          }
          if (path.endsWith('/api/panel')) {
            window.__reading++;
            try {
              const res = await real(url, init);
              return new Response(await res.text(), res);
            } finally {
              window.__reading--;
            }
          }
          if (!path.endsWith('/api/press')) return real(url, init);
          const body = JSON.parse(init.body);
          if (body.action !== 'job_seen') window.__sent.push(body.button);
          const reply = body.action === 'job_seen' ? { format: 4, ok: false, error: 'refused', reason: 'not_now' } : window.__answer?.(body);
          if (!reply) throw new TypeError('斷線');
          return new Response(JSON.stringify(reply), { headers: { 'content-type': 'application/json' } });
        };
      });
      if (tweak) {
        await page.route('**/api/home*', async (r) => {
          const res = await refetch(r);
          if (!res) return;
          const snap = await res.json();
          tweak(snap);
          await r.fulfill({ response: res, json: snap });
        });
      }
    },
  });
  const { page } = got;
  if (!(await waitReady(page))) throw new Error('頁面沒畫完');
  let ms = await page.evaluate(() => Date.now());
  const pass = (n) => setClock(page, (ms += n));
  await pass(0);
  await page.evaluate(async (twice) => {
    const act = await import('/js/act.js');
    const { redraw } = await import('/js/main.js');
    const tick = () => new Promise((ok) => { setTimeout(ok, 0); });
    const seenEl = (e) => !!e && e.getClientRects().length > 0;
    const p = (window.__place = {
      act, redraw, tick,
      // 頁頂的提醒先收起來：手機寬時它長到蓋住面板底部的按鈕，那是另一回事。
      clear: () => { for (let e; (e = document.querySelector('#sys [data-fold]')); ) e.click(); },
      close: () => [...document.querySelectorAll('#panel .close, #panel .back')].find(seenEl)?.click(),
      unfold: () => [...document.querySelectorAll('#board button')].find((e) => e.textContent === '全部攤開')?.click(),
      // 等面板內容讀完、畫上去：內容晚到時面板會變高，按鈕本來就會跟著動。
      read: async () => {
        // 只防卡死：一圈約 4 毫秒，2000 圈約 8 秒，平常幾圈就讀完。電腦忙到常常等滿才放寬。
        for (let i = 0; window.__reading; i++) {
          if (i === 2000) throw new Error('面板一直沒讀完');
          await tick();
        }
        for (let i = 0; i < 5; i++) await tick();
      },
      open: async (id) => {
        p.at = id;
        document.querySelector(`#board [data-job="${id}"] [data-button="B10"], #wrap [data-job="${id}"] [data-button="B10"]`).click();
        await p.read();
        await Promise.all([...document.querySelectorAll('#panel img')].map((e) => e.decode().catch(() => {})));
      },
      // 這顆是 TWICE 的哪一項；不用按兩下、按不動、看不到的回 null。
      item: (e) => {
        if (e.disabled || !seenEl(e)) return null;
        const c = e.dataset.button;
        const v = e.type === 'checkbox' ? `${c} ${!e.checked ? '啟用' : window.__jobs.find((j) => j.id === p.at)?.look?.off === 'low' ? '降為低風險' : '移除標記'}` : `${c} ${e.textContent}`;
        return [c, v].find((x) => twice.includes(x)) ?? null;
      },
      // 這一區要按兩下的（「收尾」畫在總表裡，另外算一區）。sig 一樣的是同一種排法：同一區、同一顆、那排按鈕也相同（總表另分是不是組裡最後一列，框會不會被切掉看它）。停用原因不算，另有一輪專驗很長的。
      list: (zone, job) => [...document.querySelectorAll(`${zone} [data-button]`)].filter((e) => p.item(e) && (zone !== '#board' || !e.closest('#wrap'))).map((e) => {
        const id = job ?? Number(e.closest('[data-job]').dataset.job);
        const foot = zone === '#panel .pf';
        const around = foot ? document.querySelectorAll('#panel .pf :is([data-button],textarea)') : e.closest('.acts, .r, .right').children;
        const last = !foot && !e.closest('.row')?.nextElementSibling;
        const sel = `${zone} ${foot ? '' : `[data-job="${id}"] `}[data-button="${e.dataset.button}"]${e.dataset.to ? `[data-to="${e.dataset.to}"]` : ''}${e.type === 'checkbox' ? '[type="checkbox"]' : ''}`;
        return { zone, id, item: p.item(e), sel, sig: JSON.stringify([zone, p.item(e), last, [...around].map((x) => x.dataset.button ?? x.className)]) };
      }),
      box: (sel) => { const r = document.querySelector(sel)?.getBoundingClientRect(); return r?.width ? [r.x, r.y, r.width, r.height].map((n) => Math.round(n * 10) / 10) : null; },
      // 先做出上一次的結果，走真的那條路。job 是手上那包裡的那件。
      before: async (kind, id) => {
        act.resetAct();
        const job = window.__jobs.find((j) => j.id === id);
        if (kind === '完成' || kind === '沒成功') {
          window.__answer = () => (kind === '完成' ? { format: 4, ok: true, job } : { format: 4, ok: false, error: 'server', raw: window.__long });
          await act.press({ code: 'B56', key: 'place', job, input: {} });
          window.__answer = null;
        } else if (kind === '剛更新') await act.press({ code: 'B57', job: { ...job, version: job.version - 1 } });
        else if (kind === '提醒') act.hint(job, window.__hint);
        redraw();
      },
      // 跳出來的框有沒有被外面那幾層切掉、四個角點不點得到。
      cut: () => {
        const box = document.querySelector('.over > :is(.reason, .pop)');
        if (!box) return null;
        const r = box.getBoundingClientRect();
        for (let n = box.parentElement; n && n !== document.body; n = n.parentElement) {
          if (getComputedStyle(n).overflowY === 'visible') continue;
          const o = n.getBoundingClientRect();
          if (r.top < o.top - 1 || r.bottom > o.bottom + 1) return `被 .${n.className} 切掉`;
        }
        if (r.left < 0 || r.right > document.documentElement.clientWidth) return '超出畫面左右';
        if (r.top < -1 || r.bottom > innerHeight + 1) return '超出畫面上下，看不到';
        for (const [x, y] of [[r.left + 4, r.top + 4], [r.right - 4, r.top + 4], [r.left + 4, r.bottom - 4], [r.right - 4, r.bottom - 4]]) {
          const top = document.elementFromPoint(x, y);
          if (!top) continue; // 那一點在畫面外（差不到 1 像素也算）：沒有東西蓋住它
          if (!box.contains(top) && !top.closest('.top')) return `被 .${top.className} 蓋住`;
        }
        return null;
      },
    });
  }, [...TWICE]);
  await page.evaluate(([long, hint]) => { window.__long = long; window.__hint = hint; }, [LONG_BAD, HINT_SAY]);
  await page.evaluate(() => { window.__place.clear(); window.__place.close(); window.__place.unfold(); });
  return { ...got, pass };
}

// 對 sel 那顆原地按兩下，對不上的寫進 no。gone：按第一下就該看不到的字；stays：還沒看過、不能收的字。
async function pressInPlace({ page, pass }, { sel, item }, no, { gone = null, stays = null, wait = 5000 } = {}) {
  await pass(wait); // 離上一顆夠久：不會被當成連點，剛換版的 0.6 秒也過了
  const at = await page.evaluate(async (s) => {
    const e = document.querySelector(s);
    if (!e) return null;
    e.scrollIntoView({ block: 'nearest' });
    // 頁頂那條黏在上面：捲到它底下的再捲下來。
    const top = document.querySelector('.top').getBoundingClientRect().bottom;
    if (e.getBoundingClientRect().top < top) scrollBy(0, e.getBoundingClientRect().top - top - 8);
    window.__sent.length = 0;
    return window.__place.box(s);
  }, sel);
  if (!at) return no('量不到位置');
  const mid = [at[0] + at[2] / 2, at[1] + at[3] / 2];
  await page.mouse.click(...mid);
  await pass(700);
  const got = await page.evaluate(async ([s, x, y, gone]) => {
    await window.__place.tick();
    const e = document.querySelector(s);
    const hit = document.elementFromPoint(x, y);
    const foot = document.querySelector('#panel .pf');
    const res = [...document.querySelectorAll('.res[data-room]')];
    return {
      box: window.__place.box(s), same: !!hit && (e.contains(hit) || e.closest('label')?.contains(hit) === true), on: hit?.textContent.slice(0, 20),
      armed: e.type === 'checkbox' ? !!document.querySelector('#panel .pop .confirm') : e.classList.contains('confirm'),
      empty: document.querySelector('.reason input')?.value === '' || (e.dataset.button === 'B70' && !foot.querySelector('textarea:not(.crit-edit *)').value.trim()),
      cut: window.__place.cut(), sent: window.__sent.length, text: [...document.querySelectorAll('.res')].map((r) => r.textContent),
      shown: !!gone && res.some((r) => getComputedStyle(r, '::after').visibility !== 'hidden'),
    };
  }, [sel, ...mid, gone]);
  if (JSON.stringify(got.box) !== JSON.stringify(at)) no(`按第一下後位置與大小從 ${at} 變成 ${got.box}`);
  if (!got.armed) no('按第一下後沒變成〔確定…？〕');
  if (!got.same) no(`原地是「${got.on}」，不是同一顆`);
  if (got.sent) no(`按第一下就送了 ${got.sent} 次`);
  if (got.cut) no(`跳出來的框${got.cut}`);
  if (gone && (got.shown || got.text.some((t) => t.includes(gone)))) no(`按第一下後還看得到「${gone}」`);
  if (stays && !got.text.some((t) => t.includes(stays))) no(`按第一下後「${stays}」不見了，還沒看過`);
  await page.mouse.click(...mid);
  const sent = await page.evaluate(async () => {
    for (let i = 0; i < 5; i++) await window.__place.tick(); // 等這次的回應寫完，才不會寫到下一顆上
    return window.__sent.length;
  });
  if (NEEDS_WORDS.has(item) && !got.empty) no('沒有要寫字的格子，或裡面已經有字');
  const want = got.empty || FOLDS.has(item) ? 0 : 1;
  if (sent !== want) no(`原地按兩下送了 ${sent} 次，該是 ${want} 次`);
}

export async function checkInPlace(browser, base) {
  const bad = [];
  const consoleErrors = [];
  const hit = new Map(PLACE_WIDTHS.map((w) => [w, new Set()])); // 每種寬度真的按到了 TWICE 的哪幾項
  let pressed = 0;
  const run = async (tasks) => {
    const left = [...tasks];
    await Promise.all(Array.from({ length: PLACE_AT_ONCE }, async () => {
      while (left.length) {
        const { name, f, width, tweak, go } = left.shift();
        const no = (s) => bad.push(`原地按兩下，寬 ${width}，${name}：${s}`);
        let at = null;
        try {
          at = await openPlace(browser, base, f, width, tweak);
          await go(at, no);
        } catch (e) {
          no(String(e?.message ?? e).split('\n')[0]);
        }
        if (!at) continue;
        consoleErrors.push(...at.consoleErrors.map((e) => `${name}：${e}`));
        await at.page.close();
      }
    }));
  };
  // 按一顆、記下按過哪一項。
  const press = async (at, width, one, no, opts) => {
    await pressInPlace(at, one, no, opts);
    hit.get(width).add(one.item);
    pressed++;
  };
  const list = (page, zone, id) => page.evaluate(([z, i]) => window.__place.list(z, i), [zone, id]);
  const show = (page, zone, id) => page.evaluate(([z, i]) => (z === '#panel .pf' ? window.__place.open(i) : window.__place.close()), [zone, id]);
  // 一顆按五輪：旁邊沒有字，與旁邊已經有上一次的各種字。1280、1920 面板跟 1000 差不多寬，後三種字只在 1000 與 390 按，整段才壓得在 20 秒上下。
  const rounds = async (at, width, one, no) => {
    const { page } = at;
    const label = `${one.id} 的 ${one.item}（${one.zone === '#panel .pf' ? '面板' : one.zone === '#wrap' ? '「收尾」' : '總表'}）`;
    for (const [before, want, how] of [
      [null], ['完成', '完成', 'gone'],
      ...(width === 1000 || width === 390 ? [['沒成功', LONG_BAD, 'stays'], ['剛更新', CHANGED_SAY, 'gone'], ...(one.zone === '#panel .pf' ? [['提醒', HINT_SAY, 'gone']] : [])] : []),
    ]) {
      const say = (s) => no(`${label}${before ? `，旁邊已經有「${before}」` : ''}：${s}`);
      await page.evaluate(([k, i]) => window.__place.before(k, i), [before, one.id]);
      if (before) {
        const where = await page.evaluate((t) => Object.fromEntries(['#board', '#wrap', '#panel .pf'].map((z) => [z, [...document.querySelectorAll(`${z} .res`)].some((r) => r.textContent.includes(t))])), want);
        if (!where[one.zone]) say('沒做出那句字，這輪等於沒驗');
        if (before === '提醒' && where['#board']) say('總表那列也寫了，那裡沒有格子可寫');
      }
      await press(at, width, one, say, how ? { [how]: want } : {});
    }
  };

  // 先在寬 1000 把每份假資料的每張卡打開，找出所有要按兩下的；排法相同的只留一顆，由它代表。
  const found = [];
  // 從工作少的假資料挑起：同一種排法在兩份都有時按少的那份，重畫快得多（最大的那份有一千多件）。
  const size = new Map();
  for (const f of await fixtureNames()) size.set(f, JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', `${f}.json`), 'utf8')).snapshot?.jobs?.length ?? 0);
  const names = [...size.keys()].sort((a, b) => size.get(a) - size.get(b));
  // 件數多的那份分幾頁找，不然全部等它一份。
  await run(names.flatMap((f) => {
    const parts = Math.ceil((size.get(f) || 1) / 200);
    return Array.from({ length: parts }, (_, part) => ({
      name: `找 ${f} 裡要按兩下的`, f, width: PLACE_WIDTHS[0],
      go: async ({ page }) => {
        const got = await page.evaluate(async ([n, k]) => {
          const p = window.__place;
          const all = k ? [] : [...p.list('#board'), ...p.list('#wrap')];
          const ids = [...new Set([...document.querySelectorAll(':is(#board, #wrap) [data-job] [data-button="B10"]')].map((e) => Number(e.closest('[data-job]').dataset.job)))];
          for (const id of ids.filter((_, i) => i % n === k)) {
            await p.open(id);
            all.push(...p.list('#panel .pf', id));
          }
          return all;
        }, [parts, part]);
        found.push(...got.map((x) => ({ f, ...x })));
      },
    }));
  }));
  found.sort((a, b) => names.indexOf(a.f) - names.indexOf(b.f) || a.id - b.id); // 哪頁先讀完不影響留下哪一顆
  const picked = [...new Map(found.toReversed().map((x) => [x.sig, x])).values()].reverse();

  const tasks = [];
  const add = (name, f, go, { tweak, widths = PLACE_WIDTHS } = {}) => {
    for (const width of widths) tasks.push({ name, f, width, tweak, go: (at, no) => go(at, no, width) });
  };
  for (const f of names) {
    const mine = picked.filter((x) => x.f === f);
    for (let i = 0; i < mine.length; i += 6) {
      add(f, f, async (at, no, width) => {
        for (const one of mine.slice(i, i + 6)) {
          await show(at.page, one.zone, one.id);
          await rounds(at, width, one, no);
        }
      });
    }
  }

  // 字最長的：步驟名 9 個字、〔忽略留言並合併〕、停用原因折成兩行。
  const words = (id) => (snap) => {
    const job = snap.jobs.find((j) => j.id === id);
    job.words = ['先別合，還要加匯出', '欄位也要'].map((text, i) => ({ at: job.changed_at + i, text }));
    job.buttons.B24.check = { ...(job.buttons.B24.check ?? {}), said: 77 };
  };
  const longest = [
    ['步驟名很長', 'trouble', 467, (snap) => Object.assign(snap.jobs.find((j) => j.id === 467).you.detail, { step: '拍完成畫面給你看', skip: 'step' }), '拍完成畫面給你看'],
    ['還有話沒照做的合併卡', 'normal', 416, words(416), '忽略留言並合併'],
    ['還有話沒照做、有外部提交合併卡', 'trouble', 465, words(465), '忽略留言並合併'],
    ['停用原因很長', 'trouble', 465, (snap) => { snap.jobs.find((j) => j.id === 465).buttons.B22 = { can: false, why: '這裡放一個很長很長、一行一定放不下、會折成兩行的停用原因，看按鈕會不會跟著動' }; }, '會折成兩行'],
  ];
  for (const [name, f, id, tweak, must] of longest) {
    add(name, f, async (at, no, width) => {
      await show(at.page, '#panel .pf', id);
      if (!(await at.page.textContent('#panel .pf')).includes(must)) return no(`面板底部沒有「${must}」，這輪等於沒驗`);
      for (const one of await list(at.page, '#panel .pf', id)) await rounds(at, width, one, no);
    }, { tweak });
  }
  // 手機寬、按鈕排貼在螢幕底的那張：原因框整個看得到、打得了字。
  add('按鈕排貼在螢幕底時的原因框', 'normal', async ({ page }, no) => {
    await show(page, '#panel .pf', 416);
    if ((await page.evaluate(() => getComputedStyle(document.querySelector('#panel .pf [data-button="B26"]').closest('.r')).position)) !== 'sticky') no('按鈕排沒有貼在螢幕底，這條等於沒驗');
    await page.click(footBtn('B26'));
    const r = await page.locator('#panel .pf .reason').boundingBox();
    if (r.x < 0 || r.y < 0 || r.x + r.width > 390 || r.y + r.height > HEIGHT) no(`原因框超出畫面：${JSON.stringify(r)}`);
    const input = await page.locator('#panel .pf .reason input').boundingBox();
    await page.mouse.click(input.x + input.width / 2, input.y + input.height / 2);
    await page.keyboard.press('End');
    await page.keyboard.type('改短');
    if (!(await page.inputValue('#panel .pf .reason input')).endsWith('改短')) no('點原因框打不了字');
  }, { tweak: words(416), widths: [390] });

  // 真的先按別顆：沒寫字按〔送回修正〕這類、完成條件沒填好就送，旁邊留著一句提醒；再對同一張卡要按兩下的原地按。
  const tap = (page, sel) => page.evaluate(async (s) => {
    const all = document.querySelectorAll(s);
    all[all.length - 1].click();
    await window.__place.tick();
  }, sel);
  const CRIT = ['請至少輸入一項完成條件', '請輸入修改原因'];
  for (const [f, id, first, then, hints] of [
    ['trouble', 464, 'B77', 'B23', [HINT_SAY]], ['trouble', 463, 'B77', 'B23', [HINT_SAY]], ['trouble', 465, 'B77', 'B23', [HINT_SAY]],
    ['normal', 412, 'B70', 'B14', [HINT_SAY]], ['normal', 412, 'B71', 'B14', CRIT], ['trouble', 469, 'B71', 'B23', CRIT],
  ]) {
    add(`${id} 先按 ${first} 再按 ${then}`, f, async (at, no, width) => {
      const { page } = at;
      await show(page, '#panel .pf', id);
      if (first === 'B71') await tap(page, '#panel [data-button="B71"]');
      for (const hint of hints) {
        if (first === 'B71') {
          await page.fill(`#panel [data-draft="crit:${id}"]`, hint === CRIT[0] ? '' : '看得到庫存');
          await page.fill(`#panel [data-draft="critwhy:${id}"]`, '');
        }
        await at.pass(5000);
        await page.evaluate(() => window.__place.act.disarm()); // 上一輪的原因框收起來，這輪才是第一下
        await tap(page, footBtn(first));
        if (first === 'B70') {
          // 〔退回重寫〕自己要按兩下，第二下才發現沒寫字。
          await at.pass(700);
          await tap(page, footBtn(first));
        }
        if (!(await page.textContent('#panel .pf')).includes(hint)) no(`按了 ${first} 沒寫「${hint}」`);
        await page.evaluate(() => window.__place.redraw());
        if (!(await page.textContent('#panel .pf')).includes(hint)) no(`重畫後「${hint}」不見了，按鈕會跟著掉`);
        if (hint === CRIT[0]) {
          await page.fill(`#panel [data-draft="critwhy:${id}"]`, '改得更清楚');
          await page.focus('#panel .crit-edit [data-button="B71"]');
          await page.keyboard.press('Enter');
          if (!(await page.textContent('#panel .pf')).includes(hint)) no(`只寫了修改原因，「${hint}」就不見了`);
          if (!(await page.evaluate(() => !!document.activeElement?.closest('.crit-edit')))) no('用鍵盤按〔送出完成條件〕後，焦點跑到別顆');
        }
        if ((await page.textContent('#board')).includes(hint)) no(`總表那列也寫了「${hint}」，那裡沒有格子可寫`);
        if (await page.$('#panel [data-tab="chat"]')) {
          const now = await page.getAttribute('#panel [data-tab][aria-selected="true"]', 'data-tab');
          await tap(page, '#panel [data-tab="chat"]');
          if ((await page.textContent('#panel')).includes(hint)) no(`對話分頁也寫了「${hint}」`);
          await tap(page, `#panel [data-tab="${now}"]`);
        }
        await press(at, width, { sel: footBtn(then), item: then }, no, { gone: hint });
      }
      if (first === 'B71') {
        await page.evaluate(() => window.__place.act.disarm());
        await tap(page, footBtn(first));
        await tap(page, '#panel [data-button="B71"]:not([data-option])');
        if (await page.$('#panel .crit-edit')) no('編輯框沒收起來');
        const left = await page.textContent('#panel .pf');
        if (CRIT.some((t) => left.includes(t))) no('編輯框收起來了，還在叫人寫那幾格');
      }
    });
  }
  // 旁邊有還沒看過的「沒成功」時空白按〔送回修正〕：兩句都在，不互相蓋掉；開始寫字、重開面板，提醒就不再出現。
  add('「沒成功」旁邊再加一句提醒', 'trouble', async (at, no, width) => {
    const { page } = at;
    await show(page, '#panel .pf', 464);
    await page.evaluate(() => window.__place.before('沒成功', 464));
    await at.pass(5000);
    const has = (where, text) => page.evaluate(([w, t]) => [...document.querySelectorAll(`${w} .res`)].some((r) => r.textContent.includes(t)), [where, text]);
    const again = async () => {
      await tap(page, footBtn('B77'));
      await page.evaluate(() => window.__place.redraw());
      if (!(await has('#panel .pf', HINT_SAY))) no(`按了〔送回修正〕沒寫「${HINT_SAY}」`);
    };
    await again();
    for (const where of ['#panel .pf', '#board [data-job="464"]']) if (!(await has(where, LONG_BAD))) no(`${where} 的「沒成功」被提醒蓋掉了`);
    await press(at, width, { sel: footBtn('B23'), item: 'B23' }, no, { gone: HINT_SAY, stays: LONG_BAD });
    await again();
    await page.fill('#panel .pf textarea', '補上了');
    await page.evaluate(() => window.__place.redraw());
    if (await has('#panel .pf', HINT_SAY)) no('已經寫了字，還在叫人先寫一句');
    await page.fill('#panel .pf textarea', '');
    await again();
    await page.evaluate(() => window.__place.close());
    await show(page, '#panel .pf', 464);
    if (await has('#panel .pf', HINT_SAY)) no('重開面板後，上次的提醒還在');
  });
  // 總表：上面一列剛按過、它的框還開著，再按下面一列，下面那列不能動。
  for (const [f, item, up, down] of [['normal', 'B83 做到好', 470, 414], ['review', 'B44 放棄', 460, 418], ['planning', 'B44 放棄', 472, 470]]) {
    add(`總表先按 ${up} 再按 ${down} 的 ${item}`, f, async (at, no, width) => {
      const { page } = at;
      const sel = (id) => `#board [data-job="${id}"] [data-button="${item.slice(0, 3)}"]${item.startsWith('B44') ? '[data-to="dropped"]' : ''}`;
      if (!(await page.evaluate(([a, b]) => document.querySelector(a).getBoundingClientRect().top < document.querySelector(b).getBoundingClientRect().top, [sel(up), sel(down)]))) no(`${up} 不在 ${down} 上面，這條等於沒驗`);
      await tap(page, sel(up));
      if (!(await page.$(`#board [data-job="${up}"] .over > :is(.reason, .pop)`))) no(`${up} 按第一下沒跳出框`);
      await press(at, width, { sel: sel(down), item }, no, { wait: 1000 });
    });
  }
  // 真的走一次：核准卡勾〔計畫審查通過後直接執行〕等到「完成」，再按〔核准〕兩下。
  add('勾了〔計畫審查通過後直接執行〕再按〔核准〕', 'normal', async (at, no, width) => {
    const { page } = at;
    await show(page, '#panel .pf', 412);
    await page.evaluate(() => {
      window.__answer = (b) => {
        const job = window.__jobs.find((j) => j.id === b.job);
        return b.button === 'B15' ? { format: 4, ok: true, job: { ...job, version: job.version + 1, grants: { ...job.grants, plan: true } } } : null;
      };
    });
    await page.click('#panel .pf input[data-button="B15"]');
    if (!(await appear(page, '#panel .pf .res[data-result="ok"]'))) return no('勾了沒寫「完成」');
    await page.evaluate(() => window.__place.read());
    await press(at, width, { sel: footBtn('B14'), item: 'B14' }, no, { gone: '完成' });
  });
  // 改成低：理由平常長短、長到要捲兩種。再點勾選框、按〔取消〕都只收起；紅色那顆看得到、按得到，按了送一次。
  for (const [name, why] of [['理由一句', null], ['理由很長', '會改到結帳頁的金額，算錯顧客會付錯錢。'.repeat(40)]]) {
    add(`改成低，${name}`, 'trouble', async (at, no) => {
      const { page } = at;
      if (why) {
        await page.route('**/api/panel*', async (r) => {
          const res = await refetch(r);
          if (!res) return;
          const body = await res.json();
          if (body.panel?.risk) body.panel.risk.why = why;
          // 順便當成核准過完成條件的：要多一句有變會先停下。
          body.panel.criteria = { ...body.panel.criteria, version: 1 };
          await r.fulfill({ response: res, json: body });
        });
      }
      await show(page, '#panel .pf', 470);
      const box = '#panel .pf input[data-button="B76"]';
      const yes = '#panel .pf .pop .confirm';
      const sent = () => page.evaluate(() => window.__sent.join());
      const open = async () => {
        await at.pass(5000);
        await page.click(box);
        await page.evaluate(() => window.__place.tick());
        if (!(await page.$(yes))) no('取消勾沒跳出〔確定降為低風險？〕');
        if (!(await page.isChecked(box))) no('還沒確認，勾就不見了');
      };
      await open();
      const cut = await page.evaluate(() => window.__place.cut());
      if (cut) no(`確認框${cut}`);
      const said = await page.textContent('#panel .pf .pop');
      for (const want of ['不會停止等待檢視', '除非審查 AI 要求本人檢視', '不會恢復為建立工作時標記的高', '由 AI 補充完整', '建立工作時標為高風險的理由：會改到結帳頁的金額']) if (!said.includes(want)) no(`確認框沒寫「${want}」：${said.slice(0, 200)}`);
      if (said.includes('已核准的完成條件若有變更，會先停止') !== !!why) no('完成條件核准過的才寫有變會先停下');
      const scrolls = await page.$eval('#panel .pf .pop .sure', (e) => e.scrollHeight > e.clientHeight + 1);
      if (scrolls !== !!why) no(why ? '理由很長，那塊字卻不能捲' : '理由只有一句就要捲才看得完');
      await at.pass(700);
      await page.click(box);
      if (await page.$(yes)) no('再點一次勾選框沒收起');
      await open();
      await page.click('#panel .pf .pop .ghost');
      if (await page.$(yes)) no('按〔取消〕沒收起');
      if (!(await page.evaluate((s) => document.activeElement === document.querySelector(s), box))) no('按〔取消〕後焦點沒回到勾選框');
      await open();
      if (await sent()) no(`還沒按紅色那顆就送了 ${await sent()}`);
      await at.pass(20000); // 看理由看了 20 秒
      const seen = await page.evaluate((q) => {
        const e = document.querySelector(q);
        const b = e.getBoundingClientRect();
        return b.top >= 0 && b.bottom <= innerHeight && e.contains(document.elementFromPoint(b.x + b.width / 2, b.y + b.height / 2));
      }, yes);
      if (!seen) no('紅色那顆不用捲就要看得到、按得到');
      await page.click(yes);
      await page.evaluate(() => window.__place.tick());
      if ((await sent()) !== 'B76') no(`按了紅色那顆送出「${await sent()}」，該是一次 B76`);
    }, { widths: [1280, 390] });
  }
  // 後果與理由拿不到就不准改低：勾選框按不動，寫為什麼。
  for (const [name, said, answer] of [
    ['面板內容拿不到', '無法取得內容', () => null],
    ['風險讀不回來', '無法讀取風險紀錄', (b) => ({ ...b, panel: { ...b.panel, risk: null } })],
  ]) {
    add(`改成低，${name}`, 'trouble', async ({ page }, no) => {
      await page.route('**/api/panel*', async (r) => {
        const res = await refetch(r);
        if (!res) return;
        const body = answer(await res.json());
        await (body ? r.fulfill({ response: res, json: body }) : r.abort());
      });
      await show(page, '#panel .pf', 470);
      if (!(await page.isDisabled('#panel .pf input[data-button="B76"]'))) no('還按得動');
      if (!(await page.textContent('#panel .pf')).includes(said)) no(`沒寫「${said}」`);
    }, { widths: [1280] });
  }
  // 沒成功的紅字：選中的列、有新消息的列、頁頂配對列，三種亮底上都看得清楚。
  const red = async (page, where, no) => {
    const text = await page.evaluate((s) => [...document.querySelectorAll(s)].filter((e) => e.getClientRects().length).map((e) => e.textContent).join(''), where);
    if (!text) no(`${where} 沒有紅字，這條等於沒驗`);
    for (const x of (await measure(page)).findings) if (x.type === 'contrast') no(`${where}：對比不夠 ${x.detail}：${x.label}`);
  };
  add('紅字看得清楚', 'normal', async ({ page }, no) => {
    const id = await page.evaluate(() => Number([...document.querySelectorAll('#board .row.new')].find((e) => e.querySelector('[data-button="B10"]')).dataset.job));
    await page.evaluate((i) => window.__place.before('沒成功', i), id);
    await red(page, '#board .row.new:not(.sel) .res.bad', no);
    await show(page, '#panel .pf', id);
    await red(page, '#board .row.sel .res.bad', no);
  }, { widths: [PLACE_WIDTHS[0]] });
  add('配對列的紅字看得清楚', 'unpaired', async ({ page }, no) => {
    await page.click('#pairbar [data-button="B03"]');
    await page.fill('#pairbar [data-pair="code"]', '12345678');
    await page.click('#pairbar [data-pair="go"]');
    await page.waitForSelector('#pairbar .res.bad:not(:empty)');
    await red(page, '#pairbar .res.bad', no);
  }, { widths: [PLACE_WIDTHS[0]] });

  await run(tasks);
  for (const [width, got] of hit) {
    const missed = [...TWICE].filter((x) => !got.has(x));
    if (missed.length) bad.push(`原地按兩下，寬 ${width}：${missed.join('、')} 一次都沒按到。假資料裡要有一張按得到它的卡`);
  }
  seen.placed = pressed;
  seen.placedOf = `找到 ${found.length} 顆、排法不同的 ${picked.length} 顆都按過`;
  return { bad, consoleErrors };
}

// 回顧中那段兩顆〔檢視摘要〕：「以後裡放超過四週的 N 件」打開以後清單、檢討建議那項打開檢討與試行清單。
async function checkReviewLinks(browser, url) {
  const { page, consoleErrors } = await openPage(browser, WIDTHS[0], url);
  const bad = [];
  try {
    if (!(await waitReady(page))) return { bad: ['頁面沒畫完'], consoleErrors };
    for (const [sel, want] of [['[data-item="stale-later"] button[data-button="B10"]', 'list:later'], ['[data-check] button[data-button="B10"]', 'list:checks']]) {
      if (!(await page.$(`#board ${sel}`))) {
        bad.push(`回顧中找不到 ${sel}`);
        continue;
      }
      await page.click(`#board ${sel}`);
      const got = await page.evaluate(() => document.getElementById('panel').dataset.panel ?? null);
      if (got !== want) bad.push(`回顧中按 ${sel} 打開的是 ${got}，該是 ${want}`);
      seen.listJumps++;
    }
  } finally {
    await page.close();
  }
  return { bad, consoleErrors };
}

// 還沒配對（unpaired）：每類清單裡會改東西的按鈕都畫成停用，逐顆按也送不出去（假後端收到 0 次）；至少要有幾顆可查。
async function checkListsLocked(browser, url, fx) {
  const { page, consoleErrors, presses } = await openPage(browser, WIDTHS[0], url);
  const bad = [];
  let checked = 0;
  try {
    if (!(await waitReady(page))) return { bad: ['頁面沒畫完'], consoleErrors };
    for (const key of Object.keys(expectedLists(fx, null))) {
      if (!(await page.$(`#side [data-entry="${key}"]`))) continue;
      await page.click(`#side [data-entry="${key}"]`);
      await listSettled(page);
      const btns = await page.$$('#panel .pb button[data-button]');
      for (const b of btns) {
        const code = await b.getAttribute('data-button');
        if (LOCAL_ONLY.has(code)) continue;
        checked++;
        if (!(await b.isDisabled())) bad.push(`還沒配對時「${LIST_NAME[key]}」的 ${code} 沒停用`);
        await b.click({ force: true }).catch(() => {});
      }
    }
    if (presses.n !== 0) bad.push(`還沒配對時按清單裡的鈕，假後端收到 ${presses.n} 次送出`);
    if (checked < 4) bad.push(`還沒配對的清單只查到 ${checked} 顆會改東西的鈕，假資料每類該至少一則帶按鈕`);
    seen.listPresses += checked;
  } finally {
    await page.close();
  }
  return { bad, consoleErrors };
}

// ---- 按鈕送出（只在寬 1000）----

// normal 的 412 在面板按〔核准〕：一下不送、3 秒後變回原字、兩下送一次；413 的選項連按兩下送一次。
async function checkTwice(browser, url, doc) {
  const { page, consoleErrors, presses } = await openPage(browser, WIDTHS[0], url);
  const bad = [];
  try {
    if (!(await waitReady(page))) return { bad: ['normal 頁面沒畫完'], consoleErrors };
    await page.click('#board [data-job="412"] button[data-button="B10"]');
    if (!(await panelLoaded(page, 'job:412'))) return { bad: ['412 的面板沒打開'], consoleErrors };
    const b14 = '#panel .pf button[data-button="B14"]';
    const look = () => page.evaluate((sel) => {
      const b = document.querySelector(sel);
      return b ? { text: b.textContent, confirm: b.classList.contains('confirm') } : null;
    }, b14);
    let before = presses.n;
    await page.click(b14);
    await page.waitForTimeout(150);
    let got = await look();
    if (presses.n !== before) bad.push(`412〔核准〕按一下，假後端就收到 ${presses.n - before} 次`);
    // 按鈕字是計畫定的：〔核准〕第一下變紅〔確定核准？〕。
    if (got?.text !== '確定核准？' || !got.confirm) bad.push(`412〔核准〕按一下後是「${got?.text}」${got?.confirm ? '' : '、沒變紅'}，該是紅色「確定核准？」`);
    await page.waitForTimeout(3200);
    got = await look();
    if (got?.text !== '核准' || got.confirm) bad.push(`412〔核准〕等 3.2 秒後是「${got?.text}」，該變回「核准」`);
    before = presses.n;
    await page.click(b14);
    await gap(page);
    await page.click(b14);
    const rowOk = await appear(page, '#board [data-job="412"] .res[data-result="ok"]');
    const footOk = await appear(page, '#panel .pf .res[data-result="ok"]');
    if (presses.n - before !== 1) bad.push(`412〔核准〕按兩下，假後端收到 ${presses.n - before} 次，該是 1 次`);
    if (!rowOk) bad.push('412 按兩下後那一列沒出現成功的結果字');
    else if ((await page.textContent('#board [data-job="412"] .res[data-result="ok"]')) !== doc.ok) bad.push(`412 那一列的結果字不是「${doc.ok}」`);
    if (!footOk) bad.push('412 按兩下後面板底部沒出現成功的結果字');
    else if ((await page.textContent('#panel .pf .res[data-result="ok"]')) !== doc.ok) bad.push(`412 面板底部的結果字不是「${doc.ok}」`);
    if (await page.$('[data-group="you"] > [data-job="412"]')) bad.push('412 核准後還在等你組');
    seen.replyKinds.add('兩次確認');

    // 選項連按兩下：第一下之後按鈕處理中停用，第二下不送。
    before = presses.n;
    await page.dblclick('#board [data-job="413"] button[data-button="B12"] >> nth=0');
    if (!(await appear(page, '#board [data-job="413"] .res[data-result="ok"]'))) bad.push('413 選項連按兩下後沒出現成功的結果字');
    if (presses.n - before !== 1) bad.push(`413 選項連按兩下，假後端收到 ${presses.n - before} 次，該是 1 次`);
    seen.replyKinds.add('連按');
  } finally {
    await page.close();
  }
  return { bad, consoleErrors };
}

// 收不回的鈕手滑按不出去：連點兩下、按住 Enter 都收到 0 次，停一下再按才收到 1 次。只數那顆鈕送的，打開面板自動送的 B78 不算。
//   按的是 normal 停在合併那件的〔合併〕、trouble 失敗那件的〔放棄〕與在做那件的〔檢查通過後自動合併〕（勾上兩下、取消勾一下）。
async function checkSlip(browser, base) {
  const bad = [];
  const consoleErrors = [];
  const open = async (name, code, pick) => {
    const got = await openPage(browser, WIDTHS[0], `${base}?f=${name}`, { clock: true });
    const sent = { n: 0 };
    got.page.on('request', (r) => {
      if (r.method() === 'POST' && new URL(r.url()).pathname.endsWith('/api/press') && r.postDataJSON()?.button === code) sent.n++;
    });
    const fx = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', `${name}.json`), 'utf8'));
    const job = fx.snapshot.jobs.find(pick);
    if (!job || !(await waitReady(got.page)) || !(await openJob(got.page, job.id))) throw new Error(`手滑：${name} 沒有帶 ${code} 的那件、或面板沒打開`);
    return { ...got, sent };
  };
  // 對上回 true；對不上寫一句、回 false，那顆鈕可能已經不在了，後面接著按的就不做。
  const want = (sent, n, what) => {
    if (sent.n !== n) bad.push(`${what}，假後端收到 ${sent.n} 次，該是 ${n} 次`);
    return sent.n === n;
  };
  // 按住 Enter：第一次重送前那段停頓有的電腦比 0.6 秒長，先隔 0.7 秒，再每 30 毫秒重送一次。
  // 只重送 10 次（共約 1 秒）：機器忙時拖過 3 秒，紅色那顆自己收回，後面就對不上。
  // 給了 `at`（`freeze` 回的）：頭一下算在第一下的同一刻，之後才往前撥。
  const hold = async (page, at = null) => {
    await page.keyboard.down('Enter');
    await gap(page);
    for (let i = 0; i < 10; i++) {
      if (at !== null) await setClock(page, at + CONFIRM_GAP_MS + 100 + 30 * i);
      await page.keyboard.down('Enter');
      await page.waitForTimeout(30);
    }
    await page.keyboard.up('Enter');
  };
  // 要驗「第一下之後馬上」的，先把頁面的時鐘停住：電腦忙時光是打字、移焦點就超過 0.6 秒，那一下是真的第二下，本來就該送。
  const freeze = async (page) => {
    const at = await page.evaluate(() => Date.now());
    await setClock(page, at);
    return at;
  };
  const merge = '#panel .pf button[data-button="B24"]';
  const canMerge = (j) => j.buttons?.B24?.can && j.you?.kind === 'merge';

  const a = await open('normal', 'B24', canMerge);
  await a.page.dblclick(merge);
  await gap(a.page);
  if (want(a.sent, 0, '〔合併〕連點兩下')) {
    await a.page.click(merge);
    await a.page.waitForTimeout(300);
    want(a.sent, 1, '〔合併〕連點之後停一下再按');
  }

  const b = await open('normal', 'B24', canMerge);
  await b.page.focus(merge);
  await hold(b.page);
  if (want(b.sent, 0, '〔合併〕按住 Enter')) {
    if ((await b.page.textContent(merge)) !== '確定合併？') bad.push('〔合併〕按住 Enter 之後，按鈕該停在「確定合併？」');
    await b.page.keyboard.press('Enter');
    await b.page.waitForTimeout(300);
    want(b.sent, 1, '〔合併〕按住放開後再按一次 Enter');
  }

  // 寫原因的格子：第一下之後馬上寫好、按住 Enter，頭一下太快不算，重送的也不算。
  const d = await open('trouble', 'B23', (j) => j.state === 'failed' && j.buttons?.B23?.can);
  const why = '#panel .reason input[data-draft]';
  const dAt = await freeze(d.page);
  await d.page.click('#panel .pf button[data-button="B23"]');
  await d.page.fill(why, '先不做');
  await d.page.focus(why);
  await hold(d.page, dAt);
  want(d.sent, 0, '〔放棄〕寫原因的格子按住 Enter');

  const c = await open('trouble', 'B25', (j) => j.buttons?.B25?.can && j.state === 'working');
  const box = '#panel input[data-button="B25"]';
  await c.page.dblclick(box);
  await gap(c.page);
  if (want(c.sent, 0, '〔檢查通過後自動合併〕連點兩下')) {
    await c.page.click('#panel button.confirm[data-button="B25"]');
    if (!(await appear(c.page, `${box}:checked`))) bad.push('〔檢查通過後自動合併〕按了〔確定啟用？〕沒變成勾著');
    want(c.sent, 1, '〔檢查通過後自動合併〕停一下按〔確定啟用？〕');
    await c.page.click(box);
    await c.page.waitForTimeout(300);
    want(c.sent, 2, '取消勾〔檢查通過後自動合併〕按一下');
  }
  // 第一下之後馬上在紅色那顆上按住 Enter：頭一下太快不算，重送的也不算。
  const e = await open('trouble', 'B25', (j) => j.buttons?.B25?.can && j.state === 'working');
  const eAt = await freeze(e.page);
  await e.page.click(box);
  await e.page.focus('#panel button.confirm[data-button="B25"]');
  await hold(e.page, eAt);
  want(e.sent, 0, '〔確定啟用？〕按住 Enter');
  // 焦點在紅色那顆時剛好有新資料、整頁重畫：焦點要留在它上面，不然接著按 Enter 沒反應。
  const f = await open('trouble', 'B25', (j) => j.buttons?.B25?.can && j.state === 'working');
  await f.page.click(box);
  await f.page.focus('#panel button.confirm[data-button="B25"]');
  await f.page.evaluate(async () => (await import('/js/main.js')).redraw());
  if (!(await f.page.evaluate(() => document.activeElement?.matches('button.confirm[data-button="B25"]')))) bad.push('〔確定啟用？〕重畫後焦點不在它上面');

  for (const x of [a, b, c, d, e, f]) {
    consoleErrors.push(...x.consoleErrors);
    await x.page.close();
  }
  seen.replyKinds.add('手滑');
  return { bad, consoleErrors };
}

// 〔做到好〕（B83）：寬 1000、500 各走一次。
//   第一下：下面寫會發生什麼（這裡照規格原句另寫一份，不 import）、正常字色，前面的按鈕不移位、沒有橫向捲動。
//   連點兩下不送、停一下再按送一次；送出後在原位置再點一下按不到〔停止〕；〔停止〕一下就送。
//   停在合併的：原因在按鈕上面、正常字色；按〔退回修改〕的回覆說做到好停了（from-store「登入頁多一顆記住我」）。normal 三件是還沒開始、停在示意圖、小修；trouble 461 開著、465 停在合併。
const THROUGH_LAST = '通過檢查與 AI 審查後自動合併。發生錯誤或需本人檢視時會停止並通知。';
const THROUGH_SURE = {
  421: `將立即開始。方向仍需確認一次。之後示意圖不再等待檢視，計畫審查通過後直接執行；${THROUGH_LAST}`,
  414: `示意圖不再等待檢視，計畫審查通過後直接執行；${THROUGH_LAST}`,
  470: `AI 擬定修改內容後，仍會等待檢視並按〔開始〕。之後${THROUGH_LAST}`,
};
// 計畫標了要你本人看：方向頁、核准卡、過了才標三種都寫得出誰標的、為什麼，框勾著、旁邊沒有勾了也沒用的那顆；
// 核准卡取消勾先寫會怎樣，按紅色那顆才送一次。四種畫面各留一張截圖。
async function checkLook(browser, base, out) {
  const bad = [];
  const consoleErrors = [];
  const box = '#panel .pf input[data-button="B76"]';
  const views = [
    ['direction', 'trouble', 470, '由本人標記。', '一律等待檢視'],
    ['plan', 'normal', 412, '由審查計畫的 AI 標記：會刪掉 4 間停用門市的庫存紀錄，刪了救不回來。', '完成後會再次等待核准'],
    ['late', 'trouble', 461, '由編輯器中的 AI 標記：會用到門市系統的正式帳號。', '此計畫已通過，退回重寫時才會停止並等待檢視。'],
  ];
  for (const width of WIDTHS) {
    for (const [name, f, id, who, more] of views) {
      const say = (s) => bad.push(`指定本人檢視 ${name} 寬 ${width}：${s}`);
      const { page, consoleErrors: errs } = await openPage(browser, width, `${base}?f=${f}`, { before: async (page) => {
        await page.route('**/api/home*', async (r) => {
          const res = await refetch(r);
          if (!res) return;
          const all = await res.json();
          const plan = all.jobs.find((j) => j.id === 412);
          if (plan) {
            plan.look = { who: 'review', why: '會刪掉 4 間停用門市的庫存紀錄，刪了救不回來。', review_why: null, late: false, off: 'go', by: 'plan' };
            plan.grants = { ...plan.grants, plan: true };
            delete plan.buttons.B15;
            plan.buttons.B76 = { can: true, check: { risk: 'high', off: 'go' } };
          }
          // 在做、勾過〔計畫審查通過後直接執行〕的一件也標上：驗它的「已放行」標籤。
          const going = all.jobs.find((j) => j.id === 418);
          if (going) going.look = { who: 'editor', why: '會刪資料', review_why: null, late: false, off: 'grant', by: 'plan' };
          await r.fulfill({ response: res, json: all });
        });
        // 打開面板自動送的「看過這件」不收：假後端回的那件沒有上面換掉的標記，會把框蓋掉。
        await page.route('**/api/press*', (r) => (r.request().postDataJSON().action === 'job_seen' ? r.fulfill({ json: { format: 4, ok: false, error: 'refused', reason: 'not_now' } }) : r.fallback()));
      } });
      const sent = [];
      page.on('request', (r) => {
        if (r.method() === 'POST' && r.postDataJSON()?.button === 'B76') sent.push(r.postDataJSON().input.on);
      });
      if (!(await waitReady(page)) || !(await openJob(page, id))) say('面板沒打開');
      else {
        const said = await page.evaluate(() => [document.querySelector('#panel').textContent, ...[...document.querySelectorAll('#panel textarea')].map((e) => e.placeholder)].join(' '));
        for (const want of [who, more]) if (!said.includes(want)) say(`沒寫「${want}」`);
        if (!(await page.isChecked(box))) say('框沒勾著');
        if (await page.$('#panel input[data-button="B15"]')) say('還列〔計畫審查通過後直接執行〕');
        // 「已放行」標籤滑過去要多講一句還是會停。
        if (name === 'plan') {
          const tip = await page.getAttribute(`#board [data-job="418"] [data-grant="plan"]`, 'title', { timeout: 2000 }).catch(() => null);
          if (!tip?.includes('還是會停')) say(`「已放行」標籤寫的是「${tip}」`);
        }
        // 方向全文長，那列要捲下去才看得到：截圖截得到它。
        await page.evaluate(() => [...document.querySelectorAll('#panel .risk')].at(-1)?.scrollIntoView({ block: 'nearest' }));
        await snap(page, { path: join(out, `look-${name}-${width}.png`) });
        if (name === 'plan') {
          await page.waitForTimeout(700); // 剛打開的 0.6 秒內按不算
          await page.click(box);
          const pop = await page.textContent('#panel .pf .pop').catch(() => '');
          if (!pop.startsWith('確定移除標記？') || !pop.includes('此計畫視為已核准並直接執行')) say(`取消勾跳出的是「${pop}」`);
          if (sent.length) say('還沒按紅色那顆就送了');
          await snap(page, { path: join(out, `look-off-${width}.png`) });
          await page.waitForTimeout(700);
          await page.click('#panel .pf .pop .confirm');
          await page.waitForTimeout(100);
          if (sent.join() !== 'false') say(`按紅色那顆送出 ${JSON.stringify(sent)}，該是一次取消勾`);
        }
      }
      consoleErrors.push(...errs);
      await page.close();
    }
  }
  return { bad, consoleErrors };
}

// 失敗卡「原因調查」那列（另一個 AI 查這次停下的原因）：正在查、查完、沒查出來三種，桌機與手機寬各一張。
// 摘要那塊（#panel .pb）要找得到那列與該有的字，不能有橫向捲動；那列捲進畫面再截。
async function checkCheckup(browser, base, out) {
  const bad = [];
  const consoleErrors = [];
  const views = [
    ['checking', 454, '正在調查原因，預計最晚'],
    ['found', 463, '調查結果：重新執行可能通過（原始原因仍列於上下兩列）\n發現：紅的是 search::two_tabs 的分頁數'],
    ['not_found', 453, '未查出原因：查超過 20 分鐘。'],
  ];
  for (const width of [1280, 390]) {
    for (const [name, id, want] of views) {
      const say = (s) => bad.push(`另一個 AI ${name} 寬 ${width}：${s}`);
      const { page, consoleErrors: errs } = await openPage(browser, width, `${base}?f=trouble`);
      if (!(await waitReady(page)) || !(await openJob(page, id))) say('面板沒打開');
      else {
        // 頁頂的提醒先收起來：trouble 的提醒很長，黏在上面會蓋住那列。
        await page.evaluate(async () => {
          for (let e, n = 0; (e = document.querySelector('#sys [data-fold]')) && n < 20; n++) e.click();
          (await import('/js/main.js')).redraw();
        });
        // 查的 AI 寫的字當純文字放：那列裡只有一塊照原樣換行的 .doc、裡面沒有別的標籤。
        const row = await page.evaluate(() => {
          const v = [...document.querySelectorAll('#panel .pb .kv')].find((r) => r.querySelector('.k')?.textContent === '原因調查')?.querySelector('.v');
          return v ? { text: v.textContent, plain: v.children.length === 1 && v.firstElementChild.matches('.doc') && v.firstElementChild.children.length === 0 } : null;
        });
        if (row === null) say('摘要沒有「原因調查」那列');
        else {
          if (!row.text.includes(want)) say(`那列寫的是「${row.text}」，該有「${want}」`);
          if (!row.plain) say('那列不是一塊純文字');
        }
        if (await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth)) say('有橫向捲動');
        await page.evaluate(() => [...document.querySelectorAll('#panel .pb .kv .k')].find((k) => k.textContent === '原因調查')?.scrollIntoView({ block: 'start' }));
        await snap(page, { path: join(out, `checkup-${name}-${width}.png`) });
      }
      consoleErrors.push(...errs);
      await page.close();
    }
  }
  // 沒有那一筆的失敗卡（465）不畫那列。
  const { page, consoleErrors: errs } = await openPage(browser, 1280, `${base}?f=trouble`);
  if (!(await waitReady(page)) || !(await openJob(page, 465))) bad.push('另一個 AI：465 的面板沒打開');
  else if (await page.evaluate(() => [...document.querySelectorAll('#panel .pb .kv .k')].some((k) => k.textContent === '原因調查'))) bad.push('另一個 AI：沒有那一筆的 465 也畫了那列');
  consoleErrors.push(...errs);
  await page.close();
  return { bad, consoleErrors };
}

// 正在做的工作摘要「卡住檢查」那列（另一個 AI 看做事的 AI 有沒有卡住）：正在看、看完、沒看成三種，桌機與手機寬各一張。
// 摘要那塊（#panel .pb）要找得到那列與該有的字、是一塊純文字（查的 AI 寫的 <b> 不當標籤），不能有橫向捲動；那列捲進畫面再截。
async function checkStall(browser, base, out) {
  const bad = [];
  const consoleErrors = [];
  const views = [
    ['looking', 'normal', 418, '已派 AI 檢查是否卡住，檢查中，預計最晚'],
    ['seen', 'trouble', 458, '檢查完成：已卡住。此為 AI 的判斷。\n發現：最後一個動作是 Bash「flock'],
    // 461 是一直重複同一動作那種：開頭寫存下的細節，不寫「重複執行相同動作」那句。
    ['not_seen', 'trouble', 461, '最近一次在 09:24:40。動作：Bash git push origin HEAD。回來的開頭：「Connection timed out」，09:25 已派 AI 檢查是否卡住，未完成檢查：看超過 20 分鐘。\n調查中途記錄：它在等 <b>git push</b> 的回應\n本次執行已檢查 1 次。'],
  ];
  const rowOf = () => {
    const v = [...document.querySelectorAll('#panel .pb .kv')].find((r) => r.querySelector('.k')?.textContent === '卡住檢查')?.querySelector('.v');
    return v ? { text: v.textContent, plain: v.children.length === 1 && v.firstElementChild.matches('.doc') && v.firstElementChild.children.length === 0 } : null;
  };
  for (const width of [1280, 390]) {
    for (const [name, fx, id, want] of views) {
      const say = (s) => bad.push(`看卡住 ${name} 寬 ${width}：${s}`);
      const { page, consoleErrors: errs } = await openPage(browser, width, `${base}?f=${fx}`);
      if (!(await waitReady(page)) || !(await openJob(page, id))) say('面板沒打開');
      else {
        await page.evaluate(async () => {
          for (let e, n = 0; (e = document.querySelector('#sys [data-fold]')) && n < 20; n++) e.click();
          (await import('/js/main.js')).redraw();
        });
        const row = await page.evaluate(rowOf);
        if (row === null) say('摘要沒有「卡住檢查」那列');
        else {
          if (!row.text.includes(want)) say(`那列寫的是「${row.text}」，該有「${want}」`);
          if (!row.plain) say('那列不是一塊純文字');
        }
        if (await page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth)) say('有橫向捲動');
        await page.evaluate(() => [...document.querySelectorAll('#panel .pb .kv .k')].find((k) => k.textContent === '卡住檢查')?.scrollIntoView({ block: 'center' }));
        await snap(page, { path: join(out, `stall-${name}-${width}.png`) });
      }
      consoleErrors.push(...errs);
      await page.close();
    }
  }
  // 在做、但這次執行沒看過的（460 是程式在重試）不畫那列。
  const { page, consoleErrors: errs } = await openPage(browser, 1280, `${base}?f=normal`);
  if (!(await waitReady(page)) || !(await openJob(page, 460))) bad.push('看卡住：460 的面板沒打開');
  else if (await page.evaluate(() => [...document.querySelectorAll('#panel .pb .kv .k')].some((k) => k.textContent === '卡住檢查'))) bad.push('看卡住：沒看過的 460 也畫了那列');
  consoleErrors.push(...errs);
  await page.close();
  // 不在做的（422 在等）：面板資料就算帶了看卡住也不畫，只有正在做的才畫。
  const waiting = await openPage(browser, 1280, `${base}?f=normal`);
  let fed = false;
  await waiting.page.route('**/api/panel?*', async (r) => {
    const res = await refetch(r);
    if (!res) return;
    const json = await res.json();
    const feed = (o) => {
      if (!o || typeof o !== 'object') return;
      if ('stall' in o && 'denied' in o) {
        o.stall = { state: 'seen', ring: 'quiet', mark: 1, look: 'stuck', found: '塞進來的', advice: null, why: null, at: 2, ended_at: 3, due_at: null, looked: 1, capped: false };
        fed = true;
      }
      Object.values(o).forEach(feed);
    };
    feed(json);
    await r.fulfill({ response: res, json });
  });
  if (!(await waitReady(waiting.page)) || !(await openJob(waiting.page, 422))) bad.push('看卡住：422 的面板沒打開');
  else if (!fed) bad.push('看卡住：422 的面板資料沒塞進看卡住（找不到 stall 欄）');
  else if (await waiting.page.evaluate(() => [...document.querySelectorAll('#panel .pb .kv .k')].some((k) => k.textContent === '卡住檢查'))) bad.push('看卡住：不在做的 422 也畫了那列');
  consoleErrors.push(...waiting.consoleErrors);
  await waiting.page.close();
  return { bad, consoleErrors };
}

// 統籌工作的〔子工作計畫審查通過後直接執行〕：框勾著、按一下就送；底下那件的「風險」與拿掉標記前那句，寫得出是哪一件勾的。
async function checkLead(browser, base, out) {
  const bad = [];
  const consoleErrors = [];
  const says = '已勾選〔子工作計畫審查通過後直接執行〕：';
  const views = [
    ['panel', 'normal', 430, 'B16', ''],
    ['direction', 'trouble', 470, null, `「門市庫存上線」${says}計畫審查通過後直接執行，不會等待檢視，除非審查 AI 要求本人檢視。`],
    ['off', 'normal', 412, 'B76', `「門市庫存上線」${says}移除後，此計畫視為已核准並直接執行。`],
  ];
  for (const width of WIDTHS) {
    for (const [name, f, id, code, want] of views) {
      const say = (s) => bad.push(`統籌工作的勾 ${name} 寬 ${width}：${s}`);
      const { page, consoleErrors: errs } = await openPage(browser, width, `${base}?f=${f}`, { before: async (page) => {
        await page.route('**/api/home*', async (r) => {
          const res = await refetch(r);
          if (!res) return;
          const all = await res.json();
          for (const kid of all.jobs.filter((j) => j.id === 470 || j.id === 412)) Object.assign(kid, { parent: { id: 20, title: '門市庫存上線' }, lead_plan: true, look: null });
          const plan = all.jobs.find((j) => j.id === 412);
          if (plan) {
            plan.look = { who: 'review', why: '會刪掉 4 間停用門市的庫存紀錄，刪了救不回來。', review_why: null, late: false, off: 'go', by: 'children_plan' };
            delete plan.buttons.B15;
            plan.buttons.B76 = { can: true, check: { risk: 'high', off: 'go' } };
          }
          // 〔子工作審查通過後自動合併〕還沒做，後端不給：截圖照現在真的會看到的樣子。
          for (const j of all.jobs) delete j.buttons.B55;
          await r.fulfill({ response: res, json: all });
        });
        await page.route('**/api/press*', (r) => (r.request().postDataJSON().action === 'job_seen' ? r.fulfill({ json: { format: 4, ok: false, error: 'refused', reason: 'not_now' } }) : r.fallback()));
      } });
      const sent = [];
      page.on('request', (r) => {
        if (r.method() === 'POST' && r.postDataJSON()?.button === code) sent.push(r.postDataJSON().input.on);
      });
      const box = `#panel .pf input[data-button="${code}"]`;
      if (!(await waitReady(page)) || !(await openJob(page, id))) say('面板沒打開');
      else {
        if (code && !(await page.isChecked(box).catch(() => false))) say('框沒列出來，或沒勾著');
        await page.waitForTimeout(700); // 剛打開的 0.6 秒內按不算
        if (name === 'off') await page.click(box, { timeout: 2000 }).catch(() => say('框按不動'));
        const said = await page.textContent(name === 'off' ? '#panel .pf .pop' : '#panel', { timeout: 2000 }).catch(() => '');
        if (!said.includes(want)) say(`沒寫「${want}」，寫的是「${said.slice(0, 200)}」`);
        if (name === 'direction') await page.evaluate(() => [...document.querySelectorAll('#panel .risk')].at(-1)?.scrollIntoView({ block: 'nearest' }));
        await snap(page, { path: join(out, `lead-${name}-${width}.png`) });
        if (name === 'panel') {
          await page.click(box, { timeout: 2000 }).catch(() => say('框按不動'));
          await page.waitForTimeout(100);
          if (sent.join() !== 'false') say(`按一下送出 ${JSON.stringify(sent)}，該是一次取消勾`);
        }
      }
      consoleErrors.push(...errs);
      await page.close();
    }
  }
  return { bad, consoleErrors };
}

// 統籌工作底下的小條、AI 的判斷與〔結束工作〕：normal 的 435 全部結束、430 還在做；30 件的小條改首頁的回應。
async function checkLeadDone(browser, base, out) {
  const bad = [];
  const consoleErrors = [];
  const views = [
    ['done', 435, null, ['全部結束', '已完成 3・已放棄 1', '目標達到', '12/9 08:02 判定'], 4],
    ['doing', 430, null, ['1／3 件結束', '先看那一件', '12/9 09:24 判定，12/10 09:00 再次確認'], 3],
    ['ten', 435, { done: 8, cancelled: 2, total: 10 }, ['已完成 8・已放棄 2'], 10],
    ['many', 435, { done: 27, cancelled: 3, total: 30 }, ['已完成 27・已放棄 3'], 2],
  ];
  for (const width of WIDTHS) {
    for (const [name, id, children, wants, cells] of views) {
      const say = (s) => bad.push(`統籌工作 ${name} 寬 ${width}：${s}`);
      const { page, consoleErrors: errs } = await openPage(browser, width, `${base}?f=normal`, { before: (page) => page.route('**/api/home*', async (r) => {
        const res = await refetch(r);
        if (!res) return;
        const all = await res.json();
        if (children) all.jobs.find((j) => j.id === id).children = children;
        // 〔子工作審查通過後自動合併〕還沒做，後端不給：截圖照現在真的會看到的樣子。
        for (const j of all.jobs) delete j.buttons.B55;
        await r.fulfill({ response: res, json: all });
      }) });
      const sent = [];
      page.on('request', (r) => {
        if (r.method() === 'POST' && r.postDataJSON()?.button === 'B85') sent.push(r.postDataJSON());
      });
      const row = `#board [data-job="${id}"]`;
      if (!(await waitReady(page))) say('頁面沒畫完');
      else {
        const line = await page.$eval(row, (e) => ({ bar: e.querySelectorAll('.l2 .kids .p5 i').length, open: e.querySelector('[data-button="B10"]')?.textContent, text: e.textContent }));
        if (line.bar !== cells) say(`列上的小條有 ${line.bar} 格，該是 ${cells}`);
        if (line.open !== (id === 435 ? '檢視後結束' : '檢視摘要')) say(`列上打開面板那顆寫「${line.open}」`);
        if (id === 435 && !line.text.includes(`子工作（${children?.total ?? 4} 件）皆已結束，是否結束「門市庫存上線」？`)) say(`列上寫「${line.text}」`);
        await page.$eval(row, (e) => e.scrollIntoView({ block: 'center' }));
        await snap(page, { path: join(out, `lead-${name}-list-${width}.png`) });
        if (!(await openJob(page, id))) say('面板沒打開');
        else {
          const said = await page.textContent('#panel');
          for (const w of wants) if (!said.includes(w)) say(`面板沒寫「${w}」：${said.slice(0, 300)}`);
          const bar = await page.$$eval('#panel .kids .p5 i', (els) => els.map((e) => [e.className, Math.round(e.getBoundingClientRect().width)]));
          if (bar.length !== cells) say(`面板的小條是 ${JSON.stringify(bar)}`);
          if (name === 'many' && !(bar[0][1] > bar[1][1] * 5 && bar[1][1] >= 6)) say(`長條沒照比例：${JSON.stringify(bar)}`);
          // 被切掉的字 textContent 照樣讀得到，要量位置。
          const cut = await page.$eval('#panel .kids', (e) => Math.round(e.lastElementChild.getBoundingClientRect().right - e.closest('.v').getBoundingClientRect().right));
          if (cut > 0) say(`小條旁的件數超出那格 ${cut}px，被切掉`);
          const m = await measure(page);
          if (m.hscroll) say('有橫向捲動');
          for (const f of m.findings) say(`字級或對比：${JSON.stringify(f)}`);
          await snap(page, { path: join(out, `lead-${name}-panel-${width}.png`) });
          if (!!(await page.$('#panel [data-button="B85"]')) !== (id === 435)) say('〔結束工作〕該有沒有、或不該有卻有');
          if (name === 'done') {
            const has = await page.$$eval('#panel .pf [data-button]', (els) => els.map((e) => e.dataset.button).join());
            if (has !== 'B85,B23,B11') say(`面板底部是 ${has}`);
            await page.waitForTimeout(CONFIRM_GAP_MS + 100); // 剛打開的 0.6 秒內按不算
            await page.click('#panel [data-button="B85"]');
            const moved = await page.waitForFunction(() => !document.querySelector('#board [data-job="435"][data-slot="you"]') && document.querySelector('#panel-title')?.textContent.includes('已完成'), null, { timeout: 3000 }).then(() => true, () => false);
            if (!moved) say(`按了〔結束工作〕，沒移到做完那組：${await page.textContent('#panel-title')}`);
            if (sent.length !== 1 || sent[0].action !== 'lead_finish') say(`送出 ${JSON.stringify(sent)}，該是一次 lead_finish`);
          }
        }
      }
      consoleErrors.push(...errs);
      await page.close();
    }
  }
  return { bad, consoleErrors };
}

async function checkThrough(browser, base, out) {
  const bad = [];
  const consoleErrors = [];
  const { jobs: stored } = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', 'from-store.json'), 'utf8')).snapshot;
  const going = stored.find((j) => j.title === '登入頁多一顆記住我');
  for (const width of WIDTHS) {
    const say = (s) => bad.push(`〔做到好〕寬 ${width}：${s}`);
    const { page, consoleErrors: errs } = await openPage(browser, width, `${base}?f=normal`);
    const sent = [];
    page.on('request', (r) => {
      if (r.method() === 'POST' && new URL(r.url()).pathname.endsWith('/api/press') && r.postDataJSON()?.button === 'B83') sent.push(r.postDataJSON());
    });
    // 小修那件按完還停在原地：回同一件、只換 through（假後端固定的回應只有還沒開始那件，按完會換到別組）。
    await page.route('**/api/press*', async (route) => {
      const body = route.request().postDataJSON();
      if (body?.button === 'B26' && body.job === going?.id) {
        const job = { ...going, version: body.version + 1, through: null };
        return route.fulfill({ json: { format: 4, ok: true, job } });
      }
      if (body?.button !== 'B83' || body.job !== 470) return route.fallback();
      const { jobs } = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', 'normal.json'), 'utf8')).snapshot;
      const old = jobs.find((j) => j.id === 470);
      const on = body.input?.on === true;
      const job = { ...old, version: body.version + 1, through: on ? { at: old.changed_at, stopped: null } : null, buttons: { ...old.buttons, B83: on ? { can: true } : old.buttons.B83 } };
      return route.fulfill({ json: { format: 4, ok: true, job } });
    });
    const at = (id) => `#board [data-job="${id}"]`;
    const b83 = (id) => `${at(id)} button[data-button="B83"]`;
    // 那排〔做到好〕前面的按鈕各在哪；下面那句寫什麼、什麼字色。
    const look = (id) => page.evaluate((sel) => {
      const row = document.querySelector(sel);
      const all = [...row.querySelectorAll('.acts > :not(.pop)')];
      const me = row.querySelector('button[data-button="B83"]');
      const due = row.querySelector('.acts > .due');
      return {
        text: me?.textContent, red: me?.classList.contains('confirm'),
        before: all.slice(0, all.indexOf(me)).map((e) => { const r = e.getBoundingClientRect(); const top = row.getBoundingClientRect().top; return [e.textContent, Math.round(r.left), Math.round(r.top - top)]; }),
        due: due?.textContent ?? null, plain: due ? getComputedStyle(due).color === getComputedStyle(document.body).color : null,
        wide: document.documentElement.scrollWidth > document.documentElement.clientWidth,
      };
    }, at(id));
    if (!(await waitReady(page))) say('normal 頁面沒畫完');
    else {
      for (const [id, want] of Object.entries(THROUGH_SURE)) {
        const was = await look(id);
        if (was.text !== '做到好' || was.red || was.due) say(`${id} 還沒按時是「${was.text}」、下面寫「${was.due}」`);
        await page.click(b83(id));
        const got = await look(id);
        if (got.text !== '確定做到好？' || !got.red) say(`${id} 按第一下變成「${got.text}」${got.red ? '' : '、沒變紅'}`);
        if (got.due !== want) say(`${id} 的確認句是「${got.due}」，該是「${want}」`);
        if (!got.plain) say(`${id} 的確認句不是正常字色`);
        if (!was.before.length || JSON.stringify(got.before) !== JSON.stringify(was.before)) say(`${id} 按第一下前面的按鈕移位了：${JSON.stringify(was.before)} → ${JSON.stringify(got.before)}`);
        if (got.wide) say(`${id} 按第一下之後有橫向捲動`);
        await snap(page.locator(at(id)), { path: join(out, `through-${id}-sure-${width}.png`) });
      }
      if (sent.length) say(`每件各按一下就送了 ${sent.length} 次`);
      // 等紅色那顆自己收回，從頭來。
      await page.waitForTimeout(3200);
      await page.dblclick(b83(470));
      await gap(page);
      if (sent.length) say(`連點兩下就送了 ${sent.length} 次`);
      const box = await page.locator(b83(470)).boundingBox();
      await page.click(b83(470));
      if (!(await appear(page, `${at(470)} .thru`))) say('停一下再按之後沒出現「做到好進行中」');
      else {
        const mid = [box.x + box.width / 2, box.y + box.height / 2];
        const hit = await page.evaluate(([x, y]) => document.elementFromPoint(x, y)?.closest('button')?.textContent ?? null, mid);
        // 比整顆的範圍，不只正中央：〔停止〕比原本那顆窄，只點中間會剛好閃過。
        const stop = await page.locator(b83(470)).boundingBox();
        if (stop.x < box.x + box.width && stop.x + stop.width > box.x && stop.y < box.y + box.height && stop.y + stop.height > box.y) say('〔停止〕跟剛才那顆〔確定做到好？〕的位置重疊，手滑會按到');
        await page.mouse.click(...mid);
        await page.waitForTimeout(300);
        if (sent.length !== 1 || sent[0].input?.on !== true) say(`停一下再按、原位置再點一下，共送了 ${JSON.stringify(sent.map((s) => s.input))}，該是一次 {on: true}（原位置現在是${hit ? `〔${hit}〕` : '字'}）`);
        const on = await page.textContent(`${at(470)} .thru`);
        if (!/^做到好進行中（\d+\/\d+ \d\d:\d\d 起）$/.test(on)) say(`按了之後寫「${on}」`);
        await snap(page.locator(at(470)), { path: join(out, `through-470-on-${width}.png`) });
        await page.click(b83(470));
        if (!(await appear(page, `${at(470)} .res[data-result="ok"]`)) || (await page.textContent(`${at(470)} .res`)) !== '已停止：工作繼續執行，後續各階段仍會等待核准') say(`按〔停止〕之後寫「${await page.textContent(`${at(470)} .res`)}」`);
        if (sent.length !== 2 || sent[1].input?.on !== false) say(`〔停止〕按一下，共送了 ${JSON.stringify(sent.map((s) => s.input))}，第二次該是 {on: false}`);
        if ((await look(470)).text !== '做到好') say('按〔停止〕之後沒變回〔做到好〕');
      }
    }
    await page.goto(`${base}?f=trouble`, { waitUntil: 'load' });
    if (!(await waitReady(page))) say('trouble 頁面沒畫完');
    else {
      const got = await page.evaluate(([going, held]) => {
        const row = (s) => document.querySelector(s);
        const why = row(`${held} .due .thru`);
        const acts = row(`${held} .acts`);
        return {
          going: row(`${going} .acts .thru`)?.textContent ?? null, goingStop: row(`${going} button[data-button="B83"]`)?.textContent ?? null,
          agreed: !!row(`${going} .auth[data-grant="merge"]`),
          why: why?.textContent ?? null, heldStop: row(`${held} button[data-button="B83"]`)?.textContent ?? null, heldGoing: !!row(`${held} .acts .thru`),
          above: !!why && why.getBoundingClientRect().bottom <= acts.getBoundingClientRect().top, plain: !!why && getComputedStyle(why).color === getComputedStyle(document.body).color,
          wide: document.documentElement.scrollWidth > document.documentElement.clientWidth,
        };
      }, [at(461), at(465)]);
      if (!got.going?.startsWith('做到好進行中（') || got.goingStop !== '停止') say(`461 開著時寫「${got.going}」〔${got.goingStop}〕`);
      if (got.agreed) say('461 開著做到好，還畫著〔已同意合併〕');
      if (got.why !== '做到好已停止：審查後完成條件已變更' || !got.above || !got.plain) say(`465 停在合併的原因是「${got.why}」、在按鈕上面 ${got.above}、正常字色 ${got.plain}`);
      if (got.heldStop !== '停止' || got.heldGoing) say(`465 停在合併時按鈕是〔${got.heldStop}〕${got.heldGoing ? '、還寫著做到好進行中' : ''}`);
      if (got.wide) say('trouble 有橫向捲動');
      // 摘要：開著與停下的原因排第一。
      for (const [id, want] of [[465, ['做到好', '停止原因']], [461, ['做到好']]]) {
        if (!(await openJob(page, id))) {
          say(`${id} 的面板沒打開`);
          continue;
        }
        const keys = await page.$$eval('#panel .pb .kv .k', (els) => els.map((e) => e.textContent));
        if (JSON.stringify(keys.slice(0, want.length)) !== JSON.stringify(want)) say(`${id} 的摘要前幾格是 ${keys.slice(0, 3).join('、')}，該從 ${want.join('、')} 開始`);
        await snap(page.locator('#panel'), { path: join(out, `through-${id}-panel-${width}.png`) });
        await page.click(width < 1000 ? '#panel .back' : '#panel .ph .close');
      }
      for (const id of [461, 465]) {
        // 捲到視窗最下面再截：頁頂橫條黏在上面，寬 500 時很高，會蓋住那一列。
        await page.evaluate((sel) => document.querySelector(sel).scrollIntoView({ block: 'end' }), at(id));
        await snap(page.locator(at(id)), { path: join(out, `through-${id}-${width}.png`) });
      }
    }
    // 開著、停在合併的那件按〔退回修改〕：回覆要說做到好停了。
    await page.goto(`${base}?f=from-store`, { waitUntil: 'load' });
    if (!going) say('from-store 找不到「登入頁多一顆記住我」，重產情境了嗎');
    else if (!(await waitReady(page)) || !(await openJob(page, going.id))) say(`from-store ${going.id} 的面板沒打開`);
    else {
      const back = '#panel .pf button[data-button="B26"]';
      await page.click(back);
      if (!(await appear(page, '#panel .reason input[data-draft]'))) say('〔退回修改〕第一下沒出原因框');
      else {
        await page.fill('#panel .reason input[data-draft]', '字改短');
        await gap(page);
        await page.click(back);
        await appear(page, '#panel .res[data-result="ok"]');
        const said = await page.$$eval('#panel .res', (els) => els.map((e) => e.textContent));
        if (!said.includes('完成：做到好已停止，修改完成後會等待檢視')) say(`按〔退回修改〕之後寫「${said.join('、')}」`);
      }
    }
    consoleErrors.push(...errs);
    await page.close();
    consoleErrors.push(...(await checkThroughChild(browser, width, base, out, say)));
  }
  seen.replyKinds.add('做到好');
  return { bad, consoleErrors };
}

// 統籌工作底下的小列（checkThrough 每種寬度叫一次）。假資料沒有這種子工作，改首頁的回應：normal 的 421 放到 430 底下。
//   按〔做到好〕要兩下、確認句整句看得到、送出後換成「做到好中」與〔停止〕、〔停止〕一下就送、沒有橫向捲動；
//   還沒按開始又停下來的（web_data.rs 驗過後端真的給得出這種），小列寫得出原因；trouble 的 465 放到 461 底下，照樣在等你組。
async function checkThroughChild(browser, width, base, out, say) {
  const sent = [];
  let cur = null;
  let first = null; // 421 原本的〔做到好〕：按〔停止〕之後放回來
  const under = (id, parent) => (page) => page.route('**/api/home*', async (route) => {
    const res = await refetch(route);
    if (!res) return;
    const s = await res.json();
    s.jobs = s.jobs.map((j) => (j.id !== id ? j : (cur ??= { ...j, parent })));
    await route.fulfill({ response: res, json: s });
  });
  const { page, consoleErrors } = await openPage(browser, width, `${base}?f=normal`, {
    before: async (p) => {
      await under(421, { id: 430, title: '新首頁分七件做完' })(p);
      // 照真的後端回：還沒開始的一起開始，〔開始〕就不列了。
      await p.route('**/api/press*', async (route) => {
        const body = route.request().postDataJSON();
        if (body?.button !== 'B83') return route.fallback();
        sent.push(body.input);
        const on = body.input?.on === true;
        first ??= cur.buttons.B83;
        const { B33: _, B15: __, ...rest } = cur.buttons;
        cur = { ...cur, state: 'working', version: body.version + 1, through: on ? { at: cur.changed_at, stopped: null } : null, buttons: { ...rest, B83: on ? { can: true } : first } };
        return route.fulfill({ json: { format: 4, ok: true, job: cur } });
      });
    },
  });
  const row = '#board .xi[data-job="421"]';
  const b83 = `${row} button[data-button="B83"]`;
  const wide = () => page.evaluate(() => document.documentElement.scrollWidth > document.documentElement.clientWidth);
  const unfold = async () => (await waitReady(page)) && ((await page.$(row)) !== null || (await page.click('#board [data-job="430"] button[data-button="B30"]').then(() => appear(page, row))));
  if (!(await unfold())) say('小列 421 沒出現在統籌工作底下');
  else if (!(await page.$(b83))) say('小列 421 沒有〔做到好〕');
  else {
    await page.click(b83);
    const got = await page.evaluate((sel) => {
      const due = document.querySelector(`${sel} .acts > .due`);
      const r = due?.getBoundingClientRect();
      // 四個角都點得到它，才算沒被切掉、沒被別的蓋住。
      const seen = !!r && [[r.left + 2, r.top + 2], [r.right - 2, r.top + 2], [r.left + 2, r.bottom - 2], [r.right - 2, r.bottom - 2]].every(([x, y]) => due.contains(document.elementFromPoint(x, y)));
      return { text: document.querySelector(`${sel} button[data-button="B83"]`).textContent, due: due?.textContent ?? null, seen };
    }, row);
    if (got.text !== '確定做到好？' || got.due !== THROUGH_SURE[421] || !got.seen) say(`小列按第一下變成「${got.text}」，確認句「${got.due}」${got.seen ? '' : '沒有整句看得到'}`);
    if (sent.length) say('小列按第一下就送了');
    if (await wide()) say('小列按第一下之後有橫向捲動');
    await snap(page, { path: join(out, `through-child-sure-${width}.png`) });
    await gap(page);
    const box = await page.locator(b83).boundingBox();
    await page.click(b83);
    if (!(await appear(page, `${row} .acts .thru`))) say('小列再按之後沒出現「做到好進行中」');
    else {
      const stop = await page.locator(b83).boundingBox();
      if (stop.x < box.x + box.width && stop.x + stop.width > box.x && stop.y < box.y + box.height && stop.y + stop.height > box.y) say('小列的〔停止〕跟剛才那顆的位置重疊，手滑會按到');
      const on = await page.textContent(`${row} .acts .thru`);
      if (!/^做到好進行中（\d+\/\d+ \d\d:\d\d 起）$/.test(on) || (await page.textContent(b83)) !== '停止') say(`小列開著時寫「${on}」〔${await page.textContent(b83)}〕`);
      if (await wide()) say('小列開著時有橫向捲動');
      await snap(page, { path: join(out, `through-child-on-${width}.png`) });
      await page.click(b83);
      if (!(await appear(page, `${row} .res[data-result="ok"]`)) || (await page.textContent(b83)) !== '做到好') say('小列按〔停止〕之後沒變回〔做到好〕');
      if (JSON.stringify(sent) !== '[{"on":true},{"on":false}]') say(`小列按〔做到好〕再按〔停止〕，共送了 ${JSON.stringify(sent)}`);
    }
    // 過了合併那關才停下、暫停又拉回本週、還沒按開始的：帶著 PR，右邊多一個 PR 標（借 trouble 465 的）。
    const { jobs: others } = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', 'trouble.json'), 'utf8')).snapshot;
    cur = { ...cur, state: 'not_started', you: null, pr: others.find((j) => j.id === 465).pr, through: { at: cur.changed_at, stopped: { why: 'criteria_changed', raw: null } }, buttons: { B10: { can: true }, B33: { can: true }, B83: { can: true } } };
    await page.reload({ waitUntil: 'load' });
    if (!(await unfold())) say('停下的小列 421 沒出現');
    else {
      const why = await page.evaluate((sel) => {
        const e = document.querySelector(`${sel} .due .thru`);
        const acts = document.querySelector(`${sel} .acts`);
        return { text: e?.textContent ?? null, above: !!e && e.getBoundingClientRect().bottom <= acts.getBoundingClientRect().top, plain: !!e && getComputedStyle(e).color === getComputedStyle(document.body).color, btns: [...acts.querySelectorAll('button')].map((b) => b.textContent) };
      }, row);
      if (why.text !== '做到好已停止：審查後完成條件已變更' || !why.above || !why.plain || why.btns.join() !== '開始,停止') say(`停下的小列寫「${why.text}」、在按鈕上面 ${why.above}、正常字色 ${why.plain}、按鈕 ${why.btns.join('、')}`);
      if (await wide()) say('停下的小列有橫向捲動');
      await snap(page, { path: join(out, `through-child-stopped-${width}.png`) });
    }
  }
  await stopRoutes(page);
  cur = null;
  await under(465, { id: 461, title: '書目頁加上出版社連結' })(page);
  await page.goto(`${base}?f=trouble`, { waitUntil: 'load' });
  if (!(await waitReady(page))) say('trouble 頁面沒畫完（子工作那段）');
  else {
    const held = await page.evaluate(() => {
      const e = document.querySelector('#board .row[data-job="465"][data-slot="you"]');
      return { why: e?.querySelector('.due .thru')?.textContent ?? null, stop: e?.querySelector('button[data-button="B83"]')?.textContent ?? null, small: !!document.querySelector('#board .xi[data-job="465"]') };
    });
    if (held.why !== '做到好已停止：審查後完成條件已變更' || held.stop !== '停止' || held.small) say(`底下停在合併的 465 在等你組寫「${held.why}」〔${held.stop}〕${held.small ? '，又畫成小列' : ''}`);
  }
  await page.close();
  return consoleErrors;
}

// trouble 失敗了那件的〔放棄〕：第一下出原因框、〔取消〕收回、沒寫字第二下不送、寫字後〔確定放棄？〕送一次。
async function checkReason(browser, url, fx) {
  const { page, consoleErrors, presses } = await openPage(browser, WIDTHS[0], url);
  const bad = [];
  try {
    if (!(await waitReady(page))) return { bad: ['trouble 頁面沒畫完'], consoleErrors };
    const job = fx.snapshot.jobs.find((j) => j.state === 'failed' && j.you?.kind === 'failed' && j.buttons?.B23?.can === true);
    if (!job) return { bad: ['trouble 沒有能按〔放棄〕的失敗了那件'], consoleErrors };
    await page.click(`#board [data-job="${job.id}"] button[data-button="B10"]`);
    if (!(await panelLoaded(page, `job:${job.id}`))) return { bad: [`${job.id} 的面板沒打開`], consoleErrors };
    const b23 = '#panel .pf button[data-button="B23"]';
    const box = '#panel .reason input[data-draft]';
    const before = presses.n;
    await page.click(b23);
    if (!(await appear(page, box, SLOW_MS))) bad.push(`${job.id}〔放棄〕第一下沒出原因框`);
    await page.click('#panel .reason button:has-text("取消")');
    if (await page.$(box)) bad.push(`${job.id} 原因框按〔取消〕沒收起來`);
    await page.click(b23);
    await appear(page, box, SLOW_MS);
    const at = () => page.locator(b23).boundingBox();
    const was = await at();
    await page.click(b23);
    await page.waitForTimeout(300);
    const now = await at();
    if (now.x !== was.x || now.y !== was.y) bad.push(`${job.id} 原因沒寫字就按第二下，按鈕從 ${was.x},${was.y} 移到 ${now.x},${now.y}`);
    if (!(await page.textContent('#panel .pf')).includes('請輸入原因')) bad.push(`${job.id} 原因沒寫字就按第二下，沒看到「請輸入原因」`);
    if (presses.n !== before) bad.push(`${job.id} 原因沒寫字就按第二下，假後端收到 ${presses.n - before} 次，該是 0 次`);
    await page.fill(box, '來源網站改版了，先不做');
    const label = await page.textContent(b23);
    if (label !== '確定放棄？') bad.push(`${job.id} 寫了原因後按鈕是「${label}」，該是「確定放棄？」`);
    await gap(page);
    await page.click(b23);
    if (!(await appear(page, '#panel .pf .res[data-result="ok"]'))) bad.push(`${job.id} 寫了原因按〔確定放棄？〕後沒出現成功的結果字`);
    if (presses.n - before !== 1) bad.push(`${job.id} 寫了原因按〔確定放棄？〕，假後端共收到 ${presses.n - before} 次，該是 1 次`);
    seen.replyKinds.add('原因框');
  } finally {
    await page.close();
  }
  return { bad, consoleErrors };
}

// 〔稍後提醒〕換到第二排也靠右；別件剛進到「等你」時，指著的那列（沒指就是畫面裡第一列）不動（checkSteady）。
async function checkSteady(browser, base) {
  const bad = [];
  const consoleErrors = [];
  let snoozes = 0;
  for (const width of [1280, 390]) {
    for (const f of ['normal', 'trouble']) {
      const { page, consoleErrors: e } = await openPage(browser, width, `${base}?f=${f}`);
      consoleErrors.push(...e);
      if (!(await waitReady(page))) { bad.push(`${f} 頁面沒畫完`); await page.close(); continue; }
      const ids = await page.evaluate(() => [...new Set([...document.querySelectorAll('#board [data-job] [data-button="B10"]')].filter((x) => x.getClientRects().length).map((x) => x.closest('[data-job]').dataset.job))]);
      for (const id of ids) {
        // 手機寬度面板蓋住總表，用滑鼠按不到下一件：這裡只要面板打開，不驗按鈕。
        await page.evaluate((x) => document.querySelector(`#board [data-job="${x}"] [data-button="B10"]`).click(), id);
        if (!(await panelLoaded(page, `job:${id}`, SLOW_MS))) { bad.push(`${id} 的面板沒打開`); continue; }
        const off = await page.evaluate(() => {
          const b = document.querySelector('#panel .pf [data-button="B11"]');
          return b ? b.closest('.r').getBoundingClientRect().right - b.getBoundingClientRect().right : null;
        });
        if (off === null) continue;
        snoozes++;
        if (Math.abs(off) > 1) bad.push(`寬 ${width}，${id}〔稍後提醒〕離右邊 ${Math.round(off)}px`);
      }
      await page.close();
    }
    for (const how of ['指著', '指著系統通知', '指著改版報告', '沒指、捲過', '手指點過別列、捲走']) {
      const touch = how.startsWith('手指');
      // 新的一件照哪件抄：通知、改版報告要挑剛好排在它上面那一類的（合併、檢查檔）。抄別類的會插在畫面上緣之外，穩住畫面第一列就不會移，等於沒驗。
      const like = { 指著系統通知: 416, 指著改版報告: 473 }[how] ?? 412;
      let add = false;
      const { page, consoleErrors: e } = await openPage(browser, width, `${base}?f=normal`, { touch, before: async (p) => {
        await p.clock.install();
        await p.route('**/api/home*', async (r) => {
          const res = await refetch(r);
          if (!res) return;
          const body = await res.json();
          if (add) body.jobs.push({ ...structuredClone(body.jobs.find((j) => j.id === like)), id: 9999 });
          await r.fulfill({ response: res, json: body });
        });
      } });
      consoleErrors.push(...e);
      if (!(await waitReady(page))) { bad.push('normal 頁面沒畫完'); await page.close(); continue; }
      if (touch) {
        const r = await page.locator('#board .row[data-slot="you"]').first().boundingBox();
        await page.touchscreen.tap(r.x + 4, r.y + 4);
        if (!(await page.evaluate(() => !!document.querySelector('#board .row[data-slot="you"]:hover')))) bad.push('手指點過的那列沒有算「指著」，這條等於沒驗');
      }
      const other = { 指著系統通知: '#board .row[data-report]', 指著改版報告: '#board .row[data-rev]' }[how];
      const sel = await page.evaluate((q) => {
        const row = [...document.querySelectorAll(q ?? '#board .row[data-slot="working"]')].at(-1);
        // 通知、改版報告放在畫面最下緣：新的一件要插在畫面第一列與它之間，只穩住第一列的話它照樣會移。
        const r = row.getBoundingClientRect();
        scrollBy(0, q ? r.bottom + 10 - innerHeight : r.top - innerHeight / 2);
        return q ?? `#board .row[data-job="${row.dataset.job}"]`;
      }, other);
      const top = async () => (await page.locator(sel).boundingBox()).y;
      if (how.startsWith('指著')) {
        const r = await page.locator(sel).boundingBox();
        await page.mouse.move(r.x + 40, r.y + r.height / 2);
      }
      const was = await top();
      add = true;
      await page.clock.fastForward(125_000);
      if (!(await appear(page, '#board [data-job="9999"]'))) bad.push(`寬 ${width}（${how}）：新的那件沒畫出來，這條等於沒驗`);
      const moved = Math.round((await top()) - was);
      if (moved) bad.push(`寬 ${width}（${how}）：別件進到「需要處理」時，下面那列移了 ${moved}px`);
      await page.close();
    }
  }
  // 沒寫原因按第二下、取消、再按：按鈕從頭到尾不動，新開的框裡沒有上次那句，原地還是〔確定放棄？〕。
  // 下面還留著別顆「沒成功」那行字時也一樣。
  for (const left of [false, true]) {
    const { page, consoleErrors: e } = await openPage(browser, 1280, `${base}?f=normal`);
    consoleErrors.push(...e);
    const drop = '#panel .pf button[data-button="B23"]';
    if (!(await waitReady(page)) || !(await openJob(page, 470))) bad.push('470 的面板沒打開');
    else {
      const top = async () => Math.round((await page.locator(drop).boundingBox()).y);
      if (left) {
        await page.route('**/api/press*', (r) => r.fulfill({ json: { format: 4, ok: false, error: 'server', raw: '先前那顆沒成功' } }));
        await page.click('#panel .pf button[data-button="B57"]');
        if (!(await appear(page, '#panel .pf .res[data-result="bad"], #panel .pf .res.bad'))) bad.push('470〔開始〕沒成功那行沒出現，這條等於沒驗');
      }
      const tops = [await top()];
      const r = await page.locator(drop).boundingBox();
      const mid = [r.x + r.width / 2, r.y + r.height / 2];
      const tap = async (go) => { await gap(page); await go(); await page.waitForTimeout(100); tops.push(await top()); };
      await tap(() => page.mouse.click(...mid));
      await tap(() => page.mouse.click(...mid));
      if (!(await page.textContent('#panel .pf .reason')).includes('請輸入原因')) bad.push('470 沒寫原因按第二下，框裡沒有「請輸入原因」');
      await tap(() => page.click('#panel .reason button:has-text("取消")'));
      await tap(() => page.mouse.click(...mid));
      if (new Set(tops).size > 1) bad.push(`470${left ? '（下面留著別顆的字）' : ''}〔放棄〕：按、空白再按、取消、再按，離頂端 ${tops.join('、')}，該都一樣`);
      if ((await page.textContent('#panel .pf')).includes('請輸入原因')) bad.push('470 取消後再按，還看得到上次的「請輸入原因」');
      const under = await page.evaluate(([x, y]) => document.elementFromPoint(x, y)?.textContent, mid);
      if (under !== '確定放棄？') bad.push(`470 取消後再按，滑鼠底下是「${under}」`);
    }
    await page.close();
  }
  // 開著原因框時收到新的一件：按鈕與框都不動。框在下面、框在上面而且捲過之後下面也放得下，兩種。
  for (const side of ['下面', '上面']) {
    let add = false;
    const { page, consoleErrors: e } = await openPage(browser, 1280, `${base}?f=planning`, { before: async (p) => {
      await p.clock.install();
      await p.route('**/api/home*', async (r) => {
        const res = await refetch(r);
        if (!res) return;
        const body = await res.json();
        if (add) body.jobs.push({ ...structuredClone(body.jobs.find((j) => j.id === 472)), id: 9999 });
        await r.fulfill({ response: res, json: body });
      });
    } });
    consoleErrors.push(...e);
    const drop = '#board [data-job="471"] [data-button="B44"]:has-text("放棄")';
    const box = '#board [data-job="471"] .reason';
    if (!(await waitReady(page))) bad.push('planning 頁面沒畫完');
    else {
      await page.locator(drop).evaluate((x, room) => scrollBy(0, x.getBoundingClientRect().bottom + room - innerHeight), side === '下面' ? 90 : 10);
      await page.locator(drop).click();
      if (side === '上面') {
        await page.evaluate(() => scrollBy(0, 150));
        await page.locator(drop).hover();
      }
      const at = async () => [(await page.locator(drop).boundingBox()).y, (await page.locator(box).boundingBox()).y].map(Math.round);
      const was = await at();
      if ((was[1] < was[0]) !== (side === '上面')) bad.push(`原因框一開始不在按鈕${side}，這條等於沒驗`);
      if (side === '上面' && was[0] + 150 > 900) bad.push('捲過之後下面還是放不下，這條等於沒驗');
      add = true;
      await page.clock.fastForward(125_000);
      if (!(await appear(page, '#board [data-job="9999"]'))) bad.push('開著原因框：新的那件沒畫出來，這條等於沒驗');
      const now = await at();
      if (now.some((y, n) => Math.abs(y - was[n]) > 1)) bad.push(`開著原因框（在${side}）時別件進到「需要處理」：按鈕與框從 ${was} 移到 ${now}`);
    }
    await page.close();
  }
  if (snoozes < 4) bad.push(`只比到 ${snoozes} 顆〔稍後提醒〕，這條等於沒驗`);
  return { bad, consoleErrors };
}

// act-replies 的每一筆回應：每筆重新開頁，讓 api/press 直接回那筆原文，按 421〔開始〕看旁邊的字。
async function checkReplies(browser, url, fx, doc) {
  const bad = [];
  const consoleErrors = [];
  const start = '#board [data-job="421"] button[data-button="B33"]';
  for (const [i, r] of (fx.replies ?? []).entries()) {
    const kind = r.reply.ok === true ? 'ok' : r.reply.error === 'refused' ? `refused:${r.reply.reason}` : r.reply.error;
    const label = `第 ${i + 1} 筆（${kind}）`;
    const want = expectedReplyText(r.reply, doc);
    const { page, consoleErrors: ce } = await openPage(browser, WIDTHS[0], url);
    try {
      if (!(await waitReady(page))) {
        bad.push(`${label}：頁面沒畫完`);
        continue;
      }
      await page.route('**/api/press**', (route) => route.fulfill({ status: 200, contentType: 'application/json; charset=utf-8', body: JSON.stringify(r.reply) }));
      await page.click(start);
      seen.replies++;
      seen.replyKinds.add(kind);
      if (r.reply.error === 'not_paired') {
        // 沒配對：那顆旁邊寫表裡那句、頁頂配對列打開、總表會改東西的按鈕全停用。
        const sel = '#board [data-job="421"] .res[data-result="bad"]';
        if (!(await appear(page, sel))) bad.push(`${label}：421 旁邊沒寫沒送出`);
        else if ((await page.textContent(sel)) !== want) bad.push(`${label}：421 旁邊寫「${await page.textContent(sel)}」，該是「${want}」`);
        if (!(await appear(page, '#pairbar [data-pair="code"]'))) bad.push(`${label}：頁頂配對那條沒展開輸入格`);
        const btns = await page.evaluate((local) => [...document.querySelectorAll('#board button[data-button], #board input[data-button]')]
          .filter((e) => !local.includes(e.dataset.button)).map((e) => ({ code: e.dataset.button, job: e.closest('[data-job]')?.dataset.job ?? null, disabled: e.disabled })), [...LOCAL_ONLY]);
        if (!btns.length) bad.push(`${label}：總表一顆會改東西的按鈕都沒找到`);
        for (const b of btns) if (!b.disabled) bad.push(`${label}：沒配對後 ${b.code}（#${b.job ?? '頁面'}）還能按`);
        continue;
      }
      const sel = '#board [data-job="421"] .res[data-result="ok"], #board [data-job="421"] .res[data-result="bad"]';
      if (!(await appear(page, sel))) {
        bad.push(`${label}：421 旁邊沒出現結果字`);
        continue;
      }
      const text = await page.locator(sel).first().textContent();
      if (text !== want) bad.push(`${label}：421 旁邊寫「${text}」，該是「${want}」`);
    } finally {
      consoleErrors.push(...ce);
      await page.close();
    }
  }
  if (!seen.replies) bad.push('act-replies 一筆回應都沒比到');
  return { bad, consoleErrors };
}

// ---- 試用時找到的畫面錯誤（只在寬 1000）：每件一條，把修法拿掉那條會紅 ----

// 一條檢查開一頁：fn(page, ctx) 回對不上的字（陣列）。開頁、等畫完、關頁、主控台錯誤都在這裡收。
async function onePage(browser, url, label, fn, { height = HEIGHT, expectNet = false } = {}) {
  const { page, consoleErrors, presses } = await openPage(browser, WIDTHS[0], url, { expectNet });
  try {
    if (height !== HEIGHT) await page.setViewportSize({ width: WIDTHS[0], height });
    if (!(await waitReady(page))) return { bad: [`${label}：頁面沒畫完`], consoleErrors };
    const bad = await fn(page, { presses });
    return { bad: bad.map((b) => `${label}：${b}`), consoleErrors };
  } catch (e) {
    return { bad: [`${label}：${String(e?.message ?? e).split('\n')[0]}`], consoleErrors };
  } finally {
    await page.close();
  }
}

// 等一件事成立，最多 SLOW_MS；成立回 true。
async function reach(page, ok) {
  for (const until = Date.now() + SLOW_MS; !ok() && Date.now() < until; ) await page.waitForTimeout(50);
  return ok();
}

// 裝上假時鐘、從頭開這一頁，數它拿了幾次整包（asked 送出、back 回來）。tweak 可以改整包、或壓住第幾次不放。
// 先開空白頁再開回來：只重新整理的話，舊那一頁還在路上的整包也會被數進去。
async function openCounted(page, tweak = async () => {}) {
  const packs = { asked: 0, back: 0 };
  const url = page.url();
  await page.goto('about:blank');
  page.on('requestfinished', (r) => new URL(r.url()).pathname.endsWith('/api/home') && packs.back++);
  await page.clock.install();
  await page.route('**/api/home*', async (route) => {
    const nth = ++packs.asked;
    const res = await refetch(route);
    if (!res) return;
    const snap = await res.json();
    await tweak(snap, nth);
    await route.fulfill({ response: res, json: snap });
  });
  await page.goto(url, { waitUntil: 'load' });
  return packs;
}

// 暫停的卡（normal 443「訂單匯出 CSV」）：從左欄（窄的從選單）打開清單、按〔檢視摘要〕。假後端的回應改成小修、看不出來、沒開過分支各看一次。
async function checkPausedCopy(browser, url, out) {
  const bad = [];
  const consoleErrors = [];
  const SCOPE = { gate: '改超過 150 行', why: '這次共改了 214 行', at: '原本寫的位置', fetch: '原本寫的指令' };
  // [名字, 怎麼改面板, 該有的列（名字與該含的字）, 有沒有複製]
  const WAYS = [
    ['大工作', () => {}, [['目前進度', '停在「實作」'], ['程式位置', '分支 foreman/1205-443'], ['取回指令', 'refs/foreman/paused-work:foreman/1205-443'], ['未推送', '3 個提交尚未推送至 GitHub'], ['接手方式', '複製給編輯器的 AI']], true],
    ['小修交回', (p) => { p.summary.scope = SCOPE; }, [['停止原因', '214 行'], ['目前進度', '實作'], ['程式位置', 'foreman/1205-443'], ['取回指令', 'paused-work'], ['未推送', '3 個'], ['接手方式', '複製']], true],
    ['小修無法判定', (p) => { p.summary.scope = SCOPE; Object.assign(p.paused_work, { state: 'unknown', branch: null, fetch: null, why: '超過 10 秒還沒讀完' }); }, [['停止原因', '214 行'], ['程式位置', '原本寫的位置'], ['取回指令', '原本寫的指令'], ['目前進度', '實作'], ['未完成的修改', '超過 10 秒還沒讀完']], false],
    ['沒開過分支', (p) => { p.paused_work = null; }, [], false],
  ];
  for (const width of WIDTHS) for (const [name, change, wants, copies] of WAYS) {
    const say = (t) => bad.push(`暫停的卡 ${name} 寬 ${width}：${t}`);
    const { page, consoleErrors: errs } = await openPage(browser, width, url);
    try {
      if (!(await waitReady(page))) { say('頁面沒畫完'); continue; }
      await page.context().grantPermissions(['clipboard-read', 'clipboard-write'], { origin: new URL(url).origin });
      await page.route('**/api/panel?job=443*', async (r) => {
        const got = await refetch(r);
        if (!got) return;
        const body = await got.json();
        change(body.panel);
        await r.fulfill({ response: got, json: body });
      });
      if (width <= 640) await page.click('#menu');
      await page.click(`${width <= 640 ? '#panel' : '#side'} [data-entry="paused"]`);
      await page.click('#panel [data-row="paused:443"] button[data-button="B10"]');
      await panelLoaded(page, 'job:443');
      const rows = await page.$$eval('#panel .pb .kv', (els) => els.map((e) => [e.querySelector('.k').textContent, e.querySelector('.v').textContent]));
      const end = rows.findIndex(([k]) => k === '原定目標');
      const mine = rows.slice(0, end < 0 ? 0 : end);
      if (end < 0) say(`沒有「原定目標」那列：${JSON.stringify(rows)}`);
      if (mine.length !== wants.length || wants.some(([k, t], i) => mine[i][0] !== k || !mine[i][1].includes(t))) say(`「原定目標」上面的列是 ${JSON.stringify(mine)}`);
      const wide = await page.$eval('#panel .pb', (e) => e.scrollWidth - e.clientWidth);
      const m = await measure(page);
      if (wide > 0 || m.hscroll) say(`內容撐寬了 ${wide} 像素`);
      for (const f of m.findings) say(`字級或對比：${JSON.stringify(f)}`);
      const b84 = '#panel button[data-button="B84"]';
      if (!!(await page.$(b84)) !== copies) say(`〔複製給編輯器的 AI〕該${copies ? '有' : '沒有'}`);
      else if (copies) {
        await page.click(b84);
        const said = await page.waitForFunction((x) => document.querySelector(x).nextElementSibling.textContent, b84, { timeout: SLOW_MS }).then((h) => h.jsonValue(), () => '');
        if (said !== '已複製，請貼至新對話') say(`按了複製寫「${said}」`);
        const clip = await page.evaluate(() => navigator.clipboard.readText());
        for (const w of ['接著做這件工作：「訂單匯出 CSV」', 'git -C /home/me/findmybook fetch /home/me/.local/share/foreman/foreman.db-repos/j443 refs/foreman/paused-work:foreman/1205-443\n', '怎樣算做完：\n1. 訂單頁按〔匯出〕會下載一份 CSV\n2. ', '計畫全文：\n# 訂單匯出 CSV']) if (!clip.includes(w)) say(`複製的那段沒有「${w}」：${clip}`);
      }
      if (name === '大工作' || name === '小修無法判定') await snap(page, { path: join(out, `paused-${copies ? 'ready' : 'unknown'}-${width}.png`), fullPage: false });
    } catch (e) {
      say(String(e?.message ?? e).split('\n')[0]);
    } finally {
      consoleErrors.push(...errs);
      await page.close();
    }
  }
  return { bad, consoleErrors };
}

// 面板的〔複製路徑〕（B64）〔複製原文〕（B75）：剪貼簿還沒回來、回來之後各重畫一次（收到新資料時就是這樣），結果字都在；
// 換到別件、關掉重開不帶著走；之後按了別顆有新的結果字，以新的為準。剪貼簿換成由這裡決定什麼時候回。
async function checkPanelCopy(browser, base) {
  const DONE = '已複製';
  const FAIL = '複製失敗：請手動選取';
  const run = (f, label, fn) => onePage(browser, `${base}?f=${f}`, label, async (page) => {
    const bad = [];
    await page.evaluate(() => {
      window.__copying = [];
      navigator.clipboard.writeText = () => new Promise((done, fail) => window.__copying.push({ done, fail }));
    });
    const redraw = () => page.evaluate(() => import('/js/main.js').then((m) => m.redraw()));
    const settle = (how) => page.evaluate((h) => window.__copying.splice(0).forEach((c) => c[h]()), how);
    const open = async (id, button, tab = null) => {
      await page.click(`[data-job="${id}"] button[data-button="B10"]`);
      if (tab) await page.click(`#panel[data-panel="job:${id}"] [data-tab="${tab}"]`);
      await page.waitForSelector(`#panel[data-panel="job:${id}"] button[data-button="${button}"]`, { timeout: SLOW_MS });
    };
    await fn({ page, bad, redraw, settle, open });
    return bad;
  });
  const path = await run('normal', '複製路徑', async ({ page, bad, redraw, settle, open }) => {
    const said = () => page.evaluate(() => document.querySelector('#panel button[data-button="B64"]').nextElementSibling.textContent);
    const want = async (text, when) => {
      const got = await said();
      if (got !== text) bad.push(`${when}：旁邊寫「${got}」，該是「${text}」`);
    };
    const copy = async (how) => {
      await page.click('#panel button[data-button="B64"]');
      await redraw();
      await settle(how);
    };
    await page.click('#board button[data-button="B09"]');
    await open(405, 'B64', 'outputs');
    await copy('done');
    await want(DONE, '按下後先重畫、剪貼簿才回來');
    await redraw();
    await want(DONE, '寫出來之後再重畫');
    await open(416, 'B64', 'outputs');
    await want('', '換到另一件');
    await copy('fail');
    await want(FAIL, '複製不了、剪貼簿回來前重畫');
    await redraw();
    await want(FAIL, '複製不了寫出來之後再重畫');
    await page.click('#panel button[data-button="B64"]');
    await open(405, 'B64', 'outputs');
    await settle('done');
    await want('', '按完馬上換到另一件，剪貼簿才回來');
    await copy('done');
    await open(405, 'B64', 'outputs');
    await want('', '重開同一件');
  });
  const raw = await run('trouble', '複製原文', async ({ page, bad, redraw, settle, open }) => {
    const want = async (text, when) => {
      const got = (await page.locator('#panel .pf span.res').allTextContents()).join('');
      if (got !== text) bad.push(`${when}：底部寫「${got}」，該是「${text}」`);
    };
    const copy = async (how) => {
      await page.click('#panel button[data-button="B75"]');
      await redraw();
      await settle(how);
    };
    await open(450, 'B75');
    await copy('done');
    await want('已複製原文', '按下後先重畫、剪貼簿才回來');
    await redraw();
    await want('已複製原文', '寫出來之後再重畫');
    await copy('fail');
    await want('複製失敗：請在上方「原文」欄手動選取', '複製不了、剪貼簿回來前重畫');
    // 〔放棄〕按一下開原因框，空著再按一下：不送，寫一句為什麼。
    await page.click('#panel .pf button[data-button="B23"]');
    await page.click('#panel .pf button[data-button="B23"]');
    await redraw();
    await want('請輸入原因', '複製之後又有新的結果');
    await copy('done');
    // 「先寫一句原因再送」寫在還開著的原因框裡，複製的那句在按鈕下面：兩句各在各的位置，只比按鈕下面那格。
    const own = page.locator('#panel .pf span.res:not(.reason .res)');
    const said = (await own.allTextContents()).join('');
    if (said !== '已複製原文') bad.push(`紅字之後再複製：按鈕下面寫「${said}」，該是「已複製原文」`);
    const cls = await own.first().getAttribute('class');
    if (cls !== 'res') bad.push(`紅字之後再複製：那句的樣式是「${cls}」，該是一般字色`);
    // 放棄成功（假資料沒備這顆的回應，這裡代回）之後在頁面層再按一顆：「完成」被清掉，舊的「已複製原文」不跑回來。
    await page.route('**/api/press*', (r) => (r.request().postDataJSON().button === 'B23' ? r.fulfill({ json: { format: 4, ok: true } }) : r.continue()));
    await page.fill('#panel .pf [data-draft^="reason:B23"]', '不做了');
    await gap(page);
    await page.click('#panel .pf button[data-button="B23"]');
    await page.waitForFunction(() => document.querySelector('#panel .pf span.res.ok')?.textContent, null, { timeout: SLOW_MS });
    await page.evaluate(() => import('/js/act.js').then((m) => m.press({ code: 'B01', job: null, input: { text: '記一句' } })));
    await redraw();
    const after = (await page.locator('#panel .pf span.res').allTextContents()).join('');
    if (after.includes('已複製')) bad.push(`新結果被清掉之後：底部又寫「${after}」`);
  });
  return { bad: [...path.bad, ...raw.bad], consoleErrors: [...path.consoleErrors, ...raw.consoleErrors] };
}

// 首頁「收尾」「剛做完」：〔引導討論〕〔討論結果〕複製到的那句跟原文組的一樣、寫在旁邊、鍵盤焦點不動、重畫後字還在；
// 瀏覽器不讓複製時先換另一種寫法，還是不行那句看得到、點一下整句選起來；「現在不用你的」攤開後重畫不收起；〔合併〕按兩下才送、只送一次。
async function checkWrap(browser, url, fx) {
  return onePage(browser, url, '收尾', async (page, { presses }) => {
    const bad = [];
    await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
    const clip = () => page.evaluate(() => navigator.clipboard.readText());
    const said = (row) => page.textContent(`${row} .talk .res`);
    const redraw = () => page.evaluate(() => import('/js/main.js').then((m) => m.redraw()));
    const [one, two] = fx.snapshot.wrap_up.blocks.map((b) => ({ row: `[data-block="${b.id}"]`, text: `跑 '${fx.snapshot.discuss.exe}' job discuss ${b.id}，照它印的帶我把「${b.name}」談完` }));
    const { job } = fx.snapshot.wrap_up.done[0];
    const done = { row: `[data-done="${job.id}"]`, text: `跑 '${fx.snapshot.discuss.exe}' job discuss --job ${job.id}，照它印的跟我談「${job.title}」做得怎麼樣` };
    const press = async (x) => {
      const btn = `${x.row} .talk button`;
      await page.click(btn);
      await page.waitForFunction((s) => document.querySelector(s)?.textContent, `${x.row} .talk .res`, { timeout: 3000 }).catch(() => {});
      if (!(await page.evaluate((s) => document.activeElement === document.querySelector(s), btn))) bad.push(`${x.row} 按完複製，鍵盤焦點不在那顆上`);
    };
    for (const x of [one, two, done]) {
      await press(x);
      if ((await said(x.row)) !== '已複製，請貼至新對話') bad.push(`${x.row} 按完旁邊寫「${await said(x.row)}」`);
      if ((await clip()) !== x.text) bad.push(`${x.row} 複製到「${await clip()}」，該是「${x.text}」`);
    }
    if (await said(one.row)) bad.push('剪貼簿已經換成別句，第一塊旁邊還寫著已複製');
    await redraw();
    if ((await said(done.row)) !== '已複製，請貼至新對話') bad.push('重畫後「已複製」不見了');

    // 第一種寫法被拒：改用另一種，照樣複製得到。
    await page.evaluate(() => { navigator.clipboard.writeText = () => Promise.reject(new Error('不准')); });
    await press(one);
    if ((await clip()) !== one.text || (await said(one.row)) !== '已複製，請貼至新對話') bad.push(`第一種寫法被拒後，剪貼簿是「${await clip()}」、旁邊寫「${await said(one.row)}」`);
    // 兩種都不行：那句出現在下面，點一下整句選起來。
    await page.evaluate(() => { document.execCommand = () => false; });
    for (const x of [two, done]) {
      await press(x);
      if ((await said(x.row)) !== '瀏覽器拒絕複製，請手動選取') bad.push(`${x.row} 複製不了時寫「${await said(x.row)}」`);
      if (!(await page.isVisible(`${x.row} .raw`))) bad.push(`${x.row} 複製不了時沒把那句顯示出來`);
      else {
        await page.click(`${x.row} .raw`);
        const got = await page.evaluate(() => String(getSelection()));
        if (got !== x.text) bad.push(`${x.row} 點那句選到「${got}」，該是整句`);
      }
      for (const width of WIDTHS) {
        await page.setViewportSize({ width, height: HEIGHT });
        const m = await measure(page);
        if (m.hscroll || m.findings.length) bad.push(`${x.row} 顯示那句時，寬 ${width} ${m.hscroll ? '有橫向捲動' : m.findings[0].detail}`);
        await snap(page, { path: join(outDir(), `wrap-up-nocopy-${x === two ? 'block' : 'done'}-${width}.png`) });
      }
      await page.setViewportSize({ width: WIDTHS[0], height: HEIGHT });
    }
    if (await page.isVisible(`${two.row} .raw`)) bad.push('換按別顆之後，前一塊的那句還留著');

    const fold = '[data-fold="wrap-idle"]';
    await page.click(`${fold} summary`);
    await redraw();
    if (!(await page.evaluate((s) => document.querySelector(s)?.open, fold))) bad.push('「無需處理」攤開後整頁重畫就收起來了');

    const b24 = '#wrap [data-job] button[data-button="B24"]';
    const id = await page.evaluate((s) => document.querySelector(s)?.closest('[data-job]').dataset.job, b24);
    const before = presses.n;
    await page.click(b24);
    await page.waitForTimeout(150);
    if (presses.n !== before) bad.push(`收尾的〔合併〕按一下就送了 ${presses.n - before} 次`);
    if ((await page.textContent(b24)) !== '確定合併？') bad.push(`收尾的〔合併〕按一下後寫「${await page.textContent(b24)}」`);
    await gap(page);
    await page.click(b24);
    if (!(await page.waitForSelector(`#wrap [data-job="${id}"]`, { state: 'detached', timeout: 5000 }).then(() => true, () => false))) bad.push('合併完那件還在收尾裡');
    if (presses.n - before !== 1) bad.push(`收尾的〔合併〕按兩下送了 ${presses.n - before} 次，該是 1 次`);

    // 〔取回〕：按一下就送、只送一次，結果寫在「收尾」標題下面；兩種寬度那顆都留在自己那件裡。
    const back = `${fold} [data-item="${fx.snapshot.wrap_up.dropped[0].id}"]`;
    const b81 = `${back} button[data-button="B81"]`;
    const from = presses.n;
    await page.click(b81);
    if (!(await appear(page, '#wrap .took .res[data-result="ok"]', 5000))) bad.push('按了〔取回〕，「收尾」標題下面沒寫結果');
    else if ((await page.textContent('#wrap .took')) !== '完成：已移回「收尾」') bad.push(`〔取回〕之後寫「${await page.textContent('#wrap .took')}」`);
    if (presses.n - from !== 1) bad.push(`〔取回〕按一下送了 ${presses.n - from} 次，該是 1 次`);
    // 截圖：收尾區，與停在〔開始〕〔合併〕那兩件的面板（合併那件剛合掉，先重開頁面）。
    const at = (kind) => fx.snapshot.jobs.find((j) => j.you?.kind === kind).id;
    for (const [name, open] of [['take-back', null], ['drop-start', at('confirm_start')], ['drop-merge', at('merge')]]) {
      if (open) {
        await page.goto(url, { waitUntil: 'load' });
        if (!(await waitReady(page))) return [...bad, `${name}：重開後頁面沒畫完`];
        await page.click(`#wrap [data-job="${open}"] button[data-button="B10"]`);
        if (!(await appear(page, '#panel .pf button[data-button="B23"]', 5000))) bad.push(`工作 ${open} 的面板沒有〔放棄〕`);
        const foot = await page.textContent('#panel .pf');
        if (!foot.includes('「收尾」中對應的遺留事項會一併標記為不處理')) bad.push(`工作 ${open} 的〔放棄〕沒寫剩事會去哪：${foot}`);
      }
      for (const width of WIDTHS) {
        await page.setViewportSize({ width, height: HEIGHT });
        const m = await measure(page);
        if (m.hscroll || m.findings.length) bad.push(`${name} 寬 ${width} ${m.hscroll ? '有橫向捲動' : m.findings[0].detail}`);
        if (!open) {
          const out = await page.evaluate(([li, b]) => {
            const [a, c] = [li, b].map((s) => document.querySelector(s).getBoundingClientRect());
            return c.top < a.top || c.bottom > a.bottom || c.right > a.right + 1;
          }, [back, b81]);
          if (out) bad.push(`寬 ${width}〔取回〕跑到那件外面`);
          await page.locator(b81).scrollIntoViewIfNeeded();
        }
        await snap(page, { path: join(outDir(), `wrap-up-${name}-${width}.png`) });
      }
      await page.setViewportSize({ width: WIDTHS[0], height: HEIGHT });
    }
    // 還沒決定去處的那排（左欄「還沒決定」）：從剩事來的，〔放棄〕旁邊也要寫剩事會去哪。
    await page.click('#side [data-entry="undecided"]');
    if (!(await appear(page, '#panel .dropnote', 5000))) bad.push('未決定去處那排的〔放棄〕旁邊沒寫剩事會去哪');
    else if (!(await page.textContent('#panel .dropnote')).includes('對應的遺留事項會一併標記為不處理')) bad.push(`未決定去處那排寫「${await page.textContent('#panel .dropnote')}」`);
    for (const width of WIDTHS) {
      await page.setViewportSize({ width, height: HEIGHT });
      const m = await measure(page);
      if (m.hscroll || m.findings.length) bad.push(`drop-undecided 寬 ${width} ${m.hscroll ? '有橫向捲動' : m.findings[0].detail}`);
      await snap(page, { path: join(outDir(), `wrap-up-drop-undecided-${width}.png`) });
    }
    await page.setViewportSize({ width: WIDTHS[0], height: HEIGHT });
    return bad;
  });
}

// 滑鼠停在 sel 上一直往下滾到它捲到底，再多滾幾下：回 {movable, atBottom, pageBefore, pageAfter}。
// movable 是它本來捲不捲得動（不成立時這項檢查空轉，呼叫端算失敗）。
// 面板內容會整塊換掉（記成看過之後）：找元件跟量它放在同一次，分兩次會量到剛被拿掉的那塊。
async function wheelToBottom(page, sel) {
  const { box, movable } = await page.evaluate((s) => {
    const el = document.querySelector(s);
    const { x, y, width, height } = el?.getBoundingClientRect() ?? {};
    return { box: el && { x, y, width, height }, movable: !!el && el.scrollHeight > el.clientHeight + 4 };
  }, sel);
  const pageBefore = await page.evaluate(() => window.scrollY);
  if (!box || !movable) return { movable, atBottom: false, pageBefore, pageAfter: pageBefore };
  await page.mouse.move(box.x + box.width / 2, box.y + Math.min(box.height / 2, 120));
  const wheel = async (times) => {
    for (let i = 0; i < times; i++) {
      await page.mouse.wheel(0, 400);
      await page.waitForTimeout(30);
    }
    await page.waitForTimeout(200);
  };
  // 不在頁面上的不算到底：三個數字都是 0，會誤算成到底。
  const bottom = () => page.evaluate((s) => {
    const el = document.querySelector(s);
    return !!el && el.scrollTop + el.clientHeight >= el.scrollHeight - 2;
  }, sel);
  // 電腦忙時 30 下可能還沒到底、或中途整塊換掉又從頭來：接著滾，滿 SLOW_MS 才算沒到底。到底後再多滾幾下，看後面會不會被帶動。
  await wheel(30);
  for (const until = Date.now() + SLOW_MS; !(await bottom()) && Date.now() < until; ) await wheel(3);
  const atBottom = await bottom();
  await wheel(3);
  return { movable, atBottom, pageBefore, pageAfter: await page.evaluate(() => window.scrollY) };
}

// 左欄頂端在頁頂（含系統橫條、配對列）底邊下面。
const sideBelowTop = (page) => page.evaluate(() => {
  const top = document.querySelector('header.top').getBoundingClientRect().bottom;
  const side = document.getElementById('side').getBoundingClientRect().top;
  return { top: Math.round(top), side: Math.round(side) };
});

// 格式說明「### 配對」表每種沒成功該寫的字：{代號: 「」裡那句}。
async function pairFailsFromDoc() {
  const doc = await readFile(join(WEB_ROOT, 'format', 'README.md'), 'utf8');
  const sec = doc.split('\n### 配對\n')[1]?.split('\n### ')[0] ?? '';
  return Object.fromEntries([...sec.matchAll(/error: "([a-z_]+)"\}` \| 「(.+?)」 \|$/gm)].map((m) => [m[1], m[2]]));
}

// 每件：發生什麼、底部按鈕、說明都對，送得出去。說明要是正常字色（跟面板內文同一個），不是較淡的灰。
async function checkWaysOut(page, width) {
  const bad = [];
  await page.setViewportSize({ width, height: HEIGHT });
  const foot = '#panel .pf';
  const look = () => page.evaluate(() => {
    const kv = Object.fromEntries([...document.querySelectorAll('#panel .kv')].map((e) => [e.querySelector('.k')?.textContent, e.querySelector('.v')?.textContent ?? '']));
    const btns = [...document.querySelectorAll('#panel .pf button[data-button]')];
    return {
      kv,
      btns: btns.map((e) => e.textContent),
      blue: btns.filter((e) => !/\b(line|ghost|confirm)\b/.test(e.className)).map((e) => e.textContent),
      notes: [...document.querySelectorAll('#panel .pf .foot-note')].map((e) => e.textContent),
      pale: [...document.querySelectorAll('#panel .pf .foot-note')].filter((e) => getComputedStyle(e).color !== getComputedStyle(document.body).color).length,
      crit: [...document.querySelectorAll('#panel .crit .vd')].map((e) => e.textContent),
    };
  });
  const see = async (id, name, { what, labels, blue, notes }) => {
    if (!(await openJob(page, id))) {
      bad.push(`#${id}：面板沒打開`);
      return null;
    }
    const got = await look();
    if (what !== undefined && got.kv['停止原因'] !== what) bad.push(`#${id}：「停止原因」寫「${got.kv['停止原因']}」`);
    if (got.btns.join('、') !== labels) bad.push(`#${id}：底部按鈕是「${got.btns.join('、')}」`);
    if (got.blue.join('、') !== blue) bad.push(`#${id}：藍的是「${got.blue.join('、')}」`);
    if (JSON.stringify(got.notes) !== JSON.stringify(notes)) bad.push(`#${id}：說明是 ${JSON.stringify(got.notes)}`);
    if (got.pale) bad.push(`#${id}：${got.pale} 句說明不是正常字色`);
    await clean(id, name);
    return got;
  };
  const clean = async (id, name) => {
    const m = await measure(page);
    if (m.hscroll || m.findings.length) bad.push(`#${id}（${name}）：橫向捲動 ${m.hscroll}、字級或對比 ${m.findings.map((f) => `${f.detail}：${f.label}`).join('；')}`);
    await shot(page, `way-out-${name}-${width}`);
  };
  const sent = async (id, said) => {
    if (!(await appear(page, `${foot} .res[data-result="ok"]`))) bad.push(`#${id}：${said}沒出現成功的字`);
  };
  // 頁頂那幾條提醒先收起：窄的時候佔半個畫面，截圖看不到底部的說明。
  const fold = async () => {
    for (let n = await page.locator('#sys button:has-text("收起")').count(); n > 0; n -= 1) await page.locator('#sys button:has-text("收起")').first().click();
  };
  const again = async () => {
    await page.reload({ waitUntil: 'load' });
    await waitReady(page);
    await fold();
  };
  const ASK = '放棄需填寫原因，並按兩次確認。';

  await fold();
  // 看不出來：有問題的條件排前面、原文不重複放；編輯框打開時只有送出那顆是藍的，填的照原本的順序。
  const unsure = await see(469, '1-cant-tell', {
    what: '「審程式」有 1 項完成條件無法判定，已停止並等待處理。本次未退回重做。',
    labels: '重試、暫停、放棄、稍後提醒', blue: '重試',
    notes: ['若條件不明確，請先按〔修改完成條件〕再按〔重試〕；若條件無誤，請直接按〔重試〕。', '〔重試〕：退回「實作」，從該步驟起重新執行。', ASK],
  });
  if (unsure) {
    if (unsure.crit.join('、') !== '無法判定、符合') bad.push(`#469：條件的順序是「${unsure.crit.join('、')}」`);
    if (unsure.kv['原文'] !== undefined) bad.push('#469：完成條件那格寫過的又放一次原文');
    await page.click('#panel .crit-act button[data-button="B71"]');
    const box = '#panel textarea[data-draft="crit:469"]';
    if (!(await appear(page, box))) bad.push('#469：〔修改完成條件〕沒攤開編輯框');
    else {
      const filled = await page.inputValue(box);
      if (filled !== '書單頁桌機寬度排成兩欄\n手機上看起來不擠') bad.push(`#469：編輯框填的是「${filled}」`);
      const open = await look();
      if (open.blue.join('、') !== '送出完成條件') bad.push(`#469：編輯框打開時藍的是「${open.blue.join('、')}」`);
      await page.fill(box, '書單頁桌機寬度排成兩欄\n寬 500 時書單排成一欄，書名不被截斷');
      await page.fill('#panel textarea[data-draft="critwhy:469"]', '寫清楚多寬算不擠');
      await clean(469, '2-edit');
      // 送出後面板重抓：這時是改過的第 3 版，逐條還沒判；為什麼看不出來要還看得到。
      await page.route('**/api/panel?*', async (route) => {
        const res = await refetch(route);
        if (!res) return;
        const body = await res.json();
        const c = (body.panel ?? body).criteria;
        if (c) Object.assign(c, { version: 3, judged_version: 2, items: [{ text: '書單頁桌機寬度排成兩欄', verdict: null, evidence: null }, { text: '寬 500 時書單排成一欄，書名不被截斷', verdict: null, evidence: null }] });
        await route.fulfill({ response: res, json: body });
      });
      await page.click('#panel .crit-edit button[data-button="B71"]');
      await sent(469, '送出完成條件');
      const done = await page.waitForFunction(() => document.querySelector('#panel')?.textContent.includes('條件已更新，按〔重試〕依新條件判定。'), null, { timeout: 5000 }).then(() => true, () => false);
      const after = await look();
      if (!done) bad.push(`#469：改完條件後「停止原因」寫「${after.kv['停止原因']}」`);
      if (!after.kv['原文']?.includes('也沒有寫多寬算不擠')) bad.push('#469：改完條件後看不到上次為什麼無法判定');
      if (after.notes.some((t) => t.includes('先按〔修改完成條件〕'))) bad.push('#469：條件改好了還叫人先改條件');
      if (after.blue.join('、') !== '重試') bad.push(`#469：改完條件後藍的是「${after.blue.join('、')}」`);
      await clean(469, '3-edited');
      await page.unrouteAll({ behavior: 'ignoreErrors' });
    }
  }

  // 只差你按〔合併〕的：不寫成沒做完。
  await again();
  if (!(await openJob(page, 465))) bad.push('#465：面板沒打開');
  else {
    const what = (await look()).kv['停止原因'];
    if (what !== '等待按〔合併〕，原因如下。') bad.push(`#465：「停止原因」寫「${what}」`);
  }
  // 上一輪看不出來、這次是 AI 自己說不過停的：只列條件，不把上一輪的判定寫成這次的。
  await page.route('**/api/home*', async (route) => {
    const res = await refetch(route);
    if (!res) return;
    const body = await res.json();
    Object.assign((body.snapshot ?? body).jobs.find((j) => j.id === 469).you.detail, { why_stopped: 'used_up', count: 1, judged: false });
    await route.fulfill({ response: res, json: body });
  });
  await again();
  if (!(await openJob(page, 469))) bad.push('#469：改成這次沒判之後面板沒打開');
  else {
    const old = await look();
    const says = old.kv['完成條件'] ?? '';
    if (old.crit.join('、') !== '尚未判定、尚未判定' || says.includes('依據：') || !says.includes('本次停止前未逐項判定。')) bad.push(`#469：這次沒判，「完成條件」卻寫「${says}」`);
    await clean(469, '7-not-judged');
  }
  await page.unrouteAll({ behavior: 'ignoreErrors' });

  // 程式合併之後停下的：有〔跳過〕、沒有〔放棄〕，按兩下才送。
  for (const [id, name, step, label, note] of [
    [467, '4-skip-handoff', '交接', '跳過交接，列入遺留事項', '〔跳過交接〕：工作進入「收尾」，並新增一項「交接沒寫成」待決定；處理後此工作才會結束。'],
    [468, '5-skip-cleanup', '清資料夾', '保留不清理，列入遺留事項', '〔保留不清理〕：保留資料夾與 GitHub 分支，工作進入「收尾」，並新增一項「資料夾與分支沒清」待決定；處理後此工作才會結束。'],
  ]) {
    await again();
    const got = await see(id, name, {
      what: `程式已合併至主分支，僅「${step}」未完成，原因如下。`,
      labels: `重試、${label}、暫停、稍後提醒`, blue: '重試',
      notes: [`〔重試〕：僅重新執行「${step}」步驟。`, note],
    });
    if (!got) continue;
    const b82 = `${foot} button[data-button="B82"]`;
    await page.click(b82);
    const armed = await page.textContent(b82);
    if (armed !== `確定${label}？`) bad.push(`#${id}：按第一下後寫「${armed}」`);
    await gap(page);
    await page.click(b82);
    await sent(id, label);
  }

  // 正在做的：〔暫停〕〔放棄〕都有，按〔暫停〕就移走。
  await again();
  const doing = await see(458, '6-working', {
    labels: '暫停、放棄', blue: '',
    notes: ['〔暫停〕：停止 AI 並保留目前進度，移至「暫停」；之後按〔繼續〕再按〔開始〕，即可從此步驟重新執行。', '放棄會關閉 PR，工作資料夾保留一天後刪除。未完成的程式碼會先推送至 GitHub 分支。', ASK],
  });
  if (doing) {
    await page.click(`${foot} button[data-button="B22"]`);
    await sent(458, '〔暫停〕');
  }
  return bad;
}

async function checkFixes(browser, srvUrl, doc) {
  const at = (f) => `${srvUrl}?f=${f}`;
  const runs = [];
  const add = async (...a) => runs.push(await onePage(browser, ...a));

  // 停用的灰底鈕、框線鈕，滑鼠停在上面字也看得清：送出中停用時滑鼠就在那顆上。底色不能換成「可以按」的那種。
  await add(at('normal'), '停用的鈕被滑鼠指著', async (page) => {
    const bad = [];
    for (const cls of ['ghost', 'line']) {
      await page.evaluate((c) => {
        document.getElementById('hover-try')?.remove();
        const b = Object.assign(document.createElement('button'), { id: 'hover-try', className: `btn sm ${c}`, textContent: '再討論' });
        b.style.cssText = 'position:fixed;left:300px;top:300px;z-index:99';
        document.body.append(b);
      }, cls);
      await page.hover('#hover-try');
      await page.evaluate(() => { document.getElementById('hover-try').disabled = true; });
      const m = await measure(page);
      bad.push(...m.findings.filter((x) => x.type === 'contrast' && x.label.includes('再討論')).map((x) => `${cls} 停用時被滑鼠指著對比 ${x.detail}`));
    }
    // 按一下變成紅色〔確定…？〕時滑鼠一定還停在上面：那顆的字也要看得清（class 跟 rows.js 的 button 一樣，灰底鈕再加 confirm）。
    for (const cls of ['ghost', 'line']) {
      await page.evaluate((c) => {
        const b = document.getElementById('hover-try');
        b.disabled = false;
        b.className = `btn sm ${c} confirm`;
      }, cls);
      const m = await measure(page);
      bad.push(...m.findings.filter((x) => x.type === 'contrast' && x.label.includes('再討論')).map((x) => `${cls} 變成〔確定…？〕被滑鼠指著對比 ${x.detail}`));
      // 等第二下時這件換了版本，面板會把紅色那顆直接停用，滑鼠還在上面。
      await page.evaluate(() => { document.getElementById('hover-try').disabled = true; });
      const off = await measure(page);
      bad.push(...off.findings.filter((x) => x.type === 'contrast' && x.label.includes('再討論')).map((x) => `${cls} 變成〔確定…？〕又停用、被滑鼠指著對比 ${x.detail}`));
    }
    return bad;
  });

  // 配對：沒配對時頁頂下面有配對那條（預設收起輸入格）；按〔輸入配對碼〕在同一條展開、焦點進輸入格；
  // 在輸入框按 Enter 送錯碼，列上寫沒成功、字與焦點都還在。右上不再放 B03，只寫「沒配對」。
  await add(at('unpaired'), '配對列', async (page) => {
    const bad = [];
    const box = '#pairbar [data-pair="code"]';
    const b03 = '#pairbar [data-button="B03"]';
    if (!(await appear(page, '#pairbar [data-pair="strip"]', SLOW_MS))) return ['沒配對時頁頂下面沒有配對那條'];
    const first = await page.evaluate(() => ({
      box: !!document.querySelector('#pairbar [data-pair="code"]'), text: document.querySelector('#pairbar [data-button="B03"]')?.textContent ?? null,
      corner: !!document.querySelector('#pair [data-button="B03"]'), pair: document.getElementById('pair').textContent,
    }));
    if (first.box) bad.push('配對那條一打開就展開了輸入格，該預設收起');
    if (first.text !== '輸入配對碼') bad.push(`配對那條收起時 B03 寫「${first.text}」，該是〔輸入配對碼〕`);
    if (first.corner || first.pair !== '未配對') bad.push(`右上該只寫「未配對」、不放 B03：B03 ${first.corner ? '還在' : '不在'}、字是「${first.pair}」`);
    if (first.text === null) return bad;
    await page.click(b03);
    if (!(await appear(page, box, SLOW_MS))) return [...bad, '按〔輸入配對碼〕後沒展開輸入格'];
    const opened = await page.evaluate((s) => ({ text: document.querySelector('#pairbar [data-button="B03"]')?.textContent, focused: document.activeElement === document.querySelector(s) }), box);
    if (opened.text !== '收起配對碼') bad.push(`配對那條展開時 B03 寫「${opened.text}」，該是〔收起配對碼〕`);
    if (!opened.focused) bad.push('按〔輸入配對碼〕後焦點沒進輸入格');
    await page.click(box);
    await page.keyboard.type('12345678');
    await page.keyboard.press('Enter');
    if (!(await page.waitForFunction(() => document.querySelector('#pairbar [data-pair="msg"]')?.textContent.startsWith('操作失敗：'), null, { timeout: 3000 }).then(() => true, () => false))) bad.push('送錯碼後列上沒寫「操作失敗：」開頭的一句');
    const got = await page.evaluate((s) => ({ value: document.querySelector(s)?.value, focused: document.activeElement === document.querySelector(s) }), box);
    if (got.value !== '12345678' || !got.focused) bad.push(`送錯碼後輸入框的字是「${got.value}」、焦點${got.focused ? '還在' : '不在'}，字與焦點都該留著`);
    if (!(await page.$('#pairbar [data-pair="strip"]')) || !(await page.$(box))) bad.push('送錯碼後配對那條或輸入格不見了');
    // B03 收起：輸入格不見（那條還在）、字變回〔輸入配對碼〕、焦點在 B03。
    await page.click(b03);
    const closed = await page.evaluate(() => ({ strip: !!document.querySelector('#pairbar [data-pair="strip"]'), box: !!document.querySelector('#pairbar [data-pair="code"]'), text: document.querySelector('#pairbar [data-button="B03"]')?.textContent, focus: document.activeElement?.closest('#pairbar') ? document.activeElement?.dataset?.button ?? null : null }));
    if (!closed.strip || closed.box || closed.text !== '輸入配對碼' || closed.focus !== 'B03') bad.push(`按 B03 收起後：那條${closed.strip ? '還在' : '不見了'}、輸入格${closed.box ? '還在' : '收了'}、字是「${closed.text}」、焦點在 ${closed.focus}`);
    return bad;
  });
  // 配對四種沒成功的字：四組碼各送一次，字跟格式說明「### 配對」表一樣；寬 1000、500 各截一張，少一張算一處。
  const fails = await pairFailsFromDoc();
  for (const width of WIDTHS) {
    for (const [code, error] of [['12345678', 'bad_code'], ...Object.entries(PAIR_BAD)]) {
      await add(at('unpaired'), `配對沒成功 ${error}（寬 ${width}）`, async (page) => {
        const bad = [];
        await page.setViewportSize({ width, height: HEIGHT });
        await page.click('#pairbar [data-button="B03"]');
        if (!(await appear(page, '#pairbar [data-pair="code"]', SLOW_MS))) return ['按〔輸入配對碼〕沒展開輸入格'];
        await page.fill('#pairbar [data-pair="code"]', code);
        await page.click('#pairbar [data-pair="go"]');
        await page.waitForFunction(() => document.querySelector('#pairbar [data-pair="msg"]')?.textContent.startsWith('操作失敗：'), null, { timeout: 3000 }).catch(() => {});
        const said = await page.evaluate(() => document.querySelector('#pairbar [data-pair="msg"]')?.textContent ?? null);
        if (!fails[error] || said !== fails[error]) bad.push(`寫「${said}」，格式說明是「${fails[error]}」`);
        const m = await measure(page);
        if (m.hscroll) bad.push('有橫向捲動');
        const path = join(outDir(), `pair-${error}-${width}.png`);
        await rm(path, { force: true });
        await snap(page, { path, fullPage: false });
        if (!existsSync(path)) bad.push(`沒截到圖 ${path}`);
        return bad;
      });
    }
  }
  // 配對列打到一半時整頁重畫（例：資料重抓）：字與焦點都還在（拿掉簽名比對這條會紅）。
  await add(at('unpaired'), '配對列重畫', async (page) => {
    const box = '#pairbar [data-pair="code"]';
    await page.click('#pairbar [data-button="B03"]');
    if (!(await appear(page, box, SLOW_MS))) return ['沒配對時按〔輸入配對碼〕沒展開輸入格'];
    await page.click(box);
    await page.keyboard.type('0000');
    await page.evaluate(() => import('/js/main.js').then((m) => m.redraw()));
    const got = await page.evaluate((s) => ({ value: document.querySelector(s)?.value, focused: document.activeElement === document.querySelector(s) }), box);
    return got.value === '0000' && got.focused ? [] : [`重畫後輸入框的字是「${got.value}」、焦點${got.focused ? '還在' : '不在'}`];
  });
  // 輸入對的碼：右上變已配對、配對列消失、會改東西的按鈕能按；重新整理還是已配對。
  await add(at('unpaired'), '配對成功', async (page) => {
    const bad = [];
    await page.click('#pairbar [data-button="B03"]');
    if (!(await appear(page, '#pairbar [data-pair="code"]', SLOW_MS))) return ['沒配對時按〔輸入配對碼〕沒展開輸入格'];
    if (!(await page.isDisabled('#cap-btn'))) bad.push('配對前〔記下〕就能按');
    await page.fill('#pairbar [data-pair="code"]', PAIR_CODE);
    await page.click('#pairbar [data-pair="go"]');
    if (!(await appear(page, '#pair[data-paired="yes"]'))) return [...bad, '輸入對的碼後右上沒變「已配對」'];
    if (await page.$('#pairbar [data-pair="strip"]')) bad.push('配對成功後配對列還在');
    if (await page.isDisabled('#cap-btn')) bad.push('配對成功後〔記下〕還是停用');
    if (await page.isDisabled('#cap-text')) bad.push('配對成功後記一句的輸入框還是停用');
    await page.reload({ waitUntil: 'load' });
    await waitReady(page);
    if (!(await page.$('#pair[data-paired="yes"]'))) bad.push('重新整理後不是已配對');
    return bad;
  });

  // 捲動：視窗矮一點讓左欄、面板都比視窗高。滑鼠在左欄滾到底，整頁不動；面板內容滾到底，總表不動。
  await add(at('normal'), '左欄自己捲', async (page) => {
    const r = await wheelToBottom(page, '#side');
    if (!r.movable) return ['左欄沒有比視窗高，這項沒驗到（調矮視窗或多放幾項）'];
    const bad = [];
    if (!r.atBottom) bad.push('滑鼠在左欄一直滾，左欄沒捲到底');
    if (r.pageAfter !== r.pageBefore) bad.push(`滑鼠在左欄滾，整頁從 ${r.pageBefore} 捲到 ${r.pageAfter}`);
    return bad;
  }, { height: 420 });
  await add(at('normal'), '面板自己捲', async (page) => {
    await page.click('#board [data-job="412"] button[data-button="B10"]');
    if (!(await panelLoaded(page, 'job:412'))) return ['412 的面板沒打開'];
    const r = await wheelToBottom(page, '#panel .pb');
    if (!r.movable) return ['面板內容沒有比面板高，這項沒驗到'];
    const bad = [];
    if (!r.atBottom) bad.push('面板內容一直滾，沒捲到底');
    if (r.pageAfter !== r.pageBefore) bad.push(`面板內容捲到底再滾，後面的總表從 ${r.pageBefore} 捲到 ${r.pageAfter}`);
    return bad;
  }, { height: 420 });
  // 頁頂多了配對列或系統橫條時，整頁往下捲後左欄（黏在頁頂下面）頂端不被蓋住；面板打開時面板頂端也一樣。
  for (const f of ['unpaired', 'offline']) {
    await add(at(f), `左欄頂端（${f}）`, async (page) => {
      await page.waitForTimeout(150);
      await page.evaluate(() => window.scrollTo(0, 300));
      await page.waitForTimeout(150);
      if ((await page.evaluate(() => window.scrollY)) < 100) return ['整頁捲不下去，這項沒驗到（調矮視窗）'];
      const bad = [];
      const p = await sideBelowTop(page);
      if (p.side < p.top) bad.push(`往下捲後左欄頂端 ${p.side}px 被頁頂（底邊 ${p.top}px）蓋住`);
      await page.click('#board [data-job="412"] button[data-button="B10"]');
      await appear(page, '#panel:not([hidden])', 2000);
      await page.evaluate(() => window.scrollTo(0, 300));
      await page.waitForTimeout(150);
      const q = await page.evaluate(() => ({ top: Math.round(document.querySelector('header.top').getBoundingClientRect().bottom), panel: Math.round(document.getElementById('panel').getBoundingClientRect().top) }));
      if (q.panel < q.top) bad.push(`往下捲後面板頂端 ${q.panel}px 被頁頂（底邊 ${q.top}px）蓋住`);
      return bad;
    }, { height: 420 });
  }

  // 第 5 件：開著面板按〔週規劃〕：面板收起、左欄寫得出結果。
  await add(at('normal'), '開著面板按週規劃', async (page) => {
    await page.click('#board [data-job="412"] button[data-button="B10"]');
    if (!(await panelLoaded(page, 'job:412'))) return ['412 的面板沒打開'];
    await page.click('#side [data-button="B68"]');
    if (!(await page.waitForFunction(() => document.getElementById('panel').hidden, null, { timeout: 3000 }).then(() => true, () => false))) return ['按〔週規劃〕後面板沒收起'];
    const ok = await page.waitForFunction(() => [...document.querySelectorAll('#side .res')].some((e) => e.textContent.startsWith('週規劃：') && e.offsetParent !== null), null, { timeout: 3000 }).then(() => true, () => false);
    return ok ? [] : ['按〔週規劃〕後左欄看不到「週規劃：」開頭的結果字'];
  });
  // 第 6 件：看回報那列〔顯示題目〕展開題目、答案框與三顆按鈕。
  await add(at('normal'), '顯示題目', async (page) => {
    await page.click('#board [data-job="417"] button[data-button="B28"]');
    const area = '#board [data-job="417"] [data-quiz="31"]';
    if (!(await appear(page, area, SLOW_MS))) return ['按〔顯示題目〕後列下沒展開那題'];
    const got = await page.evaluate((a) => ({ box: !!document.querySelector(`${a} textarea`), btns: ['quiz_answer', 'quiz_reveal', 'quiz_skip'].filter((x) => document.querySelector(`${a} [data-item="31-${x}"]`)).length, q: document.querySelector(a).textContent }), area);
    const bad = [];
    if (!got.box || got.btns !== 3) bad.push(`展開的那題答案框${got.box ? '有' : '沒有'}、按鈕 ${got.btns} 顆，該是答案框加三顆`);
    if (!got.q.includes('紀錄為什麼放在凌晨一次刪')) bad.push('展開的那塊沒寫題目');
    return bad;
  });
  // 第 7 件：〔放棄〕沒寫原因就按確定：寫一句原因。
  await add(at('trouble'), '原因空白', async (page) => {
    await page.click('#board [data-job="453"] button[data-button="B10"]');
    if (!(await panelLoaded(page, 'job:453'))) return ['453 的面板沒打開'];
    await page.click('#panel .pf button[data-button="B23"]');
    await appear(page, '#panel .reason input[data-draft]', SLOW_MS);
    await page.click('#panel .pf button[data-button="B23"]');
    const sel = '#panel .pf .res[data-result="bad"]';
    if (!(await appear(page, sel, SLOW_MS))) return ['原因空白按確定後沒寫字'];
    const t = await page.textContent(sel);
    return t === '請輸入原因' ? [] : [`原因空白按確定後寫「${t}」`];
  });
  // 第 8 件：記下的事沒選併進哪件就按〔併入〕：寫一句。
  await add(at('normal'), '沒選併進哪件', async (page) => {
    await page.click('#side [data-entry="notes"]');
    const card = '#panel [data-note="52"]';
    if (!(await appear(page, card, 2000))) return ['記下的事清單裡沒有 52 那則'];
    await page.click(`${card} [data-item="52-note_merge_into"]`);
    const ok = await page.waitForFunction((c) => document.querySelector(`${c} .res`)?.textContent === '先選要併入哪一件', card, { timeout: 2000 }).then(() => true, () => false);
    return ok ? [] : ['沒選就按〔併入〕沒寫「先選要併入哪一件」'];
  });
  // 第 9 件：還沒決定清單按〔併入〕先等 10 秒：那列換成倒數「…秒後併進「那件」」與〔復原〕，按〔復原〕回到原本那排。
  await add(at('normal'), '併進先等 10 秒', async (page) => {
    await page.click('#side [data-entry="undecided"]');
    const row = '#panel [data-row="undecided:440"]';
    const sel = `${row} select[data-into="pick"]`;
    const go = `${row} button[data-button="B31"]:has-text("併入")`;
    if (!(await appear(page, sel, 2000))) return ['未決定清單裡 440 沒有選要併進哪件的下拉'];
    await page.selectOption(sel, '418');
    await page.click(go);
    if (!(await appear(page, `${row} [data-until] ~ button[data-button="B66"]`))) return ['按〔併入〕後那列沒換成倒數與〔復原〕'];
    const t = await page.textContent(`${row} [data-until]`);
    if (!/^\d+ 秒後併入「書目頁的作者連結改成可點」$/.test(t)) return [`倒數那句寫「${t}」`];
    // 449 在假資料裡本來就在等：按〔復原〕回到原本那排（假後端只準備了 449 的復原）。
    const was = '#panel [data-row="undecided:449"]';
    if (!(await appear(page, `${was} [data-until] ~ button[data-button="B66"]`))) return ['假資料裡在等的 449 沒畫倒數與〔復原〕'];
    await page.click(`${was} button[data-button="B66"]`);
    const back = await page.waitForSelector(`${was} select[data-into="pick"]`, { timeout: 3000 }).then(() => true, () => false);
    return back ? [] : ['449 按〔復原〕後那列沒回到原本的〔排入本週〕〔延後〕〔併入〕'];
  });
  // 面板內容還在抓（剛打開、這件換了一版）時〔核准〕按不動、寫「內容還在更新」，抓回來才按得動：不會核准到沒看到的那版。
  await add(at('normal'), '面板更新中不能核准', async (page) => {
    let release;
    const gate = new Promise((r) => {
      release = r;
    });
    let passed;
    const through = new Promise((r) => {
      passed = r;
    });
    await page.route('**/api/panel?*', async (route) => {
      await gate;
      await route.continue().catch(() => {});
      passed();
    });
    await page.click('#board [data-job="412"] button[data-button="B10"]');
    const b = '#panel .pf button[data-button="B14"]';
    const bad = [];
    if (!(await appear(page, b))) bad.push('412 面板底部沒有〔核准〕');
    const st = await page.evaluate((s) => ({ off: document.querySelector(s)?.disabled ?? null, why: document.querySelector('#panel .pf .res.why')?.textContent ?? '' }), b);
    release();
    await through;
    await stopRoutes(page);
    if (st.off !== true || !st.why.includes('內容更新中')) bad.push(`面板還在抓時〔核准〕停用 ${st.off}、原因「${st.why}」`);
    if (!(await page.waitForSelector(`${b}:not([disabled])`, { timeout: 3000 }).then(() => true, () => false))) bad.push('面板抓回來後〔核准〕還是按不動');
    return bad;
  });
  // 控制程式自己停下的失敗卡：列上寫停下原因；面板有寫一句的格子與〔送回修正〕，〔重試〕改叫〔放行重跑〕，說明寫退回哪一格；空白按不送。
  await add(at('trouble'), '送回修正', async (page) => {
    const bad = [];
    const hd = await page.textContent('#board [data-job="463"] .l1 .hd');
    if (!hd.startsWith('已停止：search::two_tabs')) bad.push(`463 列上寫「${hd}」`);
    await page.click('#board [data-job="463"] button[data-button="B10"]');
    const foot = '#panel .pf';
    if (!(await appear(page, `${foot} button[data-button="B77"]`))) return [...bad, '463 面板沒有〔送回修正〕'];
    const label = await page.textContent(`${foot} button[data-button="B21"]`);
    if (label !== '放行重跑') bad.push(`能送回修正的卡〔重試〕寫「${label}」`);
    if (!(await page.textContent(foot)).includes('退回「第 3 格 code」')) bad.push('說明沒寫退回哪一格');
    await page.click(`${foot} button[data-button="B77"]`);
    if (!(await page.waitForFunction((f) => document.querySelector(`${f} .res:not(:empty)`)?.textContent === '請輸入內容', foot, { timeout: 2000 }).then(() => true, () => false))) bad.push('沒寫就按〔送回修正〕沒寫「請輸入內容」');
    await page.fill(`${foot} textarea[data-draft="back:463"]`, 'two_tabs 時好時壞，查是不是兩個分頁共用同一個暫存檔');
    await shot(page, 'send-back');
    await page.click(`${foot} button[data-button="B77"]`);
    if (!(await appear(page, `${foot} .res[data-result="ok"]`))) bad.push('寫了一句按〔送回修正〕沒出現成功的字');
    return bad;
  });
  // 停下的工作每種都有路走（寬 1000、500 各一次）：看不出來的改條件再重試、合併後的跳過交接與先不清、正在做的暫停。
  for (const width of WIDTHS) await add(at('trouble'), `停下的都有路走 ${width}`, (page) => checkWaysOut(page, width));
  // PR 裡有不是控制程式推的提交（寬 1000、500）：合併卡、只缺你按的失敗卡、還在做能先勾的那件都列得出來、連到 GitHub；
  // 查到金鑰停下那張沒有〔合併〕，〔放行重跑〕是主要的那顆、說明換成對的；別的停下的卡照舊。
  // 收進來審過的另外列在「別人推的」、不是黃字；全部審過就沒有「沒審過」，停下的卡也不說 AI 改不到。
  await add(at('normal'), '沒審過的提交', async (page) => {
    const bad = [];
    // 「控制程式量到的」那塊的兩格與底部。
    const cardOf = (page) => page.evaluate(() => {
      const rows = [...document.querySelectorAll('#panel .src[data-src="measured"] .kv')];
      const cell = (name) => rows.find((e) => e.querySelector('.k')?.textContent === name)?.querySelector('.v') ?? null;
      const links = (e) => [...(e?.querySelectorAll('li a') ?? [])].map((a) => [a.textContent, a.getAttribute('href')]);
      const [un, taken, review] = ['未審查', '外部提交', '程式審查'].map(cell);
      const foot = document.querySelector('#panel .pf');
      return {
        text: un?.textContent ?? null, links: links(un), warned: !!un?.querySelector('.tr-note'),
        taken: taken && { text: taken.textContent, links: links(taken), warned: !!taken.querySelector('.tr-note') },
        review: review && { text: review.textContent, warned: !!review.querySelector('.tr-note') },
        first: rows[0]?.querySelector('.k')?.textContent ?? null,
        foot: foot?.textContent ?? '',
        btns: [...(foot?.querySelectorAll('button[data-button]') ?? [])].map((e) => [e.textContent, !/\b(line|ghost)\b/.test(e.className)]),
        hold: foot?.querySelector('textarea')?.getAttribute('placeholder') ?? null,
      };
    });
    const takenRight = (got, job, seen, no) => {
      if (!got.taken?.text.includes(`含 ${seen.length} 個外部提交，已納入並完成審查`)) no(`「外部提交」寫「${got.taken?.text}」`);
      if (got.taken?.warned) no('「外部提交」是黃字');
      const want = seen.map((o) => [o.title, `${job.pr.url}/commits/${o.sha}`]);
      if (JSON.stringify(got.taken?.links) !== JSON.stringify(want)) no(`「外部提交」連結是 ${JSON.stringify(got.taken?.links)}`);
    };
    // 改首頁那包裡的一件再畫，不另放假資料。
    const edited = async (f, id, edit) => {
      await stopRoutes(page);
      let job = null;
      await page.route('**/api/home*', async (r) => {
        const res = await refetch(r);
        if (!res) return;
        const body = await res.json();
        const found = (body.snapshot ?? body).jobs.find((j) => j.id === id);
        // 前一頁定時重抓首頁時，卡已經換成下一張，那一包裡沒有這件：原樣回。
        if (found) edit((job = found));
        await r.fulfill({ response: res, json: body });
      });
      await page.goto(at(f));
      return (await waitReady(page)) && (await openJob(page, id)) ? job : null;
    };
    const cards = [
      { f: 'normal', id: 416, how: 'card', when: '按〔合併〕後會先檢查' },
      { f: 'trouble', id: 465, how: 'press', when: '按〔合併〕後會先檢查', labels: '合併、送回修正、暫停、放棄、稍後提醒' },
      { f: 'trouble', id: 458, how: 'ahead', when: '勾選〔檢查通過後自動合併〕後，合併前會先檢查' },
      { f: 'trouble', id: 464, how: 'stop', when: '按〔放行重跑〕後會先檢查', labels: '放行重跑、送回修正、暫停、放棄、稍後提醒' },
      { f: 'trouble', id: 463, how: 'plain', labels: '送回修正、放行重跑、暫停、放棄、稍後提醒' },
    ];
    for (const width of WIDTHS) {
      await page.setViewportSize({ width, height: HEIGHT });
      for (const c of cards) {
        const no = (s) => bad.push(`寬 ${width} #${c.id}：${s}`);
        const job = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', `${c.f}.json`), 'utf8')).snapshot.jobs.find((j) => j.id === c.id);
        await page.goto(at(c.f));
        if (!(await waitReady(page)) || !(await openJob(page, c.id))) {
          no('面板沒打開');
          continue;
        }
        const got = await cardOf(page);
        if (c.when) {
          const list = job.pr.others.filter((o) => !o.seen);
          const seen = job.pr.others.filter((o) => o.seen);
          if (c.id === 416 && !seen.length) no('假資料沒有審過的提交，兩種都有的那種沒驗到');
          if (seen.length) takenRight(got, job, seen, no);
          else if (got.taken) no('沒有審過的提交，卻有「外部提交」');
          if (!list.length) no('假資料沒有不是控制程式推的提交，這項沒驗到');
          if (got.first !== '未審查') no(`「系統檢測結果」第一格是「${got.first}」`);
          if (!got.text?.includes(`含 ${list.length} 個外部提交，尚未審查`) || !got.text.includes(c.when)) no(`寫「${got.text}」`);
          const want = list.map((o) => [o.title, `${job.pr.url}/commits/${o.sha}`]);
          if (JSON.stringify(got.links) !== JSON.stringify(want)) no(`連結是 ${JSON.stringify(got.links)}`);
          if (!got.warned) no('「未審查」那句不是黃字');
        } else if (got.text !== null) no('按不到合併的卡不該有「未審查」');
        if (c.labels && got.btns.map((b) => b[0]).join('、') !== c.labels) no(`底部按鈕是「${got.btns.map((b) => b[0]).join('、')}」`);
        if (c.how === 'stop') {
          if (got.btns[0]?.[1] !== true || got.btns[1]?.[1] !== false) no('主要的那顆不是〔放行重跑〕');
          for (const s of ['AI 無法修改外部提交，請先在 GitHub 處理。', '〔放行重跑〕：從頭重新檢查', '或那幾個提交需要重新審查時']) if (!got.foot.includes(s)) no(`說明少了「${s}」`);
          if (got.foot.includes('通過才會繼續')) no('還寫著「通過才會繼續」');
          if (got.hold !== '請輸入修改說明（可能不會使用）') no(`輸入框提示寫「${got.hold}」`);
        }
        if (c.how === 'plain' && !got.foot.includes('確認後於目前步驟重新執行，通過才會繼續')) no('別的停下的卡說明被改掉了');
        const m = await measure(page);
        if (m.hscroll || m.findings.length) no(`橫向捲動 ${m.hscroll}、字級或對比 ${m.findings.map((f) => `${f.detail}：${f.label}`).join('；')}`);
        if (c.how === 'plain') await page.$eval('#panel .pf', (e) => e.scrollIntoView({ block: 'end' }));
        await shot(page, `unreviewed-${c.how}-${width}`);
      }
      // 標題寫了標籤照原字、超過 5 個只列 5 個：兩格都一樣。
      const long = Array.from({ length: 7 }, (_, i) => ({ sha: `${i}`.repeat(40), title: i ? `第 ${i + 1} 個` : `<b>粗</b>${'長'.repeat(90)}` }));
      for (const seen of [false, true]) {
        const what = `寬 ${width} 7 個${seen ? '審過的' : ''}提交`;
        if (!(await edited('normal', 416, (j) => { j.pr.others = long.map((o) => ({ ...o, seen })); }))) {
          bad.push(`${what}那張沒打開`);
          continue;
        }
        const li = await page.$$eval('#panel .unrev li', (els) => els.map((e) => e.textContent));
        if (li.length !== 6 || !li[0].startsWith('<b>粗</b>長') || li[5] !== '另有 2 個，請至 GitHub 查看') bad.push(`${what}列成 ${JSON.stringify(li)}`);
        if ((await measure(page)).hscroll) bad.push(`${what}長標題撐出橫向捲動`);
        await shot(page, `unreviewed-many-${seen ? 'seen-' : ''}${width}`);
      }
      // 全部審過：合併卡、停在查金鑰沒做完的卡（送得回去、送不回去各一）、停下是因為退回次數用完的卡。
      const allSeen = (j) => { for (const o of j.pr.others) o.seen = true; };
      const all = [
        { how: 'card', f: 'normal', id: 416, edit: allSeen },
        { how: 'stop', f: 'trouble', id: 464, edit: (j) => {
          allSeen(j);
          Object.assign(j.you.detail, { why_stopped: 'not_finished', raw: 'PR #242 沒有合併：查外部提交有沒有金鑰時沒做完（逾時）' });
        } },
        { how: 'no-back', f: 'trouble', id: 464, edit: (j) => {
          allSeen(j);
          Object.assign(j.you.detail, { why_stopped: 'not_finished', send_back_to: null });
          delete j.buttons.B77;
        } },
        // 退回次數用完只有寫了「不過退到哪」的格子才會有，合併那格退到等檢查。
        { how: 'used-up', f: 'trouble', id: 464, edit: (j) => {
          allSeen(j);
          Object.assign(j.you.detail, { how: 'not_passed', why_stopped: 'used_up', count: 3, send_back_to: null, retry_from: '等自動檢查' });
          delete j.buttons.B77;
        } },
      ];
      for (const c of all) {
        const no = (s) => bad.push(`寬 ${width} 全部審過 ${c.how}：${s}`);
        const job = await edited(c.f, c.id, c.edit);
        if (!job) {
          no('面板沒打開');
          continue;
        }
        const got = await cardOf(page);
        if (got.text !== null) no(`還有「未審查」：「${got.text}」`);
        if (got.first !== '外部提交') no(`「系統檢測結果」第一格是「${got.first}」`);
        takenRight(got, job, job.pr.others, no);
        if (got.foot.includes('AI 無法修改外部提交')) no('還寫「AI 無法修改外部提交」');
        if (c.how === 'card' && (!got.review || got.review.warned || got.review.text.includes('沒看過'))) no(`「程式審查」寫「${got.review?.text}」${got.review?.warned ? '、是黃字' : ''}`);
        if (c.how === 'stop') {
          if (got.btns.map((b) => b[0]).join('、') !== '放行重跑、送回修正、暫停、放棄、稍後提醒') no(`底部按鈕是「${got.btns.map((b) => b[0]).join('、')}」`);
          if (got.btns[0]?.[1] !== true || got.btns[1]?.[1] !== false) no('主要的那顆不是〔放行重跑〕');
          for (const s of ['〔放行重跑〕：從頭重新檢查', '時直接合併；未通過則不合併', '完成後停在合併階段']) if (!got.foot.includes(s)) no(`說明少了「${s}」`);
          if (got.hold !== '請輸入修改說明，下一階段才會交給 AI') no(`輸入框提示寫「${got.hold}」`);
        }
        if (c.how === 'no-back' && (got.btns[0]?.[0] !== '放行重跑' || got.btns[0]?.[1] !== true)) no(`送不回去時底部按鈕是「${got.btns.map((b) => b[0]).join('、')}」`);
        if (c.how === 'used-up' && (!got.btns.some((b) => b[0] === '重試') || got.btns.some((b) => b[0] === '放行重跑'))) no(`退回次數用完的底部按鈕是「${got.btns.map((b) => b[0]).join('、')}」`);
        if (c.how === 'used-up' && (!got.foot.includes('〔重試〕：退回「等自動檢查」，從該步驟起重新執行') || got.foot.includes('從頭重新檢查'))) no(`退回次數用完的說明是「${got.foot}」`);
        const m = await measure(page);
        if (m.hscroll || m.findings.length) no(`橫向捲動 ${m.hscroll}、字級或對比 ${m.findings.map((f) => `${f.detail}：${f.label}`).join('；')}`);
        await shot(page, `reviewed-${c.how}-${width}`);
      }
      await stopRoutes(page);
    }
    return bad;
  });
  // 你在〔對話〕說的話還沒有 AI 照做、停在合併（寬 1000、500）：勾了〔檢查通過後自動合併〕的摘要寫得出為什麼停，輸入框與那句下面寫怎麼讓 AI 照著改；
  // 話都讀到了就沒有那格。416 改首頁那包的勾與〔送出〕、面板多塞一句再畫，不改假資料。
  await add(at('normal'), '話沒人照做', async (page) => {
    const bad = [];
    const WAITS = '已停止：上方留言尚未處理';
    let read = false;
    let through = null;
    await page.route('**/api/home*', async (r) => {
      const res = await refetch(r);
      if (!res) return;
      const body = await res.json();
      const job = (body.snapshot ?? body).jobs.find((j) => j.id === 416);
      job.grants.merge = true;
      job.through = through && { at: job.changed_at, ...through };
      job.words = read ? [] : [{ at: job.changed_at, text: '按鈕改成藍色' }];
      job.buttons.B37 = { can: true };
      await r.fulfill({ response: res, json: body });
    });
    await page.route('**/api/panel?*', async (r) => {
      const res = await refetch(r);
      if (!res) return;
      const body = await res.json();
      const chat = (body.panel ?? body).chat;
      chat?.push({ who: 'you', at: chat[0].at, text: '按鈕改成藍色', read, settled: false });
      await r.fulfill({ response: res, json: body });
    });
    const cell = (key) => page.$$eval('#panel .pb .kv', (els, k) => els.find((e) => e.querySelector('.k')?.textContent === k)?.querySelector('.v')?.textContent ?? null, key);
    for (const width of WIDTHS) {
      await page.setViewportSize({ width, height: HEIGHT });
      for (read of [false, true]) {
        await page.goto(at('normal'));
        if (!(await waitReady(page)) || !(await openJob(page, 416))) return [...bad, `寬 ${width}：416 的面板沒打開`];
        const got = await cell('自動合併');
        if (got !== (read ? null : WAITS)) bad.push(`寬 ${width}、那句${read ? '讀到了' : '沒讀到'}：「自動合併」那格是「${got}」`);
        if (read) continue;
        if ((await measure(page)).hscroll) bad.push(`寬 ${width}：摘要有橫向捲動`);
        await shot(page, `words-waiting-${width}`);
        await page.click('#panel [data-tab="chat"]');
        const hint = await page.getAttribute('#panel textarea[data-draft]', 'placeholder');
        if (hint !== '輸入訊息給此工作的 AI；訊息會先保存。如需 AI 依此修改，請按〔退回修改〕，會一併交給實作 AI') bad.push(`寬 ${width}：輸入框寫「${hint}」`);
        const under = await page.$eval('#panel .msg.me:last-of-type', (e) => e.textContent).catch(() => '');
        if (!under.includes('尚未處理：如需修改，請按〔退回修改〕，會一併交給實作 AI')) bad.push(`寬 ${width}：那句下面寫「${under}」`);
        // 面板裡面自己會捲（.pb），字太寬時整頁寬度不變，兩層都要量。
        const wide = await page.$eval('#panel .pb', (e) => e.scrollWidth - e.clientWidth);
        if (wide > 0 || (await measure(page)).hscroll) bad.push(`寬 ${width}：對話有橫向捲動（面板裡多 ${wide}px）`);
        await shot(page, `words-waiting-${width}-chat`);
      }
    }
    // 開著〔做到好〕、為了別的停下：照寫原因（那幾句列在上面，不再講一次），「自動合併」那格不出現。
    [read, through] = [false, { stopped: { why: 'others', raw: null } }];
    await page.goto(at('normal'));
    if (!(await waitReady(page)) || !(await openJob(page, 416))) return [...bad, '開著做到好：416 的面板沒打開'];
    const both = [await cell('做到好'), await cell('自動合併')];
    if (both[0] !== '已停止：PR 含外部提交，尚未審查' || both[1] !== null) bad.push(`開著做到好：兩格是 ${JSON.stringify(both)}`);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    return bad;
  });
  // 還有事沒談定、停在合併（寬 1000、500）：按鈕下面先寫是哪幾件、怎麼解，〔合併〕照留；停下的原因開著〔做到好〕、只勾〔檢查通過後自動合併〕各寫在自己那格。
  // 剛談定的只有〔做到好〕那格寫。416 改首頁那包再畫，不改假資料。
  await add(at('normal'), '還沒談定的合併卡', async (page) => {
    const bad = [];
    const GISTS = ['沒貨的書要不要排到後面', '字要不要再大一號'];
    const LEFT = `已停止：尚有 2 項未定案：${GISTS.join('；')}`;
    const CASES = [
      { name: '勾了自動合併', talks: true, why: [null, LEFT] },
      { name: '做到好', talks: true, stopped: 'still_talking', why: [LEFT, null] },
      { name: '剛談定', talks: false, stopped: 'just_settled', why: [`已停止：剛定案 2 項，程式可能尚未依此修改：${GISTS.join('；')}`, null] },
    ];
    let c = CASES[0];
    await page.route('**/api/home*', async (r) => {
      const res = await refetch(r);
      if (!res) return;
      const body = await res.json();
      const job = (body.snapshot ?? body).jobs.find((j) => j.id === 416);
      job.grants.merge = !c.stopped;
      job.through = c.stopped ? { at: job.changed_at, stopped: { why: c.stopped, raw: GISTS.join('\n') } } : null;
      job.talking = c.talks ? [
        { n: 2, gist: GISTS[0], quote: '沒貨的要不要排後面我再想想', at: job.changed_at },
        { n: 5, gist: GISTS[1], quote: '字的大小先不要決定，我晚一點用手機打開來看過再跟你說要…', at: job.changed_at },
      ] : [];
      await r.fulfill({ response: res, json: body });
    });
    const cell = (key) => page.$$eval('#panel .pb .kv', (els, k) => els.find((e) => e.querySelector('.k')?.textContent === k)?.querySelector('.v')?.textContent ?? null, key);
    for (const width of WIDTHS) {
      await page.setViewportSize({ width, height: HEIGHT });
      for (c of CASES) {
        const no = (what) => bad.push(`寬 ${width}、${c.name}：${what}`);
        await page.goto(at('normal'));
        if (!(await waitReady(page)) || !(await openJob(page, 416))) return [...bad, `寬 ${width}：416 的面板沒打開`];
        const why = [await cell('做到好'), await cell('自動合併')];
        if (JSON.stringify(why) !== JSON.stringify(c.why)) no(`停下的原因是 ${JSON.stringify(why)}`);
        const foot = await page.textContent('#panel .pf');
        const told = foot.includes(`尚有 2 項未定案，暫不合併：${GISTS[0]}（`) && foot.includes('說明你的決定，再按〔退回修改〕；或在編輯器輸入「接手 ') && foot.includes('完成定案，再回到此處操作');
        if (told !== c.talks) no(`按鈕下面寫「${foot}」`);
        if (!(await page.$('#panel .pf [data-button="B24"]'))) no('〔合併〕不見了');
        const wide = await page.$eval('#panel .pf', (e) => e.scrollWidth - e.clientWidth);
        const m = await measure(page);
        if (wide > 0 || m.hscroll || m.findings.length) no(`橫向捲動 ${m.hscroll}（按鈕排多 ${wide}px）、字級或對比 ${m.findings.map((f) => `${f.detail}：${f.label}`).join('；')}`);
        await shot(page, `still-talking-${c.name}-${width}`);
        // 窄的那張拍不到最下面的按鈕，捲過去再拍一張。
        if (width < 1000) {
          await page.$eval('#panel .pf', (e) => e.scrollIntoView({ block: 'end' }));
          await shot(page, `still-talking-${c.name}-按鈕-${width}`);
        }
      }
    }
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    return bad;
  });
  // 改到你指定要自己按〔合併〕的檔（寬 1000、500）：「控制程式量到的」第一列寫幾個、哪幾個，沒列完的寫總數；沒改到的沒有這一列。
  // 停下的原因：開著〔做到好〕、只勾〔檢查通過後自動合併〕各寫在自己那格。勾選那句只有登記了清單的專案多半句。416、458 改兩包資料再畫，不改假資料。
  await add(at('normal'), '指定檔案', async (page) => {
    const bad = [];
    const WHY = '已停止：修改了指定由本人合併的檔案';
    const TWO = ['hooks/merge_gate.py', 'bin/wf'];
    const FIVE = ['hooks/action_log.py', 'hooks/merge_gate.py', 'hooks/reply_check.py', 'hooks/title_gate.py', 'hooks/write_gate.py'];
    const CASES = [
      { name: '做到好停下', on: 'through', y: { listed: true, files: TWO, total: 2 }, first: `修改了 2 個指定由本人合併的檔案：${TWO.join('')}`, why: [WHY, null] },
      { name: '沒開-7個檔', y: { listed: true, files: FIVE, total: 7 }, first: `修改了 7 個指定由本人合併的檔案，先列出 5 個：${FIVE.join('')}`, why: [null, null] },
      { name: '勾了自動合併', on: 'merge', y: { listed: true, files: TWO, total: 2 }, first: `修改了 2 個指定由本人合併的檔案：${TWO.join('')}`, why: [null, WHY] },
      { name: '登記了沒改到', y: { listed: true, files: [], total: 0 }, first: null, why: [null, null] },
    ];
    let c = CASES[0];
    await page.route('**/api/home*', async (r) => {
      const res = await refetch(r);
      if (!res) return;
      const body = await res.json();
      const job = (body.snapshot ?? body).jobs.find((j) => j.id === 416);
      if (job) {
        job.grants.merge = c.on === 'merge';
        job.through = c.on === 'through' ? { at: job.changed_at, stopped: { why: 'only_you', raw: null } } : null;
      }
      await r.fulfill({ response: res, json: body });
    });
    await page.route('**/api/panel?*', async (r) => {
      const res = await refetch(r);
      if (!res) return;
      const body = await res.json();
      const p = body.panel ?? body;
      if (p.facts) p.facts.only_you = c.y;
      await r.fulfill({ response: res, json: body });
    });
    const cell = (key) => page.$$eval('#panel .pb .kv', (els, k) => els.find((e) => e.querySelector('.k')?.textContent === k)?.querySelector('.v')?.textContent ?? null, key);
    for (const width of WIDTHS) {
      await page.setViewportSize({ width, height: HEIGHT });
      for (c of CASES) {
        const no = (what) => bad.push(`寬 ${width}、${c.name}：${what}`);
        await page.goto(at('normal'));
        if (!(await waitReady(page)) || !(await openJob(page, 416))) return [...bad, `寬 ${width}：416 的面板沒打開`];
        const got = await cell('指定檔案');
        if (got !== c.first) no(`「指定檔案」那列是「${got}」`);
        const top = await page.$eval('#panel .src[data-src="measured"] .kv .k', (e) => e.textContent);
        if ((top === '指定檔案') !== (c.first !== null)) no(`「系統檢測結果」第一列是「${top}」`);
        const why = [await cell('做到好'), await cell('自動合併')];
        if (JSON.stringify(why) !== JSON.stringify(c.why)) no(`停下的原因是 ${JSON.stringify(why)}`);
        const wide = await page.$eval('#panel .pb', (e) => e.scrollWidth - e.clientWidth);
        const m = await measure(page);
        if (wide > 0 || m.hscroll || m.findings.length) no(`橫向捲動 ${m.hscroll}（面板裡多 ${wide}px）、字級或對比 ${m.findings.map((f) => `${f.detail}：${f.label}`).join('；')}`);
        await shot(page, `only-you-${c.name}-${width}`);
      }
    }
    for (const listed of [true, false]) {
      c = { y: { listed, files: [], total: 0 } };
      await page.goto(at('trouble'));
      if (!(await waitReady(page)) || !(await openJob(page, 458))) return [...bad, '458 的面板沒打開'];
      await page.click('#panel input[data-button="B25"]');
      if (!(await appear(page, '#panel button.confirm[data-button="B25"]'))) return [...bad, '458 勾〔檢查通過後自動合併〕沒出確認鈕'];
      const say = await page.$eval('#panel .pf', (e) => e.textContent);
      const want = `檢查通過後立即合併，不再詢問${listed ? '，修改到指定檔案時除外' : ''}；〔對話〕中有未處理的留言、或尚未確認是否定案時會先停止`;
      if (!say.includes(want)) bad.push(`勾選說明（${listed ? '有' : '沒'}登記清單）是「${say}」`);
      if (listed) await shot(page, 'only-you-tick');
    }
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    return bad;
  });
  // 〔對話〕的分段（寬 1000、390）：AI 的分段、條列不擠成一段；你打的照原字；頭尾的空行拿掉，短句不會上下空一塊。
  // 416 的面板多塞三句再畫，不改假資料。innerText 照畫出來的樣子給字，換行被併掉會讀成一行。
  await add(at('normal'), '對話照原本換行', async (page) => {
    const bad = [];
    const url = `https://example.com/${'abcdefghij'.repeat(30)}`;
    const LONG = `兩個做法，我建議第一個。\n理由寫在下面。\n\n- 每小時抓一次庫存\n  縮排的補充也留著\n- 點下去再查：${url}\n\n要照第一個做嗎？`;
    const WANT = [['P', '兩個做法，我建議第一個。\n理由寫在下面。'], ['UL', '每小時抓一次庫存'], ['P', '  縮排的補充也留著'], ['UL', `點下去再查：${url}`], ['P', '要照第一個做嗎？']];
    const MINE = '先**不要**動\n- 這行照原字';
    await page.route('**/api/panel?*', async (r) => {
      const res = await refetch(r);
      if (!res) return;
      const body = await res.json();
      const chat = (body.panel ?? body).chat;
      const at = chat?.[0]?.at;
      const say = (who, text) => chat?.push({ who, at, text, read: true, settled: false });
      say('ai', `\n\n${LONG}\n\n`);
      say('ai', '\n好\n\n\n');
      say('you', `\n${MINE}\n\n\n`);
      await r.fulfill({ response: res, json: body });
    });
    for (const width of [1000, 390]) {
      await page.setViewportSize({ width, height: HEIGHT });
      await page.goto(at('normal'));
      if (!(await waitReady(page)) || !(await openJob(page, 416))) return [...bad, `寬 ${width}：416 的面板沒打開`];
      await page.click('#panel [data-tab="chat"]');
      const got = await page.$$eval('#panel .pb .msg', (els) => els.slice(-3).map((e) => {
        const body = e.querySelector('.l1').nextElementSibling;
        return {
          text: body.innerText, blocks: [...body.children].map((c) => [c.tagName, c.innerText]),
          lines: Math.round(body.getBoundingClientRect().height / parseFloat(getComputedStyle(body).lineHeight)),
        };
      }));
      if (JSON.stringify(got[0]?.blocks) !== JSON.stringify(WANT)) bad.push(`寬 ${width}：AI 那段畫成 ${JSON.stringify(got[0]?.blocks)}`);
      if (got[1]?.text !== '好' || got[1]?.lines !== 1) bad.push(`寬 ${width}：AI 一個字的短句畫成 ${JSON.stringify(got[1])}`);
      if (got[2]?.text !== MINE) bad.push(`寬 ${width}：你打的話畫成 ${JSON.stringify(got[2]?.text)}`);
      // 面板裡面自己會捲（.pb），字太寬時整頁寬度不變，兩層都要量。
      const wide = await page.$eval('#panel .pb', (e) => e.scrollWidth - e.clientWidth);
      if (wide > 0 || (await measure(page)).hscroll) bad.push(`寬 ${width}：對話有橫向捲動（面板裡多 ${wide}px）`);
      await shot(page, `chat-lines-${width}`);
    }
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    return bad;
  });
  // 停下等你看的回覆（寬 1000、390）：卡片與〔對話〕裡 AI 寫的粗體、標題、條列、表格、程式碼照格式排好、不印記號；
  // 欄很多的表格在自己的框裡捲，面板與整頁都不橫向捲；回覆裡的連結、HTML 照原字，不會變成元素。
  // 460 的回覆換成下面這份再畫，不改假資料。
  await add(at('review'), 'AI 的回覆排版', async (page) => {
    const bad = [];
    const RAW = ['[說明](https://example.com/a)', '<img src="x" onerror="alert(1)">', '<script>alert(1)</script>'];
    const COLS = Array.from({ length: 10 }, (_, i) => `第${i + 1}欄`);
    const PATH = 'crates/foreman/src/guard/a_rather_long_folder_name/places_and_rules.rs';
    const row = (cells) => `| ${cells.join(' | ')} |`;
    const REPLY = [
      '**先說明一件事**：上一版少了一欄。', '', '## 為什麼先不做', '', `- **結果不變**：中位數 \`0.165\` 秒`, ...RAW.map((r) => `- ${r}`), '',
      row(COLS), row(COLS.map(() => '---')), row(COLS.map((_, i) => `0.16${i}`)), row(COLS.map((_, i) => (i ? `\`123${i}.56\`` : '`12.34%→11.98%`'))), '',
      row(['檔案', '說明']), row(['---', '---']), row([`\`${PATH}\``, '這一欄是中文說明']), '', '```', 'python3 -m todo list --all', '```',
    ].join('\n');
    await page.route('**/api/panel?*', async (r) => {
      const res = await refetch(r);
      if (!res) return;
      const body = await res.json();
      const panel = body.panel ?? body;
      panel.summary.take = REPLY;
      panel.chat[0].text = REPLY;
      await r.fulfill({ response: res, json: body });
    });
    for (const width of [1000, 390]) {
      await page.setViewportSize({ width, height: HEIGHT });
      await page.goto(at('review'));
      if (!(await waitReady(page)) || !(await openJob(page, 460))) return [...bad, `寬 ${width}：460 的面板沒打開`];
      for (const [tab, where, sel] of [['sum', '卡片', '#panel .pb .kv .v > .md'], ['chat', '對話', '#panel .pb .msg .md']]) {
        await page.click(`#panel [data-tab="${tab}"]`);
        const here = `寬 ${width} ${where}`;
        if (!(await appear(page, sel, SLOW_MS))) {
          bad.push(`${here}：回覆沒有排版`);
          continue;
        }
        const got = await page.$eval(sel, (md, path) => {
          // 這格的字畫成幾塊，超過一塊＝換行了。只量文字：連元素一起量，反引號包的那格一行也會算成兩塊。
          const pieces = (td) => {
            const r = document.createRange();
            r.selectNodeContents(td.firstElementChild ?? td);
            return r.getClientRects().length;
          };
          const tds = [...md.querySelectorAll('.mdt td')];
          const box = md.querySelector('.mdt');
          const pb = document.querySelector('#panel .pb');
          return {
            has: ['h2', 'p > b', 'ul > li > b', 'li > code', '.mdt table', 'pre > code'].filter((q) => !md.querySelector(q)),
            text: md.textContent, made: md.querySelectorAll('a, img, script').length,
            inBox: box ? box.scrollWidth - box.clientWidth : 0, wide: pb.scrollWidth - pb.clientWidth,
            cut: tds.filter((td) => /^\d/.test(td.textContent) && pieces(td) > 1).map((td) => td.textContent),
            pathLines: pieces(tds.find((td) => td.textContent === path)),
          };
        }, PATH);
        if (got.has.length) bad.push(`${here}：沒排出 ${got.has.join('、')}`);
        for (const mark of ['**', '##', '|', '`']) if (got.text.includes(mark)) bad.push(`${here}：還印著記號 ${mark}`);
        for (const raw of RAW) if (!got.text.includes(raw)) bad.push(`${here}：沒照原字出現「${raw}」`);
        if (got.made) bad.push(`${here}：回覆裡多出 ${got.made} 個連結、圖片或程式元素`);
        if (!(got.inBox > 0)) bad.push(`${here}：十欄的表格沒有在自己的框裡捲`);
        if (got.cut.length) bad.push(`${here}：表格裡的數字從中間斷開：${got.cut.join('、')}`);
        if (!(got.pathLines > 1)) bad.push(`${here}：長路徑沒有換行（旁邊中文那欄會被擠扁）`);
        const m = await measure(page);
        if (got.wide > 0 || m.hscroll) bad.push(`${here}：有橫向捲動（面板裡多 ${got.wide}px）`);
        if (m.findings.length) bad.push(`${here}：${m.findings[0].detail}（${m.findings[0].where}）`);
        await shot(page, `reply-md-${width}-${tab}`);
      }
    }
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    return bad;
  });
  // 內文裡的產出檔名（寬 1000、390）：反引號裡剛好是產出清單上打得開的檔名，點了就在〔產出〕打開那個檔；其他反引號字照舊是程式碼。
  // 卡片、〔對話〕、打開的 .md 裡都點得動；鍵盤 Tab 停得到、Enter 打得開；長檔名在中間換行。
  await add(at('review'), '內文點檔名打開', async (page) => {
    const bad = [];
    await fileRefRoutes(page);
    const onOutputs = () => appear(page, '#panel [data-tab="outputs"][aria-selected="true"]');
    const shows = (text) => page.waitForFunction((x) => document.querySelector('#panel .pb')?.textContent.includes(x), text, { timeout: SLOW_MS }).then(() => true, () => false);
    const backToList = async (here) => {
      await page.click('#panel .pb button:has-text("返回清單")');
      if (!(await appear(page, '#panel .pb button[data-button="B65"]'))) bad.push(`${here}：按〔返回清單〕沒回到產出清單`);
    };
    for (const width of [1000, 390]) {
      const here = `寬 ${width}`;
      await page.setViewportSize({ width, height: HEIGHT });
      await page.goto(at('review'));
      if (!(await waitReady(page)) || !(await openJob(page, 460))) return [...bad, `${here}：460 的面板沒打開`];
      if (!(await appear(page, '#panel .pb .fref', SLOW_MS))) return [...bad, `${here}：卡片裡沒有點得動的檔名`];
      const got = await page.$eval('#panel .pb', (pb, long) => {
        const refs = [...pb.querySelectorAll('.fref')];
        const style = getComputedStyle(refs[0]);
        return {
          names: refs.map((e) => e.textContent),
          plain: [...pb.querySelectorAll('.md code:not(.fref)')].map((e) => [e.textContent, e.getAttribute('role'), e.getAttribute('tabindex')]),
          look: [style.textDecorationLine, style.cursor, style.color === getComputedStyle(refs[0].closest('.md')).color],
          longLines: refs.find((e) => e.textContent === long).getClientRects().length,
        };
      }, REF_LONG);
      if (JSON.stringify(got.names) !== JSON.stringify(REF_NAMES)) bad.push(`${here}：點得動的是 ${JSON.stringify(got.names)}`);
      if (JSON.stringify(got.plain) !== JSON.stringify([['封存.zip', null, null], ['舊表.csv', null, null]])) bad.push(`${here}：照舊的反引號字是 ${JSON.stringify(got.plain)}`);
      if (JSON.stringify(got.look) !== JSON.stringify(['underline', 'pointer', false])) bad.push(`${here}：檔名的樣子（底線、游標、跟內文同色）是 ${JSON.stringify(got.look)}`);
      if (width === 390 && !(got.longLines > 1)) bad.push(`${here}：長檔名沒有在中間換行`);
      const m = await measure(page);
      if (m.hscroll) bad.push(`${here}：有橫向捲動`);
      if (m.findings.length) bad.push(`${here}：${m.findings[0].detail}（${m.findings[0].where}）`);
      await shot(page, `file-ref-${width}`);

      await page.click(refSel('搜尋秒數.csv'));
      if (!(await onOutputs()) || !(await shows('首頁,1.9'))) bad.push(`${here}：點卡片的檔名沒打開那個檔`);
      await backToList(here);
      await page.click('#panel [data-tab="chat"]');
      await page.click(refSel('說明.md', '#panel .pb .msg'));
      if (!(await onOutputs()) || !(await appear(page, '#panel .pb .md h2'))) bad.push(`${here}：點〔對話〕裡的檔名沒打開那個檔`);
      await page.click(refSel('搜尋秒數.csv'));
      if (!(await shows('首頁,1.9'))) bad.push(`${here}：在打開的 .md 裡點另一個檔名沒換成那個檔`);
      await backToList(here);

      // 鍵盤：Tab 停得到檔名，Enter 打開，焦點落到面板標題（跟〔打開〕一樣）。
      await page.click('#panel [data-tab="sum"]');
      let tabbed = false;
      for (let i = 0; i < 30 && !tabbed; i++) {
        await page.keyboard.press('Tab');
        tabbed = await page.evaluate(() => document.activeElement.classList.contains('fref'));
      }
      if (!tabbed) bad.push(`${here}：按 Tab 停不到檔名`);
      else {
        await page.keyboard.press('Enter');
        if (!(await onOutputs()) || !(await shows('首頁,1.9'))) bad.push(`${here}：按 Enter 沒打開那個檔`);
        const focused = await page.evaluate(() => document.activeElement.id);
        if (focused !== 'panel-title') bad.push(`${here}：打開後焦點在「${focused}」，該在面板標題`);
      }
    }
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    // 沒有產出清單的：反引號照舊是程式碼，不是按鈕。
    await fileRefRoutes(page, { outputs: false });
    await page.goto(at('review'));
    if (!(await waitReady(page)) || !(await openJob(page, 460)) || !(await appear(page, '#panel .pb .md code', SLOW_MS))) return [...bad, '沒有產出：460 的回覆沒畫出來'];
    const made = await page.$$eval('#panel .pb :is(.fref, .md [role="button"])', (els) => els.length);
    if (made) bad.push(`沒有產出：多出 ${made} 個點得動的檔名`);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    return bad;
  });
  // 清資料夾那格問過 GitHub（寬 1000、500）：說還沒合併的給〔重試〕〔放棄〕、放棄按得到送出；問不到的給〔保留不清理〕、沒有〔放棄〕。
  // 兩張都不寫「程式已經合併」，原因全文看得到。
  await add(at('from-store'), '清資料夾前問過 GitHub', async (page) => {
    const bad = [];
    const jobs = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', 'from-store.json'), 'utf8')).snapshot.jobs;
    await page.route('**/api/press*', (r) => r.fulfill({ json: { format: 4, ok: false, error: 'stale' } }));
    const sent = [];
    page.on('request', (q) => { if (q.method() === 'POST' && q.url().includes('/api/press')) sent.push(q.postDataJSON()); });
    for (const [doubt, has, hasNot, says] of [
      ['not_merged', 'B23', 'B82', ['GitHub 上還沒合併', '分支和資料夾都沒有刪', '要合就在那裡合併，再按重試；不要了就按放棄', '無法確認歸屬時不會變更，請自行至 GitHub 確認', '一併標記為不處理']],
      ['unseen', 'B82', 'B23', ['問不到 GitHub 合併了沒', 'gh auth login', '分支和資料夾都沒有刪', '保留不清理']],
    ]) {
      const job = jobs.find((j) => j.you?.detail?.merge_doubt === doubt);
      if (!job) return [`from-store 找不到 ${doubt} 的那件，重產情境了嗎`];
      for (const width of WIDTHS) {
        await page.setViewportSize({ width, height: HEIGHT });
        await page.goto(at('from-store'));
        if (!(await waitReady(page)) || !(await openJob(page, job.id)) || !(await appear(page, '#panel .pf button[data-button="B21"]'))) {
          bad.push(`${doubt} 寬 ${width}：#${job.id} 的面板沒打開、或沒有〔重試〕`);
          continue;
        }
        const text = await page.$eval('#panel', (el) => el.innerText);
        for (const w of says) if (!text.includes(w)) bad.push(`${doubt} 寬 ${width}：卡上少了「${w}」`);
        if (text.includes('程式已合併至主分支')) bad.push(`${doubt} 寬 ${width}：還不確定就說程式已經合併`);
        if (!(await page.$(`#panel .pf button[data-button="${has}"]`))) bad.push(`${doubt} 寬 ${width}：少了 ${has}`);
        if (await page.$(`#panel .pf button[data-button="${hasNot}"]`)) bad.push(`${doubt} 寬 ${width}：不該有 ${hasNot}`);
        if ((await measure(page)).hscroll) bad.push(`${doubt} 寬 ${width}：有橫向捲動`);
        await shot(page, `merge-doubt-${doubt}-${width}`);
        if (has !== 'B23') continue;
        // 〔放棄〕按一下開原因框，寫了再按一下才送。
        sent.length = 0;
        const drop = '#panel .pf button[data-button="B23"]';
        await page.click(drop);
        await page.fill('#panel .pf [data-draft^="reason:B23"]', '不做了');
        await gap(page);
        await page.click(drop);
        await reach(page, () => sent.length > 0);
        const got = sent.map((x) => [x.button, x.job]);
        if (JSON.stringify(got) !== JSON.stringify([['B23', job.id]])) bad.push(`${doubt} 寬 ${width}：〔放棄〕送出的是 ${JSON.stringify(got)}`);
      }
    }
    return bad;
  });
  // 按了就會合進去的三種卡，有話還沒人照做（寬 1000、500）：清單在最上面、字不截短；藍色的是退回那顆、排第一，原本那顆前面加「這幾句不用了，」；
  // 退回的那句先填好；送出帶著最後一句的編號；10 句、其中一句 300 字時清單自己捲，第一排按鈕不用捲就在畫面內。改首頁那包再畫，不改假資料。
  await add(at('normal'), '合併前看說過的話', async (page) => {
    const bad = [];
    const load = async (f) => JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', `${f}.json`), 'utf8')).snapshot.jobs;
    const closed = (await load('from-store')).find((j) => j.state === 'failed' && /被關掉/.test(j.you?.detail?.raw ?? ''));
    if (!closed) return ['from-store 找不到 PR 被關掉的那件，重產情境了嗎'];
    const OUT = '留言若仍需處理，請另建工作。';
    const CARDS = [
      { f: 'normal', id: 416, how: 'card', code: 'B24', first: '退回修改', go: '忽略留言並合併', say: ['〔退回修改〕：上方留言會一併交給實作 AI。', OUT] },
      { f: 'trouble', id: 465, how: 'press', code: 'B24', first: '送回修正', go: '忽略留言並合併', say: ['直接交給實作 AI。AI 無法修改外部提交', OUT] },
      { f: 'from-store', id: closed.id, how: 'rerun', code: 'B21', first: '送回修正', go: '忽略留言並放行重跑', say: ['直接交給實作 AI。', '〔忽略留言並放行重跑〕：確認後於目前步驟重新執行', OUT] },
    ];
    const LONG = `匯出的欄位照這個順序：${'書名、作者、出版社、定價、庫存；'.repeat(20)}`.slice(0, 300);
    // 只剩 AI 讀過、沒有人分過談定了沒的（`read`）：按鈕與先後跟平常的合併卡一樣，只換標題與那顆的字。
    CARDS.push({ ...CARDS[0], how: 'read', read: true, first: '已檢視留言並合併', go: '退回修改', say: [] });
    const LISTS = { two: ['先別合，還要加匯出', '欄位也要'], many: [LONG, ...Array.from({ length: 9 }, (_, i) => `第 ${i + 2} 句：這頁還要再改一個地方`)] };
    let card = null;
    let list = null;
    await page.route('**/api/home*', async (r) => {
      const res = await refetch(r);
      if (!res) return;
      const body = await res.json();
      const job = (body.snapshot ?? body).jobs.find((j) => j.id === card.id);
      // 前一頁定時重抓首頁時，卡已經換成下一張，那一包裡沒有這件：原樣回。
      if (!job) return r.fulfill({ response: res, json: body });
      job.words = list.map((text, i) => ({ at: job.changed_at + i, text, read: card.read === true }));
      // 頁頂的系統提醒跟這張卡無關，窄畫面上會把整張卡往下推：這裡先拿掉。
      (body.snapshot ?? body).health = [];
      job.buttons[card.code].check = { ...(job.buttons[card.code].check ?? {}), said: 77 };
      await r.fulfill({ response: res, json: body });
    });
    // 按下去都回「畫面過期」，重抓到的那包已經沒有話：先填好的那句要跟著收掉，不留給下一次。
    await page.route('**/api/press*', (r) => r.fulfill({ json: { format: 4, ok: false, error: 'stale' } }));
    const sent = [];
    page.on('request', (q) => { if (q.method() === 'POST' && q.url().includes('/api/press')) sent.push(q.postDataJSON()); });
    const foot = '#panel .pf';
    for (const width of WIDTHS) {
      await page.setViewportSize({ width, height: HEIGHT });
      for (card of CARDS) {
        for (const [size, texts] of Object.entries(LISTS)) {
          list = texts;
          const no = (t) => bad.push(`寬 ${width}、#${card.id}、${texts.length} 句：${t}`);
          await page.goto(at(card.f));
          if (!(await waitReady(page)) || !(await openJob(page, card.id))) return [...bad, `寬 ${width}：#${card.id} 的面板沒打開`];
          if (!(await appear(page, `${foot} button[data-button="${card.code}"]:not([disabled])`, 2000))) { no(`沒有按得動的 ${card.code}`); continue; }
          const got = await page.evaluate(() => {
            const ul = document.querySelector('#panel .words ul');
            const btns = [...document.querySelectorAll('#panel .pf button[data-button]')];
            const at = btns[0].getBoundingClientRect();
            const box = ul?.getBoundingClientRect();
            return {
              head: document.querySelector('#panel .words .k')?.textContent, texts: [...(ul?.querySelectorAll('li span:last-child') ?? [])].map((e) => e.textContent),
              top: [...document.querySelectorAll('#panel .pb .kv')][0]?.classList.contains('words'), labels: btns.map((e) => e.textContent),
              blue: btns.filter((e) => !/\b(ghost|line)\b/.test(e.className)).map((e) => e.textContent),
              seen: at.top >= 0 && at.bottom <= innerHeight, list: Boolean(box) && box.top >= 0 && box.top < innerHeight - 60, foot: document.querySelector('#panel .pf').textContent,
              cut: ul ? [...ul.querySelectorAll('span')].some((e) => getComputedStyle(e).textOverflow === 'ellipsis' || e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).overflow === 'hidden') : null,
              fill: document.querySelector('#panel .pf textarea')?.value ?? null,
            };
          });
          if (got.head !== `${card.read ? '尚未確認是否定案' : '尚未處理'}的留言（${texts.length} 則）` || JSON.stringify(got.texts) !== JSON.stringify(texts) || !got.top || got.cut) no(`清單是「${got.head}」${got.texts.length} 句、在最上面 ${got.top}、截短 ${got.cut}`);
          if (got.labels[0] !== card.first || got.labels[1] !== card.go || got.blue.join('、') !== card.first) no(`按鈕是「${got.labels.join('、')}」、藍的是「${got.blue.join('、')}」`);
          if (!got.seen || !got.list) no(`不捲動看得到第一顆按鈕 ${got.seen}、清單 ${got.list}`);
          for (const t of card.say) if (!got.foot.includes(t)) no(`說明少了「${t}」`);
          if (!['card', 'read'].includes(card.how) && got.fill !== '請依對話中的留言修改') no(`〔送回修正〕那格先填的是「${got.fill}」`);
          const m = await measure(page);
          if (m.hscroll || m.findings.length) no(`橫向捲動 ${m.hscroll}、字級或對比 ${m.findings.map((f) => `${f.detail}：${f.label}`).join('；')}`);
          await shot(page, `words-${card.how}-${size}-${width}`);
          if (size !== 'two' || width !== WIDTHS[0]) continue;
          if (card.how === 'card') {
            await page.click(`${foot} button[data-button="B26"]`);
            const why = await page.inputValue(`${foot} .reason input`).catch(() => null);
            if (why !== '請依對話中的留言修改') no(`〔退回修改〕的原因先填的是「${why}」`);
          }
          sent.length = 0;
          const go = `${foot} button[data-button="${card.code}"]`;
          if (card.code !== 'B24') list = [];
          await page.click(go);
          if (card.code === 'B24') {
            if ((await page.textContent(go)) !== `確定${card.read ? card.first : card.go}？`) no(`按一下變成「${await page.textContent(go)}」`);
            await page.waitForTimeout(CONFIRM_GAP_MS + 100);
            list = [];
            await page.click(go);
          }
          await page.waitForTimeout(300);
          const out = sent.filter((b) => b.button === card.code);
          if (out.length !== 1 || out[0].check?.said !== 77) no(`送出的是 ${JSON.stringify(out)}，該帶著最後一句的編號`);
          if (card.code === 'B24' && card.f === 'normal') await page.click(`${foot} button[data-button="B26"]`);
          const left = await page.inputValue(card.f === 'normal' ? `${foot} .reason input` : `${foot} textarea`, { timeout: 2000 }).catch(() => null);
          if (left !== '' || (await page.$('#panel .words'))) no(`話處理掉之後，先填好的那句還留著「${left}」`);
        }
      }
    }
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    return bad;
  });
  // 檢查是靠這台電腦判過的（寬 1000、500）：按得到〔合併〕的兩種卡，一打開、不捲動就看得到整句黃字；GitHub 檢查過的沒有；
  // 「收尾」清單裡那種只給〔檢視後合併〕（改首頁那包再畫，不改假資料：別的檢查靠 611 按〔合併〕）。
  await add(at('from-store'), '靠這台電腦檢查過', async (page) => {
    const bad = [];
    const { jobs } = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', 'from-store.json'), 'utf8')).snapshot;
    const pick = (kind, local) => jobs.find((j) => j.you?.kind === kind && j.buttons?.B24?.can && j.pr?.state === 'mergeable' && j.pr.local_only === local);
    const cards = [
      { how: 'card', job: pick('merge', true), here: true },
      { how: 'press', job: pick('failed', true), here: true },
      { how: 'github', job: pick('merge', false), here: false },
      // 這台那次只查了排版和語法（`tests.left` 有關名）：黃字換成「GitHub 沒有跑這一版的測試」，「測試」那列寫測試在 GitHub 跑。
      { how: 'left', job: pick('merge', true), here: true, left: ['test', 'rust (1)'] },
    ];
    if (cards.some((c) => !c.job)) return ['from-store 找不到靠這台電腦檢查過的合併卡、缺你按的卡或 GitHub 檢查過的合併卡，重產情境了嗎'];
    const HERE = 'GitHub 上沒有此版本的完整檢查結果';
    const LEFT = 'GitHub 未執行此版本的測試';
    for (const width of WIDTHS) {
      await page.setViewportSize({ width, height: 900 });
      for (const { how, job, here, left } of cards) {
        const no = (s) => bad.push(`寬 ${width} #${job.id}${left ? '（只查了排版和語法）' : ''}：${s}`);
        await page.unrouteAll({ behavior: 'ignoreErrors' });
        if (left) {
          await page.route('**/api/panel?*', async (r) => {
            const res = await refetch(r);
            if (!res) return;
            const body = await res.json();
            const panel = body.panel ?? body;
            panel.tests = { ...panel.tests, total: 0, red: [], skipped: [], flaky: [], skipped_before: 0, left };
            await r.fulfill({ response: res, json: body });
          });
        }
        await page.goto(at('from-store'));
        if (!(await waitReady(page)) || !(await openJob(page, job.id)) || !(await appear(page, '#panel .pf button[data-button="B24"]'))) {
          no('面板沒打開，或沒有〔合併〕');
          continue;
        }
        const got = await page.evaluate(() => {
          const box = (s) => document.querySelector(s).getBoundingClientRect();
          return {
            first: document.querySelector('#panel .kv .k')?.textContent ?? null,
            top: box('#panel .pb').top,
            end: Math.min(box('#panel .pb').bottom, innerHeight, box('#panel .pf').top),
            notes: [...document.querySelectorAll('#panel .kv .tr-note')].map((e) => ({ text: e.textContent, top: e.getBoundingClientRect().top, end: e.getBoundingClientRect().bottom })),
          };
        });
        const texts = got.notes.map((n) => n.text);
        // 後面的黃字是「測試」那列的，跟這句無關；這句要排第一、只有一次。
        const first = left ? LEFT : HERE;
        if (texts.filter((t) => t.startsWith(first)).length !== (here ? 1 : 0) || (here && !texts[0].startsWith(first))) no(`黃字是 ${JSON.stringify(texts)}`);
        if (left && texts.some((t) => t.startsWith(HERE))) no(`只查了排版和語法，還寫「${HERE}」`);
        if (left) {
          const tests = await page.$$eval('#panel .src .kv', (els) => els.find((e) => e.querySelector('.k')?.textContent === '測試')?.querySelector('.v')?.innerText ?? null);
          if (tests !== '本機僅檢查格式與語法；測試於 GitHub 執行') no(`「測試」那列是「${tests}」`);
        }
        if (how === 'press' && got.first !== '檢查') no(`第一格是「${got.first}」`);
        if (here && got.notes[0] && (got.notes[0].top < got.top || got.notes[0].end > got.end)) no(`不捲動看不到整句：黃字 ${Math.round(got.notes[0].top)}～${Math.round(got.notes[0].end)}，看得到 ${Math.round(got.top)}～${Math.round(got.end)}`);
        const m = await measure(page);
        if (m.hscroll || m.findings.length) no(`橫向捲動 ${m.hscroll}、字級或對比 ${m.findings.map((f) => `${f.detail}：${f.label}`).join('；')}`);
        await shot(page, `only-here-${how}-${width}`);
      }
      await page.unrouteAll({ behavior: 'ignoreErrors' });
      await page.route('**/api/home*', async (r) => {
        const res = await refetch(r);
        if (!res) return;
        const body = await res.json();
        (body.snapshot ?? body).jobs.find((j) => j.id === 611).pr.local_only = true;
        await r.fulfill({ response: res, json: body });
      });
      await page.goto(at('wrap-up'));
      const row = '#wrap [data-job="611"]';
      if (!(await waitReady(page)) || !(await appear(page, row))) bad.push(`寬 ${width}：「收尾」清單沒有 611`);
      else {
        const labels = await page.$$eval(`${row} button`, (els) => els.map((e) => e.textContent));
        if (labels.join('、') !== '檢視後合併') bad.push(`寬 ${width}：「收尾」的 611 按鈕是「${labels.join('、')}」`);
        await page.locator(row).first().scrollIntoViewIfNeeded();
        await shot(page, `only-here-wrap-${width}`);
      }
      await page.unrouteAll({ behavior: 'ignoreErrors' });
    }
    return bad;
  });
  // 合併前分得出誰說的（寬 1000、500）：按下去會合進去的三種卡都是三塊，標題、順序、每塊有哪幾列逐一比；AI 的句子放錯塊會紅。
  // 完成條件全達到收成一行、〔修改完成條件〕還在、〔檢視各項條件〕攤得開；判完程式又改過就自己攤開。改首頁與面板那包再畫，不改假資料。
  await add(at('normal'), '合併前三塊', async (page) => {
    const bad = [];
    const TITLE = { measured: '系統檢測結果', reviewer: 'AI 審查結果', writer: '實作 AI 說明' };
    const SHOTS = '完成畫面（點擊圖片可放大）';
    const COUNTED = ['變更', '測試', '程式審查', '退回紀錄'];
    const SAID = ['變更內容', '已刪除的測試'];
    const EXPLAINED = '## 這是什麼\n改之前寫的那份講解';
    const { criteria } = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', 'panels', 'wrap-up.json'), 'utf8')).jobs[611];
    const CARDS = [
      { how: 'plain', f: 'wrap-up', id: 611, edit: true, want: { measured: COUNTED, reviewer: ['審查', '完成條件'], writer: SAID } },
      { how: 'stale', f: 'wrap-up', id: 611, stale: true, explain: { text: EXPLAINED }, want: { measured: COUNTED, reviewer: ['講解', '審查', '完成條件'], writer: SAID } },
      { how: 'unwritten', f: 'wrap-up', id: 611, explain: { text: null }, want: { measured: COUNTED, reviewer: ['講解', '審查', '完成條件'], writer: SAID } },
      { how: 'odd', f: 'normal', id: 416, want: { measured: ['未審查', '外部提交', ...COUNTED, '採用預設'], reviewer: [SHOTS, '講解', '審查', '完成條件'], writer: SAID } },
      { how: 'press', f: 'trouble', id: 465, criteria, may: true, want: { measured: ['未審查', ...COUNTED], reviewer: ['完成條件'] } },
      { how: 'rerun', f: 'trouble', id: 464, want: { measured: ['未審查', ...COUNTED] } },
      { how: 'rerun-on', f: 'trouble', id: 464, on: true, may: true, want: { measured: ['未審查', ...COUNTED] } },
      { how: 'ahead', f: 'trouble', id: 458, want: { measured: ['未審查', '變更', '程式審查', '退回紀錄'], writer: SAID } },
    ];
    let card = null;
    await page.route('**/api/home*', async (r) => {
      const res = await refetch(r);
      if (!res) return;
      const body = await res.json();
      const job = (body.snapshot ?? body).jobs.find((j) => j.id === card.id);
      // 前一頁定時重抓首頁時，卡已經換成下一張，那一包裡沒有這件：原樣回。
      if (job && card.edit) job.buttons.B71 = { can: true };
      if (job && card.on) job.through = { at: job.changed_at, stopped: null };
      await r.fulfill({ response: res, json: body });
    });
    await page.route('**/api/panel?*', async (r) => {
      const res = await refetch(r);
      if (!res) return;
      const body = await res.json();
      const panel = body.panel ?? body;
      if (card.stale) panel.facts.review.stale = true;
      if (card.explain) panel.explain = card.explain;
      if (card.criteria) panel.criteria = card.criteria;
      if (card.how === 'odd') panel.summary.review_note = '透明包裝還有 2 張灰邊，其他沒有要改的地方';
      if (card.how === 'ahead') {
        // 還沒審程式：審的是計畫、條件一條都沒判過，兩樣都不放進「另一個 AI 看過的」。
        panel.review = { of: 'plan', text: '計畫沒有要改的地方', sha: null };
        panel.summary.review_note = '計畫沒有要改的地方';
        panel.criteria = { ...criteria, judged_version: null, items: criteria.items.map((i) => ({ ...i, verdict: null, evidence: null })) };
      }
      await r.fulfill({ response: res, json: body });
    });
    for (const width of WIDTHS) {
      await page.setViewportSize({ width, height: HEIGHT });
      for (card of CARDS) {
        const no = (s) => bad.push(`寬 ${width} ${card.how}：${s}`);
        await page.goto(at(card.f));
        if (!(await waitReady(page)) || !(await openJob(page, card.id)) || !(await appear(page, '#panel .src', 2000))) {
          no('面板沒打開，或沒有三塊');
          continue;
        }
        const got = await page.$$eval('#panel .src', (els) => els.map((e) => ({ name: e.dataset.src, title: e.querySelector('h3').textContent, rows: [...e.querySelectorAll('.kv > .k')].map((k) => k.textContent) })));
        const want = Object.entries(card.want).map(([name, rows]) => ({ name, title: TITLE[name], rows }));
        if (JSON.stringify(got) !== JSON.stringify(want)) no(`三塊是 ${JSON.stringify(got)}，該是 ${JSON.stringify(want)}`);
        const tabs = (await page.$$eval('#panel [role="tab"]', (els) => els.map((e) => e.textContent.trim()))).filter((t) => /審.*全文/.test(t));
        const tab = { plain: '程式審查全文', odd: '程式審查全文', ahead: '計畫審查全文' }[card.how];
        if (tab && JSON.stringify(tabs) !== JSON.stringify([tab])) no(`審查的分頁是 ${JSON.stringify(tabs)}，該是「${tab}」`);
        const again = await page.$$eval('#panel .kv > .k', (els) => els.filter((e) => e.textContent === '檢查').length);
        if (again) no('「測試」那列已經寫了，下面又多一列「檢查」');
        // 開著〔做到好〕的兩種停在合併那格的卡：〔送回修正〕那句提醒可能自己合。
        const may = (await page.textContent('#panel .pf')).includes('檢查通過後可能依〔做到好〕自動合併');
        if (may !== !!card.may) no(`〔送回修正〕那句${may ? '不該' : '沒'}提醒可能照〔做到好〕自己合`);
        const m = await measure(page);
        if (m.hscroll || m.findings.length) no(`橫向捲動 ${m.hscroll}、字級或對比 ${m.findings.map((f) => `${f.detail}：${f.label}`).join('；')}`);
        const cut = await page.$$eval('#panel .src .v, #panel .src h3', (els) => els.filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => e.textContent.slice(0, 20)));
        if (cut.length) no(`有字被截掉：${cut.join('、')}`);
        // 講解：有全文才有分頁與〔檢視講解〕；沒寫成、講的是上一版都要寫明。沒標懂透的（plain）列與分頁都沒有，列由上面逐列比。
        const EXPLAIN = { odd: '說明本次成果的運作方式檢視講解', stale: '內容為修改前的版本檢視講解', unwritten: '本次未產生講解，不影響合併' }[card.how] ?? null;
        const explain = await page.$$eval('#panel .src .kv', (els) => els.find((e) => e.querySelector('.k')?.textContent === '講解')?.querySelector('.v')?.textContent ?? null);
        if (explain !== EXPLAIN) no(`講解那列寫「${explain}」，該是「${EXPLAIN}」`);
        const explainTab = (await page.$$eval('#panel [role="tab"]', (els) => els.map((e) => e.textContent.trim()))).includes('講解');
        if (explainTab !== !!EXPLAIN?.endsWith('檢視講解')) no(`${explainTab ? '不該有' : '沒有'}「講解」分頁`);
        const crit = () => page.$$eval('#panel .crit .vd', (els) => els.length);
        const all = '#panel button[data-crit="toggle"]';
        if (card.how === 'plain' || card.how === 'press') {
          if (await crit()) no('全達到還攤開每一條');
          if (card.edit && !(await page.$('#panel .src button[data-button="B71"]'))) no('收起時沒有〔修改完成條件〕');
          await shot(page, `sources-${card.how}-${width}`);
          await page.click(all);
          if ((await crit()) !== criteria.items.length) no('按〔檢視各項條件〕沒攤開');
          await page.click(all);
          if (await crit()) no('按〔收起〕沒收回一行');
          continue;
        }
        if (card.how === 'stale' && (!(await crit()) || !(await page.textContent('#panel .src[data-src="reviewer"]')).includes('判定後程式已再修改'))) no('判完程式又改過，沒有自己攤開或沒寫那句');
        await page.$eval('#panel', (e) => { e.style.maxHeight = 'none'; });
        await shot(page, `sources-${card.how}-${width}`);
        if (!explainTab) continue;
        await page.click('#panel button[data-explain="open"]');
        const here = await page.$eval('#panel [role="tab"][aria-selected="true"]', (e) => e.textContent.trim());
        const text = await page.textContent('#panel .pb');
        if (here !== '講解' || !text.includes('這是什麼')) no(`按〔檢視講解〕到了「${here}」，或看不到全文`);
        if (text.includes('內容為修改前的版本') !== (card.how === 'stale')) no('講解分頁有沒有寫「內容為修改前的版本」不對');
        await shot(page, `sources-${card.how}-explain-${width}`);
      }
    }
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    return bad;
  });
  // 三種原本沒按鈕的卡：底部各有自己的按鈕與說明。
  await add(at('trouble'), '其他三種卡', async (page) => {
    const bad = [];
    const want = { 452: ['B73', '放行'], 460: ['B72', '仍要開始'], 450: ['B75', '複製原文'] };
    for (const [id, [code, label]] of Object.entries(want)) {
      await page.click(`#board [data-job="${id}"] button[data-button="B10"]`);
      const sel = `#panel .pf button[data-button="${code}"]`;
      if (!(await appear(page, sel))) {
        bad.push(`${id} 面板底部沒有〔${label}〕`);
        continue;
      }
      if ((await page.textContent(sel)) !== label) bad.push(`${id} 那顆寫「${await page.textContent(sel)}」`);
      if (!(await page.$('#panel .pf button[data-button="B23"]'))) bad.push(`${id} 面板底部沒有〔放棄〕`);
      await shot(page, `other-${id}`);
    }
    return bad;
  });
  // 第 10 件：剛按〔開始實作〕寫「0 分鐘沒動」，不拿上一輪的時間。
  await add(at('normal'), '剛開始的沒動', async (page) => {
    await page.click('#board [data-job="432"] button[data-button="B63"]');
    if (!(await appear(page, '#board [data-job="432"] .res[data-result="ok"]'))) return ['432 按〔開始實作〕沒出現成功的字'];
    const t = await page.textContent('#board [data-job="432"]');
    return /(^|[^\d])0 分鐘沒動/.test(t) ? [] : [`432 剛開始那列沒寫「0 分鐘沒動」：${t.replace(/\s+/g, ' ').slice(0, 120)}`];
  });
  // 第 11 件：斷線時〔重新整理〕原地重抓，寫處理中、還是連不上，總表留著；面板與左欄清單的〔再試一次〕換一句。
  await add(at('offline'), '斷線時重新整理', async (page) => {
    await page.click('[data-sys="stale"] button[data-button="B02"]');
    const ok = await page.waitForFunction(() => document.querySelector('[data-refresh="note"]')?.textContent === '仍無法連線', null, { timeout: 3000 }).then(() => true, () => false);
    const bad = ok ? [] : ['按〔重新整理〕後旁邊沒寫「仍無法連線」'];
    if (!(await page.$('#board [data-job="412"]'))) bad.push('按〔重新整理〕後總表不見了');
    return bad;
  }, { expectNet: true });
  await add(at('offline'), '面板重試', async (page) => {
    await page.click('#board [data-job="412"] button[data-button="B10"]');
    if (!(await appear(page, '#panel .miss button', 2000))) return ['斷線時 412 面板沒有〔重試〕'];
    await page.click('#panel .miss button');
    const ok = await page.waitForFunction(() => document.querySelector('#panel .miss span')?.textContent.includes('仍無法連線'), null, { timeout: 3000 }).then(() => true, () => false);
    return ok ? [] : [`按〔重試〕後寫「${await page.textContent('#panel .miss span').catch(() => '')}」，該是「仍無法連線」開頭`];
  }, { expectNet: true });
  // 斷線時打開面板，後端回來了再按〔再試一次〕：整頁跟著重畫，頁頂的連線燈換回「連線正常」（只重抓不重畫時燈停在斷線）。
  await add(at('offline'), '重試後頁頂跟著換', async (page) => {
    await page.click('#board [data-job="412"] button[data-button="B10"]');
    if (!(await appear(page, '#panel .miss button', 2000))) return ['斷線時 412 面板沒有〔重試〕'];
    const before = await page.textContent('#conn-text');
    if (before === '連線正常') return ['斷線情境一打開連線燈就寫「連線正常」，這條檢查空轉'];
    // 從這一刻起後端回來了：整包改拿連得上的那份。
    await page.route('**/api/home*', (route) => route.continue({ url: route.request().url().replace('f=offline', 'f=normal') }));
    await page.click('#panel .miss button');
    const ok = await page.waitForFunction(() => document.querySelector('#conn-text')?.textContent === '連線正常', null, { timeout: 3000 }).then(() => true, () => false);
    return ok ? [] : [`按〔重試〕重新連上後，頁頂連線燈還寫「${await page.textContent('#conn-text')}」`];
  }, { expectNet: true });
  await add(at('offline'), '回報全文重試', async (page) => {
    await page.click('#side [data-entry="reports"]');
    await page.click('#panel [data-row="reports:11"] [data-item="11-full"]');
    if (!(await appear(page, '#panel .miss button', 2000))) return ['斷線時回報全文沒有〔重試〕'];
    await page.click('#panel .miss button');
    const ok = await page.waitForFunction(() => document.querySelector('#panel .miss span')?.textContent.includes('仍無法連線'), null, { timeout: 3000 }).then(() => true, () => false);
    return ok ? [] : ['回報全文按〔重試〕後沒換成「仍無法連線」開頭'];
  }, { expectNet: true });
  // 時鐘往後撥 91 秒（每 30 秒換一次字；只撥 61 秒時，剛好在打開後重拿過一次整包的話，第 60 秒那次還差幾毫秒才滿一分鐘）：「等了多久」「多久沒動」的字照元素帶的時間換新；打開著的目標下拉還是同一個元素、焦點還在（沒有整片重畫）。
  await add(at('normal'), '時間的字自己更新', async (page) => {
    // 撥時鐘途中不能有整包還沒回來：等 15 秒沒回算斷線的計時也被撥過，頁面會重畫總表、洗掉下拉（不是換字造成的）。
    // 假資料裡在等 10 秒的，到期時頁面會自己再拿一次整包，撥 91 秒一定碰到：把到期往後推 10 分鐘，倒數照樣每秒跑（到期那次下一段驗）。
    // 通知那條線連上時也會再拿一次：先壓住，抓好下拉才放行、等它回來再撥，「內容沒變就不重畫」才驗得到。
    let release;
    const gate = new Promise((ok) => (release = ok));
    const packs = await openCounted(page, async (snap, nth) => {
      for (const x of snap.jobs.flatMap((j) => j.held ?? [])) if (Number.isFinite(x.until)) x.until += 600_000;
      if (nth > 1) await gate;
    });
    if (!(await waitReady(page))) return ['頁面沒畫完'];
    const asks = await reach(page, () => packs.asked >= 2);
    const read = () => page.$$eval('#board [data-ago]', (els) => els.map((e) => [e.dataset.agoKind, Number(e.dataset.ago), e.textContent]));
    const before = await read();
    await page.evaluate(() => {
      window.__sel = document.querySelector('#board select[data-button="B35"]');
      window.__sel.focus();
    });
    release();
    if (!asks) return ['沒有再拿一次整包（通知那條線沒連上）'];
    if (!(await reach(page, () => packs.back >= 2))) return ['再拿一次的整包沒回來'];
    await page.waitForTimeout(500); // 回來之後頁面還要比對、決定重不重畫，幾毫秒的事；留半秒給機器忙時
    await page.clock.runFor(91_000);
    const after = await read();
    const bad = [];
    if (!before.length) bad.push('沒有一個帶時間的字');
    if (!after.some(([, , t], i) => t !== before[i]?.[2])) bad.push(`過了 91 秒字都沒變：${before.map((x) => x[2]).join('、')}`);
    const fx = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', 'normal.json'), 'utf8'));
    for (const [kind, from, text] of after) {
      const min = Math.floor((fx.now + 91_000 - from) / 60_000);
      const span = min < 60 ? `${min} 分鐘` : min < 1440 ? `${Math.floor(min / 60)} 小時` : `${Math.floor(min / 1440)} 天`;
      const want = kind === 'waited' ? `已等待 ${span}` : `${span}沒動`;
      if (text !== want) bad.push(`寫「${text}」，該是「${want}」`);
    }
    if (!(await page.evaluate(() => window.__sel.isConnected && document.activeElement === window.__sel))) bad.push('打開著的下拉被重畫洗掉了');
    return bad;
  });
  // 在等 10 秒的到期時，頁面自己再拿一次整包（到期再多等 1 秒才拿）：內容沒變就不重畫，打開著的下拉還在。
  // 假資料最早那筆剩 6 秒，往後推 10 秒：假時鐘平常也在走，不推的話，前面回得慢時還沒撥就到期了。
  // 撥 18 秒：第 17 秒才拿、只再撥 1 秒，回得再慢也撥不到「等 15 秒沒回算斷線」。
  await add(at('normal'), '到期自己再拿一次、內容沒變不重畫', async (page) => {
    const packs = await openCounted(page, async (snap) => {
      for (const x of snap.jobs.flatMap((j) => j.held ?? [])) if (Number.isFinite(x.until)) x.until += 10_000;
    });
    if (!(await waitReady(page))) return ['頁面沒畫完'];
    if (!(await reach(page, () => packs.asked >= 2))) return ['沒有再拿一次整包（通知那條線沒連上）'];
    if (!(await reach(page, () => packs.back >= 2))) return ['再拿一次的整包沒回來'];
    await page.waitForTimeout(500);
    await page.evaluate(() => {
      window.__sel = document.querySelector('#board select[data-button="B35"]');
      window.__sel.focus();
    });
    const had = packs.back;
    await page.clock.runFor(18_000);
    if (!(await reach(page, () => packs.back > had))) return ['到期了沒有自己再拿一次整包'];
    await page.waitForTimeout(500);
    return (await page.evaluate(() => window.__sel.isConnected && document.activeElement === window.__sel)) ? [] : ['打開著的下拉被重畫洗掉了'];
  });
  // 頁頂橫條裡跟時間有關的字也跟著走：資料沒變（連不上時一直連不上、系統提醒還是同一則）就不重畫，
  // 只靠每 30 秒換字。撥 91 秒：「（3 分鐘前）」→ 4 分鐘、「（30 分鐘前開始）」→ 31 分鐘，焦點在〔重新整理〕上不被搶走。
  for (const [f, sel, from, to] of [['offline', '[data-sys="stale"]', '（3 分鐘前）', '（4 分鐘前）'], ['trouble', '[data-sys="health"]', '（30 分鐘前開始）', '（31 分鐘前開始）']]) {
    await add(at(f), `橫條的時間字自己更新（${f}）`, async (page) => {
      // 通知那條線讓它一直停在連線中：連上時頁面會再拿一次整包，機器忙、那次還沒回來就撥 91 秒的話，
      // 等 15 秒沒回就算連不上的計時也一起被撥過，頁面以為斷線、重畫橫條，焦點就掉了（不是換字造成的）。
      await page.route('**/api/events*', () => {});
      await page.clock.install();
      await page.reload({ waitUntil: 'load' });
      if (!(await waitReady(page))) return ['頁面沒畫完'];
      const read = () => page.textContent(sel).catch(() => null);
      const before = await read();
      if (!before?.includes(from)) return [`剛打開該有「${from}」，畫面是「${before}」`];
      await page.evaluate((s) => {
        window.__btn = document.querySelector(`#sys ${s} button`);
        window.__btn?.focus();
      }, sel);
      await page.clock.runFor(91_000);
      const after = await read();
      const bad = [];
      if (!after?.includes(to)) bad.push(`過了 91 秒該有「${to}」，畫面是「${after}」`);
      if (!(await page.evaluate(() => !window.__btn || (window.__btn.isConnected && document.activeElement === window.__btn)))) bad.push('焦點在橫條的按鈕上，換字時被洗掉了');
      return bad;
    }, f === 'offline' ? { expectNet: true } : undefined);
  }
  // PR 號點了開新分頁到 GitHub；不是 GitHub 的網址照舊是純字。
  await add(at('normal'), 'PR 號是連結', async (page) => {
    await page.route('**/api/home*', async (route) => {
      const res = await refetch(route);
      if (!res) return;
      const snap = await res.json();
      snap.jobs.find((j) => j.id === 421).pr = { number: 9, url: 'https://evil.example/https://github.com/', state: 'checking' };
      await route.fulfill({ response: res, json: snap });
    });
    await page.reload({ waitUntil: 'load' });
    await waitReady(page);
    const got = await page.$$eval('#board .pr', (els) => els.map((e) => ({ tag: e.tagName, href: e.getAttribute('href'), to: e.target, rel: e.rel, job: e.closest('[data-job]').dataset.job })));
    const bad = [];
    const odd = got.find((g) => g.job === '421');
    if (odd?.tag !== 'SPAN') bad.push(`不是 GitHub 的網址畫成 ${odd?.tag}`);
    const links = got.filter((g) => g.job !== '421');
    if (!links.length) bad.push('一個 PR 連結都沒有');
    for (const l of links) if (l.tag !== 'A' || !l.href?.startsWith('https://github.com/') || l.to !== '_blank' || !l.rel?.includes('noopener')) bad.push(`#${l.job} 的 PR 號是 ${JSON.stringify(l)}`);
    return bad;
  });
  // 沒有題目在等時，面板的背景是第一題自己的（每一題各帶背景，摘要不再有）。
  await add(at('normal'), '選一個的背景跟著題目', async (page) => {
    const fx = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', 'normal.json'), 'utf8'));
    const ctx = fx.snapshot.jobs.find((j) => j.id === 413).you.detail.questions[0].context;
    if (typeof ctx !== 'string') return ['假資料 413 第一題沒有背景'];
    await page.click('#board [data-job="413"] button[data-button="B10"]');
    if (!(await panelLoaded(page, 'job:413'))) return ['413 的面板沒打開'];
    return (await page.textContent('#panel')).includes(ctx) ? [] : ['413 面板沒寫第一題的背景'];
  });
  // 第一題在等 10 秒、check 指到第二題：總表那列與面板都要畫第二題的題目與選項、不留第一題的背景，送出的題號與選項是同一題。
  for (const where of ['總表', '面板']) {
    await add(at('normal'), `第一題在等時畫第二題（${where}）`, async (page) => {
      let want = null;
      await page.route('**/api/home*', async (route) => {
        const res = await refetch(route);
        if (!res) return;
        const snap = await res.json();
        const job = snap.jobs.find((j) => j.id === 413);
        const [first, second] = job.you.detail.questions;
        want = { id: second.id, text: second.text, notes: first.context, keys: second.options.map((o) => o.key) };
        job.held = [{ ...job.held[0], question: first.id, input: { key: first.options[0].key } }];
        job.buttons.B12.check = { question: second.id, text: second.text };
        job.buttons.B13.check = { question: second.id };
        await route.fulfill({ response: res, json: snap });
      });
      await page.reload({ waitUntil: 'load' });
      const root = where === '總表' ? '#board [data-job="413"]' : '#panel';
      if (where === '面板') {
        await page.click('#board [data-job="413"] button[data-button="B10"]');
        if (!(await panelLoaded(page, 'job:413'))) return ['413 的面板沒打開'];
      }
      if (!(await appear(page, `${root} button[data-button="B12"]`))) return [`${where}沒有選項按鈕`];
      const bad = [];
      const keys = await page.$$eval(`${root} button[data-button="B12"]`, (els) => els.map((e) => e.dataset.option));
      if (keys.join() !== want.keys.join()) bad.push(`選項是 ${keys.join()}，第二題的是 ${want.keys.join()}`);
      if (!(await page.textContent(root)).includes(want.text)) bad.push(`沒寫第二題的題目「${want.text}」`);
      if (typeof want.notes !== 'string') return ['假資料 413 第一題沒有背景，這項比不出來'];
      if ((await page.textContent(root)).includes(want.notes)) bad.push('題目是第二題，背景還寫第一題的');
      const sent = page.waitForRequest('**/api/press**', { timeout: 3000 }).then((r) => r.postDataJSON(), () => null);
      await page.click(`${root} button[data-button="B12"] >> nth=0`);
      const body = await sent;
      if (body?.check?.question !== want.id || !want.keys.includes(body?.input?.key)) bad.push(`送出第 ${body?.check?.question} 題、選項 ${body?.input?.key}`);
      // 假回應是三題都選了、都在等：對話的提示要跟著換，不能還寫「還沒選」。
      if (where === '面板') {
        await page.click('#panel [data-tab="chat"]');
        const hint = await page.waitForFunction(() => document.querySelector('#panel textarea[data-draft]')?.placeholder.includes('選擇送出後一併提供'), null, { timeout: 3000 }).then(() => true, () => false);
        if (!hint) bad.push(`都選了之後對話提示寫「${await page.getAttribute('#panel textarea[data-draft]', 'placeholder').catch(() => null)}」`);
      }
      return bad;
    });
  }
  // 兩題選了在等 10 秒（normal 的 413）：總表那列與面板各兩行「你選了「X」（題目），N 秒後送出」接〔復原〕，
  // 兩顆各指自己那筆（data-item 不同、送出的 input.held 是那筆）；按鈕清單拿掉 B74 時只剩字、沒有鈕。
  for (const where of ['總表', '面板']) {
    for (const undo of [true, false]) {
      await add(at('normal'), `選了在等的題目有〔復原〕（${where}${undo ? '' : '，清單沒有 B74'}）`, async (page) => {
        if (!undo) {
          await page.route('**/api/home*', async (route) => {
            const res = await refetch(route);
            if (!res) return;
            const snap = await res.json();
            delete snap.jobs.find((j) => j.id === 413).buttons.B74;
            await route.fulfill({ response: res, json: snap });
          });
          await page.reload({ waitUntil: 'load' });
        }
        const fx = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', 'normal.json'), 'utf8'));
        const job = fx.snapshot.jobs.find((j) => j.id === 413);
        const want = job.held.filter((x) => x.action === 'question_answer').sort((a, b) => a.until - b.until).map((x) => {
          const q = job.you.detail.questions.find((t) => t.id === x.question);
          return { id: String(x.id), text: `已選擇「${q.options.find((o) => o.key === x.input.key).text}」（${q.text}），` };
        });
        if (want.length !== 2) return [`假資料 413 該有兩筆選了在等的題目，有 ${want.length} 筆`];
        const root = where === '總表' ? '#board [data-job="413"]' : '#panel';
        if (where === '面板') {
          await page.click('#board [data-job="413"] button[data-button="B10"]');
          if (!(await panelLoaded(page, 'job:413'))) return ['413 的面板沒打開'];
        }
        if (!(await appear(page, `${root} [data-held-id]`))) return [`${where}沒有「已選擇…」那行`];
        const got = await page.$$eval(`${root} [data-held-id]`, (els) => els.map((e) => ({
          id: e.dataset.heldId, text: e.textContent, left: e.querySelector('[data-held="answer"]')?.textContent ?? null,
          item: e.querySelector('button[data-button="B74"]')?.dataset.item ?? null,
        })));
        const bad = [];
        if (got.map((g) => g.id).join() !== want.map((w) => w.id).join()) bad.push(`${where}畫了 [${got.map((g) => g.id)}] 這幾筆，該是 [${want.map((w) => w.id)}]`);
        for (const [i, w] of want.entries()) {
          const g = got[i];
          if (!g) continue;
          if (!g.text.startsWith(w.text)) bad.push(`${where}第 ${i + 1} 行寫「${g.text}」，開頭該是「${w.text}」`);
          if (!/^(\d+ 秒後送出|送出中)$/.test(g.left ?? '')) bad.push(`${where}第 ${i + 1} 行倒數字是「${g.left}」`);
          const item = undo ? `413-undo-${w.id}` : null;
          if (g.item !== item) bad.push(`${where}第 ${i + 1} 行的〔復原〕是 ${g.item}，該是 ${item}`);
        }
        if (!undo || bad.length) return bad;
        // 按第二顆：送的是 B74、指第二筆（不是第一筆）。
        const sent = page.waitForRequest('**/api/press**', { timeout: 3000 }).then((r) => r.postDataJSON(), () => null);
        await page.click(`${root} button[data-item="413-undo-${want[1].id}"]`);
        const body = await sent;
        if (body?.button !== 'B74' || body?.input?.held !== Number(want[1].id)) bad.push(`按第二行〔復原〕送出 ${JSON.stringify({ button: body?.button, input: body?.input })}`);
        return bad;
      });
    }
  }
  // 第 12 件：看 AI 回覆那張卡：討論與量測同一張，標題、四顆按鈕、輸入框提示、下面那句的字不同；兩種都看得到交代。
  for (const [f, id, want] of [
    ['review', 460, { says: 'AI 看法', about: '決定下一季做不做。舊的討論在 /home/me/notes/搜尋/。', btns: ['結束討論', '回覆', '暫停', '放棄', '稍後提醒'], box: '請輸入問題或不同意見，再按〔回覆〕', note: '〔結束討論〕需按兩次確認；AI 會撰寫結論並結束工作，如需繼續討論請另建工作。' }],
    ['from-store', null, { says: 'AI 說明', about: '量三次取中位數，用正式環境的書目。', btns: ['確認完成', '退回重做', '暫停', '放棄', '稍後提醒'], box: '請說明需修改之處，再按〔退回重做〕', note: '〔確認完成〕需按兩次確認；AI 會撰寫結論並結束工作，如需再修改請另建工作。' }],
  ]) {
    await add(at(f), `檢視 AI 回覆 ${f}`, async (page) => {
      const n = id ?? await page.evaluate(() => [...document.querySelectorAll('#board [data-job]')].find((e) => e.querySelector('button[data-button="B10"]')?.textContent === '檢視 AI 回覆')?.dataset.job);
      if (!n || !(await openJob(page, n))) return [`${f} 看 AI 回覆那件的面板沒打開`];
      const got = await page.evaluate(() => {
        const text = (s) => [...document.querySelectorAll(s)].map((e) => e.textContent);
        const kv = Object.fromEntries([...document.querySelectorAll('#panel .kv')].map((e) => [e.querySelector('.k')?.textContent, e.querySelector('.v')?.textContent]));
        return { kv, btns: text('#panel .pf button[data-button]'), box: document.querySelector('#panel .pf textarea')?.placeholder, notes: text('#panel .pf .foot-note') };
      });
      const bad = [];
      if (!got.kv[want.says]?.trim()) bad.push(`沒有「${want.says}」那列，有 [${Object.keys(got.kv)}]`);
      if (got.kv['工作說明'] !== want.about) bad.push(`交代寫「${got.kv['工作說明']}」`);
      if (String(got.btns) !== String(want.btns)) bad.push(`按鈕是 [${got.btns}]`);
      if (got.box !== want.box) bad.push(`輸入框提示是「${got.box}」`);
      // 第二句由 dropNotes 寫：從剩事來的那件也靠它說剩事會一起記成不用做（各種卡寫什麼由 panels.test 守）。
      // 討論的這一版有題時，第一句後面接「此版本尚有 N 題未送出…」（work-opinion.js 的 opinionNote），所以比開頭。
      for (const note of [want.note, '放棄需填寫原因，並按兩次確認。']) if (!got.notes.some((n) => n.startsWith(note))) bad.push(`下面沒寫「${note}」，有 [${got.notes}]`);
      return bad;
    });
  }
  // 還沒到日子的工作：點開看得到交代與等到哪天。
  await add(at('from-store'), '等日子看得到交代', async (page) => {
    const n = await page.evaluate(() => [...document.querySelectorAll('#board [data-job]')].find((e) => e.textContent.includes('分享連結加上到期日'))?.dataset.job);
    if (!n || !(await openJob(page, n))) return ['等日子那件的面板沒打開'];
    const kv = await page.evaluate(() => Object.fromEntries([...document.querySelectorAll('#panel .kv')].map((e) => [e.querySelector('.k')?.textContent, e.querySelector('.v')?.textContent])));
    return kv['工作說明'] === '等會員頁上線後再做，免得兩邊一起改到分享那段。' && kv['等待事項'] ? [] : [`摘要是 ${JSON.stringify(kv)}`];
  });
  // 第 13 件：回報全文的欄名是「出自」。
  await add(at('normal'), '回報全文欄名', async (page) => {
    await page.click('#side [data-entry="reports"]');
    await page.click('#panel [data-row="reports:31"] [data-item="31-full"]');
    if (!(await panelLoaded(page, 'report:31'))) return ['回報 31 的全文沒打開'];
    const ks = await page.$$eval('#panel .kv .k', (els) => els.map((e) => e.textContent));
    return ks.includes('出自') && !ks.includes('誰寫的') ? [] : [`回報全文的欄名是 [${ks}]`];
  });
  // 第 14 件：有進度格與沒進度格的卡，目標下拉右邊界跟第二行右邊界的距離一樣（下拉對齊）。
  await add(at('normal'), '目標下拉對齊', async (page) => {
    const got = await page.$$eval('#board .row .l2', (els) => els.map((l2) => {
      const sel = l2.querySelector(':scope > select[data-button="B35"]');
      if (!sel) return null;
      const pg = l2.querySelector(':scope > .pg');
      return { gap: Math.round(l2.getBoundingClientRect().right - sel.getBoundingClientRect().right), empty: !!pg && pg.getAttribute('aria-hidden') === 'true' };
    }).filter(Boolean));
    const empties = got.filter((g) => g.empty);
    const full = got.filter((g) => !g.empty);
    if (!empties.length || !full.length) return [`有進度格 ${full.length} 張、沒進度格 ${empties.length} 張，兩種都要有才驗得到`];
    const gaps = got.map((g) => g.gap);
    return Math.max(...gaps) - Math.min(...gaps) <= 1 ? [] : [`目標下拉右邊界離第二行右邊 ${[...new Set(gaps)].join('、')}px，沒對齊`];
  });
  // 第 15 件：放棄清單裡併進別件那件按〔看那件〕：標題寫那件現在的組名，不寫「放棄 ›」。
  await add(at('normal'), '看那件的標題', async (page) => {
    await page.click('#side [data-entry="dropped"]');
    await page.click('#panel [data-item="448-into"]');
    if (!(await panelLoaded(page, 'job:418'))) return ['〔看那件〕沒打開 418'];
    const t = await page.textContent('#panel-title');
    return t.startsWith('放棄') ? [`標題寫「${t}」`] : [];
  });
  // 方向確認與小修的〔開始〕：按下去記成同意的是方向全文，卡上就要一字不少看得到那一份，不能只有短句。
  // 三件各是 AI 常用的一種寫法（標題加空行、每行一段、條列），期望的字從假資料原文算。
  for (const [f, id, kind, okText] of [['normal', 470, 'confirm_start', '開始'], ['trouble', 451, 'confirm_direction', '確認方向，製作示意圖'], ['wrap-up', 612, 'confirm_start', '開始']]) {
    await add(at(f), `方向全文看得到（#${id}）`, async (page) => {
      const raw = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', 'panels', `${f}.json`), 'utf8')).jobs?.[id]?.direction?.text;
      if (!raw?.includes('替你決定的')) return [`${f} 的面板假資料 #${id} 沒有寫「替你決定的」的方向全文`];
      const plain = raw.split('\n').map((l) => l.replace(/^\s*(#{1,6}|-|\d+\.)\s+/, '')).join('').replaceAll('**', '').replace(/[`\s]/g, '');
      const bad = [];
      for (const width of WIDTHS) {
        await page.goto(at(f), { waitUntil: 'load' });
        await page.setViewportSize({ width, height: HEIGHT });
        if (!(await waitReady(page))) return [...bad, `寬 ${width} 頁面沒畫完`];
        // 612 只在「收尾」那塊看得到。
        await page.click(`${f === 'wrap-up' ? '#wrap' : '#board'} [data-job="${id}"] button[data-button="B10"]`);
        if (!(await panelLoaded(page, `job:${id}`))) return [...bad, `寬 ${width} #${id} 的面板沒打開`];
        const got = await page.evaluate(() => {
          const kvs = [...document.querySelectorAll('#panel .kv')];
          const full = kvs.find((e) => e.querySelector('.k')?.textContent === '方向全文')?.querySelector('.v');
          const md = full?.querySelector('.md');
          const gap = (a, b) => ({ gap: b.getBoundingClientRect().top - a.getBoundingClientRect().bottom, at: b.textContent.slice(0, 12) });
          const next = (els) => els.slice(1).map((e, n) => gap(els[n], e));
          return {
            keys: kvs.map((e) => e.querySelector('.k')?.textContent),
            text: full?.textContent ?? null,
            gaps: md ? [...next([...md.children]), ...[...md.querySelectorAll('ul,ol')].flatMap((l) => next([...l.children]))] : [],
            ok: document.querySelector('#panel .pf button[data-button="B57"]')?.textContent ?? null,
          };
        });
        const where = `寬 ${width} #${id}`;
        if (got.text === null) { bad.push(`${where} 沒有「方向全文」那格，有的是 ${got.keys.join('、')}`); continue; }
        if (got.text.replace(/\s/g, '') !== plain) bad.push(`${where} 的方向全文跟原文不一樣：畫面「${got.text}」`);
        if (got.text.includes('**')) bad.push(`${where} 的方向全文看得到星號`);
        const shorts = ['需求', '預期結果', '不包含', '執行方式'].filter((k) => got.keys.includes(k));
        if (shorts.length) bad.push(`${where} 有全文還畫四句短句：${shorts.join('、')}`);
        if (kind === 'confirm_start' && !got.keys.includes('完成條件')) bad.push(`${where} 少了「完成條件」那格`);
        if (got.gaps.length < 4) bad.push(`${where} 只量到 ${got.gaps.length} 個段距，該有好幾段`);
        for (const g of got.gaps) if (g.gap < 7.5) bad.push(`${where}「${g.at}」那段跟上一段只空 ${g.gap.toFixed(1)}px，至少要 8`);
        if (got.ok !== okText) bad.push(`${where} 那顆寫「${got.ok}」，該是「${okText}」`);
        await shot(page, `direction-${id}-${width}`);
      }
      return bad;
    });
  }
  // 推上去前看一眼（#473）：卡上看得到改了哪些檔、留意的行、前 40 行；〔檢視全文〕切到整份；面板上的改動不是最新那份時兩顆都按不下去。
  await add(at('normal'), '推送前確認', async (page) => {
    const ci = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', 'panels', 'normal.json'), 'utf8')).jobs[473].ci_files;
    const bad = [];
    const foot = (code) => `#panel .pf button[data-button="${code}"]`;
    for (const width of WIDTHS) {
      await page.setViewportSize({ width, height: HEIGHT });
      await page.goto(at('normal'), { waitUntil: 'load' });
      if (!(await waitReady(page)) || !(await openJob(page, 473))) return [...bad, `寬 ${width} 473 的面板沒打開`];
      const text = await page.textContent('#panel .pb');
      for (const want of [...ci.files.map((f) => f.path), ...ci.hot.map((x) => x.text), '未列出不代表安全']) if (!text.includes(want)) bad.push(`寬 ${width} 卡上看不到「${want}」`);
      const lines = () => page.$$eval('#panel .cidiff > div', (els) => els.map((e) => e.textContent));
      const head = await lines();
      if (head.length !== 40) bad.push(`寬 ${width} 卡上放了 ${head.length} 行改動，該是 40`);
      await shot(page, `ci-files-${width}`);
      await page.click('#panel [data-more="ci"]');
      if (!(await appear(page, '#panel [data-tab="ci"][aria-selected="true"]'))) { bad.push(`寬 ${width} 按〔檢視全文〕沒切到「變更全文」`); continue; }
      const all = await lines();
      const changed = ci.diff.split('\n').filter((l) => /^[+-](?![+-]{2} )/.test(l));
      for (const l of changed) if (!all.includes(l)) bad.push(`寬 ${width}「變更全文」少了「${l}」`);
      if (!(await page.$(`${foot('B73')}:not([disabled])`)) || !(await page.$(`${foot('B77')}:not([disabled])`))) bad.push(`寬 ${width} 看得到全文時〔確認並推送〕〔退回修改〕該按得下去`);
      await shot(page, `ci-files-full-${width}`);
    }
    // 整包已經是新的那份、面板抓回來的還是舊的。
    await page.route('**/api/panel?*', async (r) => {
      const res = await refetch(r);
      if (!res) return;
      const body = await res.json();
      body.panel.ci_files.sha = '舊的那份';
      await r.fulfill({ response: res, json: body });
    });
    await page.goto(at('normal'), { waitUntil: 'load' });
    if (!(await waitReady(page)) || !(await openJob(page, 473))) return [...bad, '473 的面板沒打開（舊的那份）'];
    for (const code of ['B73', 'B77']) if (!(await page.$(`${foot(code)}[disabled]`))) bad.push(`面板上是舊的改動，${code} 還按得下去`);
    if (!(await page.textContent('#panel .pf')).includes('內容更新中')) bad.push('按不下去時沒寫為什麼');
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    // 全文放不下、後面夾二進位檔：全文裡沒有那一行，只有檔案清單標了 `binary`，卡上照樣要提醒。
    await page.route('**/api/panel?*', async (r) => {
      const res = await refetch(r);
      if (!res) return;
      const body = await res.json();
      body.panel.ci_files.files.push({ path: '.github/z.bin', what: 'added', add: 0, del: 0, binary: true });
      Object.assign(body.panel.ci_files, { hot: [], hot_more: 0, cut_lines: 1800 });
      await r.fulfill({ response: res, json: body });
    });
    await page.goto(at('normal'), { waitUntil: 'load' });
    if (!(await waitReady(page)) || !(await openJob(page, 473))) return [...bad, '473 的面板沒打開（放不下的那份）'];
    const said = await page.textContent('#panel .cihot');
    for (const want of ['含非文字檔案，無法顯示與比對內容', '可顯示的部分未找到']) if (!said.includes(want)) bad.push(`全文放不下、有二進位檔時卡上看不到「${want}」`);
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    return bad;
  });
  // 第 16 件：〔送出意見〕送出後切到對話分頁，最後一則是剛送的字。
  await add(at('normal'), '送意見後看得到', async (page) => {
    await page.click('#board [data-job="414"] button[data-button="B10"]');
    if (!(await panelLoaded(page, 'job:414'))) return ['414 的面板沒打開'];
    const text = '手機版的分享按鈕放大一點';
    await page.fill('#panel [data-draft="mockup:414"]', text);
    await page.click('#panel .pf button[data-button="B18"]');
    if (!(await appear(page, '#panel [data-tab="chat"][aria-selected="true"]'))) return ['送意見後沒切到對話分頁'];
    const last = await page.evaluate(() => [...document.querySelectorAll('#panel .pb .xi, #panel .pb .msg, #panel .pb li')].at(-1)?.textContent ?? document.querySelector('#panel .pb')?.textContent ?? '');
    return last.includes(text) ? [] : [`對話分頁最後一則是「${last.slice(0, 60)}」`];
  });
  // 第 17 件：規劃中改目標的字冒出〔存〕，〔刪掉〕跟輸入框同一行。
  await add(at('planning'), '目標那行留存的位置', async (page) => {
    const row = '[data-sum="mode"] [data-goal="1"]';
    if (!(await appear(page, `${row} input`, 2000))) return ['規劃中找不到目標 1 的輸入框'];
    const delX = () => page.evaluate((r) => [...document.querySelectorAll(`${r} button`)].find((b) => b.textContent.includes('刪掉'))?.getBoundingClientRect().left ?? null, row);
    const before = await delX();
    await page.fill(`${row} input`, '找書：新版搜尋週五上正式站');
    const after = await delX();
    if (before === null || after === null || Math.abs(before - after) > 1) return [`改字冒出〔存〕後〔刪掉〕從 ${before} 跳到 ${after}`];
    const got = await page.evaluate((r) => {
      const el = document.querySelector(r);
      const box = el.querySelector('input').getBoundingClientRect();
      const btns = [...el.querySelectorAll('button')].filter((b) => !b.hidden).map((b) => ({ t: b.textContent, top: b.getBoundingClientRect().top, h: b.getBoundingClientRect().height }));
      return { inputMid: box.top + box.height / 2, btns };
    }, row);
    const save = got.btns.find((b) => b.t === '存');
    const del = got.btns.find((b) => b.t.includes('刪掉'));
    if (!save || !del) return [`改字後按鈕是 [${got.btns.map((b) => b.t)}]，該有〔存〕〔刪掉〕`];
    return Math.abs(del.top + del.h / 2 - got.inputMid) <= 4 ? [] : ['改字後〔刪掉〕不在輸入框那一行'];
  });

  // 第 18 件：面板裡最後一張卡（檢討與試行清單的試行規則）四邊框都在，按了〔打開，開始擋〕多一行字也一樣。
  await add(at('normal'), '面板最後一張卡的底邊', async (page) => {
    await page.click('#side [data-entry="checks"]');
    if (!(await appear(page, '#panel [data-row="checks:62"]', 2000))) return ['檢討與試行清單裡沒有試行規則 62'];
    await page.click('#panel [data-row="checks:62"] button:has-text("打開，開始擋")');
    await appear(page, '#panel [data-row="checks:62"] .res.ok', 3000);
    const got = await page.evaluate(() => {
      const pb = document.querySelector('#panel .pb');
      const last = [...pb.querySelectorAll('.card')].at(-1);
      return { border: parseFloat(getComputedStyle(last).borderBottomWidth), inside: last.getBoundingClientRect().bottom <= pb.getBoundingClientRect().bottom, id: last.dataset.row };
    });
    const bad = [];
    if (got.id !== 'checks:62') bad.push(`最後一張卡是 ${got.id}，該是 checks:62`);
    if (!(got.border > 0)) bad.push('最後一張卡沒有下框線');
    if (!got.inside) bad.push('最後一張卡的底邊超出面板內容區');
    return bad;
  });

  // 第 19 件：檢查結果分頁。有沒過的那件結論紅字、底下沒有〔合併〕；零個測試停下的黃字、不寫「沒有紅的」；
  // 第二次不穩停下的「不穩」說明寫已停下、不寫照樣算過；跳過變多的亮「比上次多」，摘要「檢查」那格多一行黃字。每件截一張。
  const testsTab = async (page, f, id) => {
    await page.click(`#board [data-job="${id}"] button[data-button="B10"]`);
    if (!(await panelLoaded(page, `job:${id}`))) return `${f} ${id} 的面板沒打開`;
    if (!(await page.$('#panel [data-tab="tests"]'))) return `${f} ${id} 的面板沒有「檢查結果」分頁`;
    await page.click('#panel [data-tab="tests"]');
    if (!(await appear(page, '#panel .pb .tr-head', 2000))) return `${f} ${id} 的檢查結果分頁沒畫出結論`;
    return null;
  };
  const readTests = (page) => page.evaluate(() => {
    const big = document.querySelector('#panel .pb .tr-big');
    const sec = (k) => document.querySelector(`#panel .pb [data-tests="${k}"]`);
    return {
      big: big?.textContent ?? null, cls: big?.className ?? '', color: big ? getComputedStyle(big).color : null,
      flaky: sec('flaky')?.textContent ?? '', skipped: sec('skipped')?.textContent ?? '',
      flag: !!sec('skipped')?.querySelector('.tr-flag'),
      foot: [...document.querySelectorAll('#panel .pf [data-button]')].map((b) => b.textContent),
    };
  });
  const color = (page, v) => page.evaluate((name) => {
    const el = document.createElement('span');
    el.style.color = `var(${name})`;
    document.body.append(el);
    const c = getComputedStyle(el).color;
    el.remove();
    return c;
  }, v);
  await add(at('trouble'), '檢查結果：有沒過', async (page) => {
    const miss = await testsTab(page, 'trouble', 453);
    if (miss) return [miss];
    const got = await readTests(page);
    const bad = [];
    if (got.big !== '2 個未通過') bad.push(`結論寫「${got.big}」，該是「2 個未通過」`);
    if (got.color !== (await color(page, '--stuck'))) bad.push(`結論顏色 ${got.color}，該是紅字`);
    if (got.foot.some((t) => t.includes('合併'))) bad.push(`有沒過的測試，底下卻有〔${got.foot.find((t) => t.includes('合併'))}〕`);
    await shot(page, 'tests-red');
    return bad;
  });
  await add(at('trouble'), '檢查結果：零個測試', async (page) => {
    const miss = await testsTab(page, 'trouble', 462);
    if (miss) return [miss];
    const got = await readTests(page);
    const bad = [];
    if (got.big !== '未執行任何測試') bad.push(`結論寫「${got.big}」，該是「未執行任何測試」`);
    if (got.color !== (await color(page, '--wait'))) bad.push(`結論顏色 ${got.color}，該是黃字`);
    if (await page.evaluate(() => document.querySelector('#panel .pb').textContent.includes('無未通過項目'))) bad.push('零個測試卻寫了「無未通過項目」');
    await shot(page, 'tests-zero');
    return bad;
  });
  await add(at('trouble'), '檢查結果：第二次不穩', async (page) => {
    const miss = await testsTab(page, 'trouble', 463);
    if (miss) return [miss];
    const got = await readTests(page);
    const bad = [];
    if (!got.flaky.includes('已停止並等待處理')) bad.push(`「不穩」那段沒寫已停下：「${got.flaky}」`);
    if (got.flaky.includes('本輪視為通過')) bad.push('停下了，「不穩」那段還寫照樣算過');
    if (got.color === (await color(page, '--done'))) bad.push('停下等你，結論卻是綠字');
    if (got.foot.some((t) => t.includes('合併'))) bad.push('停在檢查那格，底下卻有〔合併〕');
    if (!(await page.evaluate(() => document.querySelector('#panel .pb').textContent.includes('本次修改了檢查腳本')))) bad.push('改了檢查腳本那句沒出現');
    await shot(page, 'tests-flaky-stop');
    return bad;
  });
  await add(at('normal'), '檢查結果：跳過變多', async (page) => {
    await page.click('#board [data-job="416"] button[data-button="B10"]');
    if (!(await panelLoaded(page, 'job:416'))) return ['normal 416 的面板沒打開'];
    const note = await page.evaluate(() => [...document.querySelectorAll('#panel .kv')].find((k) => k.querySelector('.k')?.textContent === '測試')?.querySelector('.v')?.innerText ?? null);
    const bad = [];
    if (note !== '214 個，無未通過項目\n略過 1 個（較上次增加 1 個）：去背_大圖\n1 個不穩定（首次未通過，重新執行後通過）：去背_同時十張') bad.push(`摘要「測試」那格是「${note}」`);
    await shot(page, 'tests-summary');
    const miss = await testsTab(page, 'normal', 416);
    if (miss) return [...bad, miss];
    const got = await readTests(page);
    if (got.big !== '無未通過項目') bad.push(`結論寫「${got.big}」，該是「無未通過項目」`);
    if (!got.flag || !got.skipped.includes('較上次增加')) bad.push('跳過變多沒亮「較上次增加」');
    await shot(page, 'tests-skipped');
    return bad;
  });

  return { bad: runs.flatMap((r) => r.bad), consoleErrors: runs.flatMap((r) => r.consoleErrors), n: runs.length };
}

// ---- 試用後的修正（只在寬 1000）：每件一條，把那件的改法拿掉那條會紅；每條截一張圖 tryout-<英文短名>.png ----

// 截圖資料夾：跟 runFixtures 同一個（--out，沒給就 target/web-shots）。
const outDir = () => resolve(arg('--out') ?? join(REPO, 'target', 'web-shots'));
const shot = (page, name) => snap(page, { path: join(outDir(), `tryout-${name}.png`), fullPage: false });
// 左欄收成窄條時每項的兩個字（目標另外算：目標字的前兩個字）。照規格寫死一份，畫面那份在 side.js。
const SIDE_SHORT = { undecided: '未定', later: '延後', paused: '暫停', done: '完成', dropped: '放棄', notes: '記下', reports: '回報', digest: '整理', quiz: '考題', course: '課程', checks: '檢討', plan: '規劃', review: '回顧' };
// 總表〔檢視摘要〕在這八類改寫成點進去要做什麼（照規格寫死，畫面那份在 rows.js）。
const OPEN_SAY = { approve_plan: '檢視後核准', merge: '檢視後合併', mockup: '檢視示意圖', first_take: '檢視 AI 回覆', conclusion: '檢視結論', confirm_direction: '檢視後確認', confirm_start: '檢視後開始', scope: '檢視停止原因', ci_files: '檢視後推送' };
const GRANT_SAY = {
  plan: '你勾過「計畫審查通過後直接執行」：這件的計畫審過就動手，不等你核准。勾的時候已經交出來的那份照舊停下等你核准，退回重寫的那份才會自己過；核准過的完成條件有變會先停下給你看',
  merge: '你勾過「檢查通過後自動合併」：檢查都通過就自動合併，不再問你；你在〔對話〕說的話還沒有 AI 照做、或沒有人看過談定了沒時會先停下',
};
const OTHER_SAY = { gate_unknown: 'AI 正在等待核准，但未說明事項', after_cancelled: '前置工作已取消，是否仍要執行？' };
const NO_ASKS_SAY = 'AI 已停止，未說明原因；請開啟摘要查看進度';
// 停在每種關卡、AI 沒寫那句時列上寫的（格式說明 `asks` 那格；這裡另抄一份，畫面改錯才比得出來）。
const GATE_SAY = {
  confirm_direction: '方向已完成，等待確認', confirm_start: '修改內容已擬定，等待開始', scope: '超出小修範圍，已停止', ci_files: '修改了 GitHub 自動檢查設定，推送前需確認', mockup: '示意圖已完成，等待檢視', approve_plan: '計畫已完成，等待核准',
  first_take: 'AI 已回覆，等待檢視', conclusion: '結論已完成，等待檢視後確認', merge: '已完成，等待決定是否合併',
};
const JUST_STARTED_SAY = '剛開始，AI 還沒回報在做什麼';
const BLUE = 'rgb(116, 173, 232)';
const boardCount = (page) => page.evaluate(() => document.querySelector('#board .bh > .n')?.textContent ?? null);
const onlyShown = (page) => page.evaluate(() => {
  const o = document.querySelector('#board .bh [data-only]');
  return o && !o.hidden && o.getClientRects().length > 0 ? o.textContent : null;
});
const flashed = (page, sel) => page.evaluate((s) => !!document.querySelector(s)?.classList.contains('flash'), sel);
const firstTwo = (t) => [...String(t ?? '').trim()].slice(0, 2).join('');
const openJob = async (page, id) => {
  await page.click(`#board [data-job="${id}"] button[data-button="B10"]`);
  return panelLoaded(page, `job:${id}`);
};

async function checkTryout(browser, srvUrl) {
  const at = (f) => `${srvUrl}?f=${f}`;
  const runs = [];
  const add = async (...a) => runs.push(await onePage(browser, ...a));
  const fxOf = {};
  for (const n of ['normal', 'review', 'unpaired', 'offline', 'trouble', 'many']) fxOf[n] = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', `${n}.json`), 'utf8')).snapshot;
  const N = fxOf.normal;
  const goalTotal = (s, id) => s.jobs.filter((j) => j.place === 'this_week' && j.goal === id).length;
  const goalDone = (s, id) => s.jobs.filter((j) => j.place === 'this_week' && j.goal === id && j.state === 'finished').length;
  const allCount = (s) => `${s.jobs.filter(onBoardJob).length} 件`;

  // 面板打開時左欄收成窄條：每個目標寫目標字前兩個字與「x／y」、圖示藏起來；其他項也是兩個字。
  await add(at('normal'), '窄條寫兩個字', async (page) => {
    if (!(await openJob(page, 412))) return ['412 的面板沒打開'];
    const got = await page.evaluate(() => {
      const seen = (el) => !!el && el.getClientRects().length > 0 && getComputedStyle(el).display !== 'none';
      return {
        rail: document.getElementById('lay').classList.contains('open'),
        goals: [...document.querySelectorAll('#side [data-goal]')].map((e) => ({ id: Number(e.dataset.goal), sh: seen(e.querySelector('.sh')) ? e.querySelector('.sh').textContent : null, st: seen(e.querySelector('.st')) ? e.querySelector('.st').textContent : null, ic: seen(e.querySelector('.ic')) })),
        ents: [...document.querySelectorAll('#side [data-entry]')].map((e) => ({ key: e.dataset.entry, sh: seen(e.querySelector('.sh')) ? e.querySelector('.sh').textContent : null, ic: seen(e.querySelector('.ic')) })),
      };
    });
    await shot(page, 'rail-shorts');
    const bad = [];
    if (!got.rail) bad.push('面板打開了左欄卻沒收成窄條');
    if (got.goals.length !== N.week.goals.length) bad.push(`窄條上目標 ${got.goals.length} 個，該是 ${N.week.goals.length} 個`);
    for (const g of N.week.goals) {
      const e = got.goals.find((x) => x.id === g.id);
      const st = `${goalDone(N, g.id)}／${goalTotal(N, g.id)}`;
      if (!e) continue;
      if (e.sh !== firstTwo(g.text)) bad.push(`目標 ${g.id} 窄條寫「${e.sh}」，該是目標字前兩個字「${firstTwo(g.text)}」`);
      if (e.st !== st) bad.push(`目標 ${g.id} 窄條件數寫「${e.st}」，該是「${st}」`);
      if (e.ic) bad.push(`目標 ${g.id} 窄條上圖示還看得到`);
    }
    if (got.ents.length < Object.keys(SIDE_SHORT).length) bad.push(`窄條只找到 ${got.ents.length} 項，該有 ${Object.keys(SIDE_SHORT).length} 項`);
    for (const e of got.ents) {
      if (e.sh !== SIDE_SHORT[e.key]) bad.push(`窄條「${e.key}」寫「${e.sh}」，該是「${SIDE_SHORT[e.key]}」`);
      if (e.ic) bad.push(`窄條「${e.key}」圖示還看得到`);
    }
    return bad;
  });

  // 點左欄目標：總表只看那個目標（件數＝那個目標的「共 y」），標題列寫「只看：…」，按 × 回全部；面板開著時在窄條點也一樣。
  await add(at('normal'), '點目標只看那個目標', async (page) => {
    const bad = [];
    const all = allCount(N);
    for (const g of N.week.goals) {
      await page.click(`#side button[data-goal="${g.id}"]`);
      const got = { n: await boardCount(page), only: await onlyShown(page), pressed: await page.getAttribute(`#side [data-goal="${g.id}"]`, 'aria-pressed') };
      if (g === N.week.goals[0]) await shot(page, 'goal-only');
      if (got.n !== `${goalTotal(N, g.id)} 件`) bad.push(`點目標 ${g.id} 後總表 ${got.n}，該是 ${goalTotal(N, g.id)} 件`);
      if (got.only !== `只看：${g.text}×`) bad.push(`點目標 ${g.id} 後標題列只看那格是「${got.only}」，該是「只看：${g.text}」加 ×`);
      if (got.pressed !== 'true') bad.push(`點目標 ${g.id} 後左欄那格沒標成按下`);
      await page.click('#board .bh [data-only] button.x[aria-label="不再只看"]');
      const back = { n: await boardCount(page), only: await onlyShown(page) };
      if (back.n !== all || back.only !== null) bad.push(`目標 ${g.id} 按 × 後總表 ${back.n}、只看那格「${back.only}」，該回到 ${all}、只看那格收起`);
    }
    // 窄條：開著面板點第一個目標，再點一次回全部。
    const g = N.week.goals.at(-1);
    if (!(await openJob(page, 412))) return [...bad, '412 的面板沒打開'];
    await page.click(`#side button[data-goal="${g.id}"]`);
    const rail = await boardCount(page);
    if (rail !== `${goalTotal(N, g.id)} 件`) bad.push(`窄條點目標 ${g.id} 後總表 ${rail}，該是 ${goalTotal(N, g.id)} 件`);
    await page.click(`#side button[data-goal="${g.id}"]`);
    if ((await boardCount(page)) !== all) bad.push(`窄條再點一次目標 ${g.id} 沒回到全部 ${all}`);
    return bad;
  });

  // 回顧中摘要行「還有 N 件沒選去處」點了總表只看那幾件。
  await add(at('review'), '回顧中點沒選去處', async (page) => {
    const R = fxOf.review;
    const want = R.jobs.filter((j) => j.place === 'this_week' && j.buttons && Object.hasOwn(j.buttons, 'B44') && j.review_pick == null).length;
    if (!want) return ['review 假資料沒有沒選去處的工作，這項沒驗到'];
    const link = '[data-sum="mode"] button[data-only-pick="unpicked"]';
    if (!(await appear(page, link, SLOW_MS))) return ['回顧中摘要行「還有 N 件沒選去處」不是按得動的'];
    await page.click(link);
    const got = { n: await boardCount(page), only: await onlyShown(page) };
    await shot(page, 'review-unpicked');
    const bad = [];
    if (got.n !== `${want} 件`) bad.push(`點沒選去處後總表 ${got.n}，該是 ${want} 件`);
    if (got.only !== '只看：還沒選去處×') bad.push(`點沒選去處後只看那格是「${got.only}」`);
    return bad;
  });

  // 依主線分組：組的順序照左欄本週目標順序（組裡工作掛的目標最前那個），都沒掛的排後面照名字；最後一組組頭沒有「N 件」。
  await add(at('normal'), '依主線組序照目標、最後一組沒有件', async (page) => {
    const goalAt = new Map(N.week.goals.map((g, i) => [g.id, i]));
    const groups = new Map();
    for (const j of N.jobs.filter((x) => onBoardJob(x) && x.state !== 'snoozed')) {
      const k = String(j.stream ?? j.project ?? '');
      groups.set(k, Math.min(groups.get(k) ?? Infinity, goalAt.get(j.goal) ?? Infinity));
    }
    const want = [...groups].sort(([a, ra], [b, rb]) => (ra === rb ? a.localeCompare(b, 'zh-Hant') : ra - rb)).map(([k]) => k);
    const byName = [...groups.keys()].sort((a, b) => a.localeCompare(b, 'zh-Hant'));
    await page.click('#board .seg button:has-text("依主線")');
    const got = await page.evaluate(() => ({
      keys: [...document.querySelectorAll('#groups [data-group^="stream:"]')].map((e) => e.dataset.group.slice(7)),
      tail: document.querySelector('#groups [data-group="tail"] .gh')?.textContent ?? null,
      last: [...document.querySelectorAll('#groups > [data-group]')].at(-1)?.dataset.group ?? null,
    }));
    await shot(page, 'stream-order');
    const bad = [];
    if (want.join() === byName.join()) bad.push('normal 的主線照目標排跟照名字排一樣，這項沒驗到（假資料要讓兩種排法不同）');
    if (got.keys.join('、') !== want.join('、')) bad.push(`依主線的組序是 [${got.keys.join('、')}]，照目標該是 [${want.join('、')}]`);
    if (got.tail === null || got.last !== 'tail') bad.push(`最後一組不是「新工作與稍後提醒」（最後是 ${got.last}）`);
    else if (got.tail.includes('件')) bad.push(`「新工作與稍後提醒」組頭寫「${got.tail}」，不該有「件」`);
    return bad;
  });

  // 子線前面的指揮線名字點得動：點了那件指揮線亮起來。
  await add(at('normal'), '點指揮線名字會亮', async (page) => {
    const child = N.jobs.find((j) => j.id === 431);
    const btn = `#board [data-job="431"] button.crumb[data-crumb-to="${child.parent.id}"]`;
    if (!(await appear(page, btn, SLOW_MS))) return ['431 列前面的指揮線名字不是按得動的'];
    await page.click(btn);
    const ok = await flashed(page, `#board [data-job="${child.parent.id}"]`);
    await shot(page, 'crumb-flash');
    return ok ? [] : [`點 431 前面的指揮線名字後 #${child.parent.id} 沒亮（沒有 .flash）`];
  });

  // 面板打開、總表變窄時，標題列右邊那組（分組、全部看過、全部攤開）一起換行，不會只掉一顆。
  await add(at('normal'), '工具列一起換行', async (page) => {
    if (!(await openJob(page, 412))) return ['412 的面板沒打開'];
    const got = await page.evaluate(() => {
      const bh = document.querySelector('#board .bh');
      const items = [...bh.querySelectorAll('.seg, button[data-button="B08"], button[data-button="B09"]')].filter((e) => e.getClientRects().length);
      return { tops: items.map((e) => ({ t: e.textContent.trim().slice(0, 8), top: Math.round(e.getBoundingClientRect().top) })), inBt: items.every((e) => e.closest('.bt')) };
    });
    await shot(page, 'toolbar-wrap');
    if (got.tops.length < 3) return [`標題列只找到 ${got.tops.length} 樣（分組、全部看過、全部攤開該都在）`];
    const tops = got.tops.map((x) => x.top);
    const bad = [];
    if (!got.inBt) bad.push('分組、全部看過、全部攤開沒有包在同一組 .bt 裡');
    if (Math.max(...tops) - Math.min(...tops) > 1) bad.push(`面板打開時標題列右邊那組上緣不一樣高：${got.tops.map((x) => `${x.t} ${x.top}`).join('、')}`);
    return bad;
  });

  // 計畫全文排版：標題、條列、表格、程式碼；三欄表格塞得進面板；連結、圖片、<script> 照原字，面板裡沒有 a、img、script。
  await add(at('normal'), '長文排版', async (page) => {
    if (!(await openJob(page, 412))) return ['412 的面板沒打開'];
    await page.click('#panel [data-tab="how"]'); // 表格、程式碼、連結都在計畫的做法那一半
    if (!(await appear(page, '#panel .pb .md', SLOW_MS))) return ['計畫全文沒有排版容器 .md'];
    const got = await page.evaluate(() => {
      const md = document.querySelector('#panel .pb .md');
      const pb = document.querySelector('#panel .pb');
      const cs = getComputedStyle(pb);
      const right = pb.getBoundingClientRect().right - parseFloat(cs.borderRightWidth) - parseFloat(cs.paddingRight) - (pb.offsetWidth - pb.clientWidth - parseFloat(cs.borderLeftWidth) - parseFloat(cs.borderRightWidth));
      const table = md.querySelector('.mdt > table');
      const ths = table ? [...table.querySelectorAll('tr:first-child th')] : [];
      return {
        head: !!md.querySelector('h1, h2, h3, h4, h5, h6'), list: !!md.querySelector('ul, ol'), table: !!table, pre: !!md.querySelector('pre'),
        cols: ths.length, lastRight: ths.length ? ths.at(-1).getBoundingClientRect().right : null, pbRight: right,
        a: document.querySelectorAll('#panel a').length, img: document.querySelectorAll('#panel img').length, script: document.querySelectorAll('#panel script').length,
        text: md.textContent, doc: !!document.querySelector('#panel .pb .doc'),
      };
    });
    await shot(page, 'plan-markdown');
    const bad = [];
    for (const [k, name] of [['head', '標題'], ['list', '條列'], ['table', '表格'], ['pre', '程式碼區塊']]) if (!got[k]) bad.push(`計畫全文沒有排出${name}`);
    if (got.doc) bad.push('計畫全文還是照原樣不排版的 .doc');
    if (got.cols !== 3) bad.push(`表格第一列 ${got.cols} 欄，假資料是三欄`);
    else if (got.lastRight > got.pbRight + 0.5) bad.push(`三欄表格最右欄右緣 ${Math.round(got.lastRight)} 超出面板內容右緣 ${Math.round(got.pbRight)}`);
    if (got.a || got.img || got.script) bad.push(`面板裡有 a ${got.a} 個、img ${got.img} 個、script ${got.script} 個，都該是 0`);
    for (const raw of ['[庫存 API](https://example.com/stock-api)', 'https://example.com/stock-api?v=2', '![草圖](https://example.com/sketch.png)', '<script>alert(1)</script>']) {
      if (!got.text.includes(raw)) bad.push(`計畫全文沒照原字出現「${raw}」`);
    }
    return bad;
  });

  // 真的資料（from-store）：停在關卡、AI 沒寫那句的（第 42 件，方向確認）寫那關的固定句，不寫「沒寫原因」；
  // 總表上每件讀得出來的都有〔⋯〕、點了攤開〔對話〕，讀不出來的沒有（控制程式照格式說明列 B36）。
  await add(at('from-store'), '真資料的關卡句與〔⋯〕', async (page) => {
    const fx = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', 'from-store.json'), 'utf8')).snapshot;
    const gate = fx.jobs.find((j) => j.id === 42);
    if (gate?.you?.kind !== 'confirm_direction' || gate.you.asks !== null) return [`from-store 第 42 件不是沒寫那句的方向確認：${JSON.stringify(gate?.you ?? null)}，重產情境了嗎`];
    const bad = [];
    const head = await page.textContent('#board [data-job="42"] .l1 .hd').catch(() => null);
    if (head !== GATE_SAY.confirm_direction) bad.push(`#42 標題寫「${head}」，該是「${GATE_SAY.confirm_direction}」`);
    const rows = await page.$$eval('#board [data-job]', (els) => els.map((e) => ({ id: Number(e.dataset.job), more: !!e.querySelector(':scope > div > .l1 [data-button="B36"]') })));
    const readable = new Set(fx.jobs.filter((j) => j.you?.kind !== 'unreadable').map((j) => j.id));
    const missing = rows.filter((r) => readable.has(r.id) && !r.more).map((r) => r.id);
    const extra = rows.filter((r) => !readable.has(r.id) && r.more).map((r) => r.id);
    if (!rows.some((r) => r.more)) bad.push('總表一件〔⋯〕都沒有');
    if (missing.length) bad.push(`總表 #${missing.join('、#')} 讀得出來卻沒有〔⋯〕`);
    if (extra.length) bad.push(`總表 #${extra.join('、#')} 無法讀取卻有〔⋯〕`);
    await page.click('#board [data-job="42"] .l1 [data-button="B36"]').catch(() => bad.push('#42 的〔⋯〕按不到'));
    if (!(await appear(page, '#board [data-job="42"] button:has-text("對話")', 2000))) bad.push('#42 按〔⋯〕沒攤開〔對話〕');
    // 面板「在問什麼」跟列上標題同一句。
    if (!(await openJob(page, 42))) return [...bad, '#42 的面板沒打開'];
    // 沒有方向全文的舊工作：照舊看得到四句短句那幾格。
    const old = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', 'panels', 'from-store.json'), 'utf8')).jobs?.['42'];
    if (!old || old.direction !== null) bad.push('from-store 面板第 42 件該是沒有方向全文的，重產情境了嗎');
    const keys = await page.$$eval('#panel .kv .k', (els) => els.map((e) => e.textContent));
    const gone = ['需求', '預期結果', '不包含', '執行方式'].filter((k) => !keys.includes(k));
    if (gone.length || keys.includes('方向全文')) bad.push(`#42 沒有方向全文，該照舊畫四句短句；現在的格子是 ${keys.join('、')}`);
    if (!(await page.textContent('#panel')).includes(`確認事項${GATE_SAY.confirm_direction}`)) bad.push(`#42 面板「確認事項」沒寫「${GATE_SAY.confirm_direction}」`);
    return bad;
  });

  // 停在合併那格、缺的只是你按〔合併〕（從真的資料檔組出來的）：寬 1000、500 都有〔合併〕〔送回修正〕、沒有〔放行重跑〕，
  // 按一下變〔確定合併？〕，說明講清楚送回去修之後要在哪裡按；停在合併但原因是別的那件照舊沒有〔合併〕。
  await add(at('from-store'), '缺你按合併的卡', async (page) => {
    const fx = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', 'from-store.json'), 'utf8')).snapshot;
    const stuck = fx.jobs.find((j) => j.state === 'failed' && j.buttons?.B24);
    const other = fx.jobs.find((j) => j.state === 'failed' && /被關掉/.test(j.you?.detail?.raw ?? ''));
    if (!stuck || !other) return ['from-store 找不到缺你按合併、或 PR 被關掉的那件，重產情境了嗎'];
    const bad = [];
    const foot = '#panel .pf';
    for (const width of WIDTHS) {
      const no = (s) => bad.push(`寬 ${width}：${s}`);
      await page.setViewportSize({ width, height: HEIGHT });
      await page.reload();
      if (!(await waitReady(page)) || !(await openJob(page, stuck.id))) return [...bad, `寬 ${width}：#${stuck.id} 的面板沒打開`];
      const merge = `${foot} button[data-button="B24"]`;
      if (!(await appear(page, `${merge}:not([disabled])`, 2000))) return [...bad, `寬 ${width}：#${stuck.id} 沒有按得動的〔合併〕`];
      const labels = await page.$$eval(`${foot} button[data-button]`, (els) => els.map((e) => e.textContent));
      if (labels.join('、') !== '合併、送回修正、暫停、放棄、稍後提醒') no(`底部按鈕是「${labels.join('、')}」`);
      const said = await page.textContent('#panel');
      if (said.includes('放行重跑')) no('面板上還有「放行重跑」');
      for (const s of ['才會送出；合併後無法復原', `先退回「${stuck.you.detail.send_back_to}」`, '按〔退回修改〕才會交給 AI']) if (!said.includes(s)) no(`說明少了「${s}」`);
      const hold = await page.getAttribute(`${foot} textarea`, 'placeholder');
      if (hold !== '請輸入修改說明，下一階段才會交給 AI') no(`輸入框提示寫「${hold}」`);
      const m = await measure(page);
      if (m.hscroll || m.findings.length) no(`橫向捲動 ${m.hscroll}、字級或對比 ${m.findings.map((f) => `${f.detail}：${f.label}`).join('；')}`);
      await shot(page, `merge-unpressed-${width}`);
      await page.click(merge);
      if (!(await page.waitForFunction((q) => document.querySelector(q)?.textContent === '確定合併？', merge, { timeout: 2000 }).then(() => true, () => false))) no(`按一下〔合併〕變成「${await page.textContent(merge)}」`);
      await page.reload();
      if (!(await waitReady(page)) || !(await openJob(page, other.id))) return [...bad, `寬 ${width}：#${other.id} 的面板沒打開`];
      if (await page.$(merge)) no('PR 被關掉的那件不該有〔合併〕');
      if (!(await page.$(`${foot} button[data-button="B21"]`))) no('PR 被關掉的那件少了〔放行重跑〕');
    }
    return bad;
  });

  // 核准計畫的卡片：做完看到什麼排前面、做法只剩一句；計畫分兩頁。沒有分隔行的照舊一頁，不說「你不用看」；
  // 核准過、條件又變了的每條標新的、沒變、拿掉。
  await add(at('normal'), '核准計畫先看做完有什麼', async (page) => {
    const bad = [];
    const card = () => page.evaluate(() => ({
      tabs: [...document.querySelectorAll('#panel [data-tab]')].map((e) => e.textContent),
      keys: [...document.querySelectorAll('#panel .pb .kv > .k')].map((e) => e.textContent),
      text: document.querySelector('#panel .pb').textContent,
      marks: [...document.querySelectorAll('#panel .crit .vd')].map((e) => `${e.textContent} ${e.nextElementSibling.textContent}`),
    }));
    const fits = async (where) => {
      const m = await measure(page);
      const over = await page.$eval('#panel .pb', (e) => e.scrollWidth - e.clientWidth);
      if (m.hscroll || over > 0 || m.findings.length) bad.push(`${where}：橫向捲動 ${m.hscroll}、面板多 ${over}px、${m.findings.map((f) => `${f.detail}：${f.label}`).join('；')}`);
    };
    const plans = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', 'panels', 'normal.json'), 'utf8')).jobs;
    for (const width of [1280, 390]) {
      await page.setViewportSize({ width, height: HEIGHT });
      await page.goto(at('normal'));
      if (!(await waitReady(page)) || !(await openJob(page, 412))) return [...bad, `寬 ${width}：412 的面板沒打開`];
      if (!(await appear(page, '#panel [data-tab="how"]', SLOW_MS))) return [...bad, `寬 ${width}：412 沒有〔實作方式〕那頁`];
      const got = await card();
      const want = ['確認事項', '預期結果', '完成條件', '不包含', '代為決定事項', '實作方式', '審查'];
      if (got.keys.filter((k) => want.includes(k)).join() !== want.join() || got.keys.includes('執行方式')) bad.push(`寬 ${width}：卡片的順序是 ${got.keys.join('、')}`);
      if (got.tabs.slice(0, 3).join() !== '摘要,預期結果,實作方式') bad.push(`寬 ${width}：分頁是 ${got.tabs.join('、')}`);
      await fits(`寬 ${width} 摘要`);
      await shot(page, `plan-card-${width}`);
      await page.click('#panel [data-tab="plan"]');
      if ((await page.textContent('#panel .pb')).includes('改哪些檔')) bad.push(`寬 ${width}：〔預期結果〕那頁混進做法`);
      await shot(page, `plan-what-${width}`);
      await page.click('#panel [data-tab="how"]');
      const gap = await page.evaluate(() => {
        const top = document.querySelector('#panel .how-top');
        const next = document.querySelector('#panel .pb .md > :first-child');
        return top && next ? next.getBoundingClientRect().top - top.getBoundingClientRect().bottom : null;
      });
      if (!(gap >= 12)) bad.push(`寬 ${width}：〔實作方式〕那頁開頭那句跟下面標題只隔 ${gap}px`);
      await fits(`寬 ${width}〔實作方式〕`);
      await shot(page, `plan-how-${width}`);

      await page.goto(at('normal'));
      if (!(await waitReady(page)) || !(await openJob(page, 431))) return [...bad, `寬 ${width}：431 的面板沒打開`];
      if (!(await appear(page, '#panel .crit', SLOW_MS))) return [...bad, `寬 ${width}：431 沒有完成條件`];
      const old = await card();
      if (!old.tabs.includes('計畫全文') || old.tabs.includes('實作方式') || !old.keys.includes('執行方式') || old.text.includes('無需檢視')) bad.push(`寬 ${width}：沒有分隔行的計畫不是照舊一頁：${old.tabs.join('、')}｜${old.keys.join('、')}`);
      if (!old.text.includes('按〔核准〕後將取代第 1 版')) bad.push(`寬 ${width}：條件變了沒寫會換掉第幾版`);
      const { items, replaces } = plans[431].criteria;
      const marks = [...items.map((it, i) => `${replaces.added.includes(i) ? '新增' : '未變更'} ${it.text}`), ...replaces.gone.map((t) => `已移除 ${t}`)];
      if (old.marks.join() !== marks.join()) bad.push(`寬 ${width}：每條的標示是 ${old.marks.join('、')}`);
      await fits(`寬 ${width} 條件變了`);
      await shot(page, `plan-changed-${width}`);
      await page.click('#panel [data-tab="plan"]');
      const flat = (t) => t.replace(/[#\s]/g, '');
      if (flat(await page.textContent('#panel .pb')) !== flat(plans[431].plan.text)) bad.push(`寬 ${width}：〔計畫全文〕少了字`);
    }
    return bad;
  });

  // 真的資料（from-store，控制程式從資料檔組出來的）：標題、計畫全文裡的 <script> 照原字出現在總表與面板，總表與面板裡沒有 script。
  await add(at('from-store'), '真資料照原字', async (page) => {
    const raw = '<script>alert(1)</script>';
    const fx = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', 'from-store.json'), 'utf8')).snapshot;
    const titled = fx.jobs.find((j) => typeof j.title === 'string' && j.title.includes(raw));
    const planned = fx.jobs.find((j) => j.title === '待辦清單加匯出指令');
    if (!titled || !planned) return ['from-store 找不到標題帶 <script> 的工作或「待辦清單加匯出指令」，重產情境了嗎'];
    const row = await page.evaluate((id) => document.querySelector(`#board [data-job="${id}"]`)?.textContent ?? null, titled.id);
    const bad = [];
    if (row === null) bad.push(`總表找不到工作 ${titled.id}`);
    else if (!row.includes(raw)) bad.push(`總表工作 ${titled.id} 沒照原字寫「${raw}」：${row.trim().slice(0, 80)}`);
    if (!(await openJob(page, planned.id))) return [...bad, `${planned.id} 的面板沒打開`];
    await page.click('#panel [data-tab="plan"]');
    if (!(await appear(page, '#panel .pb .md', SLOW_MS))) return [...bad, '計畫全文沒有排版容器 .md'];
    const got = await page.evaluate(() => ({
      text: document.querySelector('#panel .pb .md').textContent,
      script: document.querySelectorAll('#board script, #panel script').length,
    }));
    await shot(page, 'from-store-raw');
    if (!got.text.includes(raw)) bad.push(`計畫全文沒照原字出現「${raw}」`);
    if (got.script) bad.push(`總表與面板裡有 ${got.script} 個 script，該是 0`);
    return bad;
  });

  // 示意圖點縮圖：蓋滿視窗照原尺寸看（寬版那張能左右捲）、〔上一張〕換圖、點圖外面關掉、焦點回縮圖。
  await add(at('normal'), '示意圖照原尺寸', async (page) => {
    if (!(await openJob(page, 414))) return ['414 的面板沒打開'];
    await page.click('#panel [data-tab="mockup"]');
    const thumb = '#panel .thumb[data-zoom="2"]';
    if (!(await appear(page, thumb, SLOW_MS))) return ['414 示意圖分頁沒有第 3 張縮圖'];
    await page.click(thumb);
    if (!(await appear(page, 'dialog.zoom[open] img.full', SLOW_MS))) return ['點第 3 張縮圖沒打開放大的 dialog'];
    await page.waitForFunction(() => document.querySelector('dialog.zoom img.full')?.complete, null, { timeout: 3000 }).catch(() => {});
    const got = await page.evaluate(() => {
      const img = document.querySelector('dialog.zoom img.full');
      const zs = document.querySelector('dialog.zoom .zs');
      return { w: Math.round(img.getBoundingClientRect().width), nat: img.naturalWidth, sw: zs.scrollWidth, cw: zs.clientWidth, name: document.querySelector('dialog.zoom .zb .zt')?.textContent ?? '', count: document.querySelector('dialog.zoom .zb .n')?.textContent ?? '', modal: document.querySelector('dialog.zoom').matches(':modal') };
    });
    await shot(page, 'mockup-zoom');
    const bad = [];
    if (!got.modal) bad.push('放大圖不是蓋住整頁的 dialog（:modal）');
    if (!got.nat || got.w !== got.nat) bad.push(`放大圖寬 ${got.w}，原圖寬 ${got.nat}，該照原尺寸`);
    if (!(got.sw > got.cw)) bad.push(`寬 1400 的圖放大後捲動區 scrollWidth ${got.sw} 不大於 clientWidth ${got.cw}，左右捲不動`);
    if (got.count !== '3／3') bad.push(`放大圖頂端寫「${got.count}」，該是「3／3」`);
    await page.click('dialog.zoom [data-zoom-go="prev"]');
    const name2 = await page.textContent('dialog.zoom .zb .zt');
    if (name2 === got.name) bad.push(`按〔上一張〕圖名沒變（還是「${name2}」）`);
    const box = await page.locator('dialog.zoom .zs').boundingBox();
    await page.mouse.click(box.x + 4, box.y + 4);
    // dialog 的 close 事件是排進下一輪才發，等它拿掉（逾時就照下面寫還在）。
    await page.waitForFunction(() => !document.querySelector('dialog.zoom'), null, { timeout: SLOW_MS }).catch(() => {});
    const after = await page.evaluate(() => ({ dialog: !!document.querySelector('dialog.zoom'), focus: document.activeElement?.matches('#panel .thumb[data-zoom="2"]') ?? false }));
    if (after.dialog) bad.push('點放大圖外面的空白後 dialog 還在');
    if (!after.focus) bad.push('放大圖關掉後焦點沒回到第 3 張縮圖');
    return bad;
  });

  // 合併卡「改完的畫面」：手機在左、桌機在右、兩張都載得出來，點了照原尺寸放大；沒改到畫面的合併卡沒有這格。
  await add(at('normal'), '合併卡看得到完成畫面', async (page) => {
    const bad = [];
    for (const width of WIDTHS) {
      await page.setViewportSize({ width, height: HEIGHT });
      await page.goto(at('normal'));
      if (!(await waitReady(page)) || !(await openJob(page, 416))) return [...bad, `寬 ${width}：416 的面板沒打開`];
      if (!(await appear(page, '#panel .shots .thumb', SLOW_MS))) return [...bad, `寬 ${width}：合併卡沒有「完成畫面」`];
      await page.locator('#panel .shots').scrollIntoViewIfNeeded();
      await page.waitForFunction(() => [...document.querySelectorAll('#panel .shots img')].every((i) => i.complete), null, { timeout: 3000 }).catch(() => {});
      const got = await page.evaluate(() => ({
        rows: [...document.querySelectorAll('#panel .pb .kv .k')].map((e) => e.textContent),
        pics: [...document.querySelectorAll('#panel .shots .thumb')].map((e) => ({ label: e.textContent, x: Math.round(e.getBoundingClientRect().left), y: Math.round(e.getBoundingClientRect().top), nat: e.querySelector('img')?.naturalWidth ?? 0 })),
      }));
      const [phone, desktop] = got.pics;
      if (got.pics.length !== 2 || phone.label !== '手機' || desktop.label !== '桌機' || !(phone.x < desktop.x) || phone.y !== desktop.y || !phone.nat || !desktop.nat) bad.push(`寬 ${width}：兩張圖是 ${JSON.stringify(got.pics)}`);
      const where = got.rows.indexOf('完成畫面（點擊圖片可放大）');
      if (where < 0 || got.rows.slice(where + 1, where + 3).join() !== '講解,完成條件') bad.push(`寬 ${width}：摘要各格的順序是 ${got.rows.join('、')}`);
      const m = await measure(page);
      if (m.hscroll || m.findings.length) bad.push(`寬 ${width}：橫向捲動 ${m.hscroll}、${m.findings.map((f) => `${f.detail}：${f.label}`).join('；')}`);
      await shot(page, `merge-shots-${width}`);
      await page.click('#panel .shots .thumb[data-shot="1"]');
      if (!(await appear(page, 'dialog.zoom[open] img.full', SLOW_MS))) return [...bad, `寬 ${width}：點桌機那張沒打開放大的圖`];
      await page.waitForFunction(() => document.querySelector('dialog.zoom img.full')?.complete, null, { timeout: 3000 }).catch(() => {});
      const zoom = await page.evaluate(() => { const i = document.querySelector('dialog.zoom img.full'); return { title: document.querySelector('dialog.zoom .zt').textContent, w: Math.round(i.getBoundingClientRect().width), nat: i.naturalWidth }; });
      if (zoom.title !== '完成畫面：photo-desktop.png' || !zoom.nat || zoom.w !== zoom.nat) bad.push(`寬 ${width}：放大的是 ${JSON.stringify(zoom)}`);
      await shot(page, `merge-shots-zoom-${width}`);
      await page.keyboard.press('Escape');
    }
    await page.goto(at('normal'));
    if (!(await waitReady(page)) || !(await openJob(page, 433))) return [...bad, '433 的面板沒打開'];
    if (await page.$('#panel .shots')) bad.push('沒改到畫面的 433 也有「完成畫面」');
    // 別的卡也能答應合併：停在合併那格只差你按〔合併〕的失敗卡（465）、勾得到〔檢查通過後自動合併〕的（458），答應之前一樣看得到圖。
    const { shots } = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', 'panels', 'normal.json'), 'utf8')).jobs[416];
    await page.route('**/api/panel?*', async (r) => {
      const res = await refetch(r);
      if (!res) return;
      const body = await res.json();
      (body.panel ?? body).shots = shots;
      await r.fulfill({ response: res, json: body });
    });
    for (const [f, id] of [['trouble', 465], ['trouble', 458]]) {
      await page.goto(at(f));
      if (!(await waitReady(page)) || !(await openJob(page, id))) bad.push(`${f} ${id} 的面板沒打開`);
      else if (!(await appear(page, '#panel .shots .thumb', SLOW_MS))) bad.push(`${f} ${id}：答應合併之前看不到「完成畫面」`);
    }
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    return bad;
  });

  // 小修停在看示意圖：完成條件在〔開始〕就鎖了，看圖改了主意，在這張卡就改得了。
  await add(at('normal'), '檢視示意圖時改完成條件', async (page) => {
    const bad = [];
    const SAYS = '完成條件第 1 條要改：分享按鈕放右上比較好按。';
    let locked = true;
    await page.route('**/api/home*', async (r) => {
      const res = await refetch(r);
      if (!res) return;
      const body = await res.json();
      if (locked) (body.snapshot ?? body).jobs.find((j) => j.id === 414).buttons.B71 = { can: true, check: { criteria: 1 } };
      await r.fulfill({ response: res, json: body });
    });
    await page.route('**/api/panel?*', async (r) => {
      const res = await refetch(r);
      if (!res) return;
      const body = await res.json();
      const p = body.panel ?? body;
      p.criteria = { version: 1, judged_version: null, items: [{ text: '分享按鈕在標題下面', verdict: null, evidence: null }] };
      p.summary.did = SAYS;
      await r.fulfill({ response: res, json: body });
    });
    let sent = null;
    await page.route('**/api/press*', async (r) => {
      sent = r.request().postDataJSON();
      await r.fulfill({ json: { format: 4, ok: true } });
    });
    const blue = () => page.$$eval('#panel .pf button[data-button]', (els) => els.filter((e) => !/\b(line|ghost|confirm)\b/.test(e.className)).map((e) => e.textContent).join('、'));
    for (const width of WIDTHS) {
      await page.setViewportSize({ width, height: HEIGHT });
      await page.goto(at('normal'));
      if (!(await waitReady(page)) || !(await openJob(page, 414))) return [...bad, `寬 ${width}：414 的面板沒打開`];
      const text = await page.textContent('#panel .pb');
      if (!text.includes(SAYS)) bad.push(`寬 ${width}：看不到畫圖的 AI 說哪條要改`);
      if ((await blue()) !== '示意圖確認，繼續') bad.push(`寬 ${width}：藍的是「${await blue()}」`);
      await shot(page, `mockup-criteria-${width}`);
      if (!(await editCriteria(page, 414, ['分享按鈕在右上'], '看圖改了主意', `寬 ${width} 檢視示意圖時`, bad, async () => {
        if ((await blue()) !== '送出完成條件') bad.push(`寬 ${width}：編輯框打開時藍的是「${await blue()}」`);
        const m = await measure(page);
        if (m.hscroll || m.findings.length) bad.push(`寬 ${width}：橫向捲動 ${m.hscroll}、${m.findings.map((f) => `${f.detail}：${f.label}`).join('；')}`);
        await shot(page, `mockup-criteria-edit-${width}`);
      }))) return bad;
      if (sent?.action !== 'criteria_edit' || sent.job !== 414 || sent.input?.items?.join() !== '分享按鈕在右上' || sent.input.reason !== '看圖改了主意') bad.push(`寬 ${width}：送出的是 ${JSON.stringify(sent)}`);
    }
    // 一般工作這關還沒鎖條件（沒有 B71）：那句是 AI 寫給程式的，不放。
    locked = false;
    await page.goto(at('normal'));
    if (!(await waitReady(page)) || !(await openJob(page, 414))) return [...bad, '沒有〔修改完成條件〕時 414 的面板沒打開'];
    if ((await page.textContent('#panel .pb')).includes(SAYS)) bad.push('一般工作檢視示意圖那張卡也放了 AI 說的那句');
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    return bad;
  });

  // 從總表打開的面板，標題第一段能點、前面有「‹」，點了面板關掉。
  await add(at('normal'), '能點的標題第一段開頭是‹', async (page) => {
    if (!(await openJob(page, 412))) return ['412 的面板沒打開'];
    const crumb = '#panel-title [data-crumb]';
    if (!(await page.$(crumb))) return ['412 面板標題第一段不能點'];
    // 找元件跟讀樣式放在同一次：記成看過之後面板會整塊換掉，分兩次會讀到剛被拿掉的那個，樣式是空的。
    const before = await page.evaluate((s) => getComputedStyle(document.querySelector(s), '::before').content, crumb);
    await shot(page, 'crumb-back');
    const bad = [];
    // 那列的「新的」亮底跟面板是同一次重畫：等它不見了再點，才不會剛好點在換掉的那一刻。
    const wait = (f) => page.waitForFunction(f, null, { timeout: SLOW_MS }).then(() => true, () => false);
    if (!(await wait(() => !document.querySelector('#board .new[data-job="412"], #board .new [data-job="412"]')))) bad.push('打開 412 之後，總表那列「新增」亮底沒消失');
    await page.click(crumb);
    const closed = await wait(() => document.getElementById('panel').hidden);
    if (!before.includes('‹')) bad.push(`標題第一段前面的字是 ${before}，該含「‹」`);
    if (!closed) bad.push('點標題第一段後面板沒關掉');
    return bad;
  });

  // 等你的七類〔檢視摘要〕寫明點進去做什麼、實心藍；其他照舊灰色〔檢視摘要〕。面板開著、關著各查一次，晚點提醒裡那件也查。
  await add(at('normal'), '按鈕新名字與實心藍', async (page) => {
    const bad = [];
    const read = (id) => page.evaluate((i) => {
      const b = document.querySelector(`#board [data-job="${i}"] button[data-button="B10"]`);
      return b ? { text: b.textContent, ghost: b.classList.contains('ghost') } : null;
    }, id);
    const look = async (where, id, kind) => {
      const got = await read(id);
      const want = OPEN_SAY[kind] ?? '檢視摘要';
      if (!got) bad.push(`${where}：#${id} 找不到〔檢視摘要〕那顆`);
      else if (got.text !== want || got.ghost !== !OPEN_SAY[kind]) bad.push(`${where}：#${id}（${kind}）寫「${got.text}」${got.ghost ? '灰色' : '實心'}，該是「${want}」${OPEN_SAY[kind] ? '實心藍' : '灰色'}`);
    };
    const rows = [[412, 'approve_plan'], [416, 'merge'], [414, 'mockup'], [413, 'choose'], [420, 'approve_plan'], [470, 'confirm_start']];
    await page.click('#board button[data-button="B09"]');
    for (const [id, k] of rows) await look('面板關著', id, k);
    await shot(page, 'open-labels');
    if (!(await openJob(page, 418))) return [...bad, '418 的面板沒打開'];
    for (const [id, k] of rows) await look('面板開著', id, k);
    // 方向確認只有 trouble 有，看 AI 的回覆看 review 那件。
    await page.goto(at('trouble'), { waitUntil: 'load' });
    await waitReady(page);
    await look('trouble 面板關著', 451, 'confirm_direction');
    await shot(page, 'open-label-direction');
    await page.goto(at('review'), { waitUntil: 'load' });
    await waitReady(page);
    await look('review 面板關著', 460, 'first_take');
    if (!(await openJob(page, 418))) return [...bad, 'review 418 的面板沒打開'];
    await look('review 面板開著', 460, 'first_take');
    return bad;
  });

  // 連不上、沒配對：原因只在頁頂寫一次，各列不寫「暫時無法操作」，灰掉的按鈕滑過看得到原因；記一句停用。
  for (const [f, name, where, why] of [['unpaired', '沒配對只寫一次', '#pairbar', '尚未配對，暫時無法操作'], ['offline', '連不上只寫一次', '[data-sys="stale"]', '連線中斷，暫時無法操作']]) {
    await add(at(f), name, async (page) => {
      const got = await page.evaluate((w) => ({
        board: (document.getElementById('board').textContent.match(/暫時無法操作/g) ?? []).length,
        top: (document.querySelector('header.top').textContent.match(/變更類按鈕暫時停用，仍可檢視內容。/g) ?? []).length,
        at: document.querySelector(w)?.textContent ?? '',
        cap: document.getElementById('cap-text').disabled,
        tips: [...document.querySelectorAll('#board button[data-button][disabled], #board select[data-button][disabled], #board input[data-button][disabled]')].map((e) => e.title),
      }), where);
      await shot(page, `${f}-once`);
      const bad = [];
      if (got.board !== 0) bad.push(`總表裡寫了 ${got.board} 次「暫時無法操作」，該是 0`);
      if (got.top !== 1) bad.push(`頁頂「變更類按鈕暫時停用，仍可檢視內容。」出現 ${got.top} 次，該是 1 次`);
      if (!got.at.includes('變更類按鈕暫時停用，仍可檢視內容。')) bad.push(`那句不在 ${where}（那裡寫「${got.at}」）`);
      if (!got.cap) bad.push('記一句的輸入框沒停用');
      if (!got.tips.length) bad.push('總表一顆灰掉的按鈕都沒有，這項沒驗到');
      else if (got.tips.some((t) => t !== why)) bad.push(`灰掉的按鈕滑過該寫「${why}」，有的寫 [${[...new Set(got.tips)].join('、')}]`);
      // 面板底部也一樣。
      if (!(await openJob(page, 412)) && f !== 'offline') bad.push('412 的面板沒打開');
      const foot = await page.evaluate(() => ({ text: document.querySelector('#panel .pf')?.textContent ?? '', tips: [...document.querySelectorAll('#panel .pf button[data-button][disabled]')].map((e) => e.title) }));
      if (foot.text.includes('暫時無法操作')) bad.push(`面板底部寫了「暫時無法操作」：${foot.text.slice(0, 60)}`);
      if (f !== 'offline' && (!foot.tips.length || foot.tips.some((t) => t !== why))) bad.push(`面板底部灰掉的按鈕滑過該寫「${why}」，是 [${foot.tips.join('、')}]`);
      return bad;
    }, { expectNet: f === 'offline' });
  }

  // 盯著的檔被改了：頁頂那行與面板裡的原因放得下最長的內容（三處、每處 200 字），兩種寬度都不能橫向捲動。
  for (const width of WIDTHS) {
    await add(at('trouble'), `盯著的檔被改了 ${width}`, async (page) => {
      await page.setViewportSize({ width, height: HEIGHT });
      const bad = [];
      const wide = () => page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
      const top = page.locator('[data-sys="health"]', { hasText: '盯著的檔被改了' });
      if ((await top.count()) !== 1) return ['頁頂沒有「盯著的檔被改了」那行'];
      if ((await wide()) > 0) bad.push(`頁頂那行撐出 ${await wide()} 像素`);
      await shot(page, `guard-changed-${width}-top`);
      await page.click('#board [data-job="466"] button[data-button="B10"]');
      if (!(await panelLoaded(page, 'job:466'))) return [...bad, '466 的面板沒打開'];
      const text = await page.textContent('#panel');
      for (const w of ['不該動的檔變了 5 處', '現在找 git 會先找到這支', 'settings.local.json（多出來的）', '另有 2 處', '按〔重試〕（有的格子叫〔放行重跑〕）就是接受現在的樣子']) if (!text.includes(w)) bad.push(`面板少了「${w}」`);
      if ((await wide()) > 0) bad.push(`面板撐出 ${await wide()} 像素`);
      await shot(page, `guard-changed-${width}-panel`);
      return bad;
    });
  }

  // 停下後另一個 AI 還在查原因（checking，兩種寬度）：在做組那列寫在查、預計最晚幾點產生結果，沒有紅色「執行失敗」標籤、不寫多久沒動；
  // 點開照樣有失敗卡（「原因調查」那列）與〔重試〕（B21）。
  for (const width of WIDTHS) {
    await add(at('trouble'), `另一個 AI 在查 ${width}`, async (page) => {
      await page.setViewportSize({ width, height: HEIGHT });
      const id = fxOf.trouble.jobs.find((j) => j.state === 'checking')?.id;
      if (!id) return ['trouble 找不到另一個 AI 在查的那件，重產情境了嗎'];
      const bad = [];
      const row = `#board [data-job="${id}"]`;
      if ((await page.getAttribute(row, 'data-slot').catch(() => null)) !== 'working') return [`#${id} 不在做組`];
      const text = await page.textContent(row);
      if (!text.includes(CHECKING_SAY)) bad.push(`#${id} 列上沒寫「${CHECKING_SAY}」`);
      if (!/預計最晚 \S+ 產生結果/.test(text)) bad.push(`#${id} 列上沒寫預計最晚幾點產生結果：${text.slice(0, 80)}`);
      if (await page.locator(`${row} .l1 .kind`).count()) bad.push(`#${id} 列上不該有類別標籤`);
      if (await page.locator(`${row} [data-ago]`).count()) bad.push(`#${id} 列上不該寫多久沒動`);
      await page.locator(row).scrollIntoViewIfNeeded();
      await shot(page, `checking-${width}-row`);
      await page.click(`${row} button[data-button="B10"]`);
      if (!(await panelLoaded(page, `job:${id}`))) return [...bad, `#${id} 的面板沒打開`];
      const panel = await page.textContent('#panel');
      if (!panel.includes('原因調查正在調查原因')) bad.push(`#${id} 面板沒有失敗卡的「原因調查」那列`);
      if (!(await appear(page, '#panel .pf button[data-button="B21"]'))) bad.push(`#${id} 面板沒有〔重試〕`);
      await shot(page, `checking-${width}-panel`);
      return bad;
    });
  }

  // 換新版沒換成、系統提醒可以〔收起〕：收起後連線燈旁出現「N 則提醒」，點了全部攤開。
  await add(at('trouble'), '提醒收起', async (page) => {
    const T = fxOf.trouble;
    const want = (T.upgrade_raw !== null ? 1 : 0) + T.health.length;
    const lines = '[data-sys="upgrade"], [data-sys="health"]';
    const n0 = await page.locator(lines).count();
    const folds = await page.locator(`:is(${lines}) [data-fold]`).count();
    const bad = [];
    if (want < 2) return ['trouble 假資料的提醒不到兩則，這項沒驗到'];
    if (n0 !== want || folds !== want) return [`提醒 ${n0} 則、〔收起〕${folds} 顆，該各 ${want}`];
    for (let i = 1; i <= want; i++) {
      await page.click(`:is(${lines}) [data-fold] >> nth=0`);
      const rem = await page.evaluate(() => document.querySelector('#rems button.rem')?.textContent ?? null);
      if ((await page.locator(lines).count()) !== want - i) bad.push(`收起第 ${i} 則後還剩 ${await page.locator(lines).count()} 則`);
      if (rem !== `${i} 則提醒`) bad.push(`收起 ${i} 則後連線燈旁寫「${rem}」，該是「${i} 則提醒」`);
    }
    await shot(page, 'reminders-folded');
    await page.click('#rems button.rem');
    if ((await page.locator(lines).count()) !== want || (await page.$('#rems button.rem'))) bad.push('點「N 則提醒」後沒全部攤開');
    return bad;
  });

  // 控制程式卡住：頁頂那行在、收不起來，燈是黃的。手機寬度燈旁邊沒有字，只剩那一行說得出來。
  for (const width of [1000, 500]) {
    await add(at('stalled'), `控制程式卡住 ${width}`, async (page) => {
      await page.setViewportSize({ width, height: HEIGHT });
      const bad = [];
      const row = page.locator('#sys [data-sys="stalled"]');
      if ((await row.count()) !== 1 || !(await row.isVisible())) return ['頁頂沒有「系統沒有回應」那行'];
      const text = await row.textContent();
      for (const w of ['系統沒有回應。', '起沒有回應（12 分鐘前開始）', '請勿按〔重新開始〕']) if (!text.includes(w)) bad.push(`那行少了「${w}」，畫面是「${text}」`);
      if (await row.locator('button').count()) bad.push('那行不該有按鈕（收起來就看不到還停著）');
      if (!(await page.evaluate(() => document.querySelector('#lamp').classList.contains('y')))) bad.push('燈不是黃的');
      const word = page.locator('#conn-text');
      if (width === 1000 && !((await word.isVisible()) && (await word.textContent()) === '系統沒有回應')) bad.push(`燈旁邊寫「${await word.textContent()}」`);
      const wide = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
      if (wide > 0) bad.push(`撐出 ${wide} 像素`);
      await shot(page, `stalled-${width}`);
      return bad;
    });
  }

  // 「已放行」「已同意合併」膠囊滑過有說明。
  await add(at('normal'), '膠囊有說明', async (page) => {
    const got = await page.evaluate(() => Object.fromEntries(['plan', 'merge'].map((k) => [k, [...document.querySelectorAll(`#board .auth[data-grant="${k}"]`)].map((e) => e.title)])));
    await shot(page, 'grant-tips');
    const bad = [];
    for (const k of ['plan', 'merge']) {
      if (!got[k].length) bad.push(`normal 總表沒有「${k === 'plan' ? '已放行' : '已同意合併'}」膠囊，這項沒驗到`);
      else if (got[k].some((t) => t !== GRANT_SAY[k])) bad.push(`「${k === 'plan' ? '已放行' : '已同意合併'}」滑過寫「${got[k][0]}」，該是「${GRANT_SAY[k]}」`);
    }
    return bad;
  });

  // 等你沒寫原因、停在不知道什麼關卡、要等的被取消、剛開始還沒回報：都寫白話句。
  await add(at('trouble'), '白話句', async (page) => {
    const T = fxOf.trouble;
    const want = [];
    for (const j of T.jobs.filter(onBoardJob)) {
      const y = j.you;
      if (['needs_you', 'snoozed', 'failed'].includes(j.state) && y && typeof y.kind === 'string') {
        if (y.kind === 'other' && Object.hasOwn(OTHER_SAY, y.other)) want.push([j.id, '.hd', OTHER_SAY[y.other]]);
        else if (y.asks === null && stoppedBecause(j)) want.push([j.id, '.hd', stoppedBecause(j)]);
        else if (y.asks === null && Object.hasOwn(GATE_SAY, y.kind)) want.push([j.id, '.hd', GATE_SAY[y.kind]]);
        else if (y.asks === null && !['missing_fact', 'child_cancelled', 'unreadable', 'other'].includes(y.kind) && !(y.kind === 'by_hand' && y.detail?.local_update) && !unreadable(j)) want.push([j.id, '.hd', NO_ASKS_SAY]);
      } else if (j.state === 'working' && !j.ai?.doing && !(Array.isArray(j.children) && j.children.length)) want.push([j.id, '.l2 .tx', JUST_STARTED_SAY]);
    }
    const bad = [];
    // 「AI 停下來了，沒寫原因」只剩 AI 停下又沒寫 asks 的；trouble 裡失敗卡都有原文，那句由 web/tests/text.test.mjs 守。
    for (const say of [...Object.values(OTHER_SAY), JUST_STARTED_SAY]) if (!want.some((w) => w[2] === say)) bad.push(`trouble 假資料沒有會寫「${say}」的工作，這句沒驗到`);
    if (!want.some((w) => w[2].startsWith('已停止：'))) bad.push('trouble 假資料沒有控制程式自己停下的失敗卡（列上寫「已停止：」），這句沒驗到');
    await page.click('#board button[data-button="B09"]');
    for (const [id, sel, say] of want) {
      const t = await page.evaluate(([i, s]) => document.querySelector(`#board [data-job="${i}"] > div > ${s.startsWith('.l2') ? '.l2 .tx' : '.l1 .hd'}`)?.textContent ?? null, [id, sel]);
      if (t === null || !t.includes(say)) bad.push(`#${id} 該寫「${say}」，畫面是「${t}」`);
    }
    await shot(page, 'plain-words');
    return bad;
  });

  // 點早會稿一句，那件亮 2 秒不變淡：1.5 秒時框還是 2px、不透明的藍。
  await add(at('normal'), '亮框 2 秒', async (page) => {
    await page.click('[data-sum="standup"] [data-button="B05"]');
    const line = N.standup.lines.find((l) => !l.dropped && Number.isFinite(l.job) && N.jobs.find((j) => j.id === l.job)?.state === 'working');
    // 由頁面自己從按下去那一刻計時、把動畫撥到 1.5 秒量：這頭卡住幾秒也量得到同一刻。
    await page.evaluate((id) => {
      window.flashAt = new Promise((done) => document.addEventListener('click', () => setTimeout(() => {
        const el = document.querySelector(`#groups [data-job="${id}"]`);
        for (const a of el?.getAnimations() ?? []) {
          a.pause();
          a.currentTime = 1500 + a.effect.getTiming().delay;
        }
        done(el ? { shadow: getComputedStyle(el).boxShadow, flash: el.classList.contains('flash') } : null);
      }, 1500), { once: true, capture: true }));
    }, line.job);
    await page.click(`[data-sum="standup"] [data-line="${line.n}"][data-to="${line.job}"] .lt`);
    const box = await page.evaluate(() => window.flashAt);
    await shot(page, 'flash-hold');
    if (!box) return [`點早會稿第 ${line.n} 句後總表找不到 #${line.job}`];
    return box.flash && box.shadow.includes(BLUE) && /\b2px\b/.test(box.shadow) ? [] : [`點早會稿 1.5 秒後 #${line.job} 的框是「${box.shadow}」${box.flash ? '' : '（沒有 .flash）'}，該是 2px 不透明的藍 ${BLUE}`];
  });

  // 連按兩顆會成功的按鈕：總表只留最後那顆的「完成」，而且那句說完整。
  await add(at('normal'), '只留一個完成', async (page) => {
    await page.click('#board [data-job="421"] button[data-button="B33"]');
    if (!(await appear(page, '#board [data-job="421"] .res[data-result="ok"]'))) return ['421〔開始〕沒成功'];
    const q = N.jobs.find((j) => j.id === 413).you.detail.questions[0].options.find((o) => o.recommended);
    await page.click(`#board [data-job="413"] button[data-button="B12"][data-option="${q.key}"]`);
    if (!(await appear(page, '#board [data-job="413"] .res[data-result="ok"]'))) return ['413 選一個沒成功'];
    const oks = await page.$$eval('#board .res[data-result="ok"]', (els) => els.map((e) => `${e.closest('[data-job]')?.dataset.job ?? '?'}：${e.textContent}`));
    await shot(page, 'one-done');
    const want = `413：完成：已選擇「${q.text}」`;
    return oks.length === 1 && oks[0] === want ? [] : [`連按兩顆後總表的「完成」是 [${oks.join('、')}]，該只剩「${want}」`];
  });

  // 晚點提醒裡那件：列尾是〔取回〕（實心藍）＋〔變更時間〕，展開處不再重複〔取回〕；
  // 從面板按〔稍後提醒〕選好時間，面板關掉、總表「晚點提醒」那行亮起來。
  await add(at('normal'), '稍後提醒列兩顆', async (page) => {
    const bad = [];
    await page.click('#board button[data-button="B09"]');
    const row = '#board [data-job="420"]';
    const btns = () => page.$$eval(`${row} button[data-button="B11"]`, (els) => els.map((e) => ({ t: e.textContent, solid: !e.classList.contains('ghost') && !e.classList.contains('line') })));
    const b = await btns();
    const back = b.filter((x) => x.t === '取回');
    if (back.length !== 1 || !back[0].solid) bad.push(`420 列〔取回〕${back.length} 顆${back[0] && !back[0].solid ? '、不是實心藍' : ''}，該是 1 顆實心藍`);
    if (!b.some((x) => x.t === '變更時間')) bad.push('420 列沒有〔變更時間〕');
    if (b.some((x) => x.t === '稍後提醒')) bad.push('420 列尾還是〔稍後提醒〕');
    if (b.some((x) => x.t === '變更時間')) {
      await page.click(`${row} button[data-button="B11"]:has-text("變更時間")`);
      if (!(await appear(page, `${row} .exp.pick`, SLOW_MS))) bad.push('420 按〔變更時間〕沒展開時間選項');
      else if ((await btns()).filter((x) => x.t === '取回').length !== 1) bad.push('420 按〔變更時間〕後〔取回〕重複出現');
    }
    await shot(page, 'snoozed-row');
    await page.reload({ waitUntil: 'load' });
    await waitReady(page);
    if (!(await openJob(page, 412))) return [...bad, '412 的面板沒打開'];
    await page.click('#panel .pf button[data-button="B11"]:has-text("稍後提醒")');
    if (!(await appear(page, '#panel .exp.pick button[data-button="B11"]', SLOW_MS))) return [...bad, '412 面板按〔稍後提醒〕沒展開時間'];
    await page.click('#panel .exp.pick button[data-button="B11"] >> nth=0');
    const closed = await page.waitForFunction(() => document.getElementById('panel').hidden, null, { timeout: 3000 }).then(() => true, () => false);
    if (!closed) bad.push('面板裡選好稍後提醒的時間後面板沒關');
    else if (!(await flashed(page, '#board [data-line="snoozed"]'))) bad.push('面板關掉後總表「稍後提醒」那行沒亮');
    return bad;
  });

  // 新工作：〔併入〕要先在下拉選好才能按，選了按才送出。
  await add(at('normal'), '併進先選再按', async (page, { presses }) => {
    await page.click('#board [data-line="new"] button[data-button="B30"]');
    const sel = '#board [data-job="440"] select[data-into="pick"]';
    const go = '#board [data-job="440"] button[data-button="B31"]:has-text("併入")';
    if (!(await appear(page, sel, SLOW_MS)) || !(await page.$(go))) return ['新工作 440 沒有選併進哪件的下拉與〔併入〕'];
    const bad = [];
    const first = await page.$eval(sel, (e) => e.options[0]?.textContent);
    if (first !== '請選擇要併入的工作…') bad.push(`下拉第一項是「${first}」`);
    if (!(await page.isDisabled(go))) bad.push('還沒選就能按〔併入〕');
    const before = presses.n;
    await page.selectOption(sel, '418');
    await page.waitForTimeout(300);
    if (presses.n !== before) bad.push(`下拉一選就送出了 ${presses.n - before} 次，該按〔併入〕才送`);
    if (await page.isDisabled(go)) bad.push('選了要併進哪件，〔併入〕還是停用');
    await shot(page, 'merge-pick');
    await page.click(go);
    const done = await appear(page, '#board [data-line="new"] .res[data-result="ok"], #board [data-job="440"] .res[data-result="ok"]', 3000);
    if (presses.n !== before + 1) bad.push(`按〔併入〕假後端收到 ${presses.n - before} 次，該是 1 次`);
    if (!done) bad.push('按〔併入〕後沒出現成功的結果字');
    return bad;
  });

  // 「做完」清單最上面多一段本週做完的；左欄件數一起算。
  await add(at('normal'), '做完含本週', async (page) => {
    const want = placeJobs(N, 'done').length;
    const week = N.jobs.filter((j) => j.place === 'this_week' && j.state === 'finished').map((j) => String(j.id));
    await page.click('#side [data-entry="done"]');
    const got = await page.evaluate(() => ({
      side: document.querySelector('#side [data-entry="done"] .n')?.textContent ?? null,
      sec: document.querySelector('#panel .lsec[data-week="this"]')?.textContent ?? null,
      first: document.querySelector('#panel .lsec[data-week]')?.dataset.week ?? null,
      after: (() => {
        const s = document.querySelector('#panel .lsec[data-week="this"]');
        const out = [];
        for (let n = s?.nextElementSibling; n && !n.classList.contains('lsec'); n = n.nextElementSibling) if (n.dataset.row) out.push(n.dataset.row.slice(5));
        return out;
      })(),
    }));
    await shot(page, 'done-this-week');
    const bad = [];
    if (got.side !== String(want)) bad.push(`左欄「已完成」寫 ${got.side}，該是 ${want}（去處做完加本週做完）`);
    if (got.sec !== '本週（還沒收工）' || got.first !== 'this') bad.push(`做完清單最上面那段是「${got.sec}」（第一段 ${got.first}），該是「本週（還沒收工）」`);
    if (got.after.join() !== week.join()) bad.push(`「本週（還沒收工）」那段列了 [${got.after}]，該是 [${week}]`);
    return bad;
  });

  // 清單超過 20 件：最上面一格搜尋，打字後只剩符合的；週別小標捲動時黏在頂端。
  await add(at('many'), '清單搜尋', async (page) => {
    const M = fxOf.many;
    const list = placeJobs(M, 'done');
    const word = firstTwo(list.find((j) => typeof j.title === 'string')?.title);
    const hit = (j) => ['title', 'intended', 'delivered'].some((f) => typeof j[f] === 'string' && j[f].toLowerCase().includes(word.toLowerCase()));
    const want = list.filter(hit).length;
    await page.click('#side [data-entry="done"]');
    const box = '#panel input.search.lq[data-draft="list-q:done"]';
    if (!(await appear(page, box, 2000))) return [`做完清單 ${list.length} 件，最上面沒有搜尋格`];
    const rows = () => page.locator('#panel [data-row^="done:"]').count();
    const n0 = await rows();
    await page.fill(box, word);
    const n1 = await rows();
    const bad = [];
    if (!(want > 0 && want < list.length)) bad.push(`搜尋字「${word}」符合 ${want} 件，這項沒驗到`);
    if (n1 !== want || n1 >= n0) bad.push(`搜尋「${word}」後剩 ${n1} 列（打字前 ${n0} 列），該是 ${want} 列`);
    if ((await page.inputValue(box)) !== word) bad.push('打完字搜尋格的字不見了');
    await page.fill(box, '');
    const pos = await page.$eval('#panel .lsec', (e) => getComputedStyle(e).position);
    if (pos !== 'sticky') bad.push(`週別小標 position 是 ${pos}，該是 sticky`);
    // 捲一段，看小標真的黏在面板內容頂端。
    await page.$eval('#panel .pb', (e) => { e.scrollTop = 1500; });
    const stuck = await page.evaluate(() => {
      const pb = document.querySelector('#panel .pb').getBoundingClientRect();
      return [...document.querySelectorAll('#panel .lsec')].some((e) => Math.abs(e.getBoundingClientRect().top - pb.top) <= 12);
    });
    if (!stuck) bad.push('清單捲下去後沒有小標黏在面板內容頂端');
    await shot(page, 'list-search');
    return bad;
  }, { expectNet: true });

  // 考題〔顯示答案〕：題目留在「還沒答」原地、答案出現，按〔確認〕才搬走；關掉面板再打開也搬走。
  // 看回報那列〔顯示題目〕看答案也原地展開答案與〔確認〕。〔略過此題〕的字。
  await add(at('normal'), '考題看答案留原地', async (page) => {
    const bad = [];
    const open = N.quizzes.filter((q) => q.state !== 'done' && q.buttons?.B28);
    if (open.length < 2) return [`normal 還沒答又能看答案的題目只有 ${open.length} 題，這項要兩題`];
    const [qa, qb] = open;
    const inOpen = (id) => page.evaluate((i) => document.querySelector('#panel [role="tab"][aria-selected="true"]')?.dataset.tab === 'open' && !!document.querySelector(`#panel [data-row="quiz:${i}"]`), id);
    await page.click('#side [data-entry="quiz"]');
    const skip = await page.textContent(`#panel [data-item="${qa.id}-quiz_skip"]`).catch(() => null);
    if (skip !== '略過此題') bad.push(`考題的跳過鈕寫「${skip}」，該是〔略過此題〕`);
    await page.click(`#panel [data-item="${qa.id}-quiz_reveal"]`);
    if (!(await appear(page, `#panel .ans[data-answer="${qa.id}"]`))) return [...bad, `考題 ${qa.id} 看答案後沒出現答案`];
    if (!(await inOpen(qa.id))) bad.push(`考題 ${qa.id} 看答案後不在「還沒答」原地`);
    await shot(page, 'quiz-reveal');
    await page.click(`#panel [data-item="${qa.id}-ack"]`);
    await page.waitForTimeout(200);
    if (await inOpen(qa.id)) bad.push(`考題 ${qa.id} 按〔確認〕後還在「還沒答」`);
    await page.click(`#panel [data-item="${qb.id}-quiz_reveal"]`);
    if (!(await appear(page, `#panel .ans[data-answer="${qb.id}"]`))) bad.push(`考題 ${qb.id} 看答案後沒出現答案`);
    await page.click('#panel .ph .close');
    await page.click('#side [data-entry="quiz"]');
    if (await inOpen(qb.id)) bad.push(`考題 ${qb.id} 看答案後關掉面板再打開，還在「還沒答」`);
    // 看回報那列。
    await page.goto(at('normal'), { waitUntil: 'load' });
    await waitReady(page);
    const rep = N.jobs.find((j) => j.you?.kind === 'report' && j.buttons?.B28);
    const qid = rep.buttons.B28.check.quiz;
    const row = `#board [data-job="${rep.id}"]`;
    await page.click(`${row} button[data-button="B28"]`);
    await page.click(`${row} [data-item="${qid}-quiz_reveal"]`);
    if (!(await appear(page, `${row} .ans[data-answer="${qid}"]`))) bad.push(`看回報那列（#${rep.id}）看答案後列下沒有答案`);
    else if (!(await page.$(`${row} [data-item="${qid}-ack"]`))) bad.push(`看回報那列（#${rep.id}）看答案後沒有〔確認〕`);
    else {
      await page.click(`${row} [data-item="${qid}-ack"]`);
      if (await page.$(`${row} [data-quiz="${qid}"]`)) bad.push(`看回報那列（#${rep.id}）按〔確認〕後那題沒收起`);
    }
    return bad;
  });

  // 只看某個目標時，點早會稿一句講別個目標的工作：先清掉「只看」，那件亮起來。
  await add(at('normal'), '只看時點早會稿別目標的句子', async (page) => {
    const g3 = N.week.goals.at(-1);
    const line = N.standup.lines.find((l) => !l.dropped && Number.isFinite(l.job) && N.jobs.find((j) => j.id === l.job)?.goal === N.week.goals[0].id && N.jobs.find((j) => j.id === l.job)?.place === 'this_week');
    await page.click(`#side button[data-goal="${g3.id}"]`);
    if ((await boardCount(page)) !== `${goalTotal(N, g3.id)} 件`) return [`點目標 ${g3.id} 後總表不是只看那個目標`];
    await page.click('[data-sum="standup"] [data-button="B05"]');
    await page.click(`[data-sum="standup"] [data-line="${line.n}"] .lt`);
    const got = { flash: await flashed(page, `#groups [data-job="${line.job}"]`), only: await onlyShown(page), n: await boardCount(page) };
    await shot(page, 'only-standup');
    const bad = [];
    if (!got.flash) bad.push(`只看目標 ${g3.id} 時點早會稿第 ${line.n} 句，#${line.job} 沒亮`);
    if (got.only !== null || got.n !== allCount(N)) bad.push(`點了之後只看那格「${got.only}」、總表 ${got.n}，該清掉只看、回到 ${allCount(N)}`);
    return bad;
  });

  // 看得到被擋了什麼：7 次的只列最近 5 次、2 次的不寫「最近」、沒被擋的沒這行；AI 寫的字帶 <img onerror> 也只是字；
  // 只用鍵盤攤得開、收得起；攤開後兩種寬度都不橫捲、字夠大夠清楚。
  await add(at('normal'), '看得到被擋了什麼', async (page) => {
    const jobs = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', 'panels', 'normal.json'), 'utf8')).jobs;
    const bad = [];
    let dialogs = 0;
    page.on('dialog', (d) => { dialogs++; d.dismiss(); });
    const btn = '#panel [data-denied="toggle"]';
    const look = () => page.evaluate((sel) => {
      const box = document.querySelector('#panel .denied');
      return {
        open: document.querySelector(sel)?.getAttribute('aria-expanded') ?? null, focused: !!document.activeElement?.matches(sel),
        line: document.querySelector(sel)?.closest('.kv')?.textContent ?? null, says: box?.querySelector('p')?.textContent ?? null,
        items: [...(box?.querySelectorAll('li') ?? [])].map((li) => ({ at: li.querySelector('.at')?.textContent, raw: li.querySelector('code.raw')?.textContent ?? '', text: li.textContent })),
        img: box?.querySelectorAll('img, script, a').length ?? 0,
      };
    }, btn);
    if (!(await openJob(page, 418))) return ['418 的面板沒打開'];
    const shut = await look();
    if (shut.open !== 'false' || shut.says !== null) bad.push(`還沒按就攤開了：${JSON.stringify(shut)}`);
    if (!shut.line?.startsWith('遭拒操作7 次')) bad.push(`那行寫「${shut.line}」，該是「遭拒操作 7 次」`);
    await page.focus(btn);
    await page.keyboard.press('Enter');
    const got = await look();
    const want = jobs['418'].denied.recent;
    if (got.open !== 'true' || !got.focused) bad.push(`按 Enter 後 aria-expanded 是 ${got.open}、焦點${got.focused ? '還在' : '不在'}那顆`);
    if (got.says !== '以下操作皆未執行。以下為最近 5 次，由新到舊排列。') bad.push(`7 次的說明寫「${got.says}」`);
    if (got.items.map((x) => x.raw).join('|') !== want.map((x) => x.what).join('|')) bad.push(`指令跟假資料原文不一樣：${JSON.stringify(got.items.map((x) => x.raw))}`);
    want.forEach((w, i) => { if (w.why && !got.items[i]?.text.endsWith(`：${w.why}`)) bad.push(`第 ${i + 1} 筆的原因跟假資料原文不一樣：「${got.items[i]?.text}」`); });
    if (got.items[0]?.at !== '09:54' || got.items.at(-1)?.at !== '12/8（二）18:20') bad.push(`時間寫「${got.items[0]?.at}」「${got.items.at(-1)?.at}」，該是今天只寫幾點、昨天帶日期`);
    if (got.img) bad.push(`清單裡多出 ${got.img} 個 img／script／a，AI 寫的字被當成網頁程式了`);
    for (const width of WIDTHS) {
      await page.setViewportSize({ width, height: HEIGHT });
      const m = await measure(page);
      if (m.hscroll) bad.push(`寬 ${width} 攤開後橫向捲得動`);
      for (const f of m.findings) bad.push(`寬 ${width} ${f.label} ${f.detail}`);
      await page.locator('#panel .denied').scrollIntoViewIfNeeded();
      await shot(page, `denied-${width}`);
    }
    await page.setViewportSize({ width: WIDTHS[0], height: HEIGHT });
    await page.focus(btn);
    await page.keyboard.press('Enter');
    const again = await look();
    if (again.open !== 'false' || again.says !== null || !again.focused) bad.push(`再按 Enter 沒收起或焦點跑掉：${JSON.stringify(again)}`);
    if (!(await openJob(page, 412))) return [...bad, '412 的面板沒打開'];
    await page.click(btn);
    const two = await look();
    if (two.says !== '以下操作皆未執行。由新到舊排列。' || two.items.length !== 2) bad.push(`2 次的寫「${two.says}」、列 ${two.items.length} 筆`);
    if (!(await openJob(page, 421))) return [...bad, '421 的面板沒打開'];
    if (jobs['421'].denied !== null || (await page.$('#panel [data-denied]'))) bad.push('421 沒被擋過，不該有「遭拒操作」那行');
    if (dialogs) bad.push(`跳了 ${dialogs} 次視窗，AI 寫的字被當成網頁程式執行了`);
    return bad;
  });

  return { bad: runs.flatMap((r) => r.bad), consoleErrors: runs.flatMap((r) => r.consoleErrors), n: runs.length };
}

// 斷線：api/press 中斷，按 421〔開始〕寫連不上；放行後重按換成完成。
async function checkDown(browser, url, doc) {
  const { page, consoleErrors } = await openPage(browser, WIDTHS[0], url, { expectNet: true });
  const bad = [];
  const start = '#board [data-job="421"] button[data-button="B33"]';
  try {
    if (!(await waitReady(page))) return { bad: ['normal 頁面沒畫完'], consoleErrors };
    await page.route('**/api/press**', (route) => route.abort());
    await page.click(start);
    const badSel = '#board [data-job="421"] .res[data-result="bad"]';
    if (!(await appear(page, badSel))) bad.push('api/press 中斷後 421 旁邊沒出現沒成功的字');
    else if ((await page.textContent(badSel)) !== doc.down) bad.push(`api/press 中斷後 421 旁邊寫「${await page.textContent(badSel)}」，該是「${doc.down}」`);
    await stopRoutes(page);
    await page.click(start);
    const okSel = '#board [data-job="421"] .res[data-result="ok"]';
    if (!(await appear(page, okSel))) bad.push('放行後重按 421，旁邊沒換成成功的字');
    else if ((await page.textContent(okSel)) !== doc.ok) bad.push(`放行後重按 421，旁邊寫「${await page.textContent(okSel)}」，該是「${doc.ok}」`);
    seen.replyKinds.add('斷線');
  } finally {
    await page.close();
  }
  return { bad, consoleErrors };
}

// 打到一半的字：回應等字打完才回來、畫面重畫後，對話框的字與游標還在；搜尋中按一顆按鈕，搜尋字與過濾後的列還在。
async function checkTyping(browser, url, fx) {
  const { page, consoleErrors } = await openPage(browser, WIDTHS[0], url);
  const bad = [];
  try {
    if (!(await waitReady(page))) return { bad: ['normal 頁面沒畫完'], consoleErrors };
    // 打完字才放行，不用固定晚幾秒：電腦忙時打字會比那幾秒還久。
    let typedAll;
    const untilTyped = new Promise((ok) => { typedAll = ok; });
    await page.route('**/api/press**', async (route) => {
      const res = await refetch(route);
      if (!res) return;
      await untilTyped;
      await route.fulfill({ response: res });
    });
    await page.click('#board [data-job="421"] button[data-button="B33"]');
    await page.click('#board [data-job="418"] button[data-button="B10"]');
    if (!(await panelLoaded(page, 'job:418'))) return { bad: ['418 的面板沒打開'], consoleErrors };
    await page.click('#panel [data-tab="chat"]');
    const chat = '#panel textarea[data-draft="chat:418"]';
    const typed = '作者連結加底線';
    await page.click(chat);
    await page.locator(chat).pressSequentially(typed);
    const early = await page.evaluate(() => document.querySelector('#board [data-job="421"] .res[data-result]')?.dataset.result ?? null);
    if (early !== 'pending') bad.push(`打完字時 421 的結果是 ${early}，回應比打字先回來，這項沒驗到重畫`);
    typedAll();
    if (!(await appear(page, '#board [data-job="421"] .res[data-result="ok"]', SLOW_MS))) bad.push('421〔開始〕的回應沒回來');
    const got = await page.evaluate((sel) => {
      const el = document.querySelector(sel);
      return { value: el?.value ?? null, focused: document.activeElement === el && !!el, caret: el?.selectionStart ?? null };
    }, chat);
    seen.typing++;
    if (got.value !== typed) bad.push(`重畫後對話框是「${got.value}」，該是「${typed}」`);
    if (!got.focused) bad.push('重畫後游標不在對話框');
    if (got.caret !== typed.length) bad.push(`重畫後游標在第 ${got.caret} 個字，該在最後（${typed.length}）`);
    // 撤的時候可能還有回應在路上，那筆會丟「已經處理過」。用 unroute 沒人接，整支當掉、看不到上面記的原因；回應沒到上面已經記了。
    await page.unrouteAll({ behavior: 'ignoreErrors' });

    // 搜尋中按一顆按鈕。「庫存」篩完只剩 412、422，兩件都沒有 B12；改打「運費」篩出 413 再按它的建議選項。
    const q = '運費';
    const job = fx.snapshot.jobs.find((j) => j.id === 413);
    const rec = job?.you?.detail?.questions?.[0]?.options?.find((o) => o.recommended)?.key;
    const hit = (j) => [j.title, j.you?.asks, j.stream, j.project].some((v) => typeof v === 'string' && v.includes(q));
    const want = fx.snapshot.jobs.filter((j) => onBoardJob(j) && hit(j)).map((j) => j.id).sort((a, b) => a - b);
    await page.click('#panel .ph .close');
    await page.fill('#board input.search', q);
    const ids = () => page.evaluate(() => [...document.querySelectorAll('#board [data-job]')].map((e) => Number(e.dataset.job)).sort((a, b) => a - b));
    const before = await ids();
    if (before.join(',') !== want.join(',')) bad.push(`搜尋「${q}」剩 [${before}]，該是 [${want}]`);
    await page.click(`#board [data-job="413"] button[data-button="B12"][data-option="${rec}"]`);
    if (!(await appear(page, '#board [data-job="413"] .res[data-result="ok"]', SLOW_MS))) bad.push('搜尋中按 413 的建議選項，沒出現成功的結果字');
    const after = { value: await page.inputValue('#board input.search'), ids: await ids() };
    seen.typing++;
    if (after.value !== q) bad.push(`搜尋中按了按鈕，搜尋框變成「${after.value}」`);
    if (after.ids.join(',') !== before.join(',')) bad.push(`搜尋中按了按鈕，列從 [${before}] 變成 [${after.ids}]`);
  } finally {
    await page.close();
  }
  return { bad, consoleErrors };
}

// ---- 示意圖並排 ----

const MOCKUP_GROUPS = ['approve', 'chat', 'trouble', 'gaps-panels', 'gaps-home', 'planning', 'review'];
// 左欄清單那組示意圖：檔名結尾「-<名字>-<寬>.png」，[名字, 左欄哪一類, 寬, 怎麼打開]；怎麼打開：menu＝從〔選單〕進、open＝點進第一則。
const LIST_MOCKUPS = [
  ['未決定', 'undecided', 1000], ['延後', 'later', 1000], ['延後', 'later', 500, 'menu'], ['暫停', 'paused', 1000], ['已完成', 'done', 1000],
  ['放棄', 'dropped', 1000], ['記下的事', 'notes', 1000], ['回報', 'reports', 1000], ['回報點進一則', 'reports', 1000, 'open'],
  ['每日整理', 'digest', 1000], ['考題', 'quiz', 1000], ['可以上的課', 'course', 1000], ['檢討與試行', 'checks', 1000], ['手機選單', null, 500, 'menu'],
];

// 左欄清單那組：normal 打開那一類（或選單），截剛打開的畫面。
async function listMockupShot(browser, srvUrl, key, width, how) {
  const { page } = await openPage(browser, width, `${srvUrl}?f=normal`);
  try {
    await waitReady(page);
    if (how === 'menu') await page.click('#menu');
    if (key) await page.click(`${how === 'menu' ? '#panel' : '#side'} [data-entry="${key}"]`);
    await listSettled(page);
    if (how === 'open') {
      await page.click('#panel [data-row^="reports:"] [data-item$="-full"]');
      await listSettled(page);
    }
    await page.evaluate(() => window.scrollTo(0, 0));
    return await snap(page, { fullPage: false });
  } finally {
    await page.close();
  }
}

// 每組對到哪份情境、打開什麼：照計畫的對照。
async function mockupShot(browser, srvUrl, group, width) {
  const scenario = ['trouble', 'gaps-panels'].includes(group) ? 'trouble' : ['planning', 'review'].includes(group) ? group : 'normal';
  const { page } = await openPage(browser, width, `${srvUrl}?f=${scenario}`);
  try {
    await waitReady(page);
    const open = async (id, tab) => {
      await page.click(`#board [data-job="${id}"] button[data-button="B10"]`);
      await panelLoaded(page, `job:${id}`);
      if (tab) await page.click(`#panel [data-tab="${tab}"]`);
    };
    if (group === 'approve') await open(412);
    if (group === 'chat') await open(418, 'chat');
    if (group === 'trouble') await open((await page.$('#board [data-job="416"] button[data-button="B10"]')) ? 416 : 453);
    if (group === 'gaps-panels') await open(451);
    if (group === 'gaps-home') await page.click('#board [data-line="new"] button[data-button="B30"]');
    // 規劃中寬 500 一打開是全寬挑選欄；示意圖 planning-500 畫的是按〔← 回總表〕之後的總表。
    if (group === 'planning' && width <= 640) await page.click('#panel .ph .back');
    await page.evaluate(() => window.scrollTo(0, 0));
    return await snap(page, { fullPage: true });
  } finally {
    await page.close();
  }
}

// 示意圖（左）與實作（右）並排成一張：另開一頁沒有安全標頭的空白頁，兩張圖用 data: 放進去截圖。
// 資料夾裡有哪一組的圖就比哪一組（面板那組、左欄清單那組各自一個資料夾）；有那組的圖卻缺了某張，算缺。
async function sideBySide(browser, srvUrl, dir, out) {
  const files = (await readdir(dir)).filter((f) => f.endsWith('.png'));
  const made = [];
  const missing = [];
  const shots = [];
  if (files.some((f) => MOCKUP_GROUPS.some((g) => f.includes(`${g}-`)))) {
    for (const group of MOCKUP_GROUPS) for (const width of WIDTHS) shots.push({ group, width, find: (f) => f.includes(`${group}-${width}.png`), shoot: () => mockupShot(browser, srvUrl, group, width) });
  }
  if (files.some((f) => LIST_MOCKUPS.some(([n, , w]) => f.endsWith(`-${n}-${w}.png`)))) {
    for (const [n, key, width, how] of LIST_MOCKUPS) shots.push({ group: n, width, find: (f) => f.endsWith(`-${n}-${width}.png`), shoot: () => listMockupShot(browser, srvUrl, key, width, how) });
  }
  if (!shots.length) missing.push('（資料夾裡沒有認得的示意圖）');
  for (const { group, width, find, shoot } of shots) {
    const file = files.find(find);
    if (!file) {
      missing.push(`${group}-${width}`);
      continue;
    }
    const mock = (await readFile(join(dir, file))).toString('base64');
    const real = (await shoot()).toString('base64');
    const page = await browser.newPage({ viewport: { width: width * 2 + 72, height: HEIGHT } });
    try {
      const col = (title, b64) => `<figure><figcaption>${title}</figcaption><img src="data:image/png;base64,${b64}"></figure>`;
      await page.setContent(
        '<!doctype html><meta charset="utf-8"><style>body{margin:0;padding:16px;display:flex;gap:24px;align-items:flex-start;background:#fff;font:16px sans-serif;color:#111}' +
          `figure{margin:0;width:${width}px}figcaption{margin:0 0 8px;font-weight:bold}img{display:block;width:${width}px;outline:1px solid #888}</style>` +
          col(`示意圖：${file}`, mock) + col(`實作：${group}（寬 ${width}）`, real),
        { waitUntil: 'load' },
      );
      const path = join(out, `並排-${group}-${width}.png`);
      await snap(page, { path, fullPage: true });
      made.push(path);
    } finally {
      await page.close();
    }
  }
  return { made, missing };
}

// ---- 每週功能：從假資料原文自己算，不 import 畫面的 week.js、text.js ----
const PICK_SAID = { keep: '留在本週', later: '移到「延後」', paused: '移到「暫停」', dropped: '放棄' };
const PART_NAME = { done: '昨天做完', doing: '現在在做', you: '今天等我處理' };
const hasPick = (j) => !!j.buttons && Object.hasOwn(j.buttons, 'B44');

function expectedWeek(fx) {
  const s = fx.snapshot;
  const wk = s.week;
  const inWeek = s.jobs.filter((j) => j.place === 'this_week');
  const goals = (wk?.goals ?? []).map((g) => ({
    id: g.id, text: g.text,
    done: inWeek.filter((j) => j.goal === g.id && j.state === 'finished').length,
    total: inWeek.filter((j) => j.goal === g.id).length,
  }));
  const seenAt = s.last_seen_all_at ?? -Infinity;
  const before = wk?.done_before ?? [];
  const avg = before.length ? Math.round(before.reduce((a, b) => a + b, 0) / before.length) : null;
  const lines = (s.standup?.lines ?? []).filter((l) => l.dropped !== true);
  const streams = new Map();
  for (const l of lines) {
    const k = l.stream || '沒寫主線';
    if (!streams.has(k)) streams.set(k, { done: [], doing: [], you: [] });
    streams.get(k)[l.part].push(l.text);
  }
  const copy = [...streams].map(([k, p]) => [k, ...['done', 'doing', 'you'].flatMap((part) => (p[part].length ? [PART_NAME[part], ...p[part].map((t) => `・${t}`)] : []))].join('\n')).join('\n\n');
  return {
    goals,
    // 整包沒有那一欄＝後端還沒接上：左欄那一項不寫數（格式說明「可以整欄不給的」），不是 0。
    notes: 'notes' in s ? String(s.notes.length) : '', notesDot: (s.notes ?? []).some((n) => n.at > seenAt),
    checks: 'checks' in s ? String(s.checks.length) : '', checksDot: (s.checks ?? []).some((c) => c.since > seenAt),
    nudge: wk?.nudge ?? null,
    planned: inWeek.length, avg, diff: avg === null ? null : inWeek.length - avg,
    done: inWeek.filter((j) => j.state === 'finished').length,
    notDone: inWeek.filter((j) => j.state !== 'finished').length,
    unpicked: inWeek.filter((j) => hasPick(j) && j.review_pick == null).length,
    b41: s.buttons.B41 ? pressable({ up: fx.transport === 'up', snapshot: s, button: s.buttons.B41 })?.can : null,
    picks: new Map(s.jobs.filter(hasPick).map((j) => [j.id, j.review_pick ?? null])),
    goalOf: new Map(s.jobs.map((j) => [j.id, j.goal ?? null])),
    standupLines: lines.length, copy,
    pickList: { undecided: s.jobs.filter((j) => j.place === 'undecided').map((j) => j.id), later: s.jobs.filter((j) => j.place === 'later').map((j) => j.id), notes: (s.notes ?? []).map((n) => n.id) },
  };
}

// 剛打開時：左欄本週目標與件數、兩個入口、模式那句的數字、〔全部開始〕、黃字、每列目標下拉。
async function checkWeek(page, fx, w, width, own) {
  const s = fx.snapshot;
  const got = await page.evaluate(() => ({
    // 讀看得到的字（innerText）：左欄收成窄條時只剩「x／y」，攤開時是「做完 x／共 y」。
    rail: document.getElementById('lay').classList.contains('open'),
    goals: [...document.querySelectorAll('#side [data-goal]')].map((e) => ({ id: Number(e.dataset.goal), text: e.querySelector('.nm').textContent, n: e.querySelector(':scope > .n').innerText.trim() })),
    notes: document.querySelector('#side [data-list="notes"]') && { n: document.querySelector('#side [data-list="notes"] .n').textContent, dot: !!document.querySelector('#side [data-list="notes"] .dot') },
    checks: document.querySelector('#side [data-list="checks"]') && { n: document.querySelector('#side [data-list="checks"] .n').textContent, dot: !!document.querySelector('#side [data-list="checks"] .dot') },
    standup: document.querySelector('[data-sum="standup"] .sh > .n')?.textContent ?? null,
    entries: Object.fromEntries([...document.querySelectorAll('#side [data-entry]')].map((e) => [e.dataset.entry, e.dataset.new === 'yes'])),
    mode: document.querySelector('[data-sum="mode"]')?.textContent ?? null,
    b41: (() => { const b = document.querySelector('[data-sum="mode"] [data-button="B41"]'); return b ? !b.disabled : null; })(),
    warn: !!document.querySelector('[data-sum="mode"] [data-warn="unpicked"]'),
    selects: [...document.querySelectorAll('#board [data-job] > div > .l2 select[data-button="B35"]')].map((e) => ({
      job: Number(e.closest('[data-job]').dataset.job), opts: [...e.options].map((o) => o.textContent), sel: e.selectedOptions[0]?.textContent ?? null,
    })),
  }));
  const bad = [];
  let n = 0;
  const eq = (what, a, b) => {
    n++;
    if (a !== b) bad.push(`${what}是「${a}」，該是「${b}」`);
  };
  if (!('standup' in s)) eq('早會稿那行', got.standup, '尚未支援');
  if (width >= 1000) {
    eq('左欄本週目標個數', got.goals.length, w.goals.length);
    for (const g of w.goals) eq(`左欄目標 ${g.id}${got.rail ? '（窄條）' : ''}`, got.goals.find((x) => x.id === g.id)?.n, got.rail ? `${g.done}／${g.total}` : `做完 ${g.done}／共 ${g.total}`);
    eq('左欄記下的事件數', got.notes?.n, w.notes);
    eq('左欄記下的事黃點', got.notes?.dot, w.notesDot);
    eq('左欄檢討與試行件數', got.checks?.n, w.checks);
    eq('左欄檢討與試行黃點', got.checks?.dot, w.checksDot);
    eq('〔週規劃〕黃點', got.entries.plan, w.nudge === 'plan');
    eq('〔週回顧〕黃點', got.entries.review, w.nudge === 'review');
  }
  const has = (what, text) => {
    n++;
    if (!got.mode?.includes(text)) bad.push(`${what}該有「${text}」，畫面是「${got.mode}」`);
  };
  if (s.mode === 'planning') {
    has('規劃中那句', `這週排了 ${w.planned} 件`);
    if (w.avg !== null) {
      has('規劃中那句', `平均做完 ${w.avg} 件`);
      has('規劃中那句', w.diff > 0 ? `多了 ${w.diff} 件` : w.diff < 0 ? `還排得下 ${-w.diff} 件` : '剛好');
    }
    eq('〔全部開始〕能按', got.b41, w.b41);
    eq('「上週沒選去處」黃字', got.warn, w.unpicked > 0);
    if (w.unpicked) has('黃字', `還有 ${w.unpicked} 件沒選`);
  }
  if (s.mode === 'review') {
    has('回顧中那句', `做完 ${w.done} 件、沒做完 ${w.notDone} 件`);
    has('回顧中那句', w.unpicked ? `還有 ${w.unpicked} 件沒選去處` : '都選了去處');
  }
  for (const sel of got.selects) {
    const g = w.goals.find((x) => x.id === w.goalOf.get(sel.job));
    eq(`#${sel.job} 目標下拉的選項`, sel.opts.join('、'), w.goals.length ? [...w.goals.map((x) => x.text), '不掛目標'].join('、') : '還沒有本週目標');
    if (w.goals.length) eq(`#${sel.job} 目標下拉選中的`, sel.sel, g ? g.text : '不掛目標');
  }
  own.week += n;
  return bad;
}

// 全部攤開後：每件有去處鈕的都畫出四顆、選了的那顆上色、結果字對得上；做完組依目標分段的段標。
async function checkPicks(page, fx, w, own) {
  const got = await page.evaluate(() => ({
    rows: [...document.querySelectorAll('#board [data-job]')].map((e) => {
      const pick = e.querySelector(':scope > div > .pick');
      return pick && {
        job: Number(e.dataset.job), n: pick.querySelectorAll('[data-button="B44"]').length,
        on: [...pick.querySelectorAll('[data-button="B44"].on')].map((b) => b.dataset.to), said: pick.querySelector('[data-pick]')?.textContent ?? null,
      };
    }).filter(Boolean),
    secs: [...document.querySelectorAll('[data-group="finished"] .goalsec')].map((e) => ({ id: e.dataset.goal, n: e.querySelector('.n').textContent })),
  }));
  const bad = [];
  let n = 0;
  const shown = new Set(got.rows.map((r) => r.job));
  for (const [id, to] of w.picks) {
    if (fx.snapshot.jobs.find((j) => j.id === id)?.place !== 'this_week') continue;
    n++;
    if (!shown.has(id)) bad.push(`#${id} 有去處鈕，畫面上沒有那一排`);
  }
  for (const r of got.rows) {
    n++;
    const to = w.picks.get(r.job);
    if (to === undefined) bad.push(`#${r.job} 沒有 B44 卻畫了去處鈕`);
    else if (r.n !== 4 || r.on.join() !== (to ?? '') || r.said !== (to ? PICK_SAID[to] : '還沒選去處')) {
      bad.push(`#${r.job} 去處鈕 ${r.n} 顆、上色 [${r.on}]、結果字「${r.said}」，該是 4 顆、[${to ?? ''}]、「${to ? PICK_SAID[to] : '還沒選去處'}」`);
    }
  }
  if (fx.snapshot.mode === 'review') {
    for (const sec of got.secs) {
      n++;
      const g = w.goals.find((x) => String(x.id) === sec.id);
      if (g && sec.n !== `做完 ${g.done}／共 ${g.total}`) bad.push(`做完組「${g.text}」段標是「${sec.n}」，該是「做完 ${g.done}／共 ${g.total}」`);
    }
    if (!got.secs.length) bad.push('回顧中做完組沒有依目標分段');
  }
  own.week += n;
  return bad;
}

// 早會稿：攤開後句數等於沒拿掉的；〔複製〕讀回剪貼簿跟原文組的一樣（不含拿掉的）。
async function checkStandup(page, w, own) {
  const bad = [];
  await page.click('[data-sum="standup"] [data-button="B05"]');
  const lines = await page.locator('[data-sum="standup"] [data-line]').count();
  if (lines !== w.standupLines) bad.push(`早會稿攤開 ${lines} 句，該是 ${w.standupLines} 句`);
  await page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
  await page.click('[data-sum="standup"] [data-act="copy"]');
  const text = await page.evaluate(() => navigator.clipboard.readText());
  if (text !== w.copy) bad.push(`〔複製〕出來的字跟原文組的不一樣：\n${text}\n---- 該是 ----\n${w.copy}`);
  own.week += 2;
  return bad;
}

// 回顧中：先收起做完組，再點早會稿裡指到做完工作、指揮線底下子工作的句子，那件要捲到視窗內並亮一下。
async function checkReveal(page, fx, own) {
  const bad = [];
  const fin = page.locator('[data-group="finished"] .gh button[data-button="B30"]');
  if ((await fin.getAttribute('aria-expanded')) === 'true') await fin.click();
  const s = fx.snapshot;
  const targets = s.standup.lines.filter((l) => !l.dropped && Number.isFinite(l.job));
  const hidden = targets.filter((l) => {
    const j = s.jobs.find((x) => x.id === l.job);
    return j.state === 'finished' || j.parent;
  });
  for (const l of hidden) {
    await page.click(`[data-sum="standup"] [data-line="${l.n}"] .lt`);
    const ok = await page.evaluate((id) => {
      const el = document.querySelector(`#groups [data-job="${id}"]`);
      if (!el) return 'not-found';
      const r = el.getBoundingClientRect();
      const inView = r.bottom > 0 && r.top < window.innerHeight;
      return inView && el.classList.contains('flash') ? 'ok' : `inView=${inView} flash=${el.classList.contains('flash')}`;
    }, l.job);
    if (ok !== 'ok') bad.push(`點早會稿第 ${l.n} 句找 #${l.job}：${ok}`);
  }
  if (!hidden.length) bad.push('回顧中早會稿沒有指到收起處的句子，點一句找那件的檢查空轉');
  own.week += hidden.length;
  return bad;
}

// 挑選欄：還沒決定、以後、記下的事每件恰好出現一次（逐個分頁數）。
async function checkPicker(page, w, own) {
  const bad = [];
  for (const tab of ['undecided', 'later', 'notes']) {
    await page.click(`#panel [data-tab="${tab}"]`);
    const ids = await page.evaluate((t) => [...document.querySelectorAll(t === 'notes' ? '#panel [data-note]' : '#panel [data-job]')].map((e) => Number(t === 'notes' ? e.dataset.note : e.dataset.job)), tab);
    const want = w.pickList[tab];
    own.pick += want.length;
    const times = new Map();
    for (const id of ids) times.set(id, (times.get(id) ?? 0) + 1);
    for (const id of want) if (times.get(id) !== 1) bad.push(`挑選欄「${tab}」#${id} 出現 ${times.get(id) ?? 0} 次`);
    for (const id of times.keys()) if (!want.includes(id)) bad.push(`挑選欄「${tab}」不該有 #${id}`);
  }
  await page.click('#panel [data-tab="undecided"]');
  return bad;
}

// 挑選欄的其他走法（寬 1000，跟 checkPicker 同一頁、不送出）：分頁字件數、搜尋一起濾、〔關閉〕後左欄〔週規劃〕打回來、
// 〔檢視摘要〕打開工作面板有〔回到挑選〕、按了回挑選欄。
async function checkPickerWays(page, fx, w, panels, own) {
  const bad = [];
  const tabs = () => page.evaluate(() => Object.fromEntries([...document.querySelectorAll('#panel [data-tab]')].map((b) => [b.dataset.tab, b.textContent])));
  const label = (want) => ({ undecided: `未決定 ${want.undecided}`, later: `延後 ${want.later}`, notes: `記下的事 ${want.notes}` });
  const cmp = (what, got, want) => {
    for (const k of Object.keys(want)) {
      own.pick++;
      if (got[k] !== want[k]) bad.push(`${what}分頁字是「${got[k]}」，該是「${want[k]}」`);
    }
  };
  const all = () => label({ undecided: w.pickList.undecided.length, later: w.pickList.later.length, notes: w.pickList.notes.length });
  cmp('剛打開', await tabs(), all());
  // 搜尋：打第一件還沒決定的編號，挑選欄只剩那件；記下的事照那句話比。
  const id = w.pickList.undecided[0];
  const q = `#${id}`;
  const box = page.locator('#board input.search');
  await box.fill(q);
  const notes = fx.snapshot.notes.filter((n) => String(n.text ?? '').toLowerCase().includes(q)).length;
  cmp(`搜尋「${q}」後`, await tabs(), label({ undecided: 1, later: 0, notes }));
  const ids = await page.evaluate(() => [...document.querySelectorAll('#panel [data-job]')].map((e) => Number(e.dataset.job)));
  own.pick++;
  if (ids.join() !== String(id)) bad.push(`搜尋「${q}」後挑選欄列了 [${ids}]，該只有 #${id}`);
  await box.fill('');
  cmp('清掉搜尋後', await tabs(), all());
  // 卡上的〔⋯〕：點了在卡片下攤開〔對話〕（跟左欄清單一樣），不寫「還沒接上」；再點收起。
  const more = `#panel [data-job="${id}"] button[data-button="B36"]`;
  own.pick++;
  if (!(await page.$(more))) bad.push(`挑選欄 #${id} 沒有〔⋯〕`);
  else {
    await page.click(more);
    const open = await page.evaluate((i) => {
      const card = document.querySelector(`#panel [data-job="${i}"]`);
      return { chat: !!card?.querySelector(`[data-item="${i}-chat"]`), expanded: card?.querySelector('[data-button="B36"]')?.getAttribute('aria-expanded'), text: card?.textContent ?? '' };
    }, id);
    if (!open.chat || open.expanded !== 'true') bad.push(`挑選欄 #${id} 按〔⋯〕沒攤開〔對話〕（aria-expanded=${open.expanded}）`);
    if (open.text.includes('尚未支援')) bad.push(`挑選欄 #${id} 按〔⋯〕寫「尚未支援」`);
    await page.click(more);
    if (await page.$(`#panel [data-item="${id}-chat"]`)) bad.push(`挑選欄 #${id} 再按〔⋯〕沒收起`);
  }
  // 〔關閉〕→ 左欄〔週規劃〕打回來。
  await page.click('#panel .close');
  const closed = await page.evaluate(() => document.getElementById('panel').hidden);
  await page.click('#side [data-mode="planning"]');
  const back = await page.evaluate(() => (document.getElementById('panel').hidden ? null : document.getElementById('panel').dataset.panel ?? null));
  own.pick += 2;
  if (!closed) bad.push('挑選欄按〔關閉〕後面板還開著');
  if (back !== 'pick') bad.push(`關掉後按左欄〔週規劃〕，面板是「${back}」，該是挑選欄`);
  // 〔檢視摘要〕→ 工作面板有〔回到挑選〕→ 按了回挑選欄。沒有面板假資料的情境跳過（拿不到內容會多一行主控台錯誤）。
  if (!panels) return bad;
  await page.click(`#panel [data-job="${id}"] [data-button="B10"]`);
  const job = await page.evaluate(() => ({ key: document.getElementById('panel').dataset.panel, back: [...document.querySelectorAll('#panel .ph button')].some((b) => b.textContent === '回到挑選') }));
  own.pick += 2;
  if (job.key !== `job:${id}`) bad.push(`挑選欄按 #${id}〔檢視摘要〕，面板是「${job.key}」`);
  if (!job.back) bad.push(`從挑選欄打開 #${id} 的工作面板沒有〔回到挑選〕`);
  else {
    await page.click('#panel .ph button:has-text("回到挑選")');
    const again = await page.evaluate(() => document.getElementById('panel').dataset.panel);
    own.pick++;
    if (again !== 'pick') bad.push(`按〔回到挑選〕後面板是「${again}」`);
  }
  return bad;
}

// 挑選欄的按鈕（另開一頁，寬 1000）：記下的事每顆送的動作與內容對、同一則一顆在送時其他顆停用；
// 用鍵盤按第二張卡的〔移至本週〕，送完焦點還在那張卡那顆（不跳到第一張）。
async function checkPickerActs(browser, url, fx, own) {
  const bad = [];
  const page = closeQuietly(await browser.newPage({ viewport: { width: 1000, height: HEIGHT } }));
  const sent = [];
  page.on('request', (r) => {
    if (new URL(r.url()).pathname === '/api/press' && r.method() === 'POST') sent.push(JSON.parse(r.postData()));
  });
  await page.goto(url);
  await page.waitForSelector('body[data-ready="yes"]');
  const settle = (sel) => page.waitForFunction((s) => { const r = document.querySelector(s); return r && r.textContent && r.textContent !== '處理中…'; }, sel, { timeout: 3000 }).catch(() => {});
  const cards = await page.locator('#panel [data-job]:has([data-button="B39"]:not([disabled]))').evaluateAll((es) => es.map((e) => e.dataset.job));
  if (cards.length < 2) bad.push(`挑選欄能按〔移至本週〕的卡只有 ${cards.length} 張，焦點檢查要兩張`);
  else {
    const id = cards[1];
    await page.focus(`#panel [data-job="${id}"] [data-button="B39"]`);
    await page.keyboard.press('Enter');
    await settle(`#panel [data-job="${id}"] .res[aria-live]`);
    const at = await page.evaluate(() => ({ btn: document.activeElement?.dataset?.button ?? null, item: document.activeElement?.dataset?.item ?? null }));
    own.pick++;
    if (at.btn !== 'B39' || at.item !== id) bad.push(`鍵盤按 #${id}〔移至本週〕送完，焦點在 ${at.btn ?? '別處'} #${at.item ?? '?'}，該留在 #${id} 那顆`);
  }
  await page.click('#panel [data-tab="notes"]');
  const NAMES = { note_to_job: '變成工作', note_merge_into: '併入', note_later: '延後', note_delete: '刪掉', said_confirm: '就照現在這樣' };
  for (const n of fx.snapshot.notes) {
    const want = [
      ['B48', 'note_to_job', { note: n.id }],
      ...(Number.isFinite(n.guess?.id) ? [['B48', 'note_merge_into', { note: n.id, into: n.guess.id }]] : []),
      ['B48', 'note_later', { note: n.id }],
      ['B48', 'note_delete', { note: n.id }],
      ...(n.source === 'said' ? [['B53', 'said_confirm', { said: n.id }]] : []),
    ];
    for (const [code, action, input] of want) {
      const card = `#panel [data-note="${n.id}"]`;
      const before = sent.length;
      // 回應先壓住，看完停用再放：不壓的話，機器忙時回應比看的早到，會誤報「還按得到」。
      let release;
      let caught = false;
      const held = new Promise((ok) => (release = ok));
      await page.route('**/api/press**', async (route) => {
        caught = true;
        await held;
        await route.continue();
      });
      await page.click(`${card} [data-item="${n.id}-${action}"]`);
      if (!(await reach(page, () => caught))) bad.push(`記下的事 #${n.id} 按〔${NAMES[action]}〕沒攔到送出，送出中的樣子沒驗到`);
      // 送出中：同一則別的按鈕與下拉都要停用。
      const open = await page.evaluate((c) => [...document.querySelectorAll(`${c} .r button, ${c} .r select`)].filter((e) => !e.disabled).map((e) => (e.tagName === 'SELECT' ? '併進的下拉' : e.textContent.trim())), card);
      release();
      await stopRoutes(page);
      await settle(`${card} .res[aria-live]`);
      own.pick += 2;
      const got = sent.slice(before);
      if (got.length !== 1 || got[0].button !== code || got[0].action !== action || JSON.stringify(got[0].input) !== JSON.stringify(input)) {
        bad.push(`記下的事 #${n.id}〔${NAMES[action]}〕送了 ${JSON.stringify(got.map((x) => [x.button, x.action, x.input]))}，該是 ${JSON.stringify([[code, action, input]])}`);
      }
      if (open.length) bad.push(`記下的事 #${n.id} 按〔${NAMES[action]}〕送出中，同一則還按得到 ${open.join('、')}`);
    }
  }
  await page.close();
  return bad;
}

// 規劃中的打字（另開一頁，寬 1000）：改目標字後點下一格打字，字要進下一格、不會先送出；
// Enter 才送那個目標；早會稿〔改〕後焦點在框裡，打字後〔取消〕，再〔改〕是原句。
async function checkWeekEdits(browser, url, fx, own) {
  const bad = [];
  const page = await browser.newPage({ viewport: { width: 1000, height: HEIGHT } });
  const sent = [];
  page.on('request', (r) => {
    if (new URL(r.url()).pathname === '/api/press' && r.method() === 'POST') sent.push(JSON.parse(r.postData()));
  });
  await page.goto(url);
  await page.waitForSelector('body[data-ready="yes"]');
  await page.click('#panel .close');
  const [g1, g2] = fx.snapshot.week.goals;
  const box = (g) => page.locator(`[data-sum="mode"] [data-goal="${g.id}"] input`);
  await box(g1).fill(`${g1.text}改`);
  await box(g2).click();
  await page.keyboard.type('XYZ');
  const typed = await box(g2).inputValue();
  own.week += 2;
  if (!typed.endsWith('XYZ')) bad.push(`改完第一個目標點第二格打 XYZ，第二格是「${typed}」，字掉了`);
  if (sent.length) bad.push(`改目標字還沒按〔存〕就送出了：${sent.map((x) => x.action).join('、')}`);
  await box(g1).press('Enter');
  // 等送完：沒有「處理中…」、目標框又能打字（不靠固定等幾毫秒）。
  await page.waitForFunction((id) => {
    const b = document.querySelector(`[data-sum="mode"] [data-goal="${id}"] input`);
    return b && !b.disabled && ![...document.querySelectorAll('.res[aria-live]')].some((r) => r.textContent === '處理中…');
  }, g1.id, { timeout: 5000 }).catch(() => {});
  const edit = sent.find((x) => x.action === 'goal_edit');
  const back = await page.evaluate((id) => document.activeElement === document.querySelector(`[data-sum="mode"] [data-goal="${id}"] input`), g1.id);
  own.week += 2;
  if (!edit || edit.input?.goal !== g1.id || edit.input?.text !== `${g1.text}改`) bad.push(`第一個目標按 Enter 送的是 ${JSON.stringify(edit ?? null)}，該是 goal ${g1.id}、「${g1.text}改」`);
  if (!back) bad.push('第一個目標按 Enter 送完，焦點沒回到那格');
  // 清成空白：〔存〕不出現（空白按了不會送，露出來只會按了沒反應）。
  await box(g2).fill('   ');
  const blankSave = await page.locator(`[data-sum="mode"] [data-goal="${g2.id}"] button:has-text("存")`).isVisible();
  own.week++;
  if (blankSave) bad.push('目標清成空白，〔存〕還露出來');
  // 早會稿：〔改〕→ 打字 →〔取消〕→〔改〕，框裡是原句。
  const line = fx.snapshot.standup.lines.find((l) => !l.dropped);
  await page.click('[data-sum="standup"] [data-button="B05"]');
  const row = `[data-sum="standup"] [data-line="${line.n}"]`;
  await page.click(`${row} [data-button="B06"][data-action="standup_edit"]`);
  const focused = await page.evaluate((r) => document.activeElement?.closest(r) != null && document.activeElement.tagName === 'INPUT', row);
  await page.keyboard.type('亂打的字');
  await page.click(`${row} button:has-text("取消")`);
  await page.click(`${row} [data-button="B06"][data-action="standup_edit"]`);
  const again = await page.locator(`${row} input`).inputValue();
  own.week += 2;
  if (!focused) bad.push('早會稿按〔改〕後焦點不在輸入框');
  if (again !== line.text) bad.push(`早會稿〔改〕打字後〔取消〕，再〔改〕框裡是「${again}」，該是原句`);
  // 目標按 Enter 送出中就按 Tab 走開：送完焦點不被拉回目標框。
  await box(g2).fill(`${g2.text}再改`);
  await box(g2).press('Enter');
  await page.keyboard.press('Tab');
  const away = await page.evaluate(() => document.activeElement?.outerHTML.slice(0, 80) ?? null);
  await page.waitForFunction(() => ![...document.querySelectorAll('.res[aria-live]')].some((r) => r.textContent === '處理中…'), null, { timeout: 5000 }).catch(() => {});
  const pulled = await page.evaluate((id) => document.activeElement === document.querySelector(`[data-sum="mode"] [data-goal="${id}"] input`), g2.id);
  own.week++;
  if (pulled) bad.push(`目標按 Enter 送出中按 Tab 走到 ${away}，送完焦點又被拉回目標框`);
  await page.close();
  return bad;
}

// 按完畫面真的變了（另開一頁，寬 1000）：規劃中重抓整包後，送出回來的那件要留在畫面上，不被假資料原樣蓋回去。
// 〔移至本週〕：那張卡離開挑選欄、總表多出那件；〔去處〕：按的那顆亮起來（aria-pressed）。
async function checkWeekApplied(browser, url, fx, own) {
  const bad = [];
  const page = await browser.newPage({ viewport: { width: 1000, height: HEIGHT } });
  await page.goto(url);
  await page.waitForSelector('body[data-ready="yes"]');
  const done = () => page.waitForFunction(() => ![...document.querySelectorAll('.res[aria-live]')].some((r) => r.textContent === '處理中…'), null, { timeout: 5000 });
  const moved = (fx.replies ?? []).find((r) => r.sent.button === 'B39' && r.reply.ok && r.reply.job?.place === 'this_week');
  // 送出中點了面板空白處：送完焦點不被拉回那顆鈕。
  const stay = await page.locator('#panel [data-job]:has([data-button="B39"]:not([disabled]))').evaluateAll((es, m) => es.map((e) => e.dataset.job).find((j) => Number(j) !== m), moved?.sent.job);
  if (stay) {
    await page.click(`#panel [data-job="${stay}"] [data-button="B39"]`);
    await page.locator('#panel .pb').click({ position: { x: 2, y: 2 } });
    await done();
    const at = await page.evaluate(() => document.activeElement?.dataset?.button ?? null);
    own.week++;
    if (at === 'B39') bad.push(`按 #${stay}〔移至本週〕送出中點了別處，送完焦點又被拉回那顆`);
  }
  if (!moved) bad.push('假資料裡沒有〔移至本週〕成功搬進本週的回應，按完畫面變了沒查');
  else {
    const id = moved.sent.job;
    await page.click(`#panel [data-job="${id}"] [data-button="B39"]`);
    await done();
    const at = await page.evaluate((i) => ({ picker: !!document.querySelector(`#panel [data-job="${i}"]`), board: !!document.querySelector(`#board [data-job="${i}"]`) }), id);
    own.week++;
    if (at.picker || !at.board) bad.push(`按 #${id}〔移至本週〕成功後${at.picker ? '卡片還在挑選欄' : ''}${!at.board ? '總表沒有那件' : ''}`);
  }
  const pick = (fx.replies ?? []).find((r) => r.sent.button === 'B44' && r.reply.ok && r.reply.job);
  if (!pick) bad.push('假資料裡沒有去處鈕成功的回應，按完畫面變了沒查');
  else {
    const id = pick.sent.job;
    const btn = `#board [data-job="${id}"] [data-button="B44"][data-to="${pick.sent.input.to}"]`;
    if (await page.locator('#panel .close').isVisible()) await page.click('#panel .close');
    await page.click(btn);
    await done();
    const on = await page.locator(btn).getAttribute('aria-pressed');
    own.week++;
    if (on !== 'true') bad.push(`按 #${id} 去處〔${pick.sent.input.to}〕成功後那顆沒亮（aria-pressed=${on}）`);
  }
  await page.close();
  return bad;
}

// 拖拉：第一張能按〔移至本週〕的卡拖到總表，結果字要跟重新開頁直接按那顆一樣。
async function checkDrag(browser, url, own) {
  const bad = [];
  const sel = '#panel [data-job]:has([data-button="B39"]:not([disabled]))';
  // 等到有字而且不是「處理中…」才讀：電腦忙時回應晚一點到，馬上讀會讀到「處理中…」。一直等不到回 null。
  const settled = (p, id) => p.waitForFunction((sel) => {
    const said = document.querySelector(sel)?.textContent;
    return said && said !== '處理中…' ? said : null;
  }, `#panel [data-job="${id}"] .res[aria-live]`, { timeout: SLOW_MS }).then((h) => h.jsonValue(), () => null);
  const a = await browser.newPage({ viewport: { width: 1000, height: HEIGHT } });
  await a.goto(url);
  await a.waitForSelector('body[data-ready="yes"]');
  const id = await a.locator(sel).first().getAttribute('data-job');
  await a.locator(sel).first().dragTo(a.locator('#board .bh'));
  const dragged = await settled(a, id);
  await a.close();
  const b = await browser.newPage({ viewport: { width: 1000, height: HEIGHT } });
  await b.goto(url);
  await b.waitForSelector('body[data-ready="yes"]');
  await b.click(`#panel [data-job="${id}"] [data-button="B39"]`);
  const pressed = await settled(b, id);
  await b.close();
  own.pick++;
  if (!dragged) bad.push(`把 #${id} 拖進總表後一直沒有結果`);
  else if (dragged !== pressed) bad.push(`把 #${id} 拖進總表寫「${dragged}」，直接按〔移至本週〕寫「${pressed}」`);
  return bad;
}

function report(lines) {
  for (const l of lines) console.log(`  ${l}`);
}

// 在做、有 PR、後面還有合併關卡的那件（trouble 的 458）：點開摘要，面板按鈕區有〔檢查通過後自動合併〕、沒勾、按得動；
// 勾上要按兩下：按一下還沒勾、旁邊出紅色〔確定啟用？〕，按那顆才照假資料的回覆變成勾著。截那個面板（真的控制程式那邊走流程小表沒有真的 PR，這格只在這裡截）。查完關掉面板。
async function checkMergeGrant(page, fx, out) {
  const job = fx.snapshot.jobs.find((j) => j.buttons?.B25 && j.state === 'working');
  if (!job) return ['在做的〔檢查通過後自動合併〕：假資料裡沒有在做、帶 B25 的工作'];
  await page.click(`#board [data-job="${job.id}"] button[data-button="B10"]`);
  const box = '#panel input[data-button="B25"]';
  if (!(await appear(page, box, 5000))) return [`在做的〔檢查通過後自動合併〕：工作 ${job.id} 的面板沒有那格`];
  const bad = [];
  const before = await page.evaluate((s) => {
    const b = document.querySelector(s);
    return { checked: b.checked, disabled: b.disabled, label: b.closest('label')?.textContent ?? '' };
  }, box);
  if (before.checked || before.disabled || before.label !== '檢查通過後自動合併') bad.push(`在做的〔檢查通過後自動合併〕：該沒勾、按得動、寫「檢查通過後自動合併」，現在勾著 ${before.checked}、停用 ${before.disabled}、寫「${before.label}」`);
  await snap(page.locator('#panel'), { path: join(out, 'going-pr-merge-grant.png') });
  await page.click(box);
  const sure = '#panel button.confirm[data-button="B25"]';
  if (!(await appear(page, sure))) return [...bad, '在做的〔檢查通過後自動合併〕：按一下沒出紅色的確認鈕'];
  if (await page.isChecked(box)) bad.push('在做的〔檢查通過後自動合併〕：按一下就勾上了，該按兩下');
  await snap(page.locator('#panel'), { path: join(out, 'going-pr-merge-grant-sure.png') });
  await gap(page);
  await page.click(sure);
  const on = await page.waitForFunction((s) => document.querySelector(s)?.checked === true, box, { timeout: 5000 }).then(() => true, () => false);
  if (!on) bad.push('在做的〔檢查通過後自動合併〕：勾了 5 秒內沒變成勾著');
  else await snap(page.locator('#panel'), { path: join(out, 'going-pr-merge-grant-on.png') });
  await page.click('#panel .ph .close');
  return bad;
}

// 同時跑幾份。不看這台幾顆核心：每份約吃一顆，機器忙時再多只會更容易截圖失敗。2026-12-24 在開發機試：
// 單獨跑 3 份、4 份各 5 次都過；跟接真控制程式那種同時起（換正式版時就是這樣），4 份 3 次、3 份 5 次裡各有一次截圖失敗。
// 用少一點的 3 份，截圖失敗由 snap 再截。
const AT_ONCE = 3;

// 照順序拿 tasks（{ name, run(browser) }），最多 AT_ONCE 份同時跑。每一路自己開一個瀏覽器：剪貼簿是整個瀏覽器共用的，
// 兩份同時按複製會讀到對方的。有一份丟錯就不再拿新的，等手上的跑完、瀏覽器都關掉才回；回丟錯的 [{ name, error }]。
// 每一段跑多久記在 task.ms。
async function runTogether(chromium, tasks) {
  const left = [...tasks];
  const failed = [];
  await Promise.all(Array.from({ length: Math.min(AT_ONCE, tasks.length) }, async () => {
    let browser = null;
    let name = '開瀏覽器';
    try {
      browser = await chromium.launch();
      while (left.length && !failed.length) {
        const task = left.shift();
        name = task.name;
        const from = Date.now();
        await task.run(browser);
        task.ms = Date.now() - from;
      }
    } catch (error) {
      failed.push({ name, error });
    } finally {
      await browser?.close().catch((error) => failed.push({ name: '關瀏覽器', error }));
    }
  }));
  return failed;
}

// 丟錯的每一份都印；最後丟第一個，結束碼照舊不是 0。
function throwFailed(failed) {
  if (!failed.length) return;
  for (const { name, error } of failed) console.error(`${name}：走到一半丟錯：${error?.stack ?? error}`);
  throw failed[0].error;
}

// ---- 假資料那種分成幾份跑（--part N/M，GitHub 上一台跑一份） ----

// 「2/3」→ { n: 2, of: 3 }；看不懂回 null。
export function parsePart(text) {
  const m = /^([1-9])\/([1-9])$/.exec(text ?? '');
  return m && Number(m[1]) <= Number(m[2]) ? { n: Number(m[1]), of: Number(m[2]) } : null;
}

// 比較久的那幾段大約幾秒，只用來分得平均、久的先跑，寫錯了不會漏查。沒列的當 6 秒。
// 在 4 核上量的；某一台明顯比別台久時，照結尾印的「最久的 5 段」重填。
export const SECS = {
  '試用時找到的畫面錯誤': 166,
  '試用後的修正': 130,
  '原地按兩下': 127,
  '新面板 normal 每件點開 寬 845': 83,
  '新面板 normal 每件點開 寬 1200': 70,
  '新面板的按鈕': 68,
  '新面板 normal 每件點開 寬 1920': 67,
  'from-store': 50,
  '新面板的操作': 43,
  '新面板 trouble 每件點開 寬 845': 41,
  '新面板 trouble 每件點開 寬 1200': 39,
  '按到一半收到新資料': 37,
  '新面板看得到原因 寬 1200': 36,
  '做到好': 35,
  '新面板看得到原因 寬 390': 33,
  '統籌工作全部結束': 33,
  'normal': 29,
  'many': 28,
  'planning': 26,
  '新面板 trouble 每件點開 寬 1920': 25,
  'planning-ready': 19,
  'trouble': 19,
  '版面不跑位': 18,
  'review': 17,
  '新面板其他待處理事項 寬 845': 15,
};
const secsOf = (task) => SECS[task.name] ?? 6;

// 把全部的段分成 total 份，回每一份有哪幾段。同樣的輸入每次分得一樣，合起來剛好是全部。
// 情境（kind 是 scene）一律在第 1 份：面板、左欄清單那幾個「一項都沒比到就算錯」的數字是所有情境加起來的，拆開會誤判。
// 其他由久到短，一段一段放進目前最輕的那份。
export function splitChecks(tasks, total) {
  const parts = Array.from({ length: total }, () => ({ secs: 0, tasks: [] }));
  const put = (part, task) => {
    part.secs += secsOf(task);
    part.tasks.push(task);
  };
  for (const t of tasks) if (t.kind === 'scene') put(parts[0], t);
  for (const t of longestFirst(tasks.filter((x) => x.kind !== 'scene'))) put(parts.reduce((a, b) => (b.secs < a.secs ? b : a)), t);
  return parts.map((p) => p.tasks);
}
// 這一份要跑哪幾段；沒分份（part 是 null）就是全部、照原本的順序。
export const tasksOf = (all, part) => (part ? longestFirst(splitChecks(all, part.of)[part.n - 1]) : all);
const longestFirst = (tasks) => [...tasks].sort((a, b) => secsOf(b) - secsOf(a));

// 比到的數字是 0 就代表那項檢查空轉，要算錯。每個數字是哪幾段加出來的：[數字, 記在哪一種對不上, 那幾段的種類或名字]。
// 「還沒配對時的清單」也會加 listPresses，不寫：那一段只有它在也不算比夠。
const COUNTED = [
  ['panels', 'panel', { kind: 'scene' }],
  ['lists', 'lists', { kind: 'scene' }],
  ['listJumps', 'lists', { kind: 'scene' }],
  ['menu', 'lists', { kind: 'scene' }],
  ['listPresses', 'lists', { name: '清單上的按鈕' }],
  ['replies', 'press', { name: '每種回應' }],
  ['held', 'press', { name: '按到一半收到新資料' }],
  ['placed', 'press', { name: '原地按兩下' }],
  ['typing', 'typing', { kind: 'typing' }],
  ['fixes', 'fixes', { kind: 'fixes' }],
  ['tryout', 'tryout', { kind: 'tryout' }],
  ['work', 'work', { kind: 'work' }],
];
// 這一份該比到、卻是 0 的有哪幾項，回 [{ what, into }]。all 是全部的段、mine 是這一份的。
// 在別份的不報；全部的段裡都找不到（那一段改名了）就丟錯，不然那項檢查會默默消失。
export function emptyKinds(all, mine, counts) {
  return COUNTED.filter(([what, , by]) => {
    const from = (tasks) => tasks.some((t) => (by.kind ? t.kind === by.kind : t.name === by.name));
    if (!from(all)) throw new Error(`「${what}」綁的那一段（${by.kind ?? by.name}）不見了：改名的話 COUNTED 要一起改`);
    return from(mine) && !counts[what];
  }).map(([what, into]) => ({ what, into }));
}

// 舊首頁那幾段：按鈕送出與打到一半的字，只在寬 1000，各自開新頁。url 是假後端，quick 是不等那 0.25 秒的那支。
export function oldFlows({ url, quick, doc, loadFx, out }) {
  const home = `${url}index.html`;
  return [
    { kind: 'press', name: '兩次確認與連按', go: (b) => checkTwice(b, `${home}?f=normal`, doc) },
    { kind: 'press', name: '手滑', go: (b) => checkSlip(b, home) },
    { kind: 'press', name: '做到好', go: (b) => checkThrough(b, home, out) },
    { kind: 'press', name: '要你本人看', go: (b) => checkLook(b, home, out) },
    { kind: 'press', name: '另一個 AI 查到的', go: (b) => checkCheckup(b, home, out) },
    { kind: 'press', name: '另一個 AI 看卡住', go: (b) => checkStall(b, home, out) },
    { kind: 'press', name: '統籌工作的勾', go: (b) => checkLead(b, home, out) },
    { kind: 'press', name: '統籌工作全部結束', go: (b) => checkLeadDone(b, home, out) },
    { kind: 'press', name: '原因框', go: async (b) => checkReason(b, `${home}?f=trouble`, await loadFx('trouble')) },
    { kind: 'press', name: '版面不跑位', go: (b) => checkSteady(b, home) },
    { kind: 'press', name: '每種回應', go: async (b) => checkReplies(b, `${home}?f=act-replies`, await loadFx('act-replies'), doc) },
    { kind: 'press', name: '斷線', go: (b) => checkDown(b, `${home}?f=normal`, doc) },
    { kind: 'press', name: '面板的複製', go: (b) => checkPanelCopy(b, home) },
    { kind: 'press', name: '暫停的卡', go: (b) => checkPausedCopy(b, `${home}?f=normal`, out) },
    { kind: 'press', name: '收尾的複製與〔合併〕', go: async (b) => checkWrap(b, `${home}?f=wrap-up`, await loadFx('wrap-up')) },
    { kind: 'typing', name: '打到一半的字', go: async (b) => checkTyping(b, `${home}?f=normal`, await loadFx('normal')) },
    { kind: 'lists', name: '清單上的按鈕', go: (b) => checkListPresses(b, `${home}?f=normal`) },
    { kind: 'press', name: '按到一半收到新資料', go: (b) => checkHeld(b, home, out) },
    { kind: 'press', name: '原地按兩下', go: (b) => checkInPlace(b, `${quick}index.html`) },
    { kind: 'lists', name: '還沒配對時的清單', go: async (b) => checkListsLocked(b, `${home}?f=unpaired`, await loadFx('unpaired')) },
    { kind: 'lists', name: '回顧中的〔看摘要〕', go: (b) => checkReviewLinks(b, `${home}?f=review`) },
    { kind: 'fixes', name: '試用時找到的畫面錯誤', go: (b) => checkFixes(b, home, doc) },
    { kind: 'tryout', name: '試用後的修正', go: (b) => checkTryout(b, home) },
  ];
}

async function runFixtures(chromium, part = null) {
  const out = resolve(arg('--out') ?? join(REPO, 'target', 'web-shots'));
  await mkdir(out, { recursive: true });
  const srv = await start({ port: 0 });
  const quick = await start({ port: 0, delay: 0 }); // 「原地按兩下」要開幾百次面板，不等假後端那 0.25 秒
  const names = await fixtureNames();
  const total = { hscroll: 0, console: 0, csp: 0, small: 0, contrast: 0, top: 0, board: 0, panel: 0, lists: 0, press: 0, typing: 0, week: 0, pick: 0, fixes: 0, tryout: 0, work: 0 };
  const order = [...(await kindOrderFromDoc())];
  const doc = await replyTextsFromDoc();
  const mockups = arg('--mockups');
  let side = null;
  let all; // 全部的段
  let mine; // 這一份要跑的，沒分份就是全部
  let fixesRun = null;
  let tryoutRun = null;
  const started = Date.now();
  const slowest = { ms: 0, name: null };
  try {
    // 每份情境、每一段要印的先收著，全部跑完照這裡的順序印，才不會交錯。
    const said = new Map(names.map((name) => [name, []]));
    const checkOne = async (browser, name) => {
      const say = said.get(name);
      const own = { week: 0, pick: 0 };
      const fx = JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', `${name}.json`), 'utf8'));
      const panelFile = join(WEB_ROOT, 'fixtures', 'panels', `${name}.json`);
      const panels = existsSync(panelFile) ? JSON.parse(await readFile(panelFile, 'utf8')) : null;
      const want = expectedTop(fx);
      const wantBoard = expectedBoard(fx);
      const wantWeek = expectedWeek(fx);
      for (const width of WIDTHS) {
        const { page, consoleErrors, presses } = await openPage(browser, width, `${srv.url}index.html?f=${name}`);
        const ready = await waitReady(page);
        const m = await measure(page);
        // 先截圖再試按 Enter，截圖才是剛打開的樣子。
        await snap(page, { path: join(out, `${name}-${width}.png`), fullPage: true });
        const topBad = ready ? compareTop(want, await shownTop(page, presses)) : ['頁面沒畫完（body 沒有 data-ready）'];
        const boardBad = [];
        const weekBad = [];
        const pickBad = [];
        const mOpen = { hscroll: false, csp: [], findings: [], checked: 1 };
        const mBoard = { hscroll: false, csp: [], findings: [], checked: 1 };
        if (ready && fx.snapshot.mode === 'planning') {
          // 規劃中一打開就是挑選欄：寬 500 佔滿全寬、總表收起，按〔← 回總表〕才是總表（跟示意圖 planning-500 比的是那張）。
          const full = await page.evaluate(() => {
            const p = document.getElementById('panel');
            const b = document.getElementById('board');
            return { panel: !p.hidden && p.getBoundingClientRect().width, board: b.getClientRects().length > 0 };
          });
          if (!full.panel) pickBad.push('規劃中一打開沒有挑選欄');
          else if (width < 1000 && (full.board || full.panel < width - 40)) pickBad.push(`寬 ${width} 挑選欄寬 ${Math.round(full.panel)}、總表${full.board ? '看得到' : '收起'}，該佔滿全寬、總表收起`);
          if (width === WIDTHS[0]) pickBad.push(...(await checkPicker(page, wantWeek, own)), ...(await checkPickerWays(page, fx, wantWeek, panels, own)));
          if (width < 1000) {
            await page.click('#panel .back');
            Object.assign(mBoard, await measure(page));
            await snap(page, { path: join(out, `${name}-${width}-board.png`), fullPage: true });
          }
        }
        if (ready) {
          boardBad.push(...(await checkFresh(page, wantBoard, width, order)));
          weekBad.push(...(await checkWeek(page, fx, wantWeek, width, own)));
          // 早會稿先攤開（句數、複製），回顧中再拿它點一句找那件。
          if (width === WIDTHS[0] && fx.snapshot.standup) weekBad.push(...(await checkStandup(page, wantWeek, own)));
          if (width === WIDTHS[0] && fx.snapshot.mode === 'review') weekBad.push(...(await checkReveal(page, fx, own)));
          if (width === WIDTHS[0] && ['normal', 'unpaired', 'offline'].includes(name)) boardBad.push(...(await checkButtons(page, fx, name, presses, doc)));
          // 按〔全部攤開〕：每件該出現的恰好一次；量攤開後的字與對比、截圖；再切〔依主線〕數一次。
          await page.click('#board button[data-button="B09"]');
          boardBad.push(...(await countBoard(page, wantBoard, '全部攤開')));
          // 要看著內容才按的（核准、示意圖可以、合併、方向對、改完成條件）不放在總表的列上：沒打開看過就按得到，等於沒看就同意。
          // 「收尾」那塊（#wrap，畫在總表裡）的〔合併〕是故意直接給的，不算。
          const blind = await page.$$eval('#board button[data-button]', (els, ids) => els.filter((e) => ids.includes(e.dataset.button) && !e.closest('#wrap')).map((e) => `#${e.closest('[data-job]')?.dataset.job}〔${e.textContent}〕`), [...NEEDS_PANEL]);
          if (blind.length) boardBad.push(`總表的列上不該有要打開看過才按的：${blind.join('、')}`);
          weekBad.push(...(await checkPicks(page, fx, wantWeek, own)));
          Object.assign(mOpen, await measure(page));
          await snap(page, { path: join(out, `${name}-${width}-open.png`), fullPage: true });
          if (name === 'trouble' && width === WIDTHS[0]) boardBad.push(...(await checkMergeGrant(page, fx, out)));
          await page.click('#board .seg button:has-text("依主線")');
          boardBad.push(...(await countBoard(page, wantBoard, '依主線')));
          await page.click('#board .seg button:has-text("依狀態")');
          if (name === 'normal' && width === WIDTHS[0]) boardBad.push(...(await checkSearch(page, fx, wantBoard)));
        }
        await page.close();
        if (ready && fx.snapshot.mode === 'planning' && width === WIDTHS[0]) {
          pickBad.push(...(await checkDrag(browser, `${srv.url}index.html?f=${name}`, own)), ...(await checkPickerActs(browser, `${srv.url}index.html?f=${name}`, fx, own)));
          if (name === 'planning') weekBad.push(...(await checkWeekEdits(browser, `${srv.url}index.html?f=${name}`, fx, own)), ...(await checkWeekApplied(browser, `${srv.url}index.html?f=${name}`, fx, own)));
        }
        // 右側面板：另開一頁（上面按過按鈕，畫面已經不是原文的樣子）。有面板假資料的每列都打開，沒有的查拿不到內容那行。
        const pn = panels
          ? await checkPanels(browser, `${srv.url}index.html?f=${name}`, fx, panels, name, width, out)
          : { measures: [], ...(await checkPanelMiss(browser, `${srv.url}index.html?f=${name}`, fx, width)) };
        consoleErrors.push(...pn.consoleErrors);
        // 左欄清單：寬 1000 逐項點左欄；寬 500 走〔選單〕。
        const ls = width === WIDTHS[0]
          ? await checkLists(browser, `${srv.url}index.html?f=${name}`, fx, panels, name, out)
          : fx.snapshot ? { slowest: 0, ...(await checkMenu(browser, `${srv.url}index.html?f=${name}`, fx, panels, name, out)) } : { bad: [], measures: [], consoleErrors: [], slowest: 0 };
        consoleErrors.push(...ls.consoleErrors);
        if (ls.slowest > slowest.ms) Object.assign(slowest, { ms: ls.slowest, name });
        const pm = [...pn.measures, ...ls.measures];
        const found = [...m.findings, ...mOpen.findings, ...mBoard.findings, ...pm.flatMap((x) => x.findings)];
        const small = found.filter((f) => f.type === 'small');
        const contrast = found.filter((f) => f.type === 'contrast');
        total.hscroll += (m.hscroll ? 1 : 0) + (mOpen.hscroll ? 1 : 0) + (mBoard.hscroll ? 1 : 0) + pm.filter((x) => x.hscroll).length;
        total.console += consoleErrors.length;
        total.csp += m.csp.length + mOpen.csp.length + mBoard.csp.length + pm.reduce((n, x) => n + x.csp.length, 0);
        total.panel += pn.bad.length;
        total.lists += ls.bad.length;
        total.small += small.length;
        total.contrast += contrast.length;
        total.top += topBad.length;
        total.board += boardBad.length;
        total.week += weekBad.length;
        total.pick += pickBad.length;
        const lines = [
          ...(m.hscroll ? ['有橫向捲動'] : []),
          ...(mOpen.hscroll ? ['全部攤開後有橫向捲動'] : []),
          ...(mBoard.hscroll ? ['回總表後有橫向捲動'] : []),
          ...pm.filter((x) => x.hscroll).map((x) => `打開「${x.cat}」面板後有橫向捲動`),
          ...consoleErrors.map((e) => `主控台錯誤：${e}`),
          ...[...m.csp, ...mOpen.csp, ...mBoard.csp, ...pm.flatMap((x) => x.csp)].map((c) => `安全設定攔截：${c}`),
          ...small.map((f) => `字太小 ${f.detail}：${f.label}`),
          ...contrast.map((f) => `對比不夠 ${f.detail}：${f.label}`),
          ...topBad.map((b) => `頁頂對不上：${b}`),
          ...boardBad.map((b) => `總表對不上：${b}`),
          ...pn.bad.map((b) => `面板對不上：${b}`),
          ...ls.bad.map((b) => `左欄清單對不上：${b}`),
          ...weekBad.map((b) => `每週內容對不上：${b}`),
          ...pickBad.map((b) => `挑選欄對不上：${b}`),
        ];
        if (m.checked === 0 || mOpen.checked === 0 || pm.some((x) => x.checked === 0)) {
          lines.push('一段字都沒量到');
          total.top++;
        }
        if (lines.length) {
          say.push(`${name} 寬 ${width}：`, ...lines.map((l) => `  ${l}`));
        }
      }
      if (fx.snapshot.mode === 'planning' && !own.pick) {
        say.push(`${name}：挑選欄一件都沒比到`);
        total.pick++;
      }
      // 每週內容比到 0 項就是檢查空轉（例如選擇器對不上畫面），算錯。
      if (['planning', 'review', 'normal'].includes(name) && !own.week) {
        say.push(`${name}：每週內容一項都沒比到`);
        total.week++;
      }
      seen.week += own.week;
      seen.pick += own.pick;
    };
    // 不存在的情境（後端回 404，瀏覽器自己印的那行不算錯）：只查頁頂退路，不截圖、不算進情境數。
    let missed = null;
    const checkMissing = async (browser) => {
      const { page, consoleErrors, presses } = await openPage(browser, WIDTHS[0], `${srv.url}index.html?f=${MISSING}`, { expectNet: true });
      await waitReady(page);
      const got = await shownTop(page, presses);
      await page.close();
      missed = { consoleErrors, bad: compareTop({ conn: 'unstable', connText: '連線中斷', paired: 'no', sys: ['no_data'], b01: 'none', staleText: null }, got) };
    };

    const loadFx = async (n) => JSON.parse(await readFile(join(WEB_ROOT, 'fixtures', `${n}.json`), 'utf8'));
    const flows = [
      ...oldFlows({ url: srv.url, quick: quick.url, doc, loadFx, out }),
      ...workCheck({ openPage, setClock, measure, snap, refetch, fileRefRoutes, base: srv.url, out }).map((t) => ({ kind: 'work', ...t })),
      ...preventCheck({ openPage, measure, snap, base: srv.url, out }).map((t) => ({ kind: 'work', ...t })),
    ].map((f) => ({ ...f, run: async (b) => (f.got = await f.go(b)), result: () => f.got }));
    const scenes = [
      ...names.map((name) => ({ kind: 'scene', name, run: (b) => checkOne(b, name) })),
      { kind: 'scene', name: `?f=${MISSING}`, run: checkMissing },
    ];
    // 最久的三段先起，才不會最後只剩它們在跑。
    const long = flows.filter((f) => f.kind === 'fixes' || f.kind === 'tryout' || f.name === '原地按兩下');
    all = [...long, ...scenes, ...flows.filter((f) => !long.includes(f))];
    mine = tasksOf(all, part);
    const failed = await runTogether(chromium, mine);
    for (const lines of said.values()) for (const l of lines) console.log(l);
    if (missed) {
      if (missed.consoleErrors.length || missed.bad.length) {
        console.log(`?f=${MISSING}：`);
        report([...missed.consoleErrors.map((e) => `主控台錯誤：${e}`), ...missed.bad.map((b) => `頁頂對不上：${b}`)]);
      }
      total.console += missed.consoleErrors.length;
      total.top += missed.bad.length;
    } else if (!failed.length && mine.some((t) => t.name === `?f=${MISSING}`)) {
      throw new Error(`?f=${MISSING}：跑完了卻沒有回結果`);
    }
    for (const { kind, name: title, result } of flows.filter((f) => mine.includes(f))) {
      const r = result();
      if (!r) {
        // 有一份丟錯、這段沒跑到：下面 throwFailed 會整支當失敗。沒人丟錯卻沒有結果，就是這段漏了回，不能當成過。
        if (!failed.length) throw new Error(`${title}：跑完了卻沒有回結果`);
        continue;
      }
      if (kind === 'fixes') fixesRun = r;
      if (kind === 'tryout') tryoutRun = r;
      total[kind] += r.bad.length;
      if (kind === 'work') seen.work += r.n;
      if (r.drawn !== undefined) seen.drawn = `${r.drawn} 毫秒`;
      total.console += r.consoleErrors.length;
      if (r.bad.length || r.consoleErrors.length) {
        console.log(kind === 'work' ? `${title}：` : `${title}（寬 ${WIDTHS[0]}）：`);
        report([...r.consoleErrors.map((e) => `主控台錯誤：${e}`), ...r.bad.map((b) => `${{ press: '按鈕回應', typing: '打字', lists: '左欄清單', fixes: '修過的錯誤', tryout: '試用修正', work: '新面板' }[kind]}對不上：${b}`)]);
      }
    }
    sayDropped();
    throwFailed(failed);
    if (mockups) throwFailed(await runTogether(chromium, [{ name: '並排', run: async (b) => (side = await sideBySide(b, `${srv.url}index.html`, resolve(mockups), out)) }]));
  } finally {
    srv.server.close();
    quick.server.close();
  }
  const rel = out.startsWith(REPO) ? out.slice(REPO.length + 1) + '/' : out;
  if (side) {
    for (const p of side.made) console.log(`並排：${p}`);
    if (side.missing.length) console.log(`並排：示意圖資料夾裡找不到 ${side.missing.join('、')}`);
  }
  for (const { what, into } of emptyKinds(all, mine, { ...seen, fixes: fixesRun?.n, tryout: tryoutRun?.n })) {
    console.log(`一項都沒比到：${what}`);
    total[into]++;
  }
  console.log(`最久的 5 段：${[...mine].sort((a, b) => b.ms - a.ms).slice(0, 5).map((t) => `${t.name} ${Math.round(t.ms / 1000)} 秒`).join('、')}`);
  const what = [
    ...(part ? [`第 ${part.n} 份（共 ${part.of} 份）${mine.length} 段`] : []),
    ...(mine.some((t) => t.kind === 'scene') ? [`${names.length} 份情境 × 寬 ${WIDTHS.join('、')}（剛打開、全部攤開、每類面板各量一次）`] : []),
  ].join('，');
  console.log(
    `${what}：橫向捲動 ${total.hscroll}、主控台錯誤 ${total.console}、安全設定攔截 ${total.csp}、` +
      `小於 ${MIN_PX}px 的字 ${total.small}、對比不夠 ${total.contrast}、頁頂對不上 ${total.top}、總表對不上 ${total.board}、` +
      `面板對不上 ${total.panel}、左欄清單對不上 ${total.lists}（比了 ${seen.lists} 項、選單裡 ${seen.menu} 項、點進去再回來 ${seen.listJumps} 次、按了 ${seen.listPresses} 顆，打開最慢 ${Math.round(slowest.ms)} 毫秒在 ${slowest.name}）、按鈕回應對不上 ${total.press}、打字對不上 ${total.typing}、` +
      `每週內容對不上 ${total.week}（比了 ${seen.week} 項）、挑選欄對不上 ${total.pick}（比了 ${seen.pick} 件）、修過的錯誤對不上 ${total.fixes}（查了 ${fixesRun?.n ?? 0} 條）、` +
      `試用修正對不上 ${total.tryout}（查了 ${tryoutRun?.n ?? 0} 條）、新面板對不上 ${total.work}（查了 ${seen.work} 項，一千多件的重畫最快 ${seen.drawn}（只印出來，不算對錯））` +
      `（數了 ${seen.jobs} 列工作、比了 ${seen.youRows} 列等你的類別、${seen.buttons} 顆會改東西的按鈕、` +
      `${seen.panels} 個面板（${seen.panelCats.size} 種類別）與裡面 ${seen.panelButtons} 顆按鈕、${seen.replies} 筆回應與 ${seen.replyKinds.size} 種送出情況、${seen.typing} 種打字情況、原地按兩下 ${seen.placed} 次（${seen.placedOf}）；` +
      `共 ${Math.round((Date.now() - started) / 1000)} 秒）；截圖在 ${rel}`,
  );
  return allClear(total) && !(side && side.missing.length);
}

// 起一支控制程式打真的：資料檔、流水帳都在暫存資料夾，埠隨便挑。回 {url, child, dir, stop}。web-idle-cpu.mjs 也用。
// more(暫存資料夾) 回另外要帶的參數。
export async function startForeman(bin, more = async () => []) {
  const { dir, own, drop } = tempHome('foreman-web-');
  const db = join(dir, 'foreman.db');
  const run = promisify(execFile);
  const exe = resolve(bin);
  const job = (title) => {
    const got = run(exe, ['job', 'new', join(REPO, 'examples', 'tables', 'demo-gates.toml'), '--project', 'demo', '--title', title, '--given', 'extra=false', '--db', db]);
    own(got.child);
    return got;
  };
  await job('網頁檢查');
  const child = own(spawn(exe, ['run', '--ledger', join(dir, 'ledger'), '--tables', join(REPO, 'examples', 'tables'), '--db', db, '--web-port', '0', '--ai', 'fake', ...(await more(dir))], { stdio: ['ignore', 'pipe', 'inherit'] }));
  const stop = async () => {
    if (alive(child)) {
      const gone = once(child, 'exit');
      child.kill('SIGTERM');
      await gone;
    }
    await drop();
  };
  let said = '';
  const url = await new Promise((ok, fail) => {
    const timer = setTimeout(() => fail(new Error(`控制程式 10 秒沒印出「網頁：」：${said}`)), 10_000);
    child.stdout.on('data', (d) => {
      said += d;
      const m = /^網頁：(http\S+)$/m.exec(said);
      if (m) {
        clearTimeout(timer);
        ok(m[1]);
      }
    });
    child.once('exit', () => fail(new Error(`控制程式自己停了：${said}`)));
  }).catch(async (e) => {
    await stop();
    throw e;
  });
  return { url, child, db, exe, job, stop };
}

// 打真的控制程式。
// 兩邊同時走：共用一支控制程式的那幾段一段接一段；整關驗收自己另起一支、自己的資料夾，互不影響。
async function runForeman(chromium, bin) {
  const out = resolve(arg('--out') ?? join(REPO, 'target', 'web-shots-real'));
  await mkdir(out, { recursive: true });
  const bad = [];
  const four = [];
  const work = [];
  const failed = await runTogether(chromium, [
    { name: '共用一支控制程式的那幾段', run: (b) => walkShared(b, bin, out, bad) },
    { name: '新面板', run: async (b) => work.push(...(await walkWork(b, { bin, out, startForeman, openButtons, openPage, measure, snap, key: FLOW_KEY }))) },
    { name: '整關驗收', run: async (b) => four.push(...(await walkStageFour(b, resolve(bin), out))) },
  ]);
  bad.push(...four, ...work);
  // 走到一半丟錯時，前面找到的問題也要先印出來：不然只看得到最後那句錯。
  report(bad);
  sayDropped();
  throwFailed(failed);
  console.log(`真的控制程式（寬 ${WIDTHS[0]}）：${bad.length} 處；截圖在 ${out}`);
  return allClear({ bad: bad.length });
}

// 找到的問題直接加進 bad：走到一半丟錯時，叫的人手上還有前面找到的。
async function walkShared(browser, bin, out, bad) {
  const f = await startForeman(bin);
  try {
    const homes = [];
    const { page, consoleErrors } = await openPage(browser, WIDTHS[0], `${f.url}index.html`);
    page.on('request', (r) => new URL(r.url()).pathname === '/api/home' && homes.push(r.url()));
    if (!(await waitReady(page))) bad.push('頁面沒畫完（body 沒有 data-ready）');
    const look = async (name, on = page) => {
      await on.mouse.move(0, 0);
      const m = await measure(on);
      await snap(on, { path: join(out, `${name}.png`), fullPage: true });
      if (m.hscroll) bad.push(`${name}：有橫向捲動`);
      if (!m.checked) bad.push(`${name}：一段字都沒量到`);
      bad.push(...m.csp.map((c) => `${name}：安全設定攔截：${c}`), ...m.findings.map((x) => `${name}：${x.type === 'small' ? '字太小' : '對比不夠'} ${x.detail}：${x.label}`));
    };
    const text = (sel) => page.textContent(sel);
    if ((await text('#conn-text')) !== '連線正常') bad.push(`連線燈寫「${await text('#conn-text')}」`);
    if (!(await text('#sys')).includes('網頁按鈕未啟用。 請在自己的終端機執行 foreman web pair')) bad.push(`按鈕沒開那行寫「${await text('#sys')}」`);
    // 記下的事接上了：按鈕沒開時〔記下〕按不動，不再寫「尚未支援」。
    if (!(await page.locator('#cap-btn').isDisabled()) || (await text('#cap-res')) === '尚未支援') bad.push(`按鈕沒開時〔記下〕該按不動、不寫尚未支援，現在旁邊寫「${await text('#cap-res')}」`);
    await look('real-closed');
    // 有寫入就自己重拿：在外面用指令開一件，不碰網頁。
    await page.waitForTimeout(500);
    const before = homes.length;
    await f.job('通知');
    const got = await page.waitForRequest((r) => new URL(r.url()).pathname === '/api/home', { timeout: 1000 }).then(() => true, () => homes.length > before);
    if (!got) bad.push('用指令開一件之後一秒內沒有自己重拿');
    bad.push(...consoleErrors.map((e) => `主控台錯誤：${e}`));
    await page.close();
    bad.push(...(await walkFlow(browser, f, out, look)));
    bad.push(...(await pressFromBothNames(browser, f)));
    bad.push(...(await walkMore(browser, f, look)));
    bad.push(...(await walkWrap(browser, f, look)));
    bad.push(...(await walkDrop(browser, f, look)));
    bad.push(...(await walkAsk(browser, f, look)));
    bad.push(...(await walkChat(browser, f, look)));
    bad.push(...(await walkPause(browser, f, look)));
    bad.push(...(await walkUpgrade(browser, f, look)));
  } finally {
    await f.stop();
  }
}

// 網頁後端只收「這一頁自己」送的按鈕（看瀏覽器帶的來源）：從 127.0.0.1 與 localhost 各打開一次、各按〔全部看過〕，都要收下；
// 別的網頁（同一台、別的埠）替你送的要被拒。鑰匙是 walkFlow 寫進暫存資料檔的那把。
async function pressFromBothNames(browser, f) {
  const bad = [];
  for (const host of ['127.0.0.1', 'localhost']) {
    const url = `${f.url.replace('127.0.0.1', host)}index.html`;
    const { page, consoleErrors } = await openPage(browser, WIDTHS[0], url);
    try {
      await page.evaluate((k) => localStorage.setItem('foreman.key.v1', k), FLOW_KEY);
      await page.reload({ waitUntil: 'load' });
      if (!(await waitReady(page))) {
        bad.push(`從 ${host} 打開：頁面沒畫完`);
        continue;
      }
      const [res] = await Promise.all([
        page.waitForResponse((r) => new URL(r.url()).pathname === '/api/press', { timeout: 5000 }).catch(() => null),
        page.click('button[data-button="B08"]:not([disabled])', { timeout: 5000 }).catch(() => {}),
      ]);
      const origin = res && (await res.request().allHeaders()).origin;
      const reply = res && (await res.json().catch(() => null));
      if (!res) bad.push(`從 ${host} 打開：〔全部看過〕按不到或沒送出`);
      else if (res.status() !== 200 || reply?.ok !== true) bad.push(`從 ${host} 打開：〔全部看過〕沒收下（來源 ${origin}）：${res.status()} ${JSON.stringify(reply)}`);
      else if (origin !== new URL(url).origin) bad.push(`從 ${host} 打開：瀏覽器帶的來源是 ${origin}，沒驗到比對`);
      bad.push(...consoleErrors.map((e) => `從 ${host} 打開：主控台錯誤：${e}`));
    } finally {
      await page.close();
    }
  }
  const other = await fetch(`${f.url}api/press`, { method: 'POST', headers: { 'Content-Type': 'application/json', 'X-Now-Key': FLOW_KEY, Origin: 'http://127.0.0.1:9' }, body: '{}' });
  if (other.status !== 403) bad.push(`別的網頁送的按鈕沒被拒：${other.status}`);
  return bad;
}

// 走完整條流程：在暫存資料檔寫一把鑰匙、打開按鈕（`foreman web pair` 刻意不給 AI 取碼，只動這支自己開的暫存檔），
// 用走流程小表（crates/foreman/tests/fixtures/web-flow/，每格都是假 AI）開一件標高的工作，在網頁依序按
// 〔確認方向〕〔示意圖確認，繼續〕〔修改完成條件〕〔退回重寫〕〔計畫審查通過後直接執行〕〔核准〕〔開始實作〕，每一步不重新整理、等通知換畫面；
// 到合併頁看逐條結果、〔修改完成條件〕改成第 2 版，查〔合併〕停用、寫原因。
const FLOW_KEY = '5eed'.repeat(16);

// 面板「完成條件」那格現在畫的：版號那句、每條 [原文, 狀態]（狀態是 class 上的 met／not_met／cant_tell／none）、舊版那句。
const criteria = (page) => page.evaluate(() => {
  const box = document.querySelector('#panel .crit');
  const vds = box ? [...box.querySelectorAll(':scope > .vd')] : [];
  return {
    head: box?.previousElementSibling?.textContent ?? '',
    items: vds.map((v) => [v.nextElementSibling?.firstChild?.textContent ?? '', ['met', 'not_met', 'cant_tell', 'none'].find((c) => v.classList.contains(c)) ?? '']),
    stale: document.querySelector('#panel .crit-stale')?.textContent ?? '',
  };
});

function criteriaSays(got, where, head, items) {
  const bad = [];
  if (!got.head.startsWith(head)) bad.push(`走流程：${where}完成條件那句該開頭是「${head}」，寫的是「${got.head}」`);
  if (JSON.stringify(got.items) !== JSON.stringify(items)) bad.push(`走流程：${where}完成條件該是 ${JSON.stringify(items)}，畫的是 ${JSON.stringify(got.items)}`);
  return bad;
}

// 面板上按〔修改完成條件〕攤開編輯框，換成 `lines`、寫理由、按〔送出完成條件〕，等編輯框收起（送成功才收）。
async function editCriteria(page, id, lines, why, where, bad, opened = async () => {}) {
  const open = '#panel .crit-act button[data-button="B71"]';
  if (!(await page.waitForSelector(`${open}:not([disabled])`, { timeout: 10_000 }).then(() => true, () => false))) {
    bad.push(`走流程：${where}〔修改完成條件〕按不到`);
    return false;
  }
  await page.click(open);
  await page.fill(`#panel textarea[data-draft="crit:${id}"]`, lines.join('\n'));
  await page.fill(`#panel textarea[data-draft="critwhy:${id}"]`, why);
  await opened();
  await page.click('#panel .crit-edit button[data-button="B71"]');
  const closed = await page.waitForSelector('#panel .crit-edit', { state: 'detached', timeout: 10_000 }).then(() => true, () => false);
  if (!closed) bad.push(`走流程：${where}〔送出完成條件〕10 秒內沒收起編輯框（${await page.textContent('#panel .res').catch(() => '沒有回覆')}）`);
  return closed;
}

// 在暫存資料檔寫那把鑰匙、打開按鈕。
async function openButtons(file) {
  const { DatabaseSync } = await import('node:sqlite');
  const { createHash } = await import('node:crypto');
  // 控制程式開著同一個資料檔：撞到它在寫時等一下，不要直接丟錯。
  const db = new DatabaseSync(file);
  db.exec('PRAGMA busy_timeout = 5000');
  db.prepare('INSERT INTO pair_keys (sha, at) VALUES (?, ?)').run(createHash('sha256').update(FLOW_KEY).digest('hex'), Date.now());
  db.prepare('INSERT INTO web_state (id, buttons_open, buttons_at, seen_all_at) VALUES (1, 1, ?, NULL) ON CONFLICT(id) DO UPDATE SET buttons_open = 1, buttons_at = excluded.buttons_at').run(Date.now());
  db.close();
}

async function walkFlow(browser, f, out, look) {
  const bad = [];
  await openButtons(f.db);
  const dir = join(dirname(f.db), 'flow');
  await cp(join(REPO, 'crates', 'foreman', 'tests', 'fixtures', 'web-flow'), dir, { recursive: true });
  for (const n of await readdir(join(dir, 'prompts'))) {
    const p = join(dir, 'prompts', n);
    await writeFile(p, (await readFile(p, 'utf8')).replaceAll('{{DIR}}', dir));
  }
  const run = promisify(execFile);
  const { stdout } = await run(f.exe, ['job', 'new', join(dir, 'table.toml'), '--project', 'shop', '--title', '購物車改排法', '--now', '--given', 'risk=high', '--db', f.db]);
  const id = openedJob(stdout, f.db);
  if (!Number.isInteger(id)) return [`走流程：開工作沒印出編號：${stdout}`];
  const { page, consoleErrors } = await openPage(browser, WIDTHS[0], `${f.url}index.html`);
  try {
    await page.evaluate((k) => localStorage.setItem('foreman.key.v1', k), FLOW_KEY);
    await page.reload({ waitUntil: 'load' });
    if (!(await waitReady(page))) return ['走流程：頁面沒畫完'];
    let navs = 0;
    page.on('framenavigated', (fr) => fr === page.mainFrame() && navs++);
    const row = `#board [data-job="${id}"]`;
    const kindIs = (label) => page.waitForFunction((l) => document.querySelector('#panel .kindline')?.textContent === l, label, { timeout: 30_000 }).then(() => true, () => false);
    const version = () => page.evaluate(async (i) => (await (await fetch('api/home', { cache: 'no-store' })).json()).jobs.find((j) => j.id === i)?.version, id);
    const click = async (sel, what) => {
      const ok = await page.waitForSelector(`${sel}:not([disabled])`, { timeout: 10_000 }).then(() => true, () => false);
      if (!ok) {
        bad.push(`走流程：${what}按不到`);
        return false;
      }
      await page.click(sel);
      return true;
    };
    const step = async (label, shot, sel, what, twice = false) => {
      if (!(await kindIs(label))) {
        bad.push(`走流程：面板等不到「${label}」，現在是「${await page.textContent('#panel .kindline').catch(() => '（沒有面板）')}」`);
        return false;
      }
      await look(shot, page);
      await gap(page); // 剛換到這一關，0.6 秒內按不算
      if (!(await click(sel, what))) return false;
      if (twice) {
        await gap(page);
        if (!(await click(sel, `${what}（第二下）`))) return false;
      }
      return true;
    };
    if (!(await click(`${row} button[data-button="B10"]`, '〔檢視摘要〕'))) return bad;
    // 〔做到好〕：方向還是要你按這一次。在這張卡上按兩下、列上寫「做到好中」，按〔停止〕就照舊一關一關問。
    if (!(await kindIs('方向確認'))) return [...bad, '走流程：面板等不到「方向確認」'];
    const b83 = `${row} button[data-button="B83"]`;
    await gap(page); // 剛換到方向確認，0.6 秒內按不算
    if (!(await click(b83, '〔做到好〕'))) return bad;
    await gap(page);
    if (!(await click(b83, '〔做到好〕（第二下）'))) return bad;
    const going = await page.waitForFunction((s) => document.querySelector(`${s} .acts .thru`)?.textContent.startsWith('做到好進行中（'), row, { timeout: 10_000 }).then(() => true, () => false);
    if (!going) return [...bad, '走流程：按了〔做到好〕10 秒內列上沒寫「做到好進行中」'];
    if (!(await kindIs('方向確認'))) bad.push('走流程：按了〔做到好〕就不在方向確認了，該照樣等你按這一次');
    const riskSays = await page.textContent('#panel .risk').catch(() => '（沒有這一格）');
    if (!riskSays.includes('不會等待檢視')) bad.push(`走流程：做到好已開啟，「風險」還寫「${riskSays}」`);
    await look('flow-0-through-on', page);
    if (!(await click(b83, '〔停止〕'))) return bad;
    if (!(await page.waitForFunction((s) => document.querySelector(s)?.textContent === '做到好', b83, { timeout: 10_000 }).then(() => true, () => false))) return [...bad, '走流程：按了〔停止〕10 秒內沒變回〔做到好〕'];
    // 先勾上（標成要你本人看）、取消勾改成低、再勾回去：畫面照後端回的那件換，後面照舊停在核准計畫。
    const b76 = '#panel .pf input[data-button="B76"]';
    const riskIs = (want) => page.waitForFunction((w) => document.querySelector('#panel .risk')?.textContent.includes(w), want, { timeout: 10_000 }).then(() => true, () => false);
    await gap(page);
    if (!(await click(`${b76}:not(:checked)`, '勾〔計畫完成後由我檢視〕'))) return bad;
    const panelSays = (want) => page.waitForFunction((w) => document.querySelector('#panel')?.textContent.includes(w), want, { timeout: 10_000 }).then(() => true, () => false);
    if (!(await panelSays('由本人標記'))) return [...bad, '走流程：勾上 10 秒內沒寫「由本人標記」'];
    if (!(await riskIs('一律等待檢視'))) bad.push('走流程：標了之後「風險」沒寫一定會停');
    await gap(page);
    if (!(await click(`${b76}:checked`, '取消勾〔計畫完成後由我檢視〕'))) return bad;
    await gap(page);
    await look('flow-0-lower-sure', page);
    if (!(await click('#panel .pf .pop .confirm', '〔確定降為低風險？〕'))) return bad;
    if (!(await riskIs('低（已手動變更）'))) return [...bad, '走流程：改成低 10 秒內「風險」沒換'];
    if (!(await riskIs('不再等待檢視'))) bad.push('走流程：改成低之後沒寫計畫不會停下');
    await look('flow-0-lowered', page);
    await gap(page);
    if (!(await click(`${b76}:not(:checked)`, '勾回〔計畫完成後由我檢視〕'))) return bad;
    if (!(await riskIs('高（已手動變更）'))) return [...bad, '走流程：勾回去 10 秒內「風險」沒換回高'];
    if (!(await step('方向確認', 'flow-1-direction', '#panel button[data-button="B57"]', '〔確認方向〕'))) return bad;
    if (!(await step('檢視示意圖', 'flow-2-mockup', '#panel button[data-button="B17"]', '〔示意圖確認，繼續〕'))) return bad;
    if (!(await kindIs('核准計畫'))) return [...bad, '走流程：面板等不到「核准計畫」'];
    // 面板是在方向確認那步打開的：工作往下走了要自己換成新內容，看得到計畫全文才按得下去。
    const planTab = () => page.waitForSelector('#panel [data-tab="plan"]', { timeout: 10_000 }).then(() => true, () => false);
    if (!(await planTab())) return [...bad, '走流程：停在核准計畫時面板沒換成新內容（沒有〔計畫全文〕頁籤）'];
    // 完成條件：AI 交的草稿每條「還沒判」；〔修改完成條件〕改一份送出，不重新整理就換成改過的。
    const draftWant = ['打開購物車，最上面是剛加的那本', '空的購物車打開不出錯'];
    bad.push(...criteriaSays(await criteria(page), '核准計畫頁草稿', '計畫中的 AI 草稿', draftWant.map((t) => [t, 'none'])));
    const edited = [...draftWant, '購物車超過 50 本時只列前 50 本'];
    if (!(await editCriteria(page, id, edited, '清單太長會卡', '核准計畫頁', bad))) return bad;
    const shown = await page.waitForFunction((n) => document.querySelectorAll('#panel .crit .vd').length === n, edited.length, { timeout: 10_000 }).then(() => true, () => false);
    if (!shown) bad.push(`走流程：核准計畫頁改了完成條件草稿，畫面 10 秒內沒換成 ${edited.length} 條`);
    else bad.push(...criteriaSays(await criteria(page), '核准計畫頁改過的草稿', '計畫中的 AI 草稿', edited.map((t) => [t, 'none'])));
    await look('flow-3b-criteria-draft', page);
    if (!(await kindIs('核准計畫'))) return [...bad, '走流程：改完成條件草稿之後不在核准計畫了'];
    const before = await version();
    await page.fill(`#panel textarea[data-draft="plan:${id}"]`, '測試也要涵蓋空的購物車');
    if (!(await step('核准計畫', 'flow-3-approve-plan', '#panel button[data-button="B70"]', '〔退回重寫〕', true))) return bad;
    if (!(await page.waitForSelector('#panel .res[data-result="ok"]', { timeout: 30_000 }).then(() => true, () => false))) return [...bad, '走流程：〔退回重寫〕30 秒內沒寫「完成」'];
    // 退回後 AI 重寫計畫、再審一輪，又停在核准計畫；版本號比按之前大才算重寫完。
    const rewritten = await page.waitForFunction(async ([i, v]) => {
      const j = (await (await fetch('api/home', { cache: 'no-store' })).json()).jobs.find((x) => x.id === i);
      return j?.you?.kind === 'approve_plan' && j.version > v + 1;
    }, [id, before], { timeout: 30_000, polling: 200 }).then(() => true, () => false);
    if (!rewritten) return [...bad, '走流程：〔退回重寫〕後等不到重寫完再停在核准計畫'];
    if (!(await planTab())) return [...bad, '走流程：重寫完面板沒有〔計畫全文〕頁籤'];
    // 還在重寫時面板也有那個框：等面板換到核准計畫，下面的「拿掉會怎樣」才是這一關的。
    if (!(await kindIs('核准計畫'))) return [...bad, '走流程：重寫完面板沒回到「核准計畫」'];
    // 標著的不列〔計畫審查通過後直接執行〕；在這頁拿掉，沒放行過，眼前這份照樣停著，那顆才回來。
    if (await page.$('#panel input[data-button="B15"]')) bad.push('走流程：標著指定本人檢視，核准計畫頁還列〔計畫審查通過後直接執行〕');
    await gap(page);
    if (!(await click(`${b76}:checked`, '核准計畫頁取消勾〔計畫完成後由我檢視〕'))) return bad;
    await gap(page);
    const offSays = await page.textContent('#panel .pf .pop').catch(() => '（沒有確認）');
    if (!offSays.includes('仍會等待核准')) bad.push(`走流程：核准計畫頁拿掉之前該寫照舊停著，寫的是「${offSays}」`);
    if (!(await click('#panel .pf .pop .confirm', '〔確定移除標記？〕'))) return bad;
    if (!(await page.waitForSelector('#panel input[data-button="B15"]', { timeout: 10_000 }).then(() => true, () => false))) return [...bad, '走流程：拿掉 10 秒內沒列出〔計畫審查通過後直接執行〕'];
    // 重寫的計畫交了新草稿，蓋掉剛才改的那份。在這頁勾〔計畫審查通過後直接執行〕：勾得上，但眼前這份照樣停著。
    if (!(await page.waitForFunction((n) => document.querySelectorAll('#panel .crit .vd').length === n, draftWant.length, { timeout: 10_000 }).then(() => true, () => false))) bad.push('走流程：重寫完完成條件沒換回 AI 新交的草稿');
    const pass = '#panel input[data-button="B15"]';
    const passSay = await page.evaluate((s) => document.querySelector(s)?.closest('.r')?.textContent ?? null, pass);
    if (!passSay?.includes('勾選不會核准目前的計畫')) bad.push(`走流程：核准計畫頁〔計畫審查通過後直接執行〕旁該說「勾選不會核准目前的計畫」，寫的是「${passSay}」`);
    if (!(await click(pass, '核准計畫頁的〔計畫審查通過後直接執行〕'))) return bad;
    if (!(await page.waitForFunction((s) => document.querySelector(s)?.checked === true, pass, { timeout: 10_000 }).then(() => true, () => false))) bad.push('走流程：勾了〔計畫審查通過後直接執行〕10 秒內沒變成勾著');
    const still = await page.evaluate(async (i) => (await (await fetch('api/home', { cache: 'no-store' })).json()).jobs.find((j) => j.id === i), id);
    if (still?.you?.kind !== 'approve_plan' || still?.grants?.plan !== true) bad.push(`走流程：核准計畫頁勾了之後該照樣停著、記著勾了：停在 ${still?.you?.kind}、plan 授權 ${still?.grants?.plan}`);
    if (!(await step('核准計畫', 'flow-4-approve-again', '#panel button[data-button="B14"]', '〔核准〕', true))) return bad;
    if (!(await click(`${row} button[data-button="B63"]`, '總表上的〔開始實作〕'))) return bad;
    if (!(await kindIs('合併'))) return [...bad, '走流程：面板等不到「合併」'];
    // 合併頁：第 1 版是核准時鎖的那份，AI 寫完程式逐條判過；改一版變第 2 版、每條還沒判、說上次照第 1 版判，工作照樣停在合併。
    // 兩條都達到，先收成一行；按〔檢視各項條件〕才看得到逐條的。
    const fold = '#panel .src[data-src="reviewer"] button[data-crit="toggle"]';
    const folded = await page.waitForSelector(fold, { timeout: 10_000 }).then(() => page.$eval(fold, (b) => b.parentElement.textContent), () => '');
    if (!folded.startsWith('2 項，AI 判定皆符合')) bad.push(`走流程：合併頁的完成條件該收成一行「2 項，AI 判定皆符合」，寫的是「${folded}」`);
    if (folded) await page.click(fold);
    const judged = await page.waitForFunction(() => document.querySelectorAll('#panel .crit .vd.met').length > 0, null, { timeout: 10_000 }).then(() => true, () => false);
    if (!judged) bad.push('走流程：合併頁完成條件沒有逐條結果');
    bad.push(...criteriaSays(await criteria(page), '合併頁第 1 版', '第 1 版，核准後鎖定', draftWant.map((t) => [t, 'met'])));
    await look('flow-5-merge', page);
    const v2 = ['打開購物車，最上面是剛加的那本', '加入時間一樣時照書名排'];
    if (!(await editCriteria(page, id, v2, '同一秒加的兩本順序會跳', '合併頁', bad))) return bad;
    const head2 = await page.waitForFunction(() => document.querySelector('#panel .crit')?.previousElementSibling?.textContent?.startsWith('第 2 版'), null, { timeout: 10_000 }).then(() => true, () => false);
    if (!head2) bad.push('走流程：合併頁改了完成條件，10 秒內標題沒換成第 2 版');
    else {
      const c = await criteria(page);
      bad.push(...criteriaSays(c, '合併頁第 2 版', '第 2 版，為目前適用版本', v2.map((t) => [t, 'none'])));
      if (!c.stale.includes('上次依第 1 版判定')) bad.push(`走流程：合併頁第 2 版該說上次照第 1 版判，寫的是「${c.stale}」`);
    }
    if (!(await kindIs('合併'))) bad.push('走流程：合併頁改了完成條件之後不在合併了');
    await look('flow-6-merge-criteria-v2', page);
    const merge = await page.evaluate(() => {
      const b = document.querySelector('#panel button[data-button="B24"]');
      return { has: !!b, disabled: b?.disabled ?? null, why: document.querySelector('#panel .res.why')?.textContent ?? '' };
    });
    if (!merge.has || merge.disabled !== true || !merge.why) bad.push(`走流程：合併頁〔合併〕該停用並寫原因：有 ${merge.has}、停用 ${merge.disabled}、原因「${merge.why}」`);
    if (navs) bad.push(`走流程：中間重新載入了 ${navs} 次（該靠通知換畫面）`);
    bad.push(...consoleErrors.map((e) => `走流程：主控台錯誤：${e}`));
  } catch (e) {
    bad.push(`走流程：走到一半丟錯：${e.message.split('\n')[0]}`);
  } finally {
    await page.close();
  }
  return bad;
}

// 改版報告走一遍：改版用的表換成判斷格叫假 AI 抄答案的版本（crates/foreman/tests/fixtures/web-upgrade/judge.md），
// 小表開三件停在「核准計畫」，連發四版。前三次都有一件拿不準，停在先看那關（第二次先由編輯器裡的 AI 代選，卡上寫得出來）：網頁上點開報告、〔套用新版〕先是停用並寫還差幾件沒選、
// 選做法、關掉面板再打開選的還亮著、〔判定有誤，退回〕一件、〔套用新版〕，那列從等你組消失；
// 第四次 AI 全判得出來不停，等你組出一則系統通知，按〔標示已讀〕收掉。每步不重新整理。鑰匙與按鈕沿用 walkFlow 開的。
async function walkUpgrade(browser, f, look) {
  const bad = [];
  const fx = join(REPO, 'crates', 'foreman', 'tests', 'fixtures', 'web-upgrade');
  const dir = join(dirname(f.db), 'upgrade');
  await cp(join(REPO, 'tables'), join(dir, 'tables'), { recursive: true });
  await writeFile(join(dir, 'tables', 'prompts', 'upgrade-judge.md'), (await readFile(join(fx, 'judge.md'), 'utf8')).replaceAll('{{DIR}}', dir));
  const run = promisify(execFile);
  const cli = (...a) => run(f.exe, [...a, '--db', f.db]);
  const table = await readFile(join(fx, 'table.toml'), 'utf8');
  const publish = async (n, items) => {
    await writeFile(join(dir, 'next.json'), JSON.stringify({ summary: `第 ${n} 版只改了標題`, items }));
    const file = join(dir, `table-${n}.toml`);
    await writeFile(file, table.replaceAll('{{N}}', String(n)));
    await cli('table', 'publish', file, '--why', `第 ${n} 版`);
  };
  try {
    await cli('table', 'publish', join(dir, 'tables', 'upgrade.toml'), '--why', '網頁檢查');
    await publish(1, []);
    const ids = [];
    for (const title of ['拿不準的那件', '退回的那件', '照換的那件']) {
      const { stdout } = await run(f.exe, ['job', 'new', join(dir, 'table-1.toml'), '--project', 'shop', '--title', title, '--now', '--db', f.db]);
      const id = openedJob(stdout, f.db);
      if (!Number.isInteger(id)) return [`改版：開工作沒印出編號：${stdout}`];
      ids.push(id);
    }
    const [unsure, kept, moved] = ids;
    const why = (id) => `工作 ${id} 停在核准計畫，新版這格沒變`;
    const judged = (last) => [
      last
        ? { job: unsure, verdict: 'move_on', reason: why(unsure) }
        : { job: unsure, verdict: 'unsure', reason: '這件剛寫好計畫，要換過去還是照舊版走完？',
          choices: [{ key: 'on', verdict: 'move_on', text: '換新版接著等你核准' }, { key: 'old', verdict: 'keep_old', text: '照舊版走完' }] },
      { job: kept, verdict: 'move_on', reason: why(kept) },
      { job: moved, verdict: 'move_on', reason: why(moved) },
    ];
    const { page, consoleErrors } = await openPage(browser, WIDTHS[0], `${f.url}index.html`);
    try {
      await page.evaluate((k) => localStorage.setItem('foreman.key.v1', k), FLOW_KEY);
      // 第二次起的改版要等前一次做完才由程式自己開始，照規則先看 7 天用量；這裡沒有用量可讀，先在新面板打開「不管每天額度」。
      await page.goto(f.url, { waitUntil: 'load' });
      await page.click('#auto-btn');
      const anyPace = '.autop [data-button="B94"]';
      await page.click(anyPace);
      if (!(await page.waitForFunction((q) => document.querySelector(q)?.getAttribute('aria-checked') === 'true', anyPace, { timeout: 10_000 }).then(() => true, () => false))) return ['改版：〔忽略每日額度〕打不開'];
      await page.goto(`${f.url}index.html`, { waitUntil: 'load' });
      if (!(await waitReady(page))) return ['改版：頁面沒畫完'];
      let navs = 0;
      page.on('framenavigated', (fr) => fr === page.mainFrame() && navs++);
      const wait = (sel, ms = 60_000) => page.waitForSelector(sel, { timeout: ms }).then(() => true, () => false);
      const gone = (sel, ms = 60_000) => page.waitForSelector(sel, { state: 'detached', timeout: ms }).then(() => true, () => false);
      const card = (id) => `#panel [data-rev-job="${id}"]`;
      // 同一頁縮成寬 500 再看一眼：那塊看得到、整頁沒有橫向捲動，看完放回原本寬度。
      const narrow = async (p, name, sel) => {
        await p.setViewportSize({ width: WIDTHS[1], height: HEIGHT });
        await p.waitForTimeout(200);
        const wide = await p.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
        if (wide > 0) bad.push(`改版：寬 ${WIDTHS[1]} 時${name} 橫向多出 ${wide}px`);
        await p.evaluate((q) => document.querySelector(q)?.scrollIntoView({ block: 'center' }), sel);
        if (!(await p.isVisible(sel))) bad.push(`改版：寬 ${WIDTHS[1]} 時${name} 看不到那塊`);
        await look(name, p);
        await p.setViewportSize({ width: WIDTHS[0], height: HEIGHT });
        await p.waitForTimeout(200);
      };
      const choice = (key) => page.locator(`${card(unsure)} button[data-button="B67"]`).filter({ hasText: key === 'on' ? '換新版接著等你核准' : '照舊版走完' });
      for (let n = 2; n <= 4; n++) {
        const round = `改版第 ${n - 1} 次`;
        await publish(n, judged(false));
        const row = '#board [data-group="you"] > [data-rev]';
        if (!(await wait(row))) return [...bad, `${round}：60 秒內等你組沒出現改版報告`];
        const hd = await page.textContent(`${row} .hd`);
        if (!hd.includes('步驟表「改版小表」更新')) bad.push(`${round}：改版報告那列寫「${hd}」，該寫步驟表的中文名`);
        const says = await page.textContent(`${row} .l2 .tx`);
        const rowSays = '編輯器中的 AI 會代為處理，也可自行操作；處理前，這 3 件沿用舊版執行。';
        if (!says.endsWith(rowSays)) bad.push(`${round}：改版報告那列第二行寫「${says}」，結尾該是「${rowSays}」`);
        if (n === 2) {
          await look('upgrade-1-row', page);
          await narrow(page, 'upgrade-1-row-500', row);
        }
        if (n === 3) {
          const { stdout } = await cli('upgrade', 'list');
          const up = Math.max(...[...stdout.matchAll(/改版工作 (\d+)：/g)].map((m) => Number(m[1])));
          const shown = (await cli('upgrade', 'show', String(up))).stdout;
          const seen = /upgrade pick \d+ \d+ old --seen (\d+)/.exec(shown)?.[1];
          await run(f.exe, ['upgrade', 'pick', String(up), String(unsure), 'old', '--seen', String(seen), '--db', f.db], { env: { ...process.env, FOREMAN_TEST_AS: 'editor' } });
        }
        await page.click(`${row} button[data-button="B10"]`);
        if (!(await wait(card(unsure), 10_000))) return [...bad, `${round}：面板等不到逐件的卡`];
        const apply = '#panel .pf button[data-button="B62"]';
        const whyShown = await page.evaluate(() => [...document.querySelectorAll('#panel .kv')].find((e) => e.querySelector('.k')?.textContent === '檢視原因')?.querySelector('.v')?.textContent ?? '');
        const whyWant = '有 AI 無法判定的工作。編輯器中的 AI 會代為選擇並於完成後通知；也可在此自行選擇。判定有誤者請退回，該工作會沿用舊版完成。';
        if (whyShown !== whyWant) bad.push(`${round}：「檢視原因」寫「${whyShown}」`);
        const cardSays = await page.textContent(card(unsure));
        if (!cardSays.includes('AI 無法判定，請選擇處理方式')) bad.push(`${round}：拿不準那張卡寫「${cardSays}」`);
        const picked = cardSays.includes('編輯器裡的 AI 替你選了「照舊版走完」');
        if (picked !== (n === 3)) bad.push(`${round}：卡上${picked ? '多' : '少'}寫了編輯器裡的 AI 代選：「${cardSays}」`);
        if (n === 3) {
          await look('upgrade-2-editor-picked', page);
          await narrow(page, 'upgrade-2-editor-picked-500', card(unsure));
        }
        const before = await page.evaluate((a) => ({ off: document.querySelector(a)?.disabled ?? null, why: document.querySelector('#panel .pf .res.why')?.textContent ?? '' }), apply);
        if (n !== 3 && (before.off !== true || !before.why.includes('尚有 1 件未選擇處理方式'))) bad.push(`${round}：還沒選做法時〔套用新版〕該停用並寫還差幾件：停用 ${before.off}、原因「${before.why}」`);
        await choice('on').click();
        const lit = () => page.waitForFunction((s) => [...document.querySelectorAll(s)].some((b) => b.classList.contains('rec') && b.textContent.includes('換新版接著等你核准')), `${card(unsure)} button[data-button="B67"]`, { timeout: 10_000 }).then(() => true, () => false);
        if (!(await lit())) bad.push(`${round}：選了做法那顆沒亮起來`);
        await page.click('#panel .ph .close');
        await page.click(`${row} button[data-button="B10"]`);
        if (!(await wait(card(unsure), 10_000)) || !(await lit())) bad.push(`${round}：關掉面板再打開，選的那顆沒亮著`);
        if (n === 2) {
          await look('upgrade-2-picked', page);
          await narrow(page, 'upgrade-2-picked-500', card(unsure));
        }
        await page.click(`${card(kept)} button[data-button="B61"]`);
        const back = await page.waitForFunction((s) => document.querySelector(s)?.textContent.includes('已退回：沿用舊版完成'), card(kept), { timeout: 10_000 }).then(() => true, () => false);
        if (!back) bad.push(`${round}：〔判定有誤，退回〕之後那張卡沒寫已退回`);
        if (!(await wait(`${apply}:not([disabled])`, 10_000))) return [...bad, `${round}：都選了、退回了，〔套用新版〕還是停用`];
        if (n === 2) await look('upgrade-3-ready', page);
        await page.click(apply);
        if (!(await gone(row))) return [...bad, `${round}：按了〔套用新版〕，改版報告那列 60 秒內沒從等你組消失`];
      }
      // 第四次：AI 每件都判得出來，不停下，換完出一則系統通知。
      await publish(5, judged(true));
      const note = '#board [data-group="you"] > [data-report]';
      if (!(await wait(note))) return [...bad, '改版第 4 次：60 秒內等你組沒出現系統通知'];
      const hd = await page.textContent(`${note} .hd`);
      if (!hd.includes('步驟表「改版小表」第 5 版換好了')) bad.push(`改版第 4 次：通知那列寫「${hd}」`);
      if (await page.$('#board [data-rev]')) bad.push('改版第 4 次：不該停下出改版報告');
      await look('upgrade-4-notice', page);
      await page.click(`${note} button[data-button="B27"]`);
      if (!(await gone(note, 10_000))) bad.push('改版第 4 次：按了〔標示已讀〕那則沒從等你組收掉');
      if (navs) bad.push(`改版：中間重新載入了 ${navs} 次（該靠通知換畫面）`);
      bad.push(...consoleErrors.map((e) => `改版：主控台錯誤：${e}`));
    } finally {
      await page.close();
    }
  } catch (e) {
    bad.push(`改版：${e.message}`);
  }
  return bad;
}

// 檢查那格每次都「沒做完」（讀不懂的腳本）、表裡寫了退回寫程式那格：停下時能〔送回修正〕。
const BACK_TABLE = `title = "寫程式再檢查"
name = "send-back"
format = 4

[[step]]
id = "implement"
kind = "ai"
prompt = "prompts/implement.md"

[[step]]
id = "checks"
kind = "program"
action = "fake-facts"
script = "broken.json"
on_fail = { back_to = "implement", max = 2 }
`;

// 再走一段（鑰匙與按鈕開關 walkFlow 已經寫好）：新工作〔併入〕按了先倒數、〔復原〕收回、不復原時到時真的併進；
// 停在合併那件〔稍後提醒〕收到最下面那行再〔取回〕；控制程式自己停下的那件〔送回修正〕。每一步不重新整理，等通知換畫面。
async function walkMore(browser, f, look) {
  const bad = [];
  const run = promisify(execFile);
  const { page, consoleErrors } = await openPage(browser, WIDTHS[0], `${f.url}index.html`);
  const home = () => page.evaluate(async () => (await (await fetch('api/home', { cache: 'no-store' })).json()).jobs);
  const opened = async (line) => {
    if (!(await page.$(`#board [data-line="${line}"] .exp`))) await page.click(`#board [data-line="${line}"] button[data-button="B30"]`);
  };
  try {
    await page.evaluate((k) => localStorage.setItem('foreman.key.v1', k), FLOW_KEY);
    await page.reload({ waitUntil: 'load' });
    if (!(await waitReady(page))) return ['再走一段：頁面沒畫完'];
    let navs = 0;
    page.on('framenavigated', (fr) => fr === page.mainFrame() && navs++);

    const fresh = (await home()).filter((j) => j.place === 'undecided');
    if (fresh.length < 2) return [`再走一段：未決定的新工作只有 ${fresh.length} 件，試〔併入〕要兩件`];
    const [a, b] = fresh;
    await opened('new');
    const row = `#board [data-job="${a.id}"][data-slot="new"]`;
    const merge = async () => {
      await page.selectOption(`${row} select[data-into="pick"]`, String(b.id));
      await page.click(`${row} button[data-button="B31"]:has-text("併入")`);
      return appear(page, `${row} [data-until] ~ button[data-button="B66"]`, 5000);
    };
    if (!(await merge())) return ['再走一段：按〔併入〕後那列沒換成倒數與〔復原〕'];
    await look('more-1-merge-wait', page);
    await page.click(`${row} button[data-button="B66"]`);
    if (!(await appear(page, `${row} select[data-into="pick"]`, 5000))) return ['再走一段：按〔復原〕後那列沒回到〔排入本週〕〔延後〕〔併入〕'];
    const kept = (await home()).find((j) => j.id === a.id);
    if (kept?.place !== 'undecided' || kept.held.length) bad.push(`再走一段：〔復原〕後那件去處 ${kept?.place}、還在等 ${kept?.held?.length}`);
    // 不復原：10 秒後控制程式自己送出，那件離開新工作、去處放棄、記著併進哪件。
    if (!(await merge())) return [...bad, '再走一段：第二次按〔併入〕沒出現倒數'];
    if (!(await page.waitForSelector(row, { state: 'detached', timeout: 20_000 }).then(() => true, () => false))) bad.push('再走一段：按〔併入〕20 秒後那件還在新工作');
    const merged = (await home()).find((j) => j.id === a.id);
    if (merged?.place !== 'dropped' || merged?.merged_into?.id !== b.id) bad.push(`再走一段：到時後那件去處 ${merged?.place}、併進 ${JSON.stringify(merged?.merged_into)}`);

    const m = (await home()).find((j) => j.you?.kind === 'merge');
    if (!m) bad.push('再走一段：沒有停在合併的那件可以試稍後提醒');
    else {
      const you = `#board [data-job="${m.id}"][data-slot="you"]`;
      await page.click(`${you} button[data-button="B11"]:has-text("稍後提醒")`);
      await page.click(`${you} .exp.pick button[data-button="B11"] >> nth=0`);
      if (!(await appear(page, '#board [data-line="snoozed"]', 5000))) bad.push('再走一段：稍後提醒後總表沒有「稍後提醒 1 件」那行');
      else {
        await opened('snoozed');
        await look('more-2-snoozed', page);
        await page.click(`#board [data-job="${m.id}"][data-slot="snoozed"] button[data-button="B11"]:has-text("取回")`);
        if (!(await appear(page, you, 5000))) bad.push('再走一段：〔取回〕後沒回到等你區');
      }
    }

    const dir = join(dirname(f.db), 'back');
    await mkdir(join(dir, 'prompts'), { recursive: true });
    await writeFile(join(dir, 'prompts', 'implement.md'), '照計畫寫程式。\nfake: form {"summary":{"did":"寫好了"}}\n');
    await writeFile(join(dir, 'broken.json'), '{ 不是 JSON');
    await writeFile(join(dir, 'table.toml'), BACK_TABLE);
    const { stdout } = await run(f.exe, ['job', 'new', join(dir, 'table.toml'), '--project', 'shop', '--title', '書單匯出加上排序', '--now', '--db', f.db]);
    const id = openedJob(stdout, f.db);
    const r = `#board [data-job="${id}"]`;
    const stopped = await page.waitForFunction((s) => document.querySelector(`${s} .l1 .hd`)?.textContent.startsWith('已停止：'), r, { timeout: 30_000 }).then(() => true, () => false);
    if (!stopped) return [...bad, `再走一段：等不到 ${id} 停下、列上寫「已停止：」`];
    await page.click(`${r} button[data-button="B10"]`);
    const box = `#panel textarea[data-draft="back:${id}"]`;
    if (!(await appear(page, box, 5000))) return [...bad, '再走一段：停下那件的面板沒有寫一句的格子'];
    if ((await page.textContent('#panel .pf button[data-button="B21"]')) !== '放行重跑') bad.push('再走一段：能送回修正的卡〔重試〕沒改叫〔放行重跑〕');
    await page.fill(box, '去背那支測試改成等圖片載完再比');
    await look('more-3-send-back', page);
    await page.click('#panel .pf button[data-button="B77"]');
    if (!(await appear(page, '#panel .pf .res[data-result="ok"]', 10_000))) bad.push('再走一段：〔送回修正〕沒寫「完成」');
    if (navs) bad.push(`再走一段：中間重新載入了 ${navs} 次（該靠通知換畫面）`);
    bad.push(...consoleErrors.map((e) => `再走一段：主控台錯誤：${e}`));
  } catch (e) {
    bad.push(`再走一段：走到一半丟錯：${e.message.split('\n')[0]}`);
  } finally {
    await page.close();
  }
  return bad;
}

const WRAP_TABLE = `format = 7
name = "web-wrap"
title = "交遺留事項"

[[step]]
id = "handoff"
kind = "ai"
prompt = "prompts/handoff.md"
gives = ["leftovers"]

[[step]]
id = "wrap-up"
kind = "gate"
title = "收尾"
ask = "wrap_up"
`;

// 小修的縮小版：寫要改什麼 → 等你按〔開始〕。收完的工作拿回剩事時，另開的那件照它走。
const SMALL_TABLE = `format = 8
name = "small-fix"
title = "小修"

[[step]]
id = "brief"
kind = "ai"
prompt = "prompts/brief.md"
gives = ["direction"]

[[step]]
id = "start-ok"
kind = "gate"
title = "開始"
ask = "confirm_start"
reject_to = "brief"
`;

// 在假 repo 下 git：固定的假提交者、不讀本機的 git 設定。`run` 由呼叫端給：整關驗收那支起的程式中途要收得掉。
const fakeGit = (run, cwd, args) => run('git', ['-c', 'user.name=測試', '-c', 'user.email=t@example.com', '-c', 'init.defaultBranch=main', ...args], { cwd, env: { ...process.env, GIT_CONFIG_GLOBAL: '/dev/null', GIT_CONFIG_NOSYSTEM: '1' } });

// 放棄等日子的小修、再拿回來，兩種各一次：剩下它的那件工作還有一件沒處理的放回清單；只剩這一件的（那件工作已經收完）另開一件。
// 另開要專案登記過（不然不知道 repo 在哪）：收完的那種先在沒登記時拿一次，要寫原因、那件不能不見；登記好再拿一次。
// 專案名不跟別段共用：登記了會改到別段同名工作的行為。
async function walkDrop(browser, f, look) {
  const bad = [];
  const run = promisify(execFile);
  const cli = async (...args) => (await run(f.exe, [...args, '--db', f.db])).stdout;
  const { page, consoleErrors } = await openPage(browser, WIDTHS[0], `${f.url}index.html`);
  const home = () => page.evaluate(async () => (await fetch('api/home', { cache: 'no-store' })).json());
  try {
    await page.evaluate((k) => localStorage.setItem('foreman.key.v1', k), FLOW_KEY);
    await page.reload({ waitUntil: 'load' });
    if (!(await waitReady(page))) return ['放棄再拿回來：頁面沒畫完'];
    const dir = join(dirname(f.db), 'drop');
    await mkdir(join(dir, 'prompts'), { recursive: true });
    await writeFile(join(dir, 'small.toml'), SMALL_TABLE);
    await writeFile(join(dir, 'prompts', 'brief.md'), `寫修改說明。\nfake: form ${JSON.stringify({ texts: [{ kind: 'direction', body: '把字改對。' }], summary: { want: '字寫對', outcome: '看得到對的字', not_doing: '不動別的字', how: ['改那一行'] } })}\n`);
    await cli('table', 'publish', join(dir, 'small.toml'), '--why', '走一遍要用');
    await writeFile(join(dir, 'table.toml'), WRAP_TABLE);
    const project = 'drop-shop';
    const register = async () => {
      const repo = join(dir, 'repo');
      await mkdir(repo);
      const git = (...args) => fakeGit(run, repo, args);
      await git('init', '-q', '-b', 'main');
      await git('commit', '-q', '--allow-empty', '-m', '第一顆');
      await cli('project', 'set', project, '--path', repo, '--branch', 'main');
    };
    for (const [n, whats, want] of [
      ['還沒收完', ['按鈕太擠', '圖示要不要換'], '完成：已移回「收尾」'],
      ['收完了', ['欄名寫錯'], '完成：已建立新工作「欄名寫錯」，擬定修改內容後會等待處理'],
    ]) {
      const tell = (s) => bad.push(`放棄再拿回來（${n}）：${s}`);
      const left = whats.map((what) => ({ what, why: '看不清楚', kind: 'you', kind_why: '要你選', advice: '改掉' }));
      await writeFile(join(dir, 'prompts', 'handoff.md'), `交遺留事項。\nfake: form ${JSON.stringify({ leftovers: left })}\n`);
      const no = (s) => openedJob(s, f.db);
      const source = no(await cli('job', 'new', join(dir, 'table.toml'), '--project', project, '--title', `大改版${n}`, '--now'));
      const row = `#wrap [data-block] li:has-text("${whats[0]}")`;
      if (!(await appear(page, row, 30_000))) { tell('等不到遺留事項'); continue; }
      const item = (await home()).wrap_up.blocks.flatMap((b) => b.items).find((x) => x.what === whats[0] && x.from.id === source).id;
      const fix = no(await cli('job', 'new', 'small-fix', '--project', project, '--title', whats[0], '--not-before', '+2d', '--now'));
      await cli('job', 'settle', String(item), '--job', String(fix), '--said', '等兩天再改');
      const fold = '[data-fold="wrap-idle"]';
      const unfold = async () => {
        if (!(await page.evaluate((s) => document.querySelector(s)?.open, fold))) await page.click(`${fold} summary`);
      };
      const idle = `${fold} [data-item="${item}"] button.crumb`;
      if (!(await appear(page, idle, 10_000))) { tell('等日子的那件不在「無需處理」'); continue; }
      await unfold();
      await page.click(idle);
      const b23 = '#panel .pf button[data-button="B23"]';
      if (!(await appear(page, b23, 5000))) { tell('等日子的那件面板沒有〔放棄〕'); continue; }
      const foot = await page.textContent('#panel .pf');
      if (!foot.includes('對應的遺留事項會一併標記為不處理')) tell(`〔放棄〕旁邊寫「${foot}」`);
      await page.click(b23);
      await page.fill('#panel .pf .reason input', '不想做了');
      await gap(page);
      await page.click(b23);
      const b81 = `${fold} [data-item="${item}"] button[data-button="B81"]`;
      if (!(await appear(page, b81, 10_000))) { tell('放棄後那件不在「最近移除」'); continue; }
      if (!(await page.textContent(`${fold} [data-item="${item}"]`)).includes('不想做了')) tell('「最近移除」沒寫放棄原因');
      await unfold();
      await look(`drop-${source}-1-gone`, page);
      if (whats.length === 1) {
        await page.click(b81);
        const why = `${fold} [data-item="${item}"]:has-text("專案 ${project} 還沒登記，開不了小修")`;
        if (!(await appear(page, why, 10_000))) { tell(`專案沒登記時拿回來沒寫原因：${await page.textContent(`${fold} [data-item="${item}"]`).catch(() => '那件不見了')}`); continue; }
        if (!(await page.$(b81))) { tell('專案沒登記時拿回來沒成功，那件卻不在「最近移除」了'); continue; }
        await look(`drop-${source}-2-refused`, page);
        await register();
        await gap(page);
        await unfold();
      }
      await page.click(b81);
      if (!(await appear(page, '#wrap .took .res[data-result="ok"]', 10_000))) { tell(`拿回來沒成功：${await page.textContent(`${fold} [data-item="${item}"]`).catch(() => '那件不見了')}`); continue; }
      const got = await page.textContent('#wrap .took');
      if (got !== want) tell(`拿回來寫「${got}」，該是「${want}」`);
      if (await page.$(b81)) tell('拿回來之後還在「最近移除」');
      if (!(await appear(page, `#wrap [data-block] [data-item="${item}"]`, 30_000))) tell('拿回來之後那件沒回到要你的清單');
      // 另開的那件寫好要改什麼要真的停在〔開始〕，不是停在失敗。
      const wrote = `#wrap [data-block] [data-item="${item}"] .wt span:has-text("AI 已擬定修改內容")`;
      if (whats.length === 1 && !(await appear(page, wrote, 30_000))) tell(`另開的那件沒停在〔開始〕：${await page.textContent(`#wrap [data-block] [data-item="${item}"]`)}`);
      await look(`drop-${source}-3-back`, page);
    }
    bad.push(...consoleErrors.map((e) => `放棄再拿回來：主控台錯誤：${e}`));
  } catch (e) {
    bad.push(`放棄再拿回來：走到一半丟錯：${e.message.split('\n')[0]}`);
  } finally {
    await page.close();
  }
  return bad;
}

// 收尾走一遍：假 AI 交一件要使用者決定的剩事，首頁自己長出那一塊與剛做完；按〔引導討論〕〔討論結果〕，
// 剪貼簿那句的指令原封不動拿去跑（換個資料夾跑，像貼到別的對話），要印出那一塊、那件工作。
async function walkWrap(browser, f, look) {
  const bad = [];
  const run = promisify(execFile);
  const { page, consoleErrors } = await openPage(browser, WIDTHS[0], `${f.url}index.html`);
  try {
    if (!(await waitReady(page))) return ['收尾：頁面沒畫完'];
    await page.context().grantPermissions(['clipboard-read', 'clipboard-write'], { origin: new URL(f.url).origin });
    const dir = join(dirname(f.db), 'wrap');
    await mkdir(join(dir, 'prompts'), { recursive: true });
    const left = { what: '地圖要不要標地標', why: '標了字會擠在一起', kind: 'you', kind_why: '要你選', advice: '先不標', block: '店內地圖', block_why: '同一張圖' };
    await writeFile(join(dir, 'prompts', 'handoff.md'), `交遺留事項。\nfake: form ${JSON.stringify({ leftovers: [left] })}\n`);
    await writeFile(join(dir, 'table.toml'), WRAP_TABLE);
    const { stdout } = await run(f.exe, ['job', 'new', join(dir, 'table.toml'), '--project', 'shop', '--title', '地圖能放大', '--now', '--db', f.db]);
    const id = openedJob(stdout, f.db);
    for (const [btn, what, wants] of [
      ['[data-block] button[data-button="B79"]', '〔引導討論〕', [left.what, left.advice, '現在：要他決定']],
      [`[data-done="${id}"] button[data-button="B80"]`, '〔討論結果〕', ['地圖能放大', '交接全文']],
    ]) {
      if (!(await appear(page, btn, 30_000))) return [...bad, `收尾：等不到${what}`];
      await page.click(btn);
      await page.waitForFunction((s) => document.querySelector(s)?.closest('.talk').querySelector('.res')?.textContent, btn, { timeout: 5000 }).catch(() => {});
      const text = await page.evaluate(() => navigator.clipboard.readText());
      const cmd = /^跑 (.+)，照它印的/.exec(text)?.[1] ?? '';
      const got = await run('sh', ['-c', cmd], { cwd: '/' }).then((r) => r.stdout, (e) => `跑不成：${e.message}`);
      for (const w of wants) if (!got.includes(w)) bad.push(`收尾：${what}複製的「${text}」跑出來沒有「${w}」：${got.slice(0, 300)}`);
    }
    await look('wrap-1-copied', page);
    bad.push(...consoleErrors.map((e) => `收尾：主控台錯誤：${e}`));
  } catch (e) {
    bad.push(`收尾：走到一半丟錯：${e.message.split('\n')[0]}`);
  } finally {
    await page.close();
  }
  return bad;
}

// AI 問你兩題走一遍（答題小表 crates/foreman/tests/fixtures/web-ask/，一格假 AI 第一次問兩題、答完接回時交過）：
// 總表那列按第一題的選項 → 同一位置不重新整理換成第二題（〔復原〕再選一次）→ 打開面板按〔再討論〕（跳到對話頁、資料檔記下）→ 總表那列選第二題
// → 兩筆各等 10 秒由控制程式送出，兩題都答完 AI 接回同一段對話做完。每步不重新整理；時間是真的等，不用假時鐘。
// 中間另走兩段：那列的〔⋯〕攤得開〔對話〕；選第一題後那列有「你選了「CSV」…」倒數加〔復原〕，按了那題回來，再選一次照原流程走。
async function walkAsk(browser, f, look) {
  const bad = [];
  const run = promisify(execFile);
  const dir = join(dirname(f.db), 'ask');
  await cp(join(REPO, 'crates', 'foreman', 'tests', 'fixtures', 'web-ask'), dir, { recursive: true });
  const { stdout } = await run(f.exe, ['job', 'new', join(dir, 'table.toml'), '--project', 'shop', '--title', '待辦清單匯出', '--now', '--db', f.db]);
  const id = openedJob(stdout, f.db);
  if (!Number.isInteger(id)) return [`答題：開工作沒印出編號：${stdout}`];
  const { page, consoleErrors } = await openPage(browser, WIDTHS[0], `${f.url}index.html`);
  const job = () => page.evaluate(async (i) => (await (await fetch('api/home', { cache: 'no-store' })).json()).jobs.find((j) => j.id === i), id);
  const row = `#board [data-job="${id}"][data-slot="you"]`;
  const option = (key) => `${row} button[data-button="B12"][data-option="${key}"]`;
  try {
    await page.evaluate((k) => localStorage.setItem('foreman.key.v1', k), FLOW_KEY);
    await page.reload({ waitUntil: 'load' });
    if (!(await waitReady(page))) return ['答題：頁面沒畫完'];
    let navs = 0;
    page.on('framenavigated', (fr) => fr === page.mainFrame() && navs++);
    if (!(await appear(page, option('csv'), 30_000))) return [`答題：30 秒內那列沒出現第一題的〔CSV〕（${JSON.stringify((await job())?.you)}）`];
    const head = await page.textContent(`${row} .l1 .hd`).catch(() => '');
    if (!head?.includes('待辦清單要匯出成哪種格式？')) bad.push(`答題：那列標題該是第一題，寫的是「${head}」`);
    await look('ask-1-first', page);
    // 〔⋯〕：控制程式列了 B36，那列畫得出來、點了攤開〔對話〕；再點收起。
    const more = `${row} .l1 button[data-button="B36"]`;
    if (!(await page.$(more))) bad.push('答題：那列沒有〔⋯〕（控制程式沒列 B36？）');
    else {
      await page.click(more);
      if (!(await appear(page, `${row} button:has-text("對話")`, 2000))) bad.push('答題：按〔⋯〕沒攤開〔對話〕');
      await page.click(more);
    }
    await page.click(option('csv'));
    if (!(await appear(page, option('open'), 5000))) return [...bad, '答題：選了第一題，5 秒內同一位置沒換成第二題'];
    // 防連點從回覆回來才起算；換成第二題是回覆之後才畫的，從這一刻量一定不早於它。
    let firstAt = Date.now();
    const held = (await job())?.held ?? [];
    if (held.length !== 1 || held[0].question === null) bad.push(`答題：選了第一題該有一筆在等 10 秒：${JSON.stringify(held)}`);
    // 倒數加〔復原〕：那行寫你選了什麼；4 秒內倒數的秒數要變小兩次（main.js 每秒換字；機器忙時會晚一點換，所以不固定隔多久讀）。
    // 只等 4 秒：選了 10 秒後就送出，後面還要留時間按〔復原〕。
    const wait = `${row} [data-held-id]`;
    const line = await page.textContent(wait).catch(() => null);
    if (!line?.startsWith('已選擇「CSV」（待辦清單要匯出成哪種格式？），')) bad.push(`答題：選了第一題後那列寫「${line}」，該有「已選擇「CSV」（待辦清單要匯出成哪種格式？），…」`);
    const left = () => page.textContent(`${wait} [data-held="answer"]`).then((t) => Number(/^(\d+) 秒後送出$/.exec(t ?? '')?.[1] ?? NaN), () => NaN);
    const l1 = await left();
    const counts = [l1];
    for (const until = Date.now() + 4000; counts.length < 3 && Date.now() < until; ) {
      await page.waitForTimeout(200);
      const l = await left();
      if (l < counts.at(-1)) counts.push(l);
    }
    if (counts.length < 3) bad.push(`答題：倒數沒有每秒往下數（4 秒內只讀到 ${counts.join('、')}）`);
    await look('ask-2-undo', page);
    // 刻意不等〔復原〕的回覆就往下選：回覆前再選同一個，新選的要留著（防連按那層會先等〔復原〕有結果）。
    await page.click(`${wait} button[data-button="B74"]`).catch(() => bad.push('答題：那行沒有〔復原〕'));
    if (!(await appear(page, option('csv'), 5000))) {
      // 分清楚是 10 秒到已經送出，還是按了沒反應。
      const now = await job();
      return [...bad, `答題：按〔復原〕5 秒內第一題的選項沒回來（held=${JSON.stringify(now?.held)}，questions=${JSON.stringify(now?.you?.detail?.questions?.map((q) => q.id))}）`];
    }
    const back = (await job())?.held ?? [];
    if (back.length) bad.push(`答題：按〔復原〕後還有在等的：${JSON.stringify(back)}`);
    // 再選一次第一題：上一次選完的 0.6 秒內同一件的選項不收，早就過了；換成第二題後重新起算。
    await page.waitForTimeout(Math.max(0, NEXT_QUESTION_MS + 100 - (Date.now() - firstAt)));
    await page.click(option('csv'));
    if (!(await appear(page, option('open'), 5000))) return [...bad, '答題：復原後再選第一題，5 秒內沒換成第二題'];
    firstAt = Date.now();
    await look('ask-2-second', page);
    await page.click(`#board [data-job="${id}"] button[data-button="B10"]`);
    const rediscuss = '#panel button[data-button="B13"]';
    if (!(await appear(page, `${rediscuss}:not([disabled])`, 10_000))) return [...bad, '答題：面板沒有能按的〔再討論〕'];
    // 按之前先確認面板上是第二題，不是就停在這裡記一處。
    if (!(await page.waitForFunction((q) => document.querySelector('#panel')?.textContent.includes(q), '已完成的項目要不要一起匯出？', { timeout: 10_000 }).then(() => true, () => false))) return [...bad, '答題：面板 10 秒內沒換成第二題'];
    await page.click(rediscuss);
    // 〔再討論〕成功後跳到對話頁；這件還沒有對話（面板沒有對話頁籤，對話是之後那條線接的）時留在原頁。
    if ((await page.$('#panel [data-tab="chat"]')) && !(await appear(page, '#panel [data-tab="chat"][aria-selected="true"]', 5000))) bad.push('答題：按〔再討論〕後沒跳到對話頁');
    const { DatabaseSync } = await import('node:sqlite');
    const marked = () => {
      const db = new DatabaseSync(f.db, { readOnly: true });
      try {
        return db.prepare('SELECT question, rediscuss_at, answer, answered_as, answered_by FROM questions WHERE job_id = ? ORDER BY id').all(id);
      } finally {
        db.close();
      }
    };
    // 按下到寫進資料檔有一小段時間：最多等 5 秒。
    for (const began = Date.now(); Date.now() - began < 5000 && !marked()[1]?.rediscuss_at; ) await page.waitForTimeout(200);
    if (!marked()[1]?.rediscuss_at) bad.push(`答題：按〔再討論〕5 秒後第二題還沒記下：${JSON.stringify(marked())}`);
    await look('ask-3-rediscuss', page);
    await page.click('#panel button.close');
    // 選完一題後這段時間內同一件的〔選項〕不收（防連點兩下答到下一題）；機器快時上面幾步不到這麼久，
    // 不等的話第二題這一下被當成連點吃掉、什麼都沒送。人讀完題才按，不會這麼快。
    await page.waitForTimeout(Math.max(0, NEXT_QUESTION_MS + 100 - (Date.now() - firstAt)));
    await page.click(option('all'));
    // 兩筆各等 10 秒由控制程式送出；兩題都答完才叫 AI，假 AI 看到答案那段改交過，這件做完。
    let state = null;
    for (const began = Date.now(); Date.now() - began < 60_000 && state !== 'finished'; await page.waitForTimeout(500)) state = (await job())?.state;
    if (state !== 'finished') bad.push(`答題：兩題都選了，60 秒內這件沒做完（停在 ${state}）`);
    const got = marked().map((q) => [q.answer, q.answered_as, q.answered_by]);
    if (JSON.stringify(got) !== JSON.stringify([['csv', 'chosen', 'web'], ['all', 'chosen', 'web']])) bad.push(`答題：資料檔記的答案是 ${JSON.stringify(got)}`);
    await look('ask-4-done', page);
    if (navs) bad.push(`答題：中間重新載入了 ${navs} 次（該靠通知換畫面）`);
    bad.push(...consoleErrors.map((e) => `答題：主控台錯誤：${e}`));
  } catch (e) {
    bad.push(`答題：走到一半丟錯：${e.message.split('\n')[0]}`);
  } finally {
    await page.close();
  }
  return bad;
}

// 〔對話〕走一遍（對話小表 crates/foreman/tests/fixtures/web-chat/，一格假 AI 開始時說一段話、做 40 秒、做的期間讀輸入）：
// 等 AI 說的那段進資料檔 → 打開面板的對話頁，看得到它、輸入框寫「它在做」→ 打一句〔送出〕，那句下面寫「已送到…」
// → 等 AI 讀到（資料檔填了送到的時間）→ 關掉面板再打開，那行不見。每步不重新整理。
async function walkChat(browser, f, look) {
  const bad = [];
  const run = promisify(execFile);
  const dir = join(dirname(f.db), 'chat');
  await cp(join(REPO, 'crates', 'foreman', 'tests', 'fixtures', 'web-chat'), dir, { recursive: true });
  const { stdout } = await run(f.exe, ['job', 'new', join(dir, 'table.toml'), '--project', 'shop', '--title', '匯出的日期改台北時間', '--now', '--db', f.db]);
  const id = openedJob(stdout, f.db);
  if (!Number.isInteger(id)) return [`對話：開工作沒印出編號：${stdout}`];
  const { DatabaseSync } = await import('node:sqlite');
  const chat = () => {
    const db = new DatabaseSync(f.db, { readOnly: true });
    try {
      return db.prepare('SELECT who, text, delivered_at FROM chat WHERE job_id = ? ORDER BY id').all(id);
    } finally {
      db.close();
    }
  };
  const LINE = '欄位順序照畫面上的，不要照資料表';
  const { page, consoleErrors } = await openPage(browser, WIDTHS[0], `${f.url}index.html`);
  const openChat = async () => {
    await page.click(`#board [data-job="${id}"] button[data-button="B10"]`);
    const tab = '#panel [data-tab="chat"]';
    if (!(await appear(page, tab, 10_000))) return false;
    await page.click(tab);
    return appear(page, '#panel [data-tab="chat"][aria-selected="true"]', 5000);
  };
  try {
    await page.evaluate((k) => localStorage.setItem('foreman.key.v1', k), FLOW_KEY);
    await page.reload({ waitUntil: 'load' });
    if (!(await waitReady(page))) return ['對話：頁面沒畫完'];
    let navs = 0;
    page.on('framenavigated', (fr) => fr === page.mainFrame() && navs++);
    for (const began = Date.now(); Date.now() - began < 30_000 && !chat().some((c) => c.who === 'ai'); ) await page.waitForTimeout(300);
    if (!chat().some((c) => c.who === 'ai')) return [`對話：30 秒內 AI 說的那段沒進資料檔：${JSON.stringify(chat())}`];
    if (!(await appear(page, `#board [data-job="${id}"] button[data-button="B10"]`, 10_000))) return ['對話：總表沒出現這件'];
    if (!(await openChat())) return ['對話：面板沒有能點的〔對話〕分頁'];
    const body = () => page.textContent('#panel').catch(() => '');
    if (!(await body()).includes('開始改匯出指令，先讀 export.py')) bad.push('對話：對話頁沒有 AI 說的那段');
    const box = `#panel textarea[data-draft="chat:${id}"]`;
    const hint = await page.getAttribute(box, 'placeholder').catch(() => null);
    if (hint !== '輸入訊息給此工作的 AI；AI 執行中，完成目前步驟後讀取') bad.push(`對話：輸入框提示寫「${hint}」`);
    await page.fill(box, LINE);
    await page.click('#panel button[data-button="B37"]');
    if (!(await appear(page, '#panel .msg.me', 5000))) bad.push('對話：送出後對話頁沒接上你那句');
    const sent = await body();
    if (!sent.includes(LINE) || !sent.includes('已送達，AI 完成目前步驟後讀取')) bad.push(`對話：送出後那句下面沒寫「已送到…」：${sent.slice(-200)}`);
    await look('chat-1-sent', page);
    const heard = () => chat().find((c) => c.who === 'you')?.delivered_at;
    for (const began = Date.now(); Date.now() - began < 20_000 && !heard(); ) await page.waitForTimeout(300);
    if (!heard()) bad.push(`對話：20 秒內 AI 沒讀到那句：${JSON.stringify(chat())}`);
    await page.click('#panel button.close');
    if (!(await openChat())) return [...bad, '對話：重開面板沒有〔對話〕分頁'];
    // 重開時先畫上一次的舊內容：最多等 5 秒讓新的回來。
    await page.waitForFunction(() => !document.querySelector('#panel')?.textContent.includes('已送達，AI 完成目前步驟後讀取'), null, { timeout: 5000 }).catch(() => {});
    const again = await body();
    if (!again.includes(LINE)) bad.push('對話：重開面板後你那句不見了');
    if (again.includes('已送達，AI 完成目前步驟後讀取')) bad.push('對話：AI 讀到了，重開面板那句下面還寫「已送到…」');
    await look('chat-2-read', page);
    await page.click('#panel button.close');
    if (navs) bad.push(`對話：中間重新載入了 ${navs} 次（該靠通知換畫面）`);
    bad.push(...consoleErrors.map((e) => `對話：主控台錯誤：${e}`));
  } catch (e) {
    bad.push(`對話：走到一半丟錯：${e.message.split('\n')[0]}`);
  } finally {
    await page.close();
  }
  return bad;
}

// 正在做的工作按〔暫停〕：AI 真的停下來，工作移到左欄「暫停」、不在總表；按〔繼續〕再按〔開始〕，同一步重新做。
async function walkPause(browser, f, look) {
  const bad = [];
  const run = promisify(execFile);
  const table = join(dirname(f.db), 'chat', 'table.toml');
  const { stdout } = await run(f.exe, ['job', 'new', table, '--project', 'shop', '--title', '匯出的檔名加上日期', '--now', '--db', f.db]);
  const id = openedJob(stdout, f.db);
  const { page, consoleErrors } = await openPage(browser, WIDTHS[0], `${f.url}index.html`);
  const job = () => page.evaluate(async (i) => (await (await fetch('api/home', { cache: 'no-store' })).json()).jobs.find((j) => j.id === i), id);
  const until = async (what, ok) => {
    for (const t = Date.now(); Date.now() - t < 20_000; await page.waitForTimeout(200)) if (ok(await job())) return true;
    bad.push(`暫停：等不到${what}：${JSON.stringify(await job()).slice(0, 400)}`);
    return false;
  };
  try {
    await page.evaluate((k) => localStorage.setItem('foreman.key.v1', k), FLOW_KEY);
    await page.reload({ waitUntil: 'load' });
    if (!(await waitReady(page))) return ['暫停：頁面沒畫完'];
    if (!(await until('AI 執行中', (j) => j?.state === 'working' && j.ai?.running === true))) return bad;
    await page.click(`#board [data-job="${id}"] button[data-button="B10"]`);
    const b22 = '#panel .pf button[data-button="B22"]';
    if (!(await appear(page, b22, 5000))) return [...bad, '暫停：正在做的那件面板沒有〔暫停〕'];
    if (!(await page.$('#panel .pf button[data-button="B23"]'))) bad.push('暫停：正在做的那件面板沒有〔放棄〕');
    await look('pause-1-working', page);
    await page.click(b22);
    if (!(await until('移到「暫停」', (j) => j?.place === 'paused' && j.ai?.running !== true))) return bad;
    if (!(await page.waitForSelector(`#board [data-job="${id}"]`, { state: 'detached', timeout: 5000 }).then(() => true, () => false))) bad.push('暫停：按了〔暫停〕還在總表');
    const b38 = '#panel .pf button[data-button="B38"]';
    if (!(await appear(page, b38, 5000))) return [...bad, '暫停：暫停之後面板沒有〔繼續〕'];
    await look('pause-2-paused', page);
    await page.click(b38);
    if (!(await until('回到本週', (j) => j?.place === 'this_week'))) return bad;
    const b33 = '#panel .pf button[data-button="B33"]';
    if (!(await appear(page, `${b33}:not([disabled])`, 5000))) return [...bad, '暫停：按〔繼續〕之後面板沒有〔開始〕'];
    await page.click(b33);
    await until('按〔開始〕後 AI 重新做', (j) => j?.state === 'working' && j.ai?.running === true);
    bad.push(...consoleErrors.map((e) => `暫停：主控台錯誤：${e}`));
  } catch (e) {
    bad.push(`暫停：走到一半丟錯：${e.message.split('\n')[0]}`);
  } finally {
    await page.close();
  }
  return bad;
}

// 整關驗收的真瀏覽器那支（walkStageFour）：正式步驟表 tables/code-change.toml 接上 crates/foreman/tests/fixtures/stage-four/ 的劇本
// （跟 cargo test --test all stage_four_walk:: 同一份），另起一支控制程式（假 AI、假 GitHub、查詢 50 毫秒），在瀏覽器一顆一顆按：
// 〔確認方向〕〔示意圖確認，繼續〕〔退回重寫〕寫一句〔核准〕、寫程式時〔對話〕送一句、中途砍控制程式用同一個埠重起（頁面先寫連不上、
// 之後自己接回、不用重新配對）、〔合併〕到收尾。另開一件讓 GitHub 一直回錯到時限，停下後按〔再試〕合併。
// 每個停下等你的地方寬 1000、500 各截一張 stage4-<名字>-<寬>.png。乙類 25 件裡在這裡演得到的幾件順便驗（見 Y_CHECKS）。
const STAGE4 = join(REPO, 'crates', 'foreman', 'tests', 'fixtures', 'stage-four');

// 正式表裡的 AI 格子：[格子名, 提示詞路徑]。只認這份表的寫法（每格 [[step]] 底下一行一個欄位）。
function aiSteps(toml) {
  return toml.split('[[step]]').slice(1).map((b) => ({
    id: /^id = "([^"]+)"/m.exec(b)?.[1],
    kind: /^kind = "([^"]+)"/m.exec(b)?.[1],
    prompt: /^prompt = "([^"]+)"/m.exec(b)?.[1],
  })).filter((x) => x.kind === 'ai');
}

// 複製正式表、接上劇本（{{DIR}} 換成 dir、寫程式做幾毫秒），合併那格時限改 2 分鐘。劇本與 AI 格子對不上就回錯。
async function stageFourTables(dir, implementMs) {
  const tables = join(dir, 'tables');
  await cp(join(REPO, 'tables'), tables, { recursive: true });
  const toml = await readFile(join(tables, 'code-change.toml'), 'utf8');
  const steps = aiSteps(toml);
  const scripts = (await readdir(STAGE4)).filter((n) => n.endsWith('.txt')).map((n) => n.slice(0, -4)).sort();
  const ids = steps.map((x) => x.id).sort();
  if (JSON.stringify(ids) !== JSON.stringify(scripts)) throw new Error(`正式表的 AI 格子 ${ids} 跟劇本 ${scripts} 對不上：改了表要跟著改劇本`);
  const fill = (t) => t.replaceAll('{{DIR}}', dir).replaceAll('{{IMPLEMENT_MS}}', String(implementMs));
  for (const st of steps) {
    const p = join(tables, st.prompt);
    await writeFile(p, `${await readFile(p, 'utf8')}\n\n${fill(await readFile(join(STAGE4, `${st.id}.txt`), 'utf8'))}`);
  }
  await writeFile(join(dir, 'plan.turns'), fill(await readFile(join(STAGE4, 'plan.turns'), 'utf8')));
  for (const png of ['phone.png', 'desktop.png', 'after-phone.png', 'after-desktop.png']) await cp(join(STAGE4, png), join(dir, png));
  if (toml.split('timeout_min = 180\n').length !== 2) throw new Error('合併那格的時限不是剛好一處 180');
  await writeFile(join(tables, 'code-change.toml'), toml.replace('timeout_min = 180\n', 'timeout_min = 2\n'));
  return join(tables, 'code-change.toml');
}

// 甲改到畫面、停在合併：卡上手機、桌機兩張改完的畫面都從控制程式載得出來，寬度跟劇本拍的一樣。手機與桌機寬度各截一張。
async function mergeShots(page, out) {
  const bad = [];
  for (const width of [390, 1280]) {
    await page.setViewportSize({ width, height: HEIGHT });
    // 面板會自己更新、整塊換掉：在頁面裡一次捲到、看完，不拿著元素等（換掉的那一刻會說元素不在了）。
    const look = () => {
      document.querySelector('#panel .shots')?.scrollIntoView({ block: 'center' }); // 頁頂與底下的按鈕列都會蓋住邊緣
      const pics = [...document.querySelectorAll('#panel .shots .thumb')].map((e) => `${e.textContent} ${e.querySelector('img')?.naturalWidth ?? 0}`);
      return pics.join('、') === '手機 390、桌機 1280';
    };
    // 15 秒：跟等面板上的按鈕同一個數，圖從本機來、平常 1 秒內載好；機器忙到常常等滿時再放寬。
    if (!(await page.waitForFunction(look, null, { timeout: 15_000 }).then(() => true, () => false))) {
      const got = await page.evaluate(() => document.querySelector('#panel .shots')?.outerHTML.slice(0, 400) ?? '沒有那一塊');
      bad.push(`整關驗收：寬 ${width} 的合併卡上，完成畫面不是「手機 390、桌機 1280」兩張：${got}`);
    }
    await snap(page, { path: join(out, `stage4-7-shots-${width}.png`), fullPage: false });
  }
  await page.setViewportSize({ width: WIDTHS[0], height: HEIGHT });
  return bad;
}

// 乙類 25 件（新首頁試用時假資料造成的，分類結果在 P894 的新首頁試用資料夾）：每件一行，寫怎麼驗、驗到什麼。
// 在這支演得到的填 walk 裡量到的結果；別支已經按過的寫哪一支；第 6、7 關不接的查「寫著還沒接上、按了不送」；Y21、Y24 不適用。
const Y_CHECKS = {
  Y1: ['這支', '〔記下〕接上了：記一句，旁邊寫完成'],
  Y2: ['第 6 關', '左欄〔週規劃〕寫「尚未支援」'],
  Y3: ['這支', '沒按開始的工作按〔開始〕，下一次重拿就在跑'],
  Y4: ['這支', '左欄〔記下的事〕列得出剛記的那句'],
  Y5: ['第 7 關', '左欄〔檢討與試行〕寫「尚未支援」'],
  Y6: ['walkUpgrade', '改版報告選做法、關掉再開還亮著、〔套用新版〕'],
  Y7: ['第 6 關', '去處那排只在週規劃裡，週規劃不接'],
  Y8: ['walkMore', '〔稍後提醒〕收到最下面再〔取回〕'],
  Y9: ['walkMore', '〔併入〕到時真的併進選的那件'],
  Y10: ['walkFlow', '〔計畫審查通過後直接執行〕勾得上、記著勾了'],
  Y11: ['第 6 關', '左欄〔整理〕寫「尚未支援」'],
  Y12: ['這支', '〔全部看過〕後總表沒有黃點'],
  Y13: ['第 6 關', '週回顧不接'],
  Y14: ['第 6 關', '目標不接'],
  Y15: ['這支', '寫程式時〔對話〕分頁有輸入框、送得出去'],
  Y16: ['第 6 關', '左欄〔考題〕寫「尚未支援」'],
  Y17: ['第 7 關', '左欄〔整理〕寫「尚未支援」'],
  Y18: ['第 6 關', '左欄〔週規劃〕〔週回顧〕寫「尚未支援」'],
  Y19: ['這支＋walkFlow', '〔開始〕〔確認方向〕真的往下走；〔稍後提醒〕見 Y8；〔標示完成〕第 6 關'],
  Y20: ['第 7 關', '指揮線不接'],
  Y21: ['不適用', '假資料裡編的句子，真資料沒有'],
  Y22: ['web_press_table.rs', '子工作被取消那件的按鈕清單有〔放棄整件工作〕（B23），沒在瀏覽器演'],
  Y23: ['這支', '重新整理後停在的那一步跟整理前一樣'],
  Y24: ['不適用', '假資料檔裡的字對不上，真資料沒有'],
  Y25: ['walkMore', '〔併入〕到時那件離開未決定'],
};

async function walkStageFour(browser, exe, out) {
  const bad = [];
  const ys = {};
  const extra = {};
  const { dir, own, drop } = tempHome('foreman-stage4-');
  const run = (...a) => {
    const got = promisify(execFile)(...a);
    own(got.child);
    return got;
  };
  const db = join(dir, 'foreman.db');
  const git = (cwd, args) => fakeGit(run, cwd, args);
  // 推上 GitHub 前查金鑰的工具：這段演的是流程，給一支假的（讀完輸入、說乾淨）；真的那支由 tests/outbound_real_gitleaks.rs 守。
  const gitleaks = join(dir, 'gitleaks');
  await writeFile(gitleaks, '#!/bin/sh\ncat > /dev/null\nexit 0\n', { mode: 0o755 });
  let child = null;
  let url = null;
  const startRun = async (port) => {
    child = own(spawn(exe, ['run', '--ledger', join(dir, 'ledger'), '--tables', join(dir, 'tables'), '--db', db, '--web-port', String(port), '--every', '100', '--github', 'fake', '--github-poll-ms', '50', '--gitleaks', gitleaks, '--outputs', join(dir, 'outputs')], { stdio: ['ignore', 'pipe', 'inherit'] }));
    let said = '';
    url = await new Promise((ok, fail) => {
      const timer = setTimeout(() => fail(new Error(`控制程式 10 秒沒印出「網頁：」：${said}`)), 10_000);
      child.stdout.on('data', (d) => {
        said += d;
        const m = /^網頁：(http\S+)$/m.exec(said);
        if (m) {
          clearTimeout(timer);
          ok(m[1]);
        }
      });
      child.once('exit', () => fail(new Error(`控制程式自己停了（埠被占？）：${said}`)));
    });
  };
  const killRun = async () => {
    const gone = once(child, 'exit');
    child.kill('SIGKILL');
    await gone;
  };
  try {
    // 甲、乙各一個專案、各一份遠端：甲合併後 sort.txt 已在主分支，乙若共用同一份，AI 交的「新增 sort.txt」對不上實際改動。
    // `ui` 是哪些檔算畫面怎麼登記。
    const project = async (name, ui) => {
      const remote = join(dir, `${name}-remote.git`);
      const user = join(dir, `${name}-user`);
      await mkdir(remote);
      await git(remote, ['init', '-q', '--bare']);
      await mkdir(join(user, 'scripts'), { recursive: true });
      await writeFile(join(user, 'README.md'), '書單\n');
      await writeFile(join(user, 'scripts', 'check.sh'), `#!/bin/sh\nprintf '{"format":1,"total":1,"red":[],"skipped":[]}\\n' > "$FOREMAN_REPORT"\n`, { mode: 0o755 });
      await git(user, ['init', '-q']);
      // 控制程式存提交讀的是這個 repo 的設定；沒有全域名字的機器上，沒寫在 repo 裡第一格就停。
      await git(user, ['config', 'user.name', '使用者']);
      await git(user, ['config', 'user.email', 'me@example.com']);
      await git(user, ['add', '-A']);
      await git(user, ['commit', '-q', '-m', '第一顆']);
      await git(user, ['remote', 'add', 'origin', remote]);
      await git(user, ['push', '-q', 'origin', 'main']);
      await run(exe, ['project', 'set', name, '--path', user, '--branch', 'main', '--checks', 'scripts/check.sh', ...ui, '--db', db]);
    };
    // 控制程式的 --tables 只拿來找子工作的表，這條流程沒有子工作：給一個空資料夾。兩件各自複製一份正式表（劇本的路徑不同）。
    await mkdir(join(dir, 'tables'));
    await project('demo-a', ['--ui-paths', 'sort.txt']);
    await project('demo-b', ['--no-ui']);
    const open = async (sub, ui, risk, ms, now = true, { noHandoff = false } = {}) => {
      const d = join(dir, sub);
      await mkdir(d);
      const table = await stageFourTables(d, ms);
      if (noHandoff) {
        const p = join(d, 'tables', aiSteps(await readFile(table, 'utf8')).find((x) => x.id === 'handoff').prompt);
        await writeFile(p, `${(await readFile(p, 'utf8')).replace(/^fake: .*\n?/gm, '')}\nfake: result broken 交接寫到一半出錯\n`);
      }
      const { stdout } = await run(exe, ['job', 'new', table, '--project', `demo-${sub}`, '--title', `書單頁依出版年排（${sub}）`, '--purpose', '書單能照出版年看', '--given', `touches_ui=${ui}`, '--given', `risk=${risk}`, '--risk-why', '只改書單頁', ...(now ? ['--now'] : []), '--db', db]);
      return openedJob(stdout, db);
    };
    const { DatabaseSync } = await import('node:sqlite');
    const { createHash } = await import('node:crypto');
    const sql = new DatabaseSync(db);
    sql.exec('PRAGMA busy_timeout = 5000');
    sql.prepare('INSERT INTO pair_keys (sha, at) VALUES (?, ?)').run(createHash('sha256').update(FLOW_KEY).digest('hex'), Date.now());
    sql.prepare('INSERT INTO web_state (id, buttons_open, buttons_at, seen_all_at) VALUES (1, 1, ?, NULL) ON CONFLICT(id) DO UPDATE SET buttons_open = 1, buttons_at = excluded.buttons_at').run(Date.now());
    sql.close();
    await startRun(0);
    const port = new URL(url).port;
    // 登記時各自排了一件「查專案」：控制程式起來才會查，查過了才開得了工作。
    for (const name of ['demo-a', 'demo-b']) {
      for (const t = Date.now(); ; await new Promise((ok) => setTimeout(ok, 200))) {
        const { stdout } = await run(exe, ['project', 'list', name, '--db', db]);
        if (stdout.includes('可以開工作（')) break;
        if (Date.now() - t > 60_000 || stdout.includes('還不能開工作，缺')) throw new Error(`練習專案 ${name} 沒查過：${stdout}`);
      }
    }
    // 甲：還沒按開始（Y3 在瀏覽器按〔開始〕）；乙：之後再開。
    const a = await open('a', true, 'high', 6000, false);
    const { page, consoleErrors } = await openPage(browser, WIDTHS[0], `${url}index.html`, { expectNet: true });
    await page.evaluate((k) => localStorage.setItem('foreman.key.v1', k), FLOW_KEY);
    await page.reload({ waitUntil: 'load' });
    if (!(await waitReady(page))) return ['整關驗收：頁面沒畫完'];
    const job = (id) => page.evaluate(async (i) => (await (await fetch('api/home', { cache: 'no-store' })).json()).jobs.find((j) => j.id === i), id).catch(() => null);
    const until = async (id, what, ok, ms = 60_000) => {
      for (const t = Date.now(); Date.now() - t < ms; ) {
        const j = await job(id);
        if (j && ok(j)) return j;
        await page.waitForTimeout(200);
      }
      const j = await job(id);
      bad.push(`整關驗收：工作 ${id} 等不到${what}：停在 ${j?.you?.kind ?? j?.state}，${JSON.stringify(j?.you ?? j)?.slice(0, 600)}`);
      return null;
    };
    const shots = async (name) => {
      for (const width of WIDTHS) {
        await page.setViewportSize({ width, height: HEIGHT });
        await page.mouse.move(0, 0);
        await page.waitForTimeout(300);
        const m = await measure(page);
        await snap(page, { path: join(out, `stage4-${name}-${width}.png`), fullPage: false });
        if (m.hscroll) bad.push(`整關驗收 ${name}（寬 ${width}）：有橫向捲動`);
        bad.push(...m.findings.map((x) => `整關驗收 ${name}（寬 ${width}）：${x.type === 'small' ? '字太小' : '對比不夠'} ${x.detail}：${x.label}`));
      }
      await page.setViewportSize({ width: WIDTHS[0], height: HEIGHT });
    };
    // 兩段確認的鈕（web/js/act.js 的 TWICE）：按第一下字會變成「確定…？」，再按一下才送出。
    // 不拿「完成」判斷：畫面上可能還留著上一顆的「完成」。
    const press = async (sel, what) => {
      if (!(await page.waitForSelector(`${sel}:not([disabled])`, { timeout: 15_000 }).then(() => true, () => false))) {
        bad.push(`整關驗收：${what}按不到`);
        return false;
      }
      await page.click(sel);
      // sel 可能帶 Playwright 才認得的 :has-text，不能丟進 document.querySelector：用 locator 讀字。
      for (const t = Date.now(); Date.now() - t < 1500; await page.waitForTimeout(100)) {
        const said = await page.locator(sel).first().textContent({ timeout: 200 }).catch(() => null);
        if (said?.startsWith('確定')) {
          await gap(page);
          await page.click(sel);
          break;
        }
      }
      return true;
    };
    const panelOf = async (id) => {
      if (await page.$(`#panel[data-job="${id}"]`)) return true;
      const b = `#board [data-job="${id}"] button[data-button="B10"]`;
      if (!(await appear(page, b, 15_000))) return false;
      await page.click(b);
      return appear(page, '#panel .kindline', 10_000);
    };
    const gate = async (id, kind, label, name, sel, what) => {
      if (!(await until(id, `停在 ${kind}`, (j) => j.you?.kind === kind))) return false;
      if (!(await panelOf(id))) {
        bad.push(`整關驗收：${label}時面板打不開`);
        return false;
      }
      if (!(await page.waitForFunction((l) => document.querySelector('#panel .kindline')?.textContent === l, label, { timeout: 15_000 }).then(() => true, () => false))) bad.push(`整關驗收：面板等不到「${label}」`);
      await shots(name);
      await gap(page); // 剛換到這一關，0.6 秒內按不算
      return press(sel, what);
    };

    // Y3：新工作那排按〔排入本週〕，放進本週後在總表按〔開始〕。
    if (!(await page.$('#board [data-line="new"] .exp'))) await page.click('#board [data-line="new"] button[data-button="B30"]').catch(() => {});
    // 希望了解程度選「要能自己改」：照標籤放行打開時（現在關著），預設的「抓重點」按〔確認方向〕會一起勾上、不停在核准計畫，這段要走核准計畫那頁。
    await page.selectOption(`select[data-draft="depth:${a}"]`, 'edit').catch(() => bad.push('整關驗收：新工作那排選不到「希望了解程度」'));
    const thisWeek = await press(`#board [data-job="${a}"][data-slot="new"] button[data-button="B31"]:has-text("排入本週")`, '新工作那排的〔排入本週〕');
    const inWeek = thisWeek && (await until(a, '放進本週', (j) => j.place === 'this_week'));
    const started = inWeek && (await press(`#board [data-job="${a}"] button[data-button="B33"]`, '總表上的〔開始〕')) && (await until(a, '按了〔開始〕往下走', (j) => j.you?.kind === 'confirm_direction' || j.state === 'working'));
    ys.Y3 = started ? '過：〔排入本週〕放進本週、〔開始〕就在跑' : `沒過：〔排入本週〕${inWeek ? '有' : '沒有'}放進本週`;
    if (!(await gate(a, 'confirm_direction', '方向確認', '1-direction', '#panel button[data-button="B57"]', '〔確認方向〕'))) return bad;
    // Y23：按完〔確認方向〕重新整理，停在的那一步不會回到方向確認。
    await until(a, '方向確認過了', (j) => j.you?.kind !== 'confirm_direction');
    await page.reload({ waitUntil: 'load' });
    await waitReady(page);
    const after = await job(a);
    ys.Y23 = after && after.you?.kind !== 'confirm_direction' ? `過：重新整理後停在 ${after.you?.kind ?? after.state}` : '沒過：重新整理後回到方向確認';
    if (!(await gate(a, 'mockup', '檢視示意圖', '2-mockup', '#panel button[data-button="B17"]', '〔示意圖確認，繼續〕'))) return bad;
    if (!(await until(a, '停在核准計畫', (j) => j.you?.kind === 'approve_plan'))) return bad;
    await panelOf(a);
    const before = (await job(a)).version;
    await shots('3-approve-plan');
    // 截完兩種寬度再打字：換寬度會重畫面板。
    await page.fill(`#panel textarea[data-draft="plan:${a}"]`, '測試也要涵蓋沒有出版年的書');
    if (!(await press('#panel button[data-button="B70"]', '〔退回重寫〕'))) return bad;
    if (!(await until(a, '重寫完再停在核准計畫', (j) => j.you?.kind === 'approve_plan' && j.version > before + 1))) return bad;
    const seen = JSON.stringify(await page.evaluate(async (i) => [await (await fetch('api/home')).json(), await (await fetch(`api/panel?job=${i}`)).json()], a));
    if (/閉環|解耦/.test(seen)) bad.push('整關驗收：網頁資料裡看得到黑話那份計畫');
    if (!(await gate(a, 'approve_plan', '核准計畫', '4-approve-again', '#panel button[data-button="B14"]', '〔核准〕'))) return bad;
    // Y15：寫程式時〔對話〕分頁有輸入框，送一句。
    await until(a, '寫程式在跑', (j) => j.ai?.chat_mode === 'live');
    await panelOf(a);
    const chatTab = '#panel [data-tab="chat"]';
    if (await appear(page, chatTab, 10_000)) {
      await page.click(chatTab);
      const box = `#panel textarea[data-draft="chat:${a}"]`;
      if (await appear(page, box, 5000)) {
        await page.fill(box, '排序按鈕的字改成「依出版年」');
        await page.click('#panel button[data-button="B37"]');
        ys.Y15 = (await appear(page, '#panel .msg.me', 5000)) ? '過：對話分頁有輸入框，送出後接上你那句' : '沒過：送出後沒接上';
        await shots('5-chat');
      } else ys.Y15 = '沒過：寫程式時對話分頁沒有輸入框';
    } else ys.Y15 = '沒過：沒有對話分頁';
    // 砍控制程式、用同一個埠重起：頁面先寫連不上，之後自己接回、不用重新配對。
    await killRun();
    const down = await page.waitForFunction(() => document.querySelector('#conn-text')?.textContent !== '連線正常', null, { timeout: 15_000 }).then(() => true, () => false);
    if (!down) bad.push('整關驗收：砍了控制程式，連線燈 15 秒內沒變');
    await shots('6-disconnected');
    await startRun(port);
    const back = await page.waitForFunction(() => document.querySelector('#conn-text')?.textContent === '連線正常', null, { timeout: 30_000 }).then(() => true, () => false);
    if (!back) bad.push('整關驗收：控制程式重起後 30 秒內沒接回');
    if ((await page.textContent('#sys').catch(() => '')).includes('foreman web pair')) bad.push('整關驗收：重起後要重新配對');
    // D 節別處沒按過的兩顆只在畫面上動的鈕，停在合併時補按：總表那列的〔⋯〕（B36）攤開後點〔對話〕打開對話頁；
    // 面板〔產出〕頁的〔複製路徑〕（B64）複製到剪貼簿的是那個資料夾。
    if (await until(a, '停在合併（補按〔⋯〕〔複製路徑〕）', (j) => j.you?.kind === 'merge')) {
      const more = `#board [data-job="${a}"] button[data-button="B36"]`;
      if (await appear(page, more, 15_000)) {
        await page.click(more);
        const chatBtn = `#board [data-job="${a}"] .exp.pick button:has-text("對話")`;
        if (await page.locator(chatBtn).first().waitFor({ timeout: 5000 }).then(() => true, () => false)) {
          await page.locator(chatBtn).first().click();
          const opened = await appear(page, `#panel textarea[data-draft="chat:${a}"], #panel [data-tab="chat"][aria-selected="true"]`, 10_000);
          extra.B36 = opened ? '過：總表那列〔⋯〕攤開有〔對話〕，點了面板打開對話頁' : '沒過：點〔對話〕面板沒打開對話頁';
        } else extra.B36 = '沒過：按〔⋯〕沒攤開〔對話〕';
      } else if (!(await job(a))?.buttons?.B36) {
        extra.B36 = '沒過：後端的 buttons 沒列 B36，總表那列不畫〔⋯〕';
      } else extra.B36 = '沒過：後端列了 B36，總表那列卻沒畫〔⋯〕';
      if (!extra.B36.startsWith('過')) bad.push(`整關驗收：${extra.B36}`);
      await page.context().grantPermissions(['clipboard-read', 'clipboard-write'], { origin: new URL(url).origin });
      await panelOf(a);
      if (await appear(page, '#panel [data-tab="outputs"]', 10_000)) {
        await page.click('#panel [data-tab="outputs"]');
        const path = await page.locator('#panel .path').first().textContent({ timeout: 5000 }).catch(() => null);
        if (await appear(page, '#panel button[data-button="B64"]', 5000)) {
          await page.click('#panel button[data-button="B64"]');
          const said = await page.waitForFunction(() => document.querySelector('#panel button[data-button="B64"]')?.nextElementSibling?.textContent, null, { timeout: 5000 }).then((h) => h.jsonValue(), () => '');
          const clip = await page.evaluate(() => navigator.clipboard.readText()).catch(() => null);
          extra.B64 = said === '已複製' && clip && clip === path ? `過：〔產出〕頁〔複製路徑〕寫已複製，剪貼簿是 ${path}` : `沒過：寫「${said}」、剪貼簿「${clip}」、畫面上的路徑「${path}」`;
        } else extra.B64 = '沒過：〔產出〕頁沒有〔複製路徑〕';
      } else extra.B64 = '沒過：停在合併時面板沒有〔產出〕頁籤';
      if (!extra.B64.startsWith('過')) bad.push(`整關驗收：${extra.B64}`);
      await page.click('#panel [data-tab="sum"]').catch(() => {});
    }
    if (!(await until(a, '停在合併', (j) => j.you?.kind === 'merge'))) return bad;
    await panelOf(a); // 打不開的話，下一行會記「不是兩張」
    bad.push(...(await mergeShots(page, out)));
    if (!(await gate(a, 'merge', '合併', '7-merge', '#panel button[data-button="B24"]', '〔合併〕'))) return bad;
    if (!(await until(a, '合併完收尾', (j) => j.state === 'finished', 60_000))) return bad;
    await shots('8-done');

    // 乙：合併時 GitHub 一直回錯，停下後〔再試〕。
    // 乙先不按開始：停在新工作那排不動，黃點不會因為它往下走又冒出來。
    // 乙的交接寫不成：合併之後停下，按〔跳過交接〕走到收尾。
    const b = await open('b', false, 'low', 100, false, { noHandoff: true });
    // Y12：乙剛開、還沒點開過，總表上那列有黃點；按〔全部看過〕後總表與左欄都沒有黃點。按之前就沒有的話寫沒驗到，不寫成過。
    const dots = () => page.evaluate(() => document.querySelectorAll('#board .new, #side [data-new="yes"]').length);
    const all = 'button[data-button="B08"]';
    // 新工作那排收著時先攤開（甲按〔排入本週〕之後那排空了、拿掉，再出現時照記住的開合畫）。
    if (await appear(page, '#board [data-line="new"]', 15_000)) {
      if ((await page.getAttribute('#board [data-line="new"] button[data-button="B30"]', 'aria-expanded')) !== 'true') await page.click('#board [data-line="new"] button[data-button="B30"]');
    } else await snap(page, { path: join(out, 'stage4-debug-no-new-line.png') });
    const had = (await appear(page, `#board .new[data-job="${b}"]`, 15_000)) ? await dots() : 0;
    if (!had) ys.Y12 = '沒驗到：按之前總表就沒有黃點';
    else if (await press(all, '〔全部看過〕')) {
      const gone = await page.waitForFunction(() => document.querySelectorAll('#board .new, #side [data-new="yes"]').length === 0, null, { timeout: 10_000 }).then(() => true, () => false);
      ys.Y12 = gone ? `過：按之前 ${had} 個黃點，按了〔全部看過〕一個都不剩` : `沒過：按了〔全部看過〕還有 ${await dots()} 個黃點`;
    } else ys.Y12 = '沒過：〔全部看過〕按不到';
    if (!(await press(`#board [data-job="${b}"][data-slot="new"] button[data-button="B31"]:has-text("排入本週")`, '乙的〔排入本週〕'))) return bad;
    if (!(await until(b, '放進本週', (j) => j.place === 'this_week'))) return bad;
    if (!(await press(`#board [data-job="${b}"] button[data-button="B33"]`, '乙的〔開始〕'))) return bad;
    if (!(await gate(b, 'confirm_direction', '方向確認', '9-b-direction', '#panel button[data-button="B57"]', '〔確認方向〕'))) return bad;
    if (!(await until(b, '停在合併', (j) => j.you?.kind === 'merge'))) return bad;
    const hub = `${db}-github.json`;
    const setFail = async (n) => {
      const st = existsSync(hub) ? JSON.parse(await readFile(hub, 'utf8')) : {};
      st.faults = { ...(st.faults ?? {}), fail_next: n };
      await writeFile(hub, JSON.stringify(st));
    };
    await setFail(1_000_000);
    if (!(await gate(b, 'merge', '合併', '10-b-merge', '#panel button[data-button="B24"]', '〔合併〕'))) return bad;
    if (await until(b, '網頁寫出重試中', (j) => (j.ai?.retry?.attempt ?? 0) >= 2)) await shots('11-b-retrying');
    if (!(await until(b, '時限到停下', (j) => j.you?.kind === 'failed', 150_000))) return bad;
    await setFail(0);
    if (!(await gate(b, 'failed', await page.textContent('#panel .kindline').catch(() => ''), '12-b-stopped', '#panel button[data-button="B21"]', '〔再試〕'))) return bad;
    if (!(await until(b, '合併後停在交接', (j) => j.you?.kind === 'failed' && j.you.detail?.skip === 'handoff', 60_000))) return bad;
    await panelOf(b);
    if (await page.$('#panel .pf button[data-button="B23"]')) bad.push('整關驗收：程式合併了還給〔放棄〕');
    if (!(await gate(b, 'failed', '執行失敗', '13-b-handoff-stuck', '#panel button[data-button="B82"]', '〔跳過交接〕'))) return bad;
    if (!(await until(b, '跳過後停在收尾', (j) => j.waits_for?.leftovers === 1, 60_000))) return bad;
    const wrap = await page.evaluate(async () => (await (await fetch('api/home', { cache: 'no-store' })).json()).wrap_up);
    const left = wrap.blocks.flatMap((x) => x.items).filter((x) => x.from.id === b);
    if (left.length !== 1 || !left[0].what.startsWith('交接沒寫成')) bad.push(`整關驗收：跳過交接後「收尾」多的是 ${JSON.stringify(left)}`);
    if (!(await appear(page, `#wrap [data-block] [data-item="${left[0]?.id}"]`, 10_000))) bad.push('整關驗收：跳過交接後首頁「收尾」沒畫那件');
    await shots('14-b-skipped');
    await run(exe, ['job', 'settle', String(left[0]?.id), '--drop', '看過了，沒有遺留事項', '--db', db]);
    if (!(await until(b, '處理完那件才結束', (j) => j.state === 'finished', 60_000))) return bad;
    const calls = JSON.parse(await readFile(hub, 'utf8')).calls ?? [];
    const merged = calls.filter((c) => c.startsWith('merged')).length;
    if (merged !== 2) bad.push(`整關驗收：兩件該各合併 1 次，假 GitHub 記了 ${merged} 次：${calls}`);
    // 第 6、7 關不接的：逐件點開，寫著還沒接上、按了不送出。
    // 〔記下〕與左欄〔記下的事〕接上了：記一句，旁邊寫完成，左欄點開列得出那句。
    const NOTE = '真的控制程式上記一句';
    const typed = await page.fill('#cap-text', NOTE).then(() => page.click('#cap-btn')).then(() => true, () => false);
    // 秒數只防卡死：等送出的那句回來、旁邊寫完成
    const capOk = typed && (await page.waitForFunction(() => document.querySelector('#cap-res')?.classList.contains('ok'), null, { timeout: 10_000 }).then(() => true, () => false));
    ys.Y1 = capOk ? '過：〔記下〕記一句，旁邊寫完成' : `沒過：〔記下〕${typed ? `按了旁邊寫「${await page.textContent('#cap-res').catch(() => '')}」` : '輸入格或按鈕按不動'}`;
    // 左欄一項：整包沒有那一欄時按了在左欄最下面寫「<名字>：還沒接上」；有那一欄但列不出時面板寫還沒接上。
    const sideSays = async (key, name) => {
      const sel = `#side [data-entry="${key}"]`;
      if (!(await page.$(sel))) return `沒過：左欄沒有〔${name}〕`;
      await page.click(sel);
      const ok = await page.waitForFunction(([n]) => document.querySelector('#side > .res, #side .res')?.textContent === `${n}：尚未支援` || document.querySelector('#panel .hint')?.textContent === '尚未支援', [name], { timeout: 5000 }).then(() => true, () => false);
      if (await page.$('#panel .kindline, #panel .crumbs')) await page.keyboard.press('Escape').catch(() => {});
      return ok ? `過：點左欄〔${name}〕寫著尚未支援` : `沒過：點左欄〔${name}〕沒寫尚未支援`;
    };
    const weekOff = async (key, name) => {
      const off = await page.$eval(`#side [data-entry="${key}"]`, (e) => e.disabled).catch(() => null);
      return off === true ? `過：左欄〔${name}〕停用、按了不送出` : `沒過：左欄〔${name}〕${off === null ? '找不到' : '按得下去'}`;
    };
    if (await page.$('#side [data-entry="notes"]')) {
      await page.click('#side [data-entry="notes"]');
      // 秒數只防卡死：等面板列出剛記的那句
      const listed = await page.waitForFunction((t) => document.querySelector('#panel')?.textContent.includes(t), NOTE, { timeout: 5000 }).then(() => true, () => false);
      await page.keyboard.press('Escape').catch(() => {});
      ys.Y4 = listed ? '過：點左欄〔記下的事〕列得出剛記的那句' : '沒過：點左欄〔記下的事〕沒列出剛記的那句';
    } else ys.Y4 = '沒過：左欄沒有〔記下的事〕';
    ys.Y5 = await sideSays('checks', '檢討與試行');
    ys.Y11 = await sideSays('digest', '每日整理');
    ys.Y17 = ys.Y11;
    ys.Y16 = await sideSays('quiz', '考題');
    ys.Y2 = await weekOff('plan', '週規劃');
    ys.Y7 = '這支沒驗：去處那排在週規劃裡，週規劃停用、進不去（停用見 Y2）';
    ys.Y13 = await weekOff('review', '週回顧');
    ys.Y18 = ys.Y2.startsWith('過') && ys.Y13.startsWith('過') ? '過：〔週規劃〕〔週回顧〕都停用' : `沒過：${ys.Y2}；${ys.Y13}`;
    ys.Y14 = (await page.$('#side [data-sec="goals"]')) ? '沒過：真資料沒有目標，左欄卻畫了本週目標' : '過：真資料沒有目標，左欄不畫本週目標';
    ys.Y20 = (await page.evaluate(() => document.body.innerText.includes('指揮'))) ? '沒過：畫面上出現指揮線的字' : '過：新首頁沒有指揮線這塊';
    // 跟 walkFlow 一起驗的：〔開始〕〔確認方向〕這支按過。
    ys.Y19 = ys.Y3?.startsWith('過') ? '過：〔開始〕〔確認方向〕真的往下走（這支）；〔稍後提醒〕見 walkMore；〔標示完成〕第 6 關' : '沒過：見 Y3';
    bad.push(...consoleErrors.filter((e) => !/Failed to load resource|ERR_CONNECTION_REFUSED/.test(e)).map((e) => `整關驗收：主控台錯誤：${e}`));
    await page.close();
  } catch (e) {
    bad.push(`整關驗收：${e.message}`);
  } finally {
    // 被 SIGKILL 收掉的子行程 exitCode 仍是 null、signalCode 才有值：兩個都空才是還活著，不然 killRun 會等一個已經發過的 exit。
    if (child && alive(child)) await killRun();
    await drop();
    // 這支自己驗的件寫「沒過」「沒驗到」就算這段沒過（結果檔照寫）；「這支沒驗，見…」「不適用」照放行。
    for (const [y, r] of Object.entries(ys)) if (/^(沒過|沒驗到)/.test(r)) bad.push(`整關驗收 ${y}：${r}`);
    for (const [y, [who]] of Object.entries(Y_CHECKS)) if (who === '這支' && !ys[y]) bad.push(`整關驗收 ${y}：沒驗到（走到一半停了）`);
    const lines = Object.entries(Y_CHECKS).map(([y, [who, how]]) => `| ${y} | ${who} | ${how} | ${ys[y] ?? (who === '這支' ? '沒驗到' : who === '不適用' ? '不適用' : `這支沒驗，見 ${who}`)} |`);
    const btns = ['B36', 'B64'].map((k) => `| ${k} | ${extra[k] ?? '沒驗到'} |`);
    await writeFile(join(out, 'stage4-乙類25件.md'), `| 件 | 誰驗 | 怎麼驗 | 這次結果 |\n|---|---|---|---|\n${lines.join('\n')}\n\n別處沒按過、這支補按的按鈕：\n\n| 按鈕 | 這次結果 |\n|---|---|\n${btns.join('\n')}\n`);
  }
  return bad;
}

function toUrl(target) {
  return /^[a-z]+:\/\//.test(target) ? target : pathToFileURL(resolve(target)).href;
}

async function runOne(chromium, target) {
  const browser = await chromium.launch();
  let ok = true;
  try {
    for (const width of WIDTHS) {
      const { page, consoleErrors } = await openPage(browser, width, toUrl(target));
      const m = await measure(page);
      await page.close();
      const small = m.findings.filter((f) => f.type === 'small');
      const contrast = m.findings.filter((f) => f.type === 'contrast');
      console.log(`寬 ${width}：量了 ${m.checked} 段字，橫向捲動 ${m.hscroll ? 1 : 0}、主控台錯誤 ${consoleErrors.length}、小於 ${MIN_PX}px 的字 ${small.length}、對比不夠 ${contrast.length}`);
      report([...small, ...contrast].map((f) => `${f.type === 'small' ? '字太小' : '對比不夠'} ${f.detail}：${f.label}`));
      if (m.hscroll || small.length || contrast.length || m.checked === 0) ok = false;
    }
  } finally {
    await browser.close();
  }
  return ok;
}

// 請求還沒回來時不再攔、關頁各一次：收法壞掉時會丟沒人接的錯，整支當掉、走不到最後那句。
// 慢的那筆什麼時候回由這裡決定，不靠隔幾秒：靠時間差的話，機器忙時回應先到，收法壞了也演不出來。
async function selfTestRoutes(browser) {
  let held;
  let began;
  const srv = createServer(async (q, r) => {
    if (q.url === '/slow') {
      began();
      await held;
    }
    r.end('<p>慢</p>');
  });
  await new Promise((ok) => srv.listen(0, '127.0.0.1', ok));
  const signal = () => {
    let on;
    return [new Promise((ok) => (on = ok)), on];
  };
  let kept = null;
  for (const how of ['不再攔', '關頁']) {
    const { page } = await openPage(browser, 1000, `http://127.0.0.1:${srv.address().port}/`);
    const [ended, end] = signal();
    let started;
    let answer;
    [started, began] = signal();
    [held, answer] = signal();
    await page.route('**/slow', async (route) => {
      try {
        const res = await route.fetch();
        await route.fulfill({ response: res });
      } finally {
        end();
      }
    });
    const text = page.evaluate(async () => (await fetch('/slow')).text()).catch(() => null);
    await started; // 伺服器收到了、還沒回
    if (how === '不再攔') {
      // 對的收法會等回應，所以要先放行才等得到它；不等的收法這 2 秒內就收完了，回應一定比它晚。電腦忙到 2 秒收不完時再放寬。
      const stopped = stopRoutes(page);
      await Promise.race([stopped, new Promise((ok) => setTimeout(ok, 2000))]);
      answer();
      await stopped;
      kept = await text;
      await page.close();
    } else {
      await page.close();
      answer();
    }
    await ended;
  }
  await new Promise((ok) => setTimeout(ok, 100)); // 沒人接的錯要過一下才會讓整支停掉；收法改壞了卻沒紅時再放寬
  srv.closeAllConnections();
  srv.close();
  console.log(`自我檢查：請求還沒回來時不再攔、關頁各一次，走得完；不再攔之後頁面${kept === '<p>慢</p>' ? '照樣拿到回應' : `拿到 ${kept}`}`);
  return kept === '<p>慢</p>';
}

// 停時鐘那一刻，頁面不能讀到 1970 年：頁面一直讀時間，記下最小的那個。
async function selfTestClock(browser) {
  const { page } = await openPage(browser, 1000, toUrl(join(WEB_ROOT, 'tests', 'pages', 'bad-contrast.html')), { clock: true });
  await page.evaluate(() => {
    const c = (window.__keep = new MessageChannel());
    window.__low = Infinity;
    window.__reads = 0;
    c.port1.onmessage = () => {
      window.__reads++;
      window.__low = Math.min(window.__low, Date.now());
      c.port2.postMessage(0);
    };
    c.port2.postMessage(0);
  });
  const at = await page.evaluate(() => Date.now());
  await setClock(page, at);
  const got = await page.evaluate(() => ({ low: window.__low, reads: window.__reads }));
  await page.close();
  if (!got.reads) {
    console.log('自我檢查：停時鐘時頁面一次時間都沒讀到，等於沒驗');
    return false;
  }
  console.log(`自我檢查：停時鐘時頁面讀了 ${got.reads} 次時間，最早的是 ${new Date(got.low).toISOString()}（不能是 1970 年）`);
  return new Date(got.low).getUTCFullYear() !== 1970;
}

async function selfTest(chromium) {
  const browser = await chromium.launch();
  try {
    const routes = await selfTestRoutes(browser);
    const clock = await selfTestClock(browser);
    const { page } = await openPage(browser, 1000, toUrl(join(WEB_ROOT, 'tests', 'pages', 'bad-contrast.html')));
    const { findings } = await measure(page);
    const count = (where, type) => findings.filter((f) => f.where === where && f.type === type).length;
    const got = {
      contrast: count('contrast', 'contrast'),
      small: count('small', 'small'),
      overlay: count('overlay', 'contrast'),
      selectSmall: count('select', 'small'),
      selectContrast: count('select', 'contrast'),
      ok: findings.filter((f) => f.where === 'ok').length,
    };
    console.log(
      `自我檢查：對比不夠 ${got.contrast} 處、字太小 ${got.small} 處、疊在半透明底上不夠 ${got.overlay} 處、` +
        `下拉字太小 ${got.selectSmall} 處、下拉對比不夠 ${got.selectContrast} 處、合格那段 ${got.ok} 處（前五類都要至少 1，合格那段要 0）`,
    );
    report(findings.filter((f) => f.where === 'ok').map((f) => `合格那段被報了：${f.label} ${f.detail}`));
    return routes && clock && got.contrast > 0 && got.small > 0 && got.overlay > 0 && got.selectSmall > 0 && got.selectContrast > 0 && got.ok === 0;
  } finally {
    await browser.close();
  }
}

async function main() {
  catchSignals();
  const part = parsePart(arg('--part'));
  if (process.argv.includes('--part')) {
    const refuse = (text) => {
      console.error(text);
      process.exit(2);
    };
    if (!part) refuse(`--part 後面要接像 2/3 這樣的（1 到 9），收到：${arg('--part') ?? ''}`);
    const other = ['--mockups', '--self-test', '--url', '--foreman', '--stage-four', '--work-real'].find((o) => process.argv.includes(o));
    if (other) refuse(`--part 只有配假資料那種用得到，不能跟 ${other} 一起帶`);
  }
  // 打真程式的兩種跑法把暫存資料（資料檔、練習 repo）放記憶體：硬碟很忙時控制程式寫一筆要好幾秒，超過按鈕的
  // 10 秒倒數，〔併入〕〔複製路徑〕那幾步就誤報。這支查的是畫面，不是硬碟快慢。沒有 /dev/shm 的機器照舊。
  if ((arg('--foreman') || arg('--stage-four') || arg('--work-real')) && existsSync('/dev/shm')) process.env.TMPDIR = '/dev/shm';
  // 這台一次只跑一份（見 takeTurn）：放在找 playwright 之前，等的時候不佔記憶體；參數錯的上面已經結束、不排。
  await takeTurn();
  const { chromium } = await loadPlaywright();
  let ok;
  if (process.argv.includes('--self-test')) ok = await selfTest(chromium);
  else if (arg('--work-real')) {
    const out = resolve(arg('--out') ?? join(REPO, 'target', 'web-shots-real'));
    await mkdir(out, { recursive: true });
    const bad = [];
    throwFailed(await runTogether(chromium, [{ name: '新面板', run: async (b) => bad.push(...(await walkWork(b, { bin: arg('--work-real'), out, startForeman, openButtons, openPage, measure, snap, key: FLOW_KEY }))) }]));
    report(bad);
    console.log(`新面板配真的控制程式：${bad.length} 處；截圖在 ${out}`);
    ok = bad.length === 0;
  } else if (arg('--foreman')) ok = await runForeman(chromium, arg('--foreman'));
  else if (arg('--stage-four')) {
    const out = resolve(arg('--out') ?? join(REPO, 'target', 'web-shots-real'));
    await mkdir(out, { recursive: true });
    const browser = await chromium.launch();
    let bad;
    try {
      bad = await walkStageFour(browser, resolve(arg('--stage-four')), out);
    } finally {
      await browser.close();
    }
    report(bad);
    console.log(`整關驗收（真瀏覽器）：${bad.length} 處；截圖在 ${out}`);
    ok = bad.length === 0;
  }
  else if (arg('--url')) ok = await runOne(chromium, arg('--url'));
  else ok = await runFixtures(chromium, part);
  process.exit(ok ? 0 : 1);
}
if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) await main();
