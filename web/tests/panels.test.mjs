// 面板假資料（web/fixtures/panels/*.json）照格式說明「點開面板時向後端要什麼、回什麼」那節檢查。
// 頂層三張表（面板的欄位、面板的摘要、改版報告每件）的欄位名、型別與代號從格式說明原文讀；
// 寫成 `{a, b}` 的巢狀寫法是這裡抄的第二份（說明「面板的假資料」那段寫明了），說明改了這裡跟著改。
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile, readdir, access } from 'node:fs/promises';
import { ciBlind, diffLines, directionOpts, dropNotes, lowerSure, oversizeNote, pauseNote, planSay, rechecks, retryNote, riskSays, riskStop, riskStopShown, seenCi, sendBackFromMerge, sendBackFromOthers, sendBackWords, sentBackSay, skipSay, startNote, stopText } from '../js/views.js';
import { newJobNote } from '../js/rows.js';

const WEB = new URL('../', import.meta.url);
const doc = await readFile(new URL('format/README.md', WEB), 'utf8');
const sec = doc.split('## 點開面板時向後端要什麼、回什麼')[1]?.split('\n## ')[0];
assert.ok(sec, '格式說明找不到「點開面板時向後端要什麼、回什麼」那節');

// 某個小節第一張表：[{name, type, mean}]
function rows(heading) {
  const part = sec.split(`### ${heading}\n`)[1]?.split('\n### ')[0];
  assert.ok(part, `那節找不到「### ${heading}」`);
  return [...part.matchAll(/^\| `([a-z_]+)` \| ([^|]+) \| (.+) \|$/gm)].map((m) => ({ name: m[1], type: m[2].trim(), mean: m[3] }));
}
const codesIn = (text) => [...text.matchAll(/`([a-z_]+)`/g)].map((m) => m[1]);

const PANEL = rows('面板的欄位');
const SUMMARY = rows('面板的摘要');
const REV_ITEM = rows('改版報告面板');
const DIGEST_ITEM = rows('每日整理那天');
const REACTIONS = codesIn(DIGEST_ITEM.find((r) => r.name === 'reaction').mean.split('；')[0]);
const KINDS = codesIn(PANEL.find((r) => r.name === 'outputs').mean.split('`kind` 是')[1].split('，')[0]);
// 完成條件逐條的判定與風險：代號寫在「面板的欄位」那張表的句子裡。
const CRITERIA_VERDICTS = codesIn(PANEL.find((r) => r.name === 'criteria').mean.split('`verdict` 是')[1].split('，或')[0]);
const RISKS = codesIn(PANEL.find((r) => r.name === 'risk').mean.split('`value` 是')[1].split('，')[0]);
const DENIED_LAYERS = codesIn(PANEL.find((r) => r.name === 'denied').mean.split('`layer` 誰擋的：')[1].split('，')[0]);
const STALL_STATES = codesIn(PANEL.find((r) => r.name === 'stall').mean.split('`stall.state` 是')[1].split('；')[0]);
const STALL_RINGS = codesIn(PANEL.find((r) => r.name === 'stall').mean.split('`stall.ring` 是')[1].split('；')[0]);
const STALL_LOOKS = codesIn(PANEL.find((r) => r.name === 'stall').mean.split('`stall.look` 是')[1].split('。')[0]);
const CI_WHAT = codesIn(PANEL.find((r) => r.name === 'ci_files').mean.split('`what` 是')[1].split('，')[0]);
const PAUSED = codesIn(PANEL.find((r) => r.name === 'paused_work').mean.split('`state` 是')[1].split('，後兩種')[0]);
const VERDICTS = codesIn(REV_ITEM.find((r) => r.name === 'verdict').mean);

test('從格式說明讀到的表不是空的', () => {
  assert.equal(PANEL.length, 19);
  assert.equal(SUMMARY.length, 16);
  assert.ok(REV_ITEM.length >= 12, `改版報告每件只讀到 ${REV_ITEM.length} 欄`);
  assert.deepEqual(KINDS, ['text', 'table', 'image', 'other']);
  assert.deepEqual(VERDICTS, ['keep_old', 'move_on', 'move_back', 'unsure']);
  assert.equal(DIGEST_ITEM.length, 10);
  assert.deepEqual(REACTIONS, ['now', 'later', 'useless']);
  assert.deepEqual(CRITERIA_VERDICTS, ['met', 'not_met', 'cant_tell']);
  assert.deepEqual(RISKS, ['low', 'high']);
  assert.deepEqual(DENIED_LAYERS, ['list', 'claude_code']);
  assert.deepEqual(CI_WHAT, ['added', 'changed', 'deleted']);
  assert.deepEqual(STALL_STATES, ['waiting', 'looking', 'seen', 'not_seen', 'capped']);
  assert.deepEqual(STALL_RINGS, ['quiet', 'long', 'repeat']);
  assert.deepEqual(STALL_LOOKS, ['stuck', 'fine', 'unsure']);
  assert.deepEqual(PAUSED, ['ready', 'stopping', 'unknown']);
});

const isInt = Number.isInteger;
const isStr = (v) => typeof v === 'string';
const isObj = (v) => v !== null && typeof v === 'object' && !Array.isArray(v);
const keysAre = (o, want, where) => assert.deepEqual(Object.keys(o).sort(), [...want].sort(), where);

// 型別欄：「字串或 null」「陣列或 null」「物件或 null」「物件」「整數」「字串」「代號」「真假」
function typeOk(type, v) {
  const nullable = type.endsWith('或 null');
  if (v === null) return nullable;
  const base = type.replace('或 null', '').trim();
  return { 字串: isStr(v), 陣列: Array.isArray(v), 物件: isObj(v), 整數: isInt(v), 代號: isStr(v), 真假: typeof v === 'boolean' }[base] ?? false;
}

