// 面板假資料（web/fixtures/panels/*.json）照格式說明「點開面板時向後端要什麼、回什麼」那節檢查。
// 頂層三張表（面板的欄位、面板的摘要、改版報告每件）的欄位名、型別與代號從格式說明原文讀；
// 寫成 `{a, b}` 的巢狀寫法是這裡抄的第二份（說明「面板的假資料」那段寫明了），說明改了這裡跟著改。
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile, readdir, access } from 'node:fs/promises';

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
const KINDS = codesIn(PANEL.find((r) => r.name === 'outputs').mean.split('`kind` 是')[1].split('，')[0]);
const VERDICTS = codesIn(REV_ITEM.find((r) => r.name === 'verdict').mean);

test('從格式說明讀到的表不是空的', () => {
  assert.equal(PANEL.length, 6);
  assert.equal(SUMMARY.length, 13);
  assert.ok(REV_ITEM.length >= 12, `改版報告每件只讀到 ${REV_ITEM.length} 欄`);
  assert.deepEqual(KINDS, ['text', 'table', 'image', 'other']);
  assert.deepEqual(VERDICTS, ['keep_old', 'move_on', 'move_back', 'unsure']);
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
  for (const k of ['plan', 'review']) if (p[k]) { keysAre(p[k], ['text', 'sha'], `${where}.${k}`); assert.ok(isStr(p[k].text) && isStr(p[k].sha)); }
  if (p.mockup) {
    keysAre(p.mockup, ['n', 'images'], `${where}.mockup`);
    assert.ok(isInt(p.mockup.n) && p.mockup.images.length > 0, `${where}.mockup`);
    for (const im of p.mockup.images) {
      keysAre(im, ['name', 'url', 'w', 'h'], `${where}.mockup.images`);
      assert.ok(im.url.startsWith('fixtures/panels/img/'), im.url);
      assert.ok(isStr(im.name) && isInt(im.w) && isInt(im.h), `${where} 示意圖的型別`);
    }
  }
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
    keysAre(m, ['who', 'at', 'text'], `${where}.chat`);
    assert.ok(['ai', 'you'].includes(m.who) && isInt(m.at) && isStr(m.text), `${where}.chat`);
  }
}

function checkRevision(r, where) {
  keysAre(r, ['items', 'cells', 'buttons'], where);
  assert.ok(r.items.length > 0, `${where} 沒有任何一件`);
  for (const it of r.items) {
    keysAre(it, REV_ITEM.map((x) => x.name), `${where}.items`);
    for (const x of REV_ITEM) assert.ok(typeOk(x.type, it[x.name]), `${where}.items[${it.job}].${x.name} 型別該是「${x.type}」`);
    assert.ok(VERDICTS.includes(it.verdict), `${where} verdict ${it.verdict}`);
    assert.equal(it.verdict === 'unsure', it.choices.length > 0, `${where} #${it.job}：拿不準才有做法可選`);
    for (const [code, b] of Object.entries(it.buttons)) assert.ok(['B61', 'B67'].includes(code) && typeof b.can === 'boolean', `${where} #${it.job} 的按鈕 ${code}`);
  }
  for (const [code, b] of Object.entries(r.buttons)) assert.ok(code === 'B62' && typeof b.can === 'boolean', `${where} 整份的按鈕 ${code}`);
  keysAre(r.cells, ['old', 'new'], `${where}.cells`);
  for (const c of [...r.cells.old, ...r.cells.new]) assert.ok([null, 'changed', 'added', 'removed'].includes(c.mark), `${where} mark ${c.mark}`);
}

const dir = new URL('fixtures/panels/', WEB);
const names = (await readdir(dir)).filter((f) => f.endsWith('.json')).map((f) => f.slice(0, -5)).sort();

test('有面板假資料的是那六份情境，連不上與上千件不放', () => {
  assert.deepEqual(names, ['act-replies', 'normal', 'planning', 'review', 'trouble', 'unpaired']);
});

for (const name of names) {
  test(`${name}：每件有〔看摘要〕的工作都有面板，欄位照格式說明`, async () => {
    const pf = JSON.parse(await readFile(new URL(`${name}.json`, dir), 'utf8'));
    const fx = JSON.parse(await readFile(new URL(`fixtures/${name}.json`, WEB), 'utf8'));
    keysAre(pf, ['format', 'scenario', 'jobs', 'revisions', 'files'], name);
    assert.equal(pf.format, 3);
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
      assert.ok(pf.jobs[id]?.outputs?.files.some((f) => f.name === file), `${name}：讀檔 ${key} 不在那件的產出清單裡`);
      assert.equal(reply.ok, true);
      if (reply.kind === 'text') keysAre(reply, ['format', 'ok', 'kind', 'text', 'cut'], key);
      else { keysAre(reply, ['format', 'ok', 'kind', 'url'], key); assert.equal(reply.kind, 'image'); }
    }
    // 每張圖的檔都在（網址是 web/ 底下的相對路徑）。
    const urls = [
      ...Object.values(pf.jobs).flatMap((p) => p.mockup?.images.map((i) => i.url) ?? []),
      ...Object.values(pf.files).filter((r) => r.kind === 'image').map((r) => r.url),
    ];
    for (const u of urls) await access(new URL(u, WEB));
  });
}
