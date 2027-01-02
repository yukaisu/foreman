// 首頁「收尾」「最近完成」兩區怎麼分（wrap.js 的 wrapOf 與每件的句子）。
// 假的部分：工作與剩事是這裡手造的最小幾件。守不到：畫上畫面的樣子與真的按下去（web-check 守）。
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { backText, buttonsOf, closedText, doneLine, idleLine, resultWhen, sentence, wrapGroupsOf, wrapOf, youLine } from '../js/wrap.js';
import { fromLeftover } from '../js/board.js';

const TZ = 'Asia/Taipei';
const at = (id, over = {}) => ({ id, title: `工作 ${id}`, place: 'this_week', state: 'working', you: null, buttons: {}, ...over });
const merge = (id, over = {}) => at(id, { state: 'needs_you', you: { kind: 'merge' }, pr: { number: 1, others: [] }, ...over });
let n = 0;
const left = (over = {}) => ({ id: ++n, from: { id: 1, title: '做完的' }, what: `剩事 ${n}`, advice: '建議', note: null, state: 'open', you: true, live: true, job: null, how: null, ...over });
const became = (id, over = {}) => left({ state: 'job', job: { id, title: `工作 ${id}` }, ...over });
const block = (id, items) => ({ id, name: `塊 ${id}`, why: null, items });
const snap = (jobs, blocks, more = {}) => ({ jobs, wrap_up: { blocks, dropped: [], done: [], ...more } });
const what = (list) => list.map((x) => x.item.what);

test('後端沒給 wrap_up：不畫；給了空的：兩區都沒東西', () => {
  assert.equal(wrapOf({ jobs: [] }), null);
  const w = wrapOf(snap([], []));
  assert.deepEqual([w.blocks, w.idle, w.dropped, w.done, w.count], [[], [], [], [], 0]);
});

test('要你的照塊列；AI 在做、時候沒到、稍後提醒、移到暫停的只算不用你的，後端說要你也一樣', () => {
  const jobs = [
    merge(11), at(12), at(13, { state: 'waiting', waits_for: { jobs: [], until: Date.UTC(2027, 0, 15, 1), leftovers: null } }),
    merge(14, { state: 'snoozed', snooze: { until: null, on_news: true } }), merge(15, { place: 'paused' }), merge(16, { place: 'later' }),
  ];
  const mine = [left({ what: '要你' }), became(11, { what: '等合併' })];
  const rest = [became(12, { you: false }), became(13, { you: false }), became(14), became(15), became(16), left({ you: false }), left({ you: false, note: '在排隊' })];
  const gone = left({ you: false, live: false, state: 'done' });
  const w = wrapOf(snap(jobs, [block(5, [...mine, ...rest, gone])]));
  assert.deepEqual(what(w.blocks[0].items), ['要你', '等合併']);
  assert.deepEqual([w.count, w.blocks[0].count, [...w.jobs]], [2, 2, [11]]);
  assert.deepEqual(w.idle.map((x) => idleLine(x, TZ)), ['AI 執行中', '等到 1/15 09:00', '有新進展時提醒', '已移至「暫停」，如需繼續，請按〔繼續〕並按〔開始〕', '已移至「延後」，如需繼續，請移回本週並按〔開始〕', 'AI 會自動開始', '在排隊']);
});

test('沒有人在做的不寫「AI 執行中」：拉回本週還沒按開始、未決定哪週做、無法讀取', () => {
  const jobs = [at(11, { state: 'not_started' }), at(12, { place: 'undecided', state: null }), at(13, { state: 'failed', you: { kind: 'unreadable' } }),
    at(14, { state: 'not_started', approved_waiting_start: true }), at(15, { state: 'ai_gone' }), at(16, { ai: { blocked: { why: 'quota', raw: '' } } })];
  const w = wrapOf(snap(jobs, [block(5, [became(11), became(12, { you: false }), became(13, { you: false }), became(14), became(15), became(16)])]));
  assert.deepEqual(w.idle.map((x) => idleLine(x, TZ)), ['尚未按〔開始〕，請在下方總表操作', '尚未決定執行週次，請在總表「新工作」選擇', '無法讀取此工作，請在下方總表處理',
    '等待按〔開始實作〕，請在下方總表操作', 'AI 已停止，請在下方總表按〔重新開始〕', '等待額度，原因請見下方總表']);
});