// 巢狀的寫法（表裡 `{a, b}` 那幾種）照說明再查一層。
function checkPanel(p, where) {
  keysAre(p, PANEL.map((r) => r.name), `${where} 的欄位`);
  for (const r of PANEL) assert.ok(typeOk(r.type, p[r.name]), `${where}.${r.name} 型別該是「${r.type}」`);
  keysAre(p.summary, SUMMARY.map((r) => r.name), `${where}.summary 的欄位`);
  for (const r of SUMMARY) assert.ok(typeOk(r.type, p.summary[r.name]), `${where}.summary.${r.name} 型別該是「${r.type}」`);
  for (const k of ['how', 'steps']) if (p.summary[k]) assert.ok(p.summary[k].every(isStr), `${where}.summary.${k} 每步是字串`);
  for (const c of p.summary.cancelled ?? []) {
    keysAre(c, ['id', 'title', 'at', 'by', 'reason'], `${where}.summary.cancelled`);
    assert.ok(['you', 'ai'].includes(c.by), `${where} cancelled.by`);
  }
  for (const c of p.summary.cancelled ?? []) assert.ok(isInt(c.id) && isInt(c.at) && isStr(c.title) && isStr(c.reason), `${where} cancelled 的型別`);
  if (p.summary.others) {
    keysAre(p.summary.others, ['done', 'total'], `${where}.summary.others`);
    assert.ok(isInt(p.summary.others.done) && isInt(p.summary.others.total), `${where} others 是整數`);
  }
  if (p.summary.scope) {
    keysAre(p.summary.scope, ['gate', 'why', 'at', 'fetch'], `${where}.summary.scope`);
    assert.ok(isStr(p.summary.scope.gate) && ['why', 'at', 'fetch'].every((k) => p.summary.scope[k] === null || isStr(p.summary.scope[k])), `${where} scope 的型別`);
  }
  for (const k of ['direction', 'plan']) if (p[k]) { keysAre(p[k], ['text', 'sha'], `${where}.${k}`); assert.ok(isStr(p[k].text) && isStr(p[k].sha)); }
  if (p.review) { keysAre(p.review, ['of', 'text', 'sha'], `${where}.review`); assert.ok(['plan', 'code'].includes(p.review.of) && isStr(p.review.text) && isStr(p.review.sha), `${where}.review`); }
  for (const x of p.summary.deleted) { keysAre(x, ['test', 'why'], `${where}.summary.deleted`); assert.ok(isStr(x.test) && isStr(x.why), `${where} deleted 的型別`); }
  if (p.explain) {
    keysAre(p.explain, ['text'], `${where}.explain`);
    assert.ok(p.explain.text === null || (isStr(p.explain.text) && p.explain.text), `${where} explain.text`);
    // 後端只在跟得上一份過了的審程式時才給（`store/facts.rs` 的 `explain_shown`）。
    assert.ok(p.review?.of === 'code' && p.facts?.review?.last === 'passed', `${where} 沒有過了的審程式卻有講解`);
  }
  if (p.facts) {
    const f = p.facts;
    keysAre(f, ['changed_lines', 'review', 'returned', 'defaulted', 'only_you'], `${where}.facts`);
    assert.ok(f.changed_lines === null || isInt(f.changed_lines), `${where} facts.changed_lines`);
    if (f.review) {
      keysAre(f.review, ['times', 'last', 'stale', 'latest'], `${where}.facts.review`);
      assert.ok(isInt(f.review.times) && typeof f.review.stale === 'boolean', `${where} facts.review 的型別`);
      assert.equal(f.review.last === null, f.review.times === 0, `${where}：一次都沒審過才沒有最後結果`);
      assert.ok([null, 'passed', 'failed'].includes(f.review.last), `${where} facts.review.last`);
    }
    // `pressed` 只有改到了、你按過而且還算數時才帶（`store/facts.rs` 的 `only_you_shown`）。
    const pressed = 'pressed' in f.only_you;
    keysAre(f.only_you, ['listed', 'files', 'total', ...(pressed ? ['pressed'] : [])], `${where}.facts.only_you`);
    if (pressed) assert.ok(f.only_you.pressed === true && f.only_you.total > 0, `${where} facts.only_you.pressed`);
    assert.ok(typeof f.only_you.listed === 'boolean' && f.only_you.files.every((x) => isStr(x) && x) && isInt(f.only_you.total) && f.only_you.total >= f.only_you.files.length, `${where} facts.only_you 的型別`);
    for (const x of f.returned) { keysAre(x, ['by', 'n'], `${where}.facts.returned`); assert.ok(isStr(x.by) && x.by && isInt(x.n) && x.n > 0, `${where} returned 的型別`); }
    for (const x of f.defaulted) { keysAre(x, ['q', 'a'], `${where}.facts.defaulted`); assert.ok(isStr(x.q) && isStr(x.a), `${where} defaulted 的型別`); }
  }
  for (const k of ['mockup', 'shots']) if (p[k]) {
    keysAre(p[k], ['n', 'images'], `${where}.${k}`);
    assert.ok(isInt(p[k].n) && p[k].images.length > 0, `${where}.${k}`);
    for (const im of p[k].images) {
      keysAre(im, ['name', 'url', 'w', 'h'], `${where}.${k}.images`);
      assert.ok(im.url.startsWith('fixtures/panels/img/'), im.url);
      assert.ok(isStr(im.name) && isInt(im.w) && isInt(im.h), `${where} ${k} 的型別`);
    }
  }
  // 走得到這裡的一定手機、桌機都有。
  if (p.shots) assert.deepEqual([...new Set(p.shots.images.map((i) => /phone/i.test(i.name)))].sort(), [false, true], `${where}.shots`);
  if (p.outputs) {
    keysAre(p.outputs, ['dir', 'files'], `${where}.outputs`);
    for (const f of p.outputs.files) {
      keysAre(f, ['name', 'kind', 'size', 'rows', 'modified_at'], `${where}.outputs.files`);
      assert.ok(KINDS.includes(f.kind), `${where} 檔案種類 ${f.kind}`);
      assert.ok(f.rows === null || isInt(f.rows));
      assert.ok(isStr(f.name) && isInt(f.size) && isInt(f.modified_at), `${where} 產出檔 ${f.name} 的型別`);
    }
  }
  for (const m of p.chat ?? []) {
    keysAre(m, ['who', 'at', 'text', 'read', 'settled'], `${where}.chat`);
    assert.ok(['ai', 'you'].includes(m.who) && isInt(m.at) && isStr(m.text) && typeof m.read === 'boolean' && typeof m.settled === 'boolean', `${where}.chat`);
    assert.ok(m.who === 'you' || m.read, `${where}.chat：AI 說的 read 一律是 true`);
  }
  if (p.criteria) {
    keysAre(p.criteria, ['version', 'items', 'judged_version', 'replaces'], `${where}.criteria`);
    if (p.criteria.replaces !== null) {
      const { items, judged_version: judged, replaces, version } = p.criteria;
      keysAre(replaces, ['version', 'added', 'gone'], `${where}.criteria.replaces`);
      assert.ok(version === 0 && judged === null && isInt(replaces.version) && replaces.version > 0, `${where}.criteria.replaces`);
      assert.ok(replaces.added.every((i) => isInt(i) && i >= 0 && i < items.length) && replaces.gone.every((t) => typeof t === 'string'), `${where}.criteria.replaces`);
    }
    assert.ok(isInt(p.criteria.version) && p.criteria.items.length > 0, `${where}.criteria`);
    assert.ok(p.criteria.judged_version === null || isInt(p.criteria.judged_version), `${where}.criteria.judged_version`);
    for (const c of p.criteria.items) {
      keysAre(c, ['text', 'verdict', 'evidence'], `${where}.criteria.items`);
      assert.ok(isStr(c.text) && (c.verdict === null || CRITERIA_VERDICTS.includes(c.verdict)) && (c.evidence === null || isStr(c.evidence)), `${where} 完成條件「${c.text}」`);
    }
  }
  if (p.tests) {
    keysAre(p.tests, ['total', 'red', 'skipped', 'flaky', 'skipped_before', 'at', 'full', 'script_changed', 'outcome', 'left'], `${where}.tests`);
    assert.ok([null, 'passed', 'failed', 'stopped'].includes(p.tests.outcome), `${where}.tests.outcome`);
    assert.ok(Array.isArray(p.tests.left) && p.tests.left.every(isStr), `${where}.tests.left`);
    assert.ok(isInt(p.tests.total) && isInt(p.tests.at) && (p.tests.skipped_before === null || isInt(p.tests.skipped_before)), `${where}.tests`);
    for (const k of ['red', 'skipped', 'flaky']) assert.ok(Array.isArray(p.tests[k]) && p.tests[k].every(isStr), `${where}.tests.${k}`);
  }
  if (p.risk) {
    keysAre(p.risk, ['value', 'why', 'first', 'plan_shown', 'will_stop', 'by_you'], `${where}.risk`);
    assert.ok(RISKS.includes(p.risk.value) && (p.risk.why === null || isStr(p.risk.why)) && (p.risk.first === null || RISKS.includes(p.risk.first)) && typeof p.risk.plan_shown === 'boolean', `${where}.risk`);
    assert.ok((p.risk.will_stop === null || typeof p.risk.will_stop === 'boolean') && typeof p.risk.by_you === 'boolean', `${where}.risk 的 will_stop、by_you`);
  }
  if (p.judged) {
    keysAre(p.judged, ['at', 'text', 'next_at', 'stale'], `${where}.judged`);
    const { at, text, next_at: next, stale } = p.judged;
    assert.ok(isInt(at) && isStr(text) && text && (next === null || isInt(next)) && typeof stale === 'boolean', `${where}.judged 的型別`);
  }
  if (p.denied) {
    keysAre(p.denied, ['total', 'recent'], `${where}.denied`);
    const { total, recent } = p.denied;
    assert.ok(isInt(total) && Array.isArray(recent) && recent.length >= 1 && recent.length <= Math.min(5, total), `${where}.denied：recent 1～5 筆、不超過 total`);
    for (const d of recent) {
      keysAre(d, ['at', 'tool', 'what', 'layer', 'by', 'rule', 'why'], `${where}.denied.recent`);
      assert.ok(isInt(d.at) && [d.tool, d.what, d.layer].every(isStr) && [d.by, d.rule, d.why].every((v) => v === null || isStr(v)), `${where}.denied.recent 的型別`);
      assert.ok(DENIED_LAYERS.includes(d.layer), `${where} 誰擋的 ${d.layer}`);
    }
  }
  if (p.stall) {
    const s = p.stall;
    keysAre(s, ['state', 'ring', 'mark', 'look', 'found', 'advice', 'why', 'detail', 'at', 'ended_at', 'due_at', 'looked', 'capped'], `${where}.stall`);
    assert.ok(STALL_STATES.includes(s.state) && isInt(s.looked) && typeof s.capped === 'boolean', `${where}.stall`);
    assert.ok(s.state === 'capped' || (STALL_RINGS.includes(s.ring) && isInt(s.mark) && isInt(s.at)), `${where}.stall 的原因與時間`);
    assert.ok(s.look === null || STALL_LOOKS.includes(s.look), `${where}.stall 的判斷 ${s.look}`);
    assert.ok([s.found, s.advice, s.why, s.detail].every((v) => v === null || isStr(v)) && [s.ended_at, s.due_at].every((v) => v === null || isInt(v)), `${where}.stall 的型別`);
  }
  if (p.ci_files) {
    const c = p.ci_files;
    keysAre(c, ['sha', 'files', 'hot', 'hot_more', 'diff', 'cut_lines'], `${where}.ci_files`);
    assert.ok(isStr(c.sha) && c.sha && isStr(c.diff) && isInt(c.hot_more) && isInt(c.cut_lines) && c.files.length > 0, `${where}.ci_files`);
    // 不是真時沒有的那兩欄，有的話一定是 true。
    const maybe = (o, k) => { const { [k]: v, ...rest } = o; assert.ok(v === undefined || v === true, `${where}.ci_files ${k}`); return rest; };
    for (const f of c.files) {
      keysAre(maybe(maybe(f, 'main_too'), 'binary'), ['path', 'what', 'add', 'del'], `${where}.ci_files.files`);
      assert.ok(isStr(f.path) && CI_WHAT.includes(f.what) && isInt(f.add) && isInt(f.del), `${where}.ci_files 的檔 ${f.path}`);
    }
    for (const x of c.hot) {
      keysAre(maybe(x, 'gone'), ['path', 'line', 'text'], `${where}.ci_files.hot`);
      assert.ok(isStr(x.path) && isInt(x.line) && isStr(x.text), `${where}.ci_files 留意的行`);
    }
  }
  if (p.paused_work) {
    const w = p.paused_work;
    keysAre(w, ['state', 'branch', 'at', 'fetch', 'on_github', 'unpushed', 'unsaved', 'unsolved', 'left_out', 'not_in', 'why'], `${where}.paused_work`);
    assert.ok(PAUSED.includes(w.state) && typeof w.on_github === 'boolean' && typeof w.unsaved === 'boolean', `${where}.paused_work`);
    assert.ok((w.unpushed === null || isInt(w.unpushed)) && w.unsolved.every(isStr) && w.left_out.every(isStr), `${where}.paused_work 的型別`);
    assert.ok([w.at, w.not_in, w.why].every((v) => v === null || isStr(v)), `${where}.paused_work 的字`);
    for (const k of ['branch', 'at', 'fetch']) assert.ok(w.state !== 'ready' || (isStr(w[k]) && w[k]), `${where}.paused_work：抓得到就要有 ${k}`);
  }
}

