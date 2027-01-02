// 介面用字：面板與後端送來的固定句子用正式的軟體用語，同一個意思只用一個詞。
// wording.json 是整張對照表（改前、改後、在哪個檔），`${}`、`{}` 是程式裡會變的那一段；加新句子時照同一份用詞。
// 假的部分：document 只有這支用得到的那幾樣，資料用 web/fixtures/。
// 守不到：字有沒有被切掉或疊在一起（scripts/web-check-work.mjs 量寬 390 那段守）。
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile, readdir } from 'node:fs/promises';

class El {
  constructor(tag) {
    Object.assign(this, { tag, kids: [], attrs: {}, ons: {}, style: {}, scrollTop: 0, value: '' });
    const camel = (k) => k.replace(/-(\w)/g, (_, c) => c.toUpperCase());
    this.dataset = new Proxy({}, { set: (o, k, v) => { o[k] = String(v); return true; } });
    this.setAttribute = (k, v) => { this.attrs[k] = String(v); if (k.startsWith('data-')) this.dataset[camel(k.slice(5))] = v; if (k === 'value') this.value = String(v); };
    const list = () => this.className.split(/\s+/).filter(Boolean);
    this.classList = {
      contains: (x) => list().includes(x),
      add: (...x) => { this.className = [...new Set([...list(), ...x])].join(' '); },
      remove: (...x) => { this.className = list().filter((c) => !x.includes(c)).join(' '); },
      toggle: (x, on) => (on ? this.classList.add(x) : this.classList.remove(x)),
    };
  }
  get className() { return this.attrs.class ?? ''; }
  set className(v) { this.attrs.class = v; }
  get title() { return this.attrs.title ?? ''; }
  set title(v) { this.attrs.title = v; }
  get disabled() { return 'disabled' in this.attrs; }
  set disabled(v) { this.toggleAttribute('disabled', v); }
  toggleAttribute(k, v) { if (v) this.attrs[k] = ''; else delete this.attrs[k]; }
  addEventListener(e, f) { (this.ons[e] ??= []).push(f); }
  append(...c) { this.kids.push(...c); }
  prepend(...c) { this.kids.unshift(...c); }
  replaceChildren(...c) { this.kids = [...c]; }
  // 只認得 [data-x]、[data-x="v"]、.名字，別的直接炸，免得測試以為找過了。
  match(sel) {
    const m = /^\[data-([\w-]+)(?:="([^"]*)")?\]$/.exec(sel);
    if (m) { const v = this.attrs[`data-${m[1]}`]; return v !== undefined && (m[2] === undefined || v === m[2]); }
    if (/^\.[\w-]+$/.test(sel)) return this.classList.contains(sel.slice(1));
    throw new Error(`假的 document 不認得：${sel}`);
  }
  get all() { return this.kids.flatMap((k) => (k instanceof El ? [k, ...k.all] : [])); }
  querySelectorAll(sel) { return this.all.filter((e) => e.match(sel)); }
  querySelector(sel) { return this.querySelectorAll(sel)[0] ?? null; }
  get textContent() { return this.kids.map((k) => k.textContent).join(''); }
  focus() {}
  showModal() {}
  close() {}
  remove() {}
  click() { if (!this.disabled) for (const f of this.ons.click ?? []) f({ target: this, detail: 1, preventDefault() {}, stopPropagation() {} }); }
}
const page = new Map();
const byId = (id) => { if (!page.has(id)) page.set(id, new El('div')); return page.get(id); };
globalThis.document = {
  createElement: (t) => new El(t), createElementNS: (_, t) => new El(t), createTextNode: (t) => ({ textContent: t }),
  getElementById: byId, querySelector: () => null, querySelectorAll: () => [], addEventListener() {}, activeElement: null, body: new El('body'),
};
globalThis.window = { matchMedia: () => ({ matches: false }), addEventListener() {} };