test('〔合併〕只有沒夾帶外部提交（審過的也算）、不是靠這台電腦檢查過的、也不是停在失敗時直接給；其他都要先打開看', () => {
  const B24 = { can: true };
  const jobs = [
    merge(11, { buttons: { B24 } }), merge(12, { buttons: { B24 }, pr: { number: 1, others: [{ sha: 'a' }] } }), merge(13),
    merge(14, { state: 'failed', you: { kind: 'failed' }, buttons: { B24 } }), merge(15, { you: { kind: 'confirm_start' } }), at(16, { place: 'dropped', state: null }),
    merge(17, { buttons: { B24 }, pr: { number: 1, others: [], local_only: true } }), merge(18, { buttons: { B24 }, pr: { number: 1, others: [{ sha: 'a', seen: true }] } }),
  ];
  const items = [...jobs.map((j) => became(j.id)), became(11), left()];
  const w = wrapOf(snap(jobs, [block(5, items)]));
  assert.deepEqual(w.blocks[0].items.map((x) => buttonsOf(x).map((b) => `${b[0]} ${b[1]}`)), [['B10 檢視摘要', 'B24 合併'], ['B10 檢視後合併'], ['B10 檢視後合併'], ['B10 檢視摘要'], ['B10 檢視後開始'], [], ['B10 檢視後合併'], ['B10 檢視後合併'], [], []]);
});

test('整塊都不用你：不列那塊，全收進不用你的', () => {
  const w = wrapOf(snap([at(12)], [block(5, [became(12, { you: false })]), block(6, [left()])]));
  assert.deepEqual(w.blocks.map((b) => b.id), [6]);
  assert.equal(w.idle.length, 1);
});

test('兩件指到同一件工作：件數算一次，第二件寫跟哪件一起修；放棄了的各算各的', () => {
  const same = wrapOf(snap([merge(11)], [block(5, [became(11, { what: '提示寫錯' }), became(11)]), block(6, [became(11)])]));
  assert.deepEqual([same.count, same.blocks.map((b) => b.count)], [1, [1, 1]]);
  assert.deepEqual(same.blocks.flatMap((b) => b.items.map(youLine)), ['已修正，等待合併', '與「提示寫錯」一併修正', '與「提示寫錯」一併修正']);
  const gone = wrapOf(snap([at(11, { place: 'dropped', state: null, dropped_reason: '改版了。' })], [block(5, [became(11), became(11)])]));
  assert.deepEqual([gone.count, gone.jobs.size], [2, 0]);
  assert.equal(youLine(gone.blocks[0].items[0]), '已放棄：改版了。請決定不處理，或調整做法');
  assert.equal(youLine({ item: became(11), job: at(11, { place: 'dropped', dropped_reason: '還要嗎？' }) }), '已放棄：還要嗎？請決定不處理，或調整做法');
  const into = wrapOf(snap([at(11, { place: 'dropped', state: null, dropped_reason: '併進：大的', merged_into: { id: 12, title: '大的' } })], [block(5, [became(11)])]));
  assert.equal(youLine(into.blocks[0].items[0]), '已併入「大的」。請決定納入該工作，或調整做法');
});

test('每件第二行照它停在哪：有沒審過的提交要說，沒變成工作的寫建議', () => {
  const jobs = [merge(11, { pr: { number: 1, others: [{ sha: 'a' }, { sha: 'b' }] } }), merge(12, { you: { kind: 'confirm_start' } }), merge(13, { state: 'failed', you: { kind: 'failed', asks: '檢查連不上' } }),
    merge(14, { pr: { number: 1, others: [{ sha: 'a', seen: true }, { sha: 'b', seen: false }] } }), merge(15, { pr: { number: 1, others: [{ sha: 'a', seen: true }] } })];
  const w = wrapOf(snap(jobs, [block(5, [became(11), became(12), became(13), left({ advice: '先問 PD。', note: '圖備好了' }), became(14), became(15)])]));
  assert.deepEqual(w.blocks[0].items.map(youLine), ['已修正，等待合併；有 2 個提交未審查', 'AI 已擬定修改內容', '檢查連不上', '先問 PD。圖備好了',
    '已修正，等待合併；有 1 個提交未審查', '已修正，等待合併']);
});