function checkRevision(r, where) {
  keysAre(r, ['version', 'items', 'skipped', 'cells', 'buttons'], where);
  assert.ok(isInt(r.version), `${where}.version`);
  for (const s of r.skipped) {
    keysAre(s, ['job', 'title', 'raw'], `${where}.skipped`);
    assert.ok(isInt(s.job) && isStr(s.title) && isStr(s.raw), `${where} 跳過的那件`);
  }
  assert.ok(r.items.length > 0, `${where} 沒有任何一件`);
  for (const it of r.items) {
    keysAre(it, REV_ITEM.map((x) => x.name), `${where}.items`);
    for (const x of REV_ITEM) assert.ok(typeOk(x.type, it[x.name]), `${where}.items[${it.job}].${x.name} 型別該是「${x.type}」`);
    assert.ok(VERDICTS.includes(it.verdict), `${where} verdict ${it.verdict}`);
    assert.equal(it.verdict === 'unsure', it.choices.length > 0, `${where} #${it.job}：拿不準才有做法可選`);
    for (const c of it.choices) {
      keysAre(c, ['key', 'text', 'verdict'], `${where} #${it.job}.choices`);
      assert.ok(isStr(c.key) && isStr(c.text) && VERDICTS.includes(c.verdict) && c.verdict !== 'unsure', `${where} #${it.job} 做法 ${c.key} 的 verdict ${c.verdict}`);
    }
    for (const [code, b] of Object.entries(it.buttons)) assert.ok(['B61', 'B67'].includes(code) && typeof b.can === 'boolean', `${where} #${it.job} 的按鈕 ${code}`);
  }
  for (const [code, b] of Object.entries(r.buttons)) assert.ok(code === 'B62' && typeof b.can === 'boolean', `${where} 整份的按鈕 ${code}`);
  keysAre(r.cells, ['old', 'new'], `${where}.cells`);
  for (const c of [...r.cells.old, ...r.cells.new]) assert.ok([null, 'changed', 'added', 'removed'].includes(c.mark), `${where} mark ${c.mark}`);
}

