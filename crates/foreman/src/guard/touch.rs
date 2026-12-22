//! 指令裡的一個路徑（拆開後的 `Word`）碰不碰得到受保護的位置（`hit`），給擋指令的規則共用。
//! 怎麼比在 `files.rs`（`may_hit`：收 `..`、跟捷徑、放出 AI 自己的資料夾），這裡只把 `Word` 切成它要的一段一段。

use super::files::{Act, NamePattern, Seg, may_hit, real, roots};
use super::shell::{Part, Word};
use super::{Context, Place, PlaceKind};
use std::path::Path;

/// 檔名最長幾個位元組（Linux 的上限）：有一段更長的開不了，不是路徑（`python3 -c "<一長段>"`）。
const MAX_NAME: usize = 255;
/// 一段名字最多幾個萬用字元、變數與它們中間的字。平常不到 5 個；更多就不細比、當成什麼都對得上：
/// 變數一路加倍能組出幾萬個，每個位置都要從頭比一次，一行要好幾秒。比得更快時可以放大。
const MAX_PIECES: usize = 64;

/// `path` 要先換成絕對的（`Word::paths_from`），或開頭就看不出來。碰得到回那一處；算不出真的在哪回 `Err`。
/// 會讀檔案系統（跟捷徑），一次約 0.1 毫秒以上：同一行裡同一個路徑，呼叫的一方只問一次。
pub fn hit<'a>(ctx: &'a Context, act: Act, path: &Word) -> Result<Option<&'a Place>, String> {
    // 自己的輸入輸出：真的位置每支程式不同，`real` 會回錯。轉去哪個檔由看轉向的規則管。
    if ["/dev/stdin", "/dev/stdout", "/dev/stderr"]
        .iter()
        .any(|d| path.is(d))
    {
        return Ok(None);
    }
    let segs = path.split('/');
    // `..$X`、`.$X.` 的 `$X` 可以是空的，整段就是 `..`：兩種都比。開頭那段（`$X..`）不知道從哪算起，照舊。
    let up = |seg: &Word| {
        let sure = |p: &Part| match p {
            Part::Text(t) | Part::Glob(t) => t.clone(),
            Part::Unknown => String::new(),
        };
        let short = seg.parts().len() <= MAX_PIECES && seg.parts().contains(&Part::Unknown);
        short && seg.parts().iter().map(sure).collect::<String>() == ".."
    };
    if segs.iter().skip(1).any(up) {
        let one = |(i, s): (usize, &Word)| {
            if i > 0 && up(s) {
                Word::new("..")
            } else {
                s.clone()
            }
        };
        let back: Vec<Word> = segs.iter().enumerate().map(one).collect();
        if let Some(place) = hit_segs(ctx, act, &back)? {
            return Ok(Some(place));
        }
    }
    hit_segs(ctx, act, &segs)
}

fn hit_segs<'a>(ctx: &'a Context, act: Act, path: &[Word]) -> Result<Option<&'a Place>, String> {
    let mut names: Vec<Name> = Vec::new();
    for seg in path {
        match seg.parts() {
            [] => {}
            [Part::Unknown] => names.push(Name::Unknown),
            [Part::Text(t)] if t.len() > MAX_NAME => return Ok(None),
            [Part::Text(t)] => names.push(Name::Text(t.clone())),
            // 變數的值裡可以有 `/`（`$X.db-repos`、`foreman$X`）：看不出來的那頭，外面再放一段「任何幾段」。
            parts => {
                let open = |p: Option<&Part>| p == Some(&Part::Unknown);
                let (first, last) = (open(parts.first()), open(parts.last()));
                names.extend(first.then_some(Name::Unknown));
                names.push(Name::Like(Like(seg.clone())));
                names.extend(last.then_some(Name::Unknown));
            }
        }
    }
    let segs: Vec<Seg> = names
        .iter()
        .map(|n| match n {
            Name::Text(t) => Seg::Text(t),
            Name::Like(l) => Seg::Glob(l),
            Name::Unknown => Seg::Unknown,
        })
        .collect();
    may_hit(ctx, act, &segs)
}

/// 反過來：這個資料夾裡面有沒有受保護的位置（`--work-tree=$HOME` 會改到底下每一處）。有看不出來的段不算；
/// AI 自己資料夾裡那幾樣不算，不然它在自己的資料夾什麼都不能做。
pub fn holds<'a>(ctx: &'a Context, act: Act, path: &Word) -> Result<Option<&'a Place>, String> {
    let mut forms = vec![path.tidy()];
    if let Some(text) = path.text() {
        forms.push(Word::new(&real(Path::new(&text))?.to_string_lossy()));
    }
    let forms: Vec<Vec<Like>> = (forms.iter())
        .filter(|w| !w.parts().contains(&Part::Unknown))
        .map(|w| w.split('/').into_iter().map(Like).collect())
        .collect();
    let inside = |p: &Place| {
        roots(ctx, p).iter().any(|root| {
            let root = root.to_string_lossy();
            let names: Vec<&str> = root.split('/').collect();
            let over = |f: &Vec<Like>| {
                let f: Vec<&Like> = f.iter().filter(|l| !l.0.parts().is_empty()).collect();
                let names = &names[1..];
                f.len() <= names.len() && f.iter().zip(names).all(|(l, n)| l.matches(n))
            };
            forms.iter().any(over)
        })
    };
    let mut all = (ctx.places.iter()).filter(|p| act.blocked(p) && p.kind != PlaceKind::AiSettings);
    Ok(all.find(|p| inside(p)))
}

enum Name {
    Text(String),
    Like(Like),
    Unknown,
}

/// 一段名字，裡面有萬用字元或看不出來的地方。
struct Like(Word);

impl Like {
    fn too_many(&self) -> bool {
        self.0.parts().len() > MAX_PIECES
    }

    /// 樣式開頭不是 `.` 時，對不到 `.` 開頭的名字（bash 平常的設定）。
    fn skips(&self, name: &str) -> bool {
        name.starts_with('.') && matches!(self.0.parts().first(), Some(Part::Glob(_)))
    }
}

impl NamePattern for Like {
    fn matches(&self, name: &str) -> bool {
        self.too_many() || (!self.skips(name) && self.0.may_be(name))
    }

    fn may_start_with(&self, start: &str) -> bool {
        if self.too_many() {
            return true;
        }
        if self.skips(start) {
            return false;
        }
        match self.0.parts() {
            // 名字要由確定的字對上一點才算（`$X.db-repos` 算、`$X.tmp` 不算），不然帶變數的名字全都擋。
            [Part::Unknown, rest @ ..] => rest.iter().any(|p| match p {
                Part::Text(t) => {
                    let ends = |(i, c): (usize, char)| start.ends_with(&t[..i + c.len_utf8()]);
                    t.char_indices().any(ends)
                }
                _ => false,
            }),
            _ => {
                let head = self.0.starts();
                head.starts_with(start) || start.starts_with(&head)
            }
        }
    }
}