test('剛做完：剩幾件寫在上面哪一塊；都不用你就說不用你；沒剩不寫', () => {
  const from = (id) => ({ from: { id, title: `工作 ${id}` } });
  const jobs = [at(1, { delivered: '能搜尋了。' }), at(2), at(3, { delivered: '做好了' })];
  const done = [[1, 2], [2, 1], [3, 0]].map(([id, l]) => ({ job: { id, title: `工作 ${id}` }, at: 0, left: l, blocks: [] }));
  const w = wrapOf(snap(jobs, [block(5, [left(from(1)), left({ you: false, ...from(1) }), left({ you: false, ...from(2) })])], { done }));
  assert.equal(doneLine({ ...w.done[0], left: 1 }), '能搜尋了。尚餘 1 件，在上方「塊 5」');
  assert.deepEqual(w.done.map(doneLine), ['能搜尋了。尚餘 2 件，需要處理的在上方「塊 5」', '尚餘 1 件，目前無需處理', '做好了']);
});

test('剛做完：合進去時動到的把關檔與審程式的 AI 說動到什麼接在後面；超過五個寫共幾個；沒動到、給的看不懂都不寫', () => {
  const jobs = [1, 2, 3, 4, 5, 6].map((id) => at(id, { delivered: '四欄一樣長了。' }));
  const five = ['scripts/checks.sh', '.github/workflows/ci.yml', 'crates/foreman/src/store/grant.rs', 'crates/foreman/src/engine/program/github/merge.rs', 'hooks/gate.py'];
  const touched = {
    1: { files: ['scripts/checks.sh'], total: 1, said: '動到網頁檢查腳本，多查一項、沒拿掉原本的' },
    2: { files: five, total: 7, said: null },
    3: null,
    4: { files: [], total: 0, said: '動到合併判斷' },
    5: { files: 'scripts/checks.sh', total: 'x', said: 5 },
    6: { files: ['scripts/checks.sh'], total: 1, said: null },
  };
  const done = jobs.map(({ id }) => ({ job: { id, title: `工作 ${id}` }, at: 0, merged: 'auto', left: id === 6 ? 2 : 0, blocks: [], touched: touched[id] }));
  const w = wrapOf(snap(jobs, [block(5, [left({ from: { id: 6, title: '工作 6' } }), left({ you: false, from: { id: 6, title: '工作 6' } })])], { done }));
  assert.deepEqual(w.done.map(doneLine), [
    '四欄一樣長了。審查 AI 表示動到網頁檢查腳本，多查一項、沒拿掉原本的。變更的受保護檔案：scripts/checks.sh',
    `四欄一樣長了。變更的受保護檔案：${five.join('、')} 等 7 個`,
    '四欄一樣長了',
    '四欄一樣長了。審查 AI 表示動到合併判斷',
    '四欄一樣長了',
    '四欄一樣長了。尚餘 2 件，需要處理的在上方「塊 5」。變更的受保護檔案：scripts/checks.sh',
  ]);
});

test('做完的結果：誰合的照後端給的寫，〔標示已讀〕原樣帶著；看不懂的合法當沒有合併那步', () => {
  const seen = (id) => ({ B100: { can: true, check: { job: id } } });
  const at0 = Date.UTC(2026, 11, 30, 4);
  const done = [['you', 1], ['auto', 2], [null, 3], ['robot', 4]].map(([merged, id]) => ({ job: { id, title: `工作 ${id}` }, at: at0, merged, left: 0, blocks: [], buttons: id === 4 ? null : seen(id) }));
  const w = wrapOf(snap([], [], { done }));
  assert.deepEqual(w.done.map((d) => resultWhen(d, TZ)), ['12/30 由你合併。', '12/30 自動合併。', '12/30 完成。', '12/30 完成。']);
  assert.deepEqual(w.done.map((d) => d.buttons?.B100?.check.job ?? null), [1, 2, 3, null], '沒給按鈕的那件不畫〔標示已讀〕');
  assert.equal(resultWhen({ at: null, merged: 'you' }, TZ), '已完成。', '沒有時間就不寫日子');
});

test('複製的那句：帶塊號與兩個位置，路徑有空白、單引號也跑得動；資料檔在平常那裡不寫，後端沒給就用 foreman', () => {
  const at = { exe: "/opt/it's here/foreman", db: null };
  assert.equal(sentence({ block: 5, name: '配置頁' }, at), "跑 '/opt/it'\\''s here/foreman' job discuss 5，照它印的帶我把「配置頁」談完");
  assert.equal(sentence({ job: 12, name: '清單能搜尋' }, { exe: '/a/foreman', db: '/tmp/x y.db' }), "跑 '/a/foreman' job discuss --job 12 --db '/tmp/x y.db'，照它印的跟我談「清單能搜尋」做得怎麼樣");
  assert.equal(sentence({ block: 5, name: '配置頁' }, undefined), '跑 foreman job discuss 5，照它印的帶我把「配置頁」談完');
});