// 每日整理那天：`{date, days, items, note}`，每則照「每日整理那天」那張表。
function checkDigest(dp, date, where) {
  keysAre(dp, ['date', 'days', 'items', 'note'], where);
  assert.ok(dp.note === null || isStr(dp.note), `${where}.note`);
  assert.equal(dp.date, date, `${where} 的 date 跟鍵一樣`);
  assert.ok(dp.days.includes(date) && dp.days.every(isStr), `${where}.days 含這天`);
  for (const it of dp.items) {
    keysAre(it, DIGEST_ITEM.map((r) => r.name), `${where}.items`);
    for (const r of DIGEST_ITEM) assert.ok(typeOk(r.type, it[r.name]), `${where} #${it.id}.${r.name} 型別該是「${r.type}」`);
    assert.ok(it.reaction === null || REACTIONS.includes(it.reaction), `${where} #${it.id} reaction ${it.reaction}`);
    if (it.taken) { keysAre(it.taken, ['id', 'title'], `${where} #${it.id}.taken`); assert.ok(isInt(it.taken.id) && isStr(it.taken.title)); }
    for (const [code, b] of Object.entries(it.buttons)) assert.ok(['B49', 'B54'].includes(code) && typeof b.can === 'boolean', `${where} #${it.id} 的按鈕 ${code}`);
  }
}

// 過去的早會稿：形狀跟整包的 standup 一樣 `{id, at, lines}`。
function checkStandup(st, id, where) {
  keysAre(st, ['id', 'at', 'lines'], where);
  assert.equal(String(st.id), id, `${where} 的 id 跟鍵一樣`);
  assert.ok(isInt(st.at), `${where}.at`);
  for (const l of st.lines) {
    keysAre(l, ['n', 'stream', 'part', 'job', 'text', 'dropped'], `${where}.lines`);
    assert.ok(isInt(l.n) && isStr(l.stream) && isStr(l.text) && typeof l.dropped === 'boolean' && (l.job === null || isInt(l.job)), `${where} 第 ${l.n} 句的型別`);
  }
}

const dir = new URL('fixtures/panels/', WEB);
const names = (await readdir(dir)).filter((f) => f.endsWith('.json')).map((f) => f.slice(0, -5)).sort();

test('有面板假資料的是那十份情境，連不上與上千件不放', () => {
  assert.deepEqual(names, ['act-replies', 'from-store', 'normal', 'partial', 'planning', 'prevent', 'review', 'trouble', 'unpaired', 'wrap-up']);
});

for (const name of names) {
  test(`${name}：每件有〔檢視摘要〕的工作都有面板，欄位照格式說明`, async () => {
    const pf = JSON.parse(await readFile(new URL(`${name}.json`, dir), 'utf8'));
    const fx = JSON.parse(await readFile(new URL(`fixtures/${name}.json`, WEB), 'utf8'));
    keysAre(pf, ['format', 'scenario', 'jobs', 'revisions', 'files', 'reports', 'digests', 'standups', ...(name === 'prevent' ? ['prevents'] : [])], name);
    assert.equal(pf.format, 4);
    assert.equal(pf.scenario, name);
    const jobs = new Map(fx.snapshot.jobs.map((j) => [String(j.id), j]));
    const withB10 = fx.snapshot.jobs.filter((j) => j.buttons.B10).map((j) => String(j.id)).sort();
    assert.deepEqual(Object.keys(pf.jobs).sort(), withB10, `${name}：面板的工作要剛好是有 B10 的那幾件`);
    for (const [id, p] of Object.entries(pf.jobs)) checkPanel(p, `${name} #${id}`);
    assert.deepEqual(Object.keys(pf.revisions).sort(), fx.snapshot.revisions.map((r) => String(r.id)).sort(), `${name}：改版報告每份一筆`);
    for (const [id, r] of Object.entries(pf.revisions)) {
      checkRevision(r, `${name} 改版報告 ${id}`);
      for (const it of r.items) assert.ok(jobs.has(String(it.job)), `${name} 改版報告 ${id} 指到不在情境裡的 #${it.job}`);
    }
    for (const [key, reply] of Object.entries(pf.files)) {
      const [id, ...rest] = key.split('/');
      const file = rest.join('/');
      // 避免再犯的證據檔：那一頁直接指到檔，不經過那件的面板。
      const proof = (pf.prevents?.['1'].items ?? []).some((i) => i.evidence.some((e) => e.file?.name === file && String(e.file.job) === id));
      assert.ok(proof || pf.jobs[id]?.outputs?.files.some((f) => f.name === file), `${name}：讀檔 ${key} 不在那件的產出清單裡`);
      assert.equal(reply.ok, true);
      if (reply.kind === 'text') keysAre(reply, ['format', 'ok', 'kind', 'text', 'cut'], key);
      else { keysAre(reply, ['format', 'ok', 'kind', 'url'], key); assert.equal(reply.kind, 'image'); }
    }
    // 左欄清單點開要的：整包每則回報、每份過去的早會稿、每日整理那天與它的每一天，各一筆。尚未支援的整欄沒有，就一筆都不該有。
    const s = fx.snapshot;
    assert.deepEqual(Object.keys(pf.reports).sort(), (s.reports ?? []).map((r) => String(r.id)).sort(), `${name}：回報全文每則一筆`);
    for (const [id, r] of Object.entries(pf.reports)) { keysAre(r, ['text'], `${name} 回報 ${id}`); assert.ok(isStr(r.text)); }
    assert.deepEqual(Object.keys(pf.standups).sort(), (s.standups_past ?? []).map((x) => String(x.id)).sort(), `${name}：過去的早會稿每份一筆`);
    for (const [id, st] of Object.entries(pf.standups)) {
      checkStandup(st, id, `${name} 早會稿 ${id}`);
      const head = s.standups_past.find((x) => String(x.id) === id);
      assert.equal(st.lines.filter((l) => !l.dropped).length, head.count, `${name} 早會稿 ${id}：整包寫 ${head.count} 句`);
    }
    const days = s.digest ? pf.digests[s.digest.date]?.days ?? [] : [];
    assert.deepEqual(Object.keys(pf.digests).sort(), [...days].sort(), `${name}：每日整理那天與它列的每一天各一筆`);
    for (const [date, dp] of Object.entries(pf.digests)) checkDigest(dp, date, `${name} 每日整理 ${date}`);
    if (s.digest) assert.equal(pf.digests[s.digest.date].items.length, s.digest.count, `${name}：整包寫那天 ${s.digest.count} 則`);
    // 每張圖的檔都在（網址是 web/ 底下的相對路徑）。
    const urls = [
      ...Object.values(pf.jobs).flatMap((p) => [p.mockup, p.shots].flatMap((m) => m?.images.map((i) => i.url) ?? [])),
      ...Object.values(pf.files).filter((r) => r.kind === 'image').map((r) => r.url),
    ];
    for (const u of urls) await access(new URL(u, WEB));
  });
}