const { KIND_LABEL, pickResult, REVIEW_PICK, sysLines, unpickedNote } = await import('../js/text.js');
const { resetAct, setupAct } = await import('../js/act.js');
const { jobView, loadJob, setupViews } = await import('../js/views.js');
const { renderAct, WAITS } = await import('../js/work-act.js');
const { alertsOf, detailOf, modelOf, statusOf } = await import('../js/work-data.js');
const { renderBoard, renderFoot, renderTop, sheet } = await import('../js/work-view.js');
const { renderNew } = await import('../js/work-new.js');

const TZ = 'Asia/Taipei';
const read = (path) => readFile(new URL(`../../${path}`, import.meta.url), 'utf8');
const fixture = async (name) => JSON.parse(await read(`web/fixtures/${name}.json`));
// 註解不是畫面上的字：整行的、接在程式後面的都不看。
const bare = (text) => text.split('\n').filter((l) => !/^\s*\/\//.test(l)).map((l) => l.replace(/\s\/\/ .*$/, '')).join('\n').replace(/\/\*[^]*?\*\//g, '');
const env = (over = {}) => ({ layout: '1', pick: { project: null, lanes: new Set(), need: false }, query: '', folds: new Set(), openId: null, ended: { open: false }, home: () => './index.html', wrapForm: null, on: {}, ...over });

test('看板用字：四欄、篩選鈕、三種檢視、卡片狀態、頁尾、連線中斷', async () => {
  const { snapshot, now } = await fixture('normal');
  const model = modelOf(snapshot, { now, tz: TZ });
  renderBoard(model, env());
  const heads = byId('main').all.filter((e) => e.tag === 'h2').map((e) => e.textContent);
  assert.deepEqual(heads, ['需求定義', '分析規劃', '開發執行', '驗收']);
  renderTop(model, env());
  assert.equal(byId('scope').all.find((e) => e.attrs.id === 'only-need').textContent, `需要處理${model.need}`);
  const html = await read('web/work.html');
  assert.deepEqual([...html.matchAll(/data-go="\d"[^>]*>.*<\/svg>([^<]+)<\/button>/g)].map((m) => m[1]), ['看板', '清單', '階段分區']);
  assert.match(html, /aria-label="檢視模式"/);
  renderBoard({ ...model, cards: [], leads: [] }, env({ pick: { project: null, lanes: new Set(), turn: 'new' } }));
  assert.equal(byId('main').querySelector('.empty').textContent, '目前沒有需要處理的工作。');

  const gone = statusOf({ id: 1, place: 'this_week', state: 'ai_gone', you: null, ai: {} }, { tz: TZ });
  assert.deepEqual([gone.say, gone.todo], ['AI 已停止', '按〔重新開始〕']);
  // 「其他」照用詞規則會變成「需要處理・需要處理」，另外取名。
  const other = statusOf({ id: 1, title: '甲', place: 'this_week', state: 'needs_you', you: { kind: 'other', other: 'x', detail: null } }, { tz: TZ });
  assert.equal(`${other.say}・${other.val}`, '需要處理・待確認');
  assert.equal(KIND_LABEL.other, '待確認');

  const off = await fixture('offline');
  const view = { transport: 'down', now: off.now, snapshot: off.snapshot, error: { kind: 'unreachable' }, versionChanged: true };
  assert.match(sysLines(view, TZ)[0].bold, /^連線中斷，資料更新至 /);
  assert.match(alertsOf(view, TZ)[0].bold, /^連線中斷，資料更新至 /);
  renderFoot(modelOf(off.snapshot, { now: off.now, tz: TZ }), { quota: [], fresh: true }, env());
  const foot = byId('counts').textContent;
  assert.ok(foot.includes('網頁已更新，請按此重新整理'), `頁尾沒有換新版那句：${foot}`);
});

test('工作說明用字：各列、分頁、按兩次的提示、新增工作的欄位與錯誤句', async () => {
  const { snapshot, now } = await fixture('normal');
  const panels = (await fixture('panels/normal')).jobs;
  const view = { transport: 'up', now, snapshot };
  resetAct();
  setupAct({ getView: () => view, redraw() {}, now: () => now });
  setupViews({ getView: () => view, tz: TZ, host: { key: () => null, redraw() {}, close() {}, show() {}, snoozed() {}, picks: true, waits: WAITS } });
  const job = snapshot.jobs.find((j) => j.id === 412);
  const panel = { ...panels[412], plan: { text: '# 甲\n\n上半\n\n# 實作細節\n\n下半', sha: 'a' }, review: { of: 'plan', text: '過' } };
  globalThis.fetch = async () => ({ ok: true, status: 200, text: async () => JSON.stringify({ format: 4, ok: true, panel }) });
  await loadJob(job);
  const content = jobView(412);
  assert.deepEqual(content.tabs.map((t) => t.label).filter((t) => ['預期結果', '實作方式', '計畫審查全文'].includes(t)), ['預期結果', '實作方式', '計畫審查全文']);
  assert.ok(sheet(content, 'sum', env()).textContent.includes('確認事項'));
  assert.ok(renderAct(job, content, 'sum', env()).textContent.includes('需再按一次〔確定核准？〕才會送出。'));
  const card = { stuck: '計畫需核准', todo: '核准計畫', after: '開始實作' };
  assert.deepEqual(detailOf({ ...job, card }, { now, tz: TZ }).rows.map((r) => r.label), ['阻礙', '待辦事項', '完成後']);
  assert.deepEqual(detailOf({ ...job, state: 'working', you: null, ai: { running: true, blocked: null, step: { kind: 'ai', action: null, since: null } }, card }, { now, tz: TZ }).rows.filter((r) => r.key !== 'progress').map((r) => r.label), ['阻礙', '待辦事項', '後續步驟']);

  const lanes = { lanes: [], cards: [] };
  const on = { moved() {}, open() {} };
  renderNew(view, lanes, env({ on }));
  byId('new-open').onclick();
  const form = byId('new-work').kids.at(-1);
  assert.deepEqual(form.all.filter((e) => e.tag === 'label' && e.attrs.for).map((e) => e.textContent), ['工作名稱', '目的', '專案', '指揮線（選填）']);
  const buttons = form.querySelectorAll('[data-button]');
  assert.deepEqual(buttons.map((e) => e.textContent), ['新增並開始', '加入等待中']);
  buttons[1].click();
  assert.deepEqual(form.querySelectorAll('.nw-bad').map((e) => e.textContent), ['請輸入工作名稱', '請輸入目的，供 AI 判斷方向', '請選擇專案']);
});

// 對照表的一段 → 比對用的式子：`${}`、`{}` 對到程式裡的任何一段變數。
const pattern = (say) => new RegExp(say.split(/\$?\{\}/).map((s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('\\$?\\{(?:[^{}]|\\{(?:[^{}]|\\{[^{}]*\\})*\\})*\\}'));
test('對照表每一列：改後的字在程式裡、改前的字不在', async () => {
  const rows = JSON.parse(await read('web/tests/wording.json'));
  assert.ok(rows.length > 1000, `對照表只有 ${rows.length} 列`);
  const files = new Map();
  const wrong = [];
  for (const { file, part, old, new: now } of rows) {
    if (!files.has(file)) files.set(file, bare(await read(file)));
    // part：同一個檔裡有兩套字的（paused.js），只看那一份。
    const all = files.get(file);
    const text = part ? all.split(`const ${part} = `)[1].split('\n};')[0] : all;
    if (!pattern(now).test(text)) wrong.push(`${file} 沒有改後的字：${now}`);
    if (pattern(old).test(text)) wrong.push(`${file} 還留著改前的字：${old}（該是：${now}）`);
  }
  assert.deepEqual(wrong, []);
});

// 口語說法 → 該改用的詞。面板會顯示的固定文字不能有。
const SPOKEN = {
  還沒: '尚未', 等你: '需要處理、等待核准', 要你: '需要處理', 給你看: '等待檢視', 你點頭: '核准', 做完: '已完成', 做好了: '已完成', 寫好: '已完成', 沒在跑: '已停止', 沒起: '未啟動',
  連不上: '連線中斷', 讀不到: '無法讀取', 讀不出來: '無法讀取', 讀不回來: '無法讀取', 打不開: '無法開啟', 拿不到: '無法取得', 自己開始: '自動開始', 自己合: '自動合併', 收不回: '無法復原',
  寫一句: '請輸入', 先寫: '請輸入', 沒過: '未通過', 審過: '已審查', 拿掉: '移除', 拿回來: '取回', 劃掉: '移除', 看不出來: '無法判定', 拿不準: '無法判定', 控制程式: '系統', 別人推: '外部提交',
  剩下的事: '遺留事項', 剩事: '遺留事項', 子線: '子工作', 沒成功: '操作失敗', 卡在哪: '阻礙', 接下來: '後續步驟', 接著走: '繼續', 照樣: '仍要', 往下走: '繼續', 往下做: '繼續',
  按兩下: '按兩次確認', 按了會變成: '需再按一次', 停下: '停止', 不能按: '無法操作', 這件: '此工作',
};
const PANEL = ['work-act.js', 'work-data.js', 'work-entry.js', 'work-new.js', 'work-notes.js', 'work-other.js', 'work-small.js', 'work-view.js', 'work.js', 'text.js', 'views.js', 'rows.js', 'act.js', 'quiz.js', 'topbar.js', 'wrap.js', 'paused.js', 'lists.js', 'work-opinion.js'];
// 准留著的整段：[檔, 原文, 理由]。理由只有三種；沒用到的也算錯，清單才不會越積越多。
const HOME = '只在舊版首頁出現';
const PASTE = '複製給 AI';
const NAMES = '引用後端既有名稱';
const KEPT = [
  ['text.js', '還沒選去處', HOME],
  ['text.js', "'昨天做完', doing: '現在在做', you: '今天等我處理'", HOME],
  ['text.js', '你說過還沒說定的', HOME],
  ['text.js', '這週的資料還沒有。', HOME],
  ['text.js', '週平均做完 ', HOME],
  ['text.js', ' 這週做完 ${line.done} 件、沒做完 ', HOME],
  ['text.js', '今天的還沒寫好', HOME],
  ['text.js', ' 自動寫好', HOME],
  ['text.js', '`做完 ${c?.done ?? 0}／共 ', HOME],
  ['text.js', ' 件都還沒選）', HOME],
  ['text.js', ' 件已選、${notPicked} 件還沒選）', HOME],
  ['text.js', '第一次還沒做完', HOME],
  ['text.js', '進度讀不到', HOME],
  ['text.js', '還沒開課', HOME],
  ['text.js', '這件的計畫審過就動手，不等你核准。勾的時候已經交出來的那份照舊停下等你核准，退回重寫的那份才會自己過；核准過的完成條件有變會先停下給你看', HOME],
  ['text.js', '。這件標了要你本人看，還是會停', HOME],
  ['rows.js', '還沒有本週目標', HOME],
  ['rows.js', '你在〔對話〕說的話還沒有 AI 照做、或沒有人看過談定了沒時會先停下', HOME],
  ['rows.js', '在總表找這件指揮線', HOME],
  ['rows.js', '剛開始，AI 還沒回報在做什麼', HOME],
  ['rows.js', '計畫已經核准，要你按〔開始實作〕才動手。', HOME],
  ['views.js', '待決定事項：${step}沒做完。', NAMES],
  ['paused.js', '有沒有全推上 GitHub 看不出來', PASTE],
  ['paused.js', ' 個提交還沒推上 GitHub', PASTE],
  ['paused.js', '跟主分支的衝突還沒解完：', PASTE],
  ['paused.js', '接著做這件工作：', PASTE],
  ['paused.js', '計畫可能是還沒核准的新版', PASTE],
  ['paused.js', '怎樣算做完：', PASTE],
  ['lists.js', '剛開、還沒選去處的工作', HOME],
  ['lists.js', '再按〔開始〕從停下那一步接著做', HOME],
  ['lists.js', '還沒看 ', HOME],
  ['lists.js', '還沒答 ', HOME],
  ['lists.js', '本週（還沒收工）', HOME],
  ['lists.js', '沒成功：瀏覽器不讓複製', HOME],
  ['work-notes.js', '還沒開成工作的 ', PASTE],
];

test('面板沒有漏改的口語', async () => {
  assert.equal(Object.keys(SPOKEN).length, 45);
  const wrong = [];
  for (const name of [...PANEL, 'work.html']) {
    let text = bare(await read(name === 'work.html' ? 'web/work.html' : `web/js/${name}`));
    for (const [file, say] of KEPT.filter((k) => k[0] === name)) {
      if (!text.includes(say)) wrong.push(`例外清單的「${say}」在 ${file} 已經找不到，拿掉這一筆`);
      text = text.replaceAll(say, '');
    }
    for (const line of text.split('\n')) for (const [say, use] of Object.entries(SPOKEN)) if (line.includes(say)) wrong.push(`${name}「${say}」改用「${use}」：${line.trim().slice(0, 120)}`);
  }
  assert.deepEqual(wrong, []);
});

// 改了名的按鈕、勾選與分頁的舊名。〔知道了〕不列：考題那顆改成〔確認〕，試行規則那顆照舊。
const OLD_NAMES = [
  '不再等待', '退回去修', '送回去修', '退回重改', '回一句', '談完了', '可以', '送意見', '示意圖可以，往下做', '示意圖可以', '方向對，先做示意圖', '方向對，開始寫計畫', '方向對，往下走', '方向對', '改方向',
  '改完成條件', '收起改完成條件', '送出新的完成條件', '開始寫程式', '看過了，推上去', '這次照樣審完合併', '讓它往下走', '照樣開始', '照樣做完剩下的', '放棄整件', '結束這件', '交回 wf', '做好了', '看完了', '晚點提醒',
  '改時間', '拿回來', '本週做', '回本週', '→ 本週', '以後', '併進', '這幾句不用了，合併', '這幾句看過了，合併', '這幾句看過了，放行重跑', '這幾句看過了，重試', '這幾句不用了，放行重跑', '這幾句不用了，重試', '跳過交接，記成剩下的事', '先不清，記成剩下的事', '先不清', '照這樣換', '判錯了，退回',
  '帶我討論', '停', '看每一條', '看講解', '看摘要', '看全文', '看被擋了什麼', '打開', '附 1 題', '跳過這題', '收起子線', '攤開子線', '回到清單', '不會，看答案', '先放等待中', '補模型', '改類型', '做法', '做完看到',
  '檢查過了就自己合', '計畫審過就直接做', '子線計畫審過就直接做', '子線審過就自己合', '計畫寫好先停下給我看', '確定勾上？', '確定改成低？', '確定拿掉？',
  '收掉', '不用做', '不用補', '不要', '看剩下的事', '原本的首頁', '回清單', '看過的', '再補答一次', '等你關對話', '不只看底下的', '需要你處理', '條件到了自己開始', '不管每天額度', '看摘要再核准', '看摘要再合併', '看方向再確認', '看要改什麼再開始', '看為什麼停', '看改了什麼再推', '看結果再結束', '看示意圖', '看 AI 的回覆',
];
async function filesUnder(dir, ok) {
  const out = [];
  for (const e of await readdir(new URL(`../../${dir}`, import.meta.url), { withFileTypes: true })) {
    if (e.isDirectory()) out.push(...await filesUnder(`${dir}/${e.name}`, ok));
    else if (ok(`${dir}/${e.name}`)) out.push(`${dir}/${e.name}`);
  }
  return out;
}
test('按鈕舊名沒有留下：網頁、兩份說明、後端會印給使用者看的句子', async () => {
  // worker/ 底下是給 AI 的題目，照舊。
  const rust = (p) => /\.(rs|md)$/.test(p) && !p.includes('/worker/');
  const files = ['README.md', 'web/format/README.md', ...await filesUnder('web/js', (p) => p.endsWith('.js')), ...await filesUnder('crates/foreman/src', rust), ...await filesUnder('crates/foreman-core/src', rust)];
  assert.ok(files.length > 100, `只掃到 ${files.length} 個檔`);
  const wrong = [];
  for (const f of files) {
    const text = f.endsWith('.md') ? await read(f) : bare(await read(f));
    for (const name of OLD_NAMES) if (text.includes(`〔${name}〕`)) wrong.push(`${f}：〔${name}〕`);
  }
  assert.deepEqual(wrong, []);
});

test('舊版首頁名稱一致：去處與組名每個地方都是同一個詞', async () => {
  assert.equal(REVIEW_PICK.later, '延後');
  assert.equal(pickResult('later'), '移到「延後」');
  assert.equal(unpickedNote({ unpicked: 3, unpickedYou: 2 }), '「上週沒選去處」還有 3 件沒選，選完才能全部開始。（其中 2 件在「需要處理」組）');
  const src = Object.fromEntries(await Promise.all(['table', 'side', 'picker', 'lists', 'views'].map(async (n) => [n, bare(await read(`web/js/${n}.js`))])));
  const names = (text, re) => [...text.matchAll(re)].map((m) => m[1]);
  const place = (key) => [
    ...names(src.side, new RegExp(`place: '${key}', name: '([^']+)'`, 'g')), ...names(src.picker, new RegExp(`key: '${key}', name: '([^']+)'`, 'g')),
    ...names(src.lists, new RegExp(`PLACE_LIST\\('${key}', '([^']+)'`, 'g')), ...names(src.views, new RegExp(`PLACE_LABEL = \\{.*?\\b${key}: '([^']+)'`, 'g')),
  ];
  assert.deepEqual(place('later'), Array(4).fill('延後'));
  assert.deepEqual(place('undecided'), Array(4).fill('未決定'));
  assert.deepEqual(place('done'), Array(3).fill('已完成'));
  for (const [slot, name] of [['you', '需要處理'], ['working', '執行中'], ['waiting', '等待中'], ['not_started', '未開始'], ['finished', '已完成']]) {
    assert.deepEqual([...names(src.table, new RegExp(`TITLES = \\{.*?\\b${slot}: '([^']+)'`, 'g')), ...names(src.views, new RegExp(`SLOT_LABEL = \\{.*?\\b${slot}: '([^']+)'`, 'g'))], [name, name], slot);
  }
});

// 有一段瀏覽器檢查要接真的控制程式才跑（web-check.mjs 的 --foreman），平常這裡跑不到；它還在找改掉的舊句時，在這裡就先紅。
// 對照表每列改前的字照變數與標點切開，五個字以上、現在的程式裡已經沒有的才查：太短的會誤中別句。
test('瀏覽器檢查的腳本不再找改掉的舊句', async () => {
  const rows = JSON.parse(await read('web/tests/wording.json'));
  const code = [...await filesUnder('web/js', (p) => p.endsWith('.js')), ...await filesUnder('crates/foreman/src', (p) => p.endsWith('.rs')), ...await filesUnder('crates/foreman-core/src', (p) => p.endsWith('.rs'))];
  const now = (await Promise.all(code.map(async (f) => bare(await read(f))))).join('\n');
  const gone = new Set(rows.flatMap((r) => r.old.split(/\$?\{\}|[^\p{Script=Han}A-Za-z ]+/u)).map((s) => s.trim()).filter((s) => /\p{Script=Han}{5}/u.test(s) && !now.includes(s)));
  assert.ok(gone.size > 300, `只切出 ${gone.size} 段舊句`);
  const scripts = await filesUnder('scripts', (p) => /\/(web-|stage-walk)[^/]*\.mjs$/.test(p));
  const wrong = [];
  for (const f of scripts) {
    const text = bare(await read(f));
    for (const say of gone) if (text.includes(say)) wrong.push(`${f} 還在找「${say}」`);
  }
  assert.deepEqual(wrong, []);
});