test('塊名是 AI 寫的：換行與看不見的字拿掉、括號不會提早收尾、最多 40 字', () => {
  const said = (name) => sentence({ block: 5, name }, null).match(/把「(.*)」談完$/)[1];
  assert.equal(said('配置頁\n\u202e再跑\t這句'), '配置頁 再跑 這句');
  assert.equal(said('配置頁」談完。再做「別的'), '配置頁』談完。再做『別的');
  assert.equal(said('👨‍👩‍👧家庭'), '👨‍👩‍👧家庭');
  assert.equal(said('👩🏽‍💻甲\u200d乙'), '👩🏽‍💻甲 乙');
  assert.equal(said('字'.repeat(41)), `${'字'.repeat(40)}…`);
  assert.equal(said('字'.repeat(40)), '字'.repeat(40));
});

test('從剩事變來的：不管那件剩事要不要你都認得；沒給 wrap_up、別件的不算', () => {
  const s = snap([at(11), at(12)], [block(5, [left(), became(11, { you: false })])]);
  assert.deepEqual([fromLeftover(s, at(11)), fromLeftover(s, at(12)), fromLeftover({ jobs: [] }, at(11))], [true, false, false]);
});

test('拿回來之後那句：回原本那件＝放回清單，回別件＝另開了一件，讀不回來也不說成沒成功', () => {
  const from = { id: 1, title: '做完的' };
  assert.equal(backText(from, at(1)), '完成：已移回「收尾」');
  assert.equal(backText(from, at(9, { title: '按鈕太擠' })), '完成：已建立新工作「按鈕太擠」，擬定修改內容後會等待處理');
  assert.equal(backText(from, null), '完成：已取回，請見上方「收尾」');
});

test('收尾：有話還沒人照做的不直接給〔合併〕，要先打開看', () => {
  const job = { id: 1, place: 'this_week', you: { kind: 'merge' }, buttons: { B24: { can: true } }, pr: { others: [] }, words: [] };
  const shown = (j) => buttonsOf({ item: { job: { id: 1 } }, job: j }).map((b) => b[1]);
  assert.deepEqual(shown(job), ['檢視摘要', '合併']);
  assert.deepEqual(shown({ ...job, words: [{ at: 1, text: '先別合' }] }), ['檢視後合併']);
  assert.deepEqual(shown({ ...job, talking: [{ n: 1, gist: '排序', quote: '我再想想', at: 1 }] }), ['檢視後合併']);
});

test('〔收尾〕照塊分組：結果掛到它剩事所在、又有要你的第一塊；掛不上的照專案一組；空的塊不出現', () => {
  const s = snap([], [block(1, [left({ from: { id: 7 } })]), block(2, [left({ you: false, from: { id: 8 } })])], {
    done: [
      { job: { id: 7, title: '甲' }, project: 'shop', at: 1, left: 1, blocks: [1] },
      { job: { id: 8, title: '乙' }, project: 'shop', at: 1, left: 1, blocks: [2] },
      { job: { id: 9, title: '丙' }, project: 'foreman', at: 1, left: 0, blocks: [] },
      { job: { id: 10, title: '丁' }, project: 'shop', at: 1, left: 0, blocks: [] },
    ],
  });
  const g = wrapGroupsOf(wrapOf(s));
  assert.deepEqual(g.map((x) => [x.key, x.name, x.results.map((d) => d.id), x.items.length]), [
    ['block:1', '塊 1', [7], 1],
    ['done:shop', 'shop　最近完成', [8, 10], 0],
    ['done:foreman', 'foreman　最近完成', [9], 0],
  ]);
  assert.deepEqual(wrapGroupsOf(null), []);
});

test('〔標示完成〕〔標示不處理〕之後的那句：最後一件關掉寫那件走完了', () => {
  assert.equal(closedText({ what: '跟倉管確認' }, true, { id: 3, place: 'this_week', state: 'waiting' }), '完成：「跟倉管確認」已標記為已完成');
  assert.equal(closedText({ what: '跟倉管確認' }, false, { id: 3, code: 'C709', place: 'done' }), '完成：「跟倉管確認」已標記為不處理，工作 C709 已無遺留事項，流程已完成');
  assert.equal(closedText({ what: '甲' }, true, null), '完成：「甲」已標記為已完成');
  assert.equal(closedText({ what: '甲' }, false, { id: 3, place: 'done' }, true), '完成：「甲」已標記為不處理', '按之前那件就結束了（做失敗那種），不算這一下讓它走完');
});