// 「### 避免再犯」那節寫在句子裡的幾個 `{…}`：欄位要跟假資料一樣，型別抽看畫面靠它判斷的那幾欄。
test('避免再犯那一頁的假資料，每一層的欄位照格式說明', async () => {
  const part = sec.split('### 避免再犯\n')[1].split('\n### ')[0];
  const shapes = [...part.matchAll(/`\{([a-z_, ]+)\}`/g)].map((m) => m[1].split(', '));
  const shape = (first) => shapes.find((x) => x[0] === first && x.length > 2);
  const [page, item, evidence, decided, owed] = ['items', 'id', 'say', 'at', 'job'].map(shape);
  const seen = shapes.find((x) => x[0] === 'id' && x[1] === 'at');
  const pf = JSON.parse(await readFile(new URL('prevent.json', dir), 'utf8'));
  const p = pf.prevents['1'];
  keysAre(p, page, 'prevent');
  assert.deepEqual([...new Set(p.items.map((i) => i.state))].sort(), ['closed', 'job', 'no', 'open', 'rule']);
  for (const i of p.items) {
    keysAre(i, item, `第 ${i.id} 筆`);
    assert.equal(i.state === 'open', i.decided === null, `第 ${i.id} 筆：決定過才有 decided`);
    assert.equal(i.state === 'open', isInt(i.waiting_since), `第 ${i.id} 筆：等你決定才有 waiting_since`);
    if (i.decided) keysAre(i.decided, decided, `第 ${i.id} 筆 decided`);
    for (const s of i.seen) {
      keysAre(s, seen, `第 ${i.id} 筆 seen`);
      for (const e of s.evidence) {
        keysAre(e, evidence, `第 ${i.id} 筆 evidence`);
        assert.ok([e.url, e.job, e.file].filter((x) => x !== null).length <= 1);
      }
    }
  }
  for (const o of p.owed) keysAre(o, owed, 'owed');
});

test('面板新加的每一樣至少有一筆：逐條結果四種、檢查、兩種風險、做了什麼、還沒讀到的一句、跳過的工作、被擋下的動作', async () => {
  const all = await Promise.all(names.map(async (n) => JSON.parse(await readFile(new URL(`${n}.json`, dir), 'utf8'))));
  const jobs = all.flatMap((p) => Object.values(p.jobs));
  const verdicts = new Set(jobs.flatMap((p) => p.criteria?.items ?? []).map((c) => c.verdict));
  assert.deepEqual([...verdicts].map(String).sort(), [...CRITERIA_VERDICTS, 'null'].sort());
  assert.deepEqual([...new Set(jobs.filter((p) => p.risk).map((p) => p.risk.value))].sort(), [...RISKS].sort());
  assert.ok(jobs.some((p) => p.tests && p.tests.skipped.length && p.tests.flaky.length && p.tests.skipped_before !== null), '檢查');
  assert.ok(jobs.some((p) => p.summary.did), '做了什麼');
  assert.ok(jobs.some((p) => p.shots), '完成畫面');
  assert.ok(jobs.some((p) => p.ci_files?.hot.length && diffLines(p.ci_files.diff).length > 40), '推送前確認：有留意的行、改動長到要看全文');
  assert.ok(jobs.some((p) => p.chat?.some((m) => m.who === 'you' && !m.read)), '還沒讀到的一句');
  assert.ok(all.some((p) => Object.values(p.revisions).some((r) => r.skipped.length)), '跳過的工作');
  assert.ok(jobs.some((p) => p.judged?.next_at) && jobs.some((p) => p.judged && !p.judged.next_at), 'AI 的判斷：排了下次與沒排');
  const denied = jobs.map((p) => p.denied).filter(Boolean);
  assert.ok(denied.some((d) => d.total > 5) && denied.some((d) => d.total > 1 && d.total <= 5), '被擋超過 5 次、5 次以內');
  assert.ok(denied.some((d) => d.recent.some((r) => r.what.includes('<img'))), '被擋的指令裡帶網頁程式');
  const stalls = new Set(jobs.map((p) => p.stall?.state).filter(Boolean));
  for (const st of ['looking', 'seen', 'not_seen']) assert.ok(stalls.has(st), `另一個 AI 看卡住：${st}`);
});

test('〔放棄〕旁邊寫的：從剩事來的寫那件剩事會去哪，合併過的不說「只收掉這次的修改」，沒有這顆就不寫', () => {
  const ASK = '放棄需填寫原因，並按兩次確認。';
  const PR = '放棄會關閉 PR，工作資料夾保留一天後刪除。未完成的程式碼會先推送至 GitHub 分支。若已在 GitHub 上合併，請改按〔合併〕。';
  const GONE = '放棄表示不再執行，「收尾」中對應的遺留事項會一併標記為不處理。';
  const BACK = '放棄僅結束本次修改，對應的遺留事項會回到「收尾」，待決定不處理或調整做法。';
  const MERGED = '修改已合併，放棄不會還原；對應的遺留事項會回到「收尾」，待決定標記為完成或再次處理。';
  const KIDS = '未完成的子工作會一併放棄，處於收尾階段者除外。';
  const OPEN_PR = '放棄會關閉 PR，工作資料夾保留一天後刪除。未完成的程式碼會先推送至 GitHub 分支。';
  const can = { can: true };
  const gone = { can: true, settles: true };
  const job = (you, over = {}) => ({ id: 7, you, pr: null, buttons: { B23: can }, ...over });
  const wrap = { wrap_up: { blocks: [{ items: [{ job: { id: 7, title: '小修' } }] }] } };
  const notes = (j, snapshot = wrap) => dropNotes(j, { snapshot });
  const settled = { buttons: { B23: gone } };
  // 剩事去哪只看後端標的 settles，同一種卡標了與沒標寫的不一樣。
  const cases = [
    [job({ kind: 'confirm_start' }, settled), [`${GONE}如需調整做法，請按〔修改方向〕。`, ASK]],
    [job({ kind: 'merge' }, settled), [`${GONE}如需修改，請按〔退回修改〕。`, PR, ASK]],
    [job({ kind: 'failed' }, { buttons: { B23: gone, B24: can, B77: can } }), [`${GONE}如需修改，請按〔送回修正〕。`, PR, ASK]],
    [job({ kind: 'failed' }, { buttons: { B23: gone, B24: can } }), [GONE, PR, ASK]],
    [job({ kind: 'choose' }, settled), [GONE, ASK]],
    [job({ kind: 'first_take' }, settled), [GONE, ASK]],
    // 結論還沒收掉：它列的剩事跟著收掉，要先說。
    [job({ kind: 'conclusion' }, { buttons: { B23: { ...gone, drops_list: true } } }), [GONE, '放棄時，結論所列的遺留事項會一併標記為不處理。', ASK]],
    [job(null, settled), [GONE, ASK]],
    [job({ kind: 'other', other: 'after_cancelled' }, settled), [`${GONE}如需繼續，請按〔仍要開始〕。`, ASK]],
    [job({ kind: 'other', other: 'gate_unknown' }), [BACK, ASK]],
    [job({ kind: 'failed' }), [BACK, ASK]],
    [job({ kind: 'scope' }), [BACK, ASK]],
    [job({ kind: 'unreadable' }), [BACK, ASK]],
    [job({ kind: 'child_cancelled' }), [BACK, ASK]],
    [job({ kind: 'failed' }, { pr: { state: 'merged' } }), [MERGED, ASK]],
    // 紀錄寫已合併、GitHub 說沒有：不說已經合併，寫 PR 與剩事會怎樣；問不到的照舊。
    [job({ kind: 'failed', detail: { merge_doubt: 'not_merged' } }, { pr: { state: 'merged' } }), [BACK, '若此工作的 PR 仍開啟，放棄會將其關閉；無法確認歸屬時不會變更，請自行至 GitHub 確認。工作資料夾保留一天後刪除，未完成的程式碼會先推送至 GitHub 分支。', '交接時列出的遺留事項會一併標記為不處理，三天內可在「收尾」取回。', ASK]],
    [job({ kind: 'failed', detail: { merge_doubt: 'unseen' } }, { pr: { state: 'merged' } }), [MERGED, ASK]],
    // 做到一半的：還沒停下等人，剩事也回到「收尾」；有開著的 PR 才寫會關掉。
    [job(null, { state: 'working' }), [BACK, ASK]],
    [job(null, { state: 'working', pr: { state: 'checking' } }), [BACK, OPEN_PR, ASK]],
    [job({ kind: 'failed' }, { pr: { state: 'draft' } }), [BACK, OPEN_PR, ASK]],
    [job(null, { pr: { state: 'closed' } }), [BACK, ASK]],
    [job(null, { children: { done: 1, cancelled: 0, total: 3 } }), [BACK, KIDS, ASK]],
    [job(null, { children: { done: 2, cancelled: 1, total: 3 } }), [BACK, ASK]],
  ];
  for (const [j, want] of cases) {
    assert.deepEqual(notes(j), want, JSON.stringify(j.you));
    // 不是從剩事來的：剩事那句不寫，其他照舊。
    assert.deepEqual(notes(j, { wrap_up: { blocks: [] } }), want.slice(1), JSON.stringify(j.you));
    assert.deepEqual(notes({ ...j, buttons: {} }), []);
  }
  // 有話還沒人照做：會合進去的三種卡都寫完整的那句，引用的按鈕名跟卡上的一樣；沒有話時跟以前一樣。
  const words = [{ at: 1, text: '先別合' }];
  const outside = (go, back) => `若已在 GitHub 上合併，請按〔忽略留言並${go}〕繼續收尾，請勿按〔${back}〕；留言若仍需處理，請另建工作。若合併的並非此版本，會再次停止，此時僅能〔放棄〕。`;
  const cards = [
    [job({ kind: 'merge' }, { buttons: { B23: can, B24: can } }), outside('合併', '退回修改')],
    [job({ kind: 'failed' }, { buttons: { B23: can, B24: can, B77: can } }), outside('合併', '送回修正')],
    [job({ kind: 'failed' }, { buttons: { B23: can, B21: can, B77: can } }), outside('放行重跑', '送回修正')],
  ];
  for (const [j, want] of cards) {
    assert.ok(notes({ ...j, words }).join('').includes(want), notes({ ...j, words }).join(''));
    assert.ok(!notes({ ...j, words: [] }).join('').includes('請另建工作'));
    // AI 都讀過、只剩沒分的：沒有東西要另開一件做。
    const read = words.map((w) => ({ ...w, read: true }));
    assert.ok(!notes({ ...j, words: read }).join('').includes('請另建工作'));
  }
  // 暫停中的卡只有〔繼續〕〔放棄〕：不叫他按卡上沒有的〔忽略留言並…〕。
  for (const state of ['checking', 'closed']) {
    const paused = job(null, { place: 'paused', pr: { state } });
    assert.deepEqual(notes({ ...paused, words }), notes({ ...paused, words: [] }), state);
  }
  // 未決定去處那排的〔放棄〕是 B31，剩事也一起記成不用做，照樣要先寫出來。
  const fresh = job(null, { buttons: { B31: can } });
  assert.equal(newJobNote(fresh, wrap), GONE);
  assert.equal(newJobNote(fresh, { wrap_up: { blocks: [] } }), null);
  assert.equal(newJobNote({ ...fresh, buttons: {} }, wrap), null);
});

test('失敗卡「停止原因」照真正原因寫；合併之後才停的先說程式已經合進去', () => {
  const say = (detail, { merged = false, criteria = null } = {}) => stopText({ you: { detail: { step: '程式審查', retry_from: '實作', count: null, ...detail } }, buttons: merged ? { B82: { can: true } } : {} }, criteria);
  const CANT = '「程式審查」有 1 項完成條件無法判定，已停止並等待處理。本次未退回重做。';
  assert.equal(say({ why_stopped: 'cant_tell', count: 1 }), CANT);
  assert.equal(say({ why_stopped: 'cant_tell', count: 1 }, { criteria: { version: 2, judged_version: 2 } }), CANT);
  assert.equal(say({ why_stopped: 'cant_tell', count: 1 }, { criteria: { version: 3, judged_version: 2 } }), `${CANT}條件已更新，按〔重試〕依新條件判定。`);
  assert.equal(say({ why_stopped: 'used_up', step: '跑檢查', count: 5 }), '「跑檢查」未通過，已自動退回「實作」重做 5 次，達到次數上限。');
  assert.equal(say({ why_stopped: 'used_up', step: '跑檢查' }), '「跑檢查」未通過，已自動退回「實作」重做，達到次數上限。');
  assert.equal(say({ why_stopped: 'no_way_back', step: '確認方向' }), '「確認方向」未通過。步驟表未定義此步驟未通過時的退回位置，因此已停止。');
  assert.equal(say({ why_stopped: 'not_finished', step: '實作' }), '「實作」未完成，原因如下。');
  assert.equal(say({ why_stopped: 'not_pressed', step: '合併' }), '等待按〔合併〕，原因如下。');
  assert.equal(say({ why_stopped: 'no_way_back', step: '交接' }, { merged: true }), '程式已合併至主分支。「交接」未通過，步驟表未定義此步驟未通過時的退回位置，因此已停止。');
  assert.equal(say({ why_stopped: 'not_finished', step: '交接' }, { merged: true }), '程式已合併至主分支，僅「交接」未完成，原因如下。');
  // 問過 GitHub 說還沒合併、或問不到：不說程式已經合併。
  for (const merge_doubt of ['not_merged', 'unseen']) {
    assert.equal(say({ why_stopped: 'not_finished', step: '清資料夾', merge_doubt }, { merged: true }), '「清資料夾」未完成，原因如下。');
  }
  // 後端算不出原因時不猜，尤其不寫次數用完。
  assert.equal(say({ why_stopped: null, how: 'not_passed' }), '此步驟未通過。');
  assert.equal(say({ why_stopped: null, how: 'not_finished' }), '此步驟未完成，原因如下。');
});

test('〔重試〕〔跳過〕〔暫停〕旁邊寫的：從哪一步重來、多哪一件剩事、AI 會不會停', () => {
  assert.equal(retryNote({ step: '程式審查', retry_from: '實作' }), '〔重試〕：退回「實作」，從該步驟起重新執行。');
  assert.equal(retryNote({ step: '交接', retry_from: '交接' }), '〔重試〕：僅重新執行「交接」步驟。');
  assert.equal(retryNote({ step: null, retry_from: null }), null);
  assert.deepEqual(skipSay({ skip: 'handoff', step: '交接' }), ['跳過交接，列入遺留事項', '〔跳過交接〕：工作進入「收尾」，並新增一項「交接沒寫成」待決定；處理後此工作才會結束。']);
  assert.match(skipSay({ skip: 'cleanup' })[1], /^〔保留不清理〕：保留資料夾與 GitHub 分支.*「資料夾與分支沒清」待決定/);
  assert.equal(skipSay({ skip: 'other', step: '通知' })[0], '跳過「通知」，列入遺留事項');
  for (const state of ['working', 'ai_gone']) assert.match(pauseNote({ state }), /^〔暫停〕：停止 AI 並保留目前進度/);
  for (const state of ['waiting', 'not_started']) assert.equal(pauseNote({ state }), '〔暫停〕：移至「暫停」；要繼續時依序按〔繼續〕、〔開始〕。');
  // 等按〔開始實作〕的：按〔繼續〕之後要先按它，〔開始〕才會出現。
  assert.equal(pauseNote({ state: 'not_started', approved_waiting_start: true }), '〔暫停〕：移至「暫停」；要繼續時依序按〔繼續〕、〔開始實作〕、〔開始〕。');
});

test('做到好已開啟時：〔開始〕〔忽略行數上限〕不再說等待按〔合併〕，〔退回修改〕說做到好停了；沒開照舊', () => {
  const on = { through: { at: 1, stopped: null } };
  const off = { through: null };
  for (const say of [startNote, oversizeNote]) {
    assert.match(say(off), /等待按〔合併〕/);
    assert.doesNotMatch(say(on), /等待按〔合併〕/);
    assert.match(say(on), /通過檢查與 AI 審查後自動合併/);
  }
  assert.equal(sentBackSay(on)(), '完成：做到好已停止，修改完成後會等待檢視');
  assert.equal(sentBackSay(off), undefined);
});

test('方向確認頁的「風險」停不停：標了一定停，再看做到好、計畫審查通過後直接執行，最後才照 will_stop', () => {
  const unless = '除非審查 AI 要求本人檢視。';
  const look = { who: 'you', late: false, off: 'low' };
  const through = { at: 1, stopped: null };
  const plan = { plan: true };
  const marked = '已指定本人檢視：計畫完成後一律等待檢視。';
  const going = `做到好已開啟：計畫審查通過後直接執行，不會等待檢視，${unless}`;
  const ticked = `已勾選〔計畫審查通過後直接執行〕：計畫審查通過後直接執行，不會等待檢視，${unless}`;
  const lead = { lead_plan: true, parent: { id: 20, title: '門市庫存上線' } };
  const byLead = `「門市庫存上線」已勾選〔子工作計畫審查通過後直接執行〕：計畫審查通過後直接執行，不會等待檢視，${unless}`;
  const skips = `因此計畫完成後不再等待檢視，審查通過即直接開始實作，${unless}`;
  const rows = [
    ['標了', { look }, [marked, marked, marked]],
    ['標了又都放行', { look, through, grants: plan }, [marked, marked, marked]],
    ['做到好', { through }, [going, going, going]],
    ['做到好又勾了', { through, grants: plan }, [going, going, going]],
    ['勾了計畫審查通過後直接執行', { grants: plan }, [ticked, skips, undefined]],
    ['統籌工作勾了', lead, [byLead, skips, undefined]],
    ['統籌工作勾了又標了', { ...lead, look }, [marked, marked, marked]],
    ['統籌工作與自己都勾了', { ...lead, grants: plan }, [ticked, skips, undefined]],
    ['都沒有', {}, ['計畫完成後會停止並等待檢視。', skips, undefined]],
  ];
  const locked = '已核准的完成條件若有變更，會先停止。';
  for (const [name, job, want] of rows) {
    [true, false, null].forEach((will_stop, i) => {
      assert.equal(riskStop(job, { will_stop })?.join(''), want[i], `${name}，will_stop ${will_stop}`);
      // 完成條件核准過、又退回來確認方向的：條件變了還是會停，每一種「不停」都要講。
      const stops = !want[i] || want[i] === marked || want[i].startsWith('計畫完成後會');
      assert.equal(riskStop(job, { will_stop }, true)?.join(''), stops ? want[i] : want[i] + locked, `${name}，核准過條件`);
    });
  }
});

test('方向確認卡：標「不用管」「抓重點」、後端給了 label_pass 才多一列「計畫」、按鈕多送記號，「風險」那格不再說會停', () => {
  const risk = { value: 'high', will_stop: true };
  for (const [code, name] of [['gist', '了解重點'], ['skip', '不需了解']]) {
    const job = { label_pass: code, touches_ui: false };
    const say = planSay(job);
    assert.ok(say.startsWith(`此工作標示為「${name}」：按〔確認方向，撰寫計畫〕等同於同時啟用〔計畫審查通過後直接執行〕`), say);
    assert.ok(say.includes('除非審查 AI 要求本人檢視') && say.endsWith('如需先檢視計畫，請先勾選下方〔計畫完成後由我檢視〕再按。'), say);
    assert.ok(planSay(job, true).includes('已核准的完成條件若有變更，會先停止。'), '完成條件核准過的要多講一句');
    assert.deepEqual(directionOpts(job).input(), { plan_pass: true });
    assert.equal(riskStopShown(job, risk), null, `${name}：停不停寫在「計畫」那列`);
  }
  // 後端沒給（沒標、另外兩種標籤、標了要你看、取消過勾）：一個字都不變，也不多送。
  for (const job of [{ label_pass: null }, {}, { label_pass: 'edit' }, { label_pass: 'deep' }]) {
    assert.equal(planSay(job), null);
    assert.equal(directionOpts(job).input, undefined);
    assert.deepEqual(riskStopShown(job, risk), ['計畫完成後會停止並等待檢視。']);
  }
});

test('「風險」那列：標的時候一起改高的，不接當初標低的理由；拿掉之後寫明風險沒有改回低', () => {
  const said = (job, risk) => riskSays(job, { why: '只改幾個字', will_stop: null, by_you: false, ...risk });
  const look = { who: 'review', late: false, off: 'high' };
  assert.deepEqual(said({ look }, { value: 'high', first: 'low' }), ['高', '：因指定本人檢視，已調整為高。']);
  assert.deepEqual(said({}, { value: 'high', first: 'low' }), ['高', '：曾因指定本人檢視調整為高，標記移除後風險未恢復為低。']);
  assert.deepEqual(said({ look }, { value: 'high', first: 'high' }), ['高', '：只改幾個字。']);
  assert.deepEqual(said({ look }, { value: 'high', first: 'low', by_you: true }), ['高', '（已手動變更）。']);
  assert.deepEqual(said({}, { value: 'low', first: 'low' }), ['低', '：只改幾個字。']);
});

test('停在合併那格的〔送回修正〕：平常說會停在合併那張卡；開著做到好的不一定會停，不能這樣寫', () => {
  const [note, hold] = sendBackFromMerge('第 9 格 wait-ci');
  assert.match(note, /先退回「第 9 格 wait-ci」，完成後停在合併階段/);
  assert.equal(hold, '請輸入修改說明，下一階段才會交給 AI');
  assert.deepEqual(sendBackFromMerge('第 9 格 wait-ci', { through: null }), [note, hold]);
  // 停下的原因重跑之後可能就沒了，所以不管現在有沒有原因都提醒。
  for (const stopped of [null, { why: 'guarded', raw: 'ci.yml' }]) {
    const [said, box] = sendBackFromMerge('第 9 格 wait-ci', { through: { at: 1, stopped } });
    assert.match(said, /檢查通過後可能依〔做到好〕自動合併，不一定會再次詢問；如需 AI 修改，請先在〔對話〕送出，再按此按鈕/);
    assert.doesNotMatch(said + box, /完成後停在|下一階段/);
  }
});

test('PR 裡有外部提交：開著做到好時，送回修正那句提醒可能自己合', () => {
  const said = (through) => sendBackFromOthers('等待檢查', '放行重跑', through)[0];
  assert.match(said({ at: 1, stopped: null }), /重新確認檢查，檢查通過後可能依〔做到好〕自動合併，不一定會再次詢問；AI 無法修改外部提交/);
  assert.match(said(null), /重新確認檢查；AI 無法修改外部提交/);
});

test('停在合併、PR 裡外部提交都審過：送回修正那句跟一般卡一樣，不說 AI 改不到；重跑那句不提重審', () => {
  for (const through of [null, { at: 1, stopped: null }]) {
    const [back, again] = sendBackFromOthers('等待檢查', '放行重跑', through, 0);
    assert.equal(back, sendBackFromMerge('等待檢查', { through })[0]);
    assert.doesNotMatch(back, /AI 無法修改/);
    assert.match(again, /^〔放行重跑〕：從頭重新檢查；.*時直接合併；未通過則不合併。$/);
  }
  for (const [n, these] of [[1, '該提交'], [2, '那幾個提交']]) assert.ok(sendBackFromOthers('等待檢查', '放行重跑', null, n)[1].endsWith(`時直接合併；未通過，或${these}需要重新審查時，不會直接合併。`));
});

test('停在合併那格、下一步是重查一次：有沒審過的，或都審過但那格沒做完', () => {
  const job = (others, why_stopped, at_merge = true) => ({ pr: { others }, you: { detail: { at_merge, why_stopped } } });
  const [yes, no] = [{ sha: 'a', seen: true }, { sha: 'b', seen: false }];
  for (const why of ['not_finished', 'used_up', 'not_pressed']) assert.equal(rechecks(job([yes, no], why)), true, why);
  assert.equal(rechecks(job([yes], 'not_finished')), true);
  assert.equal(rechecks(job([yes], 'used_up')), false);
  assert.equal(rechecks(job([yes], 'not_pressed')), false);
  assert.equal(rechecks(job([], 'not_finished')), false);
  assert.equal(rechecks(job([yes, no], 'not_finished', false)), false);
  assert.equal(rechecks({ pr: { others: [no] }, you: null }), false);
});

test('有話還沒人照做、PR 又有外部提交：送回修正那句提醒 AI 改不到外部提交', () => {
  const FIRST = '〔送回修正〕：上方留言與此說明會直接交給實作 AI。';
  assert.equal(sendBackWords({ pr: { others: [] } }), FIRST);
  assert.equal(sendBackWords({ pr: { others: [{ sha: 'a', title: 'b' }] } }), `${FIRST}AI 無法修改外部提交，請先在 GitHub 處理。`);
  // 收進來審過的 AI 改得到：不提醒；還有一個沒審過就照寫。
  assert.equal(sendBackWords({ pr: { others: [{ sha: 'a', seen: true }] } }), FIRST);
  assert.match(sendBackWords({ pr: { others: [{ sha: 'a', seen: true }, { sha: 'b', seen: false }] } }), /AI 無法修改外部提交/);
});

test('變更全文：檔名、第幾行起、加的、刪的分得開；內容自己長得像 git 標頭也照內容放', () => {
  const diff = [
    'diff --git a/.github/a b.yml b/.github/a b.yml', 'new file mode 100644', 'index 0000000..1', '--- /dev/null', '+++ b/.github/a b.yml',
    '@@ -0,0 +1,2 @@', '+on: push', '+++ b/x',
    'diff --git a/.github/old.yml b/.github/old.yml', 'deleted file mode 100644', 'index 1..0', '--- a/.github/old.yml', '+++ /dev/null',
    '@@ -7,2 +0,0 @@ jobs:', '--- a/x', '-  b',
    'diff --git a/.github/run.sh b/.github/run.sh', 'old mode 100644', 'new mode 100755',
    'diff --git a/.github/x.bin b/.github/x.bin', 'index 1..2 100644', 'Binary files a/.github/x.bin and b/.github/x.bin differ', '',
  ].join('\n');
  assert.deepEqual(diffLines(diff).map((l) => [l.cls, l.text]), [
    ['fh', '.github/a b.yml（新增的檔案）'], ['at', '第 1 行起'], ['add', '+on: push'], ['add', '+++ b/x'],
    ['fh', '.github/old.yml（已刪除的檔案）'], ['at', '第 7 行起'], ['del', '--- a/x'], ['del', '-  b'],
    ['fh', '.github/run.sh'], ['', 'old mode 100644'], ['', 'new mode 100755'],
    ['fh', '.github/x.bin'], ['bin', '非文字檔案，無法顯示內容'],
  ]);
  assert.deepEqual(diffLines(''), []);
});

test('推送前確認：有看不到內容的檔，全文放不下那行時也看得出來', () => {
  const bin = 'diff --git a/x.bin b/x.bin\nBinary files a/x.bin and b/x.bin differ\n';
  assert.equal(ciBlind({ files: [{ binary: true }], diff: '' }), true, '只有檔案清單標了');
  assert.equal(ciBlind({ files: [{}], diff: bin }), true, '升級前存的：只有全文那一行');
  assert.equal(ciBlind({ files: [{}], diff: '' }), false);
});

test('〔確認並推送〕〔退回修改〕：面板上的改動跟按鈕要送的是同一份才按得下去', () => {
  const job = { buttons: { B73: { can: true, check: { ci_files: 'a1' } }, B77: { can: true, check: { ci_files: 'a1' } }, B21: { can: true } } };
  for (const code of ['B73', 'B77']) {
    assert.equal(seenCi(job, code, { ci_files: { sha: 'a1' } }), true);
    for (const data of [{ ci_files: { sha: 'b2' } }, { ci_files: null }, null, undefined]) assert.equal(seenCi(job, code, data), false, JSON.stringify(data));
  }
  assert.equal(seenCi({ buttons: { B73: { can: true } } }, 'B73', { ci_files: {} }), false, '兩邊都沒給也不算看過');
});

test('改成低之前寫的：後果與「叫 AI 寫完整」一定有；標高的理由只在開工作時就標高才寫，沒寫理由的說沒寫', () => {
  const head = ['降為低風險後，計畫審查通過即直接開始實作，不會停止等待檢視，除非審查 AI 要求本人檢視。', '若上方的方向不夠明確，降為低風險後請按〔修改方向〕，由 AI 補充完整。'];
  const high = [`${head[0]}風險將降為低，不會恢復為建立工作時標記的高。`, head[1]];
  assert.deepEqual(lowerSure({ first: 'high', why: '會改到金額。' }), [...high, '建立工作時標為高風險的理由：會改到金額。']);
  for (const why of [null, ' ']) assert.deepEqual(lowerSure({ first: 'high', why }), [...high, '建立工作時未說明標為高風險的理由。']);
  assert.deepEqual(lowerSure({ first: 'low', why: '只改排法' }), head, '那是標低的理由');
  assert.equal(lowerSure({ first: 'low' }, '有變會先停下。')[0], `${head[0]}有變會先停下。`, '核准過完成條件的要補這句');
});
