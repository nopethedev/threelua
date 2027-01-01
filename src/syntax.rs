//! The small extras ThreeLua adds on top of Lua 5.4, translated to plain Lua before loading:
//! `x += 1` (and -= *= /= //= %= ^= ..=), `continue`, `!=` and `` `text {expr}` `` strings.
//! Line numbers never shift, so errors point at the line you wrote.
//! The tokenizer also drives the editor's syntax highlighting.
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Comment,
    Str,
    Interp,
    Num,
    Name,
    Keyword,
    Op,
}
#[derive(Clone, Debug)]
pub struct Token {
    pub kind: Kind,
    pub range: Range<usize>,
}

pub const KEYWORDS: &[&str] = &[
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "goto", "if", "in", "local", "nil",
    "not", "or", "repeat", "return", "then", "true", "until", "while",
];

fn long_bracket(b: &[u8], i: usize) -> Option<usize> {
    // Length of `[==[` level when one starts at i.
    if b.get(i) != Some(&b'[') {
        return None;
    }
    let mut j = i + 1;
    while b.get(j) == Some(&b'=') {
        j += 1;
    }
    (b.get(j) == Some(&b'[')).then_some(j - i - 1)
}
fn long_end(b: &[u8], i: usize, level: usize) -> usize {
    let close: Vec<u8> = [b"]".to_vec(), vec![b'='; level], b"]".to_vec()].concat();
    let from = (i + level + 2).min(b.len());
    b[from..].windows(close.len()).position(|w| w == close).map(|p| from + p + close.len()).unwrap_or(b.len())
}

pub fn tokenize(src: &str) -> Vec<Token> {
    let b = src.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let s = i;
        let kind = match c {
            _ if c.is_ascii_whitespace() => {
                i += 1;
                continue;
            }
            b'-' if b.get(i + 1) == Some(&b'-') => {
                i = match long_bracket(b, i + 2) {
                    Some(l) => long_end(b, i + 2, l),
                    None => b[i..].iter().position(|c| *c == b'\n').map(|p| i + p).unwrap_or(b.len()),
                };
                Kind::Comment
            }
            b'[' if long_bracket(b, i).is_some() => {
                i = long_end(b, i, long_bracket(b, i).unwrap());
                Kind::Str
            }
            b'"' | b'\'' => {
                i += 1;
                while i < b.len() && b[i] != c && b[i] != b'\n' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                i = (i + 1).min(b.len());
                Kind::Str
            }
            b'`' => {
                i += 1;
                let mut depth = 0;
                while i < b.len() {
                    match b[i] {
                        b'\\' => i += 1,
                        b'{' => depth += 1,
                        b'}' if depth > 0 => depth -= 1,
                        b'`' if depth == 0 => break,
                        q @ (b'"' | b'\'') if depth > 0 => {
                            i += 1;
                            while i < b.len() && b[i] != q && b[i] != b'\n' {
                                i += if b[i] == b'\\' { 2 } else { 1 };
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
                i = (i + 1).min(b.len());
                Kind::Interp
            }
            _ if c.is_ascii_digit() || (c == b'.' && b.get(i + 1).is_some_and(|c| c.is_ascii_digit())) => {
                let hex = c == b'0' && matches!(b.get(i + 1), Some(b'x' | b'X'));
                i += 1;
                while i < b.len()
                    && (b[i].is_ascii_alphanumeric()
                        || (b[i] == b'.' && b.get(i + 1) != Some(&b'.'))
                        || (matches!(b[i], b'+' | b'-')
                            && matches!(b[i - 1], b'e' | b'E' | b'p' | b'P')
                            && (!hex || matches!(b[i - 1], b'p' | b'P'))))
                {
                    i += 1;
                }
                Kind::Num
            }
            _ if c.is_ascii_alphabetic() || c == b'_' => {
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
                if KEYWORDS.contains(&&src[s..i]) {
                    Kind::Keyword
                } else {
                    Kind::Name
                }
            }
            _ if c >= 0x80 => {
                while i < b.len() && b[i] >= 0x80 {
                    i += 1;
                }
                Kind::Op
            }
            _ => {
                const OPS: &[&str] = &[
                    "...", "..=", "//=", "..", "==", "~=", "!=", "<=", ">=", "<<", ">>", "//", "::", "+=", "-=", "*=",
                    "/=", "%=", "^=",
                ];
                let rest = &b[i..];
                i += OPS.iter().find(|o| rest.starts_with(o.as_bytes())).map(|o| o.len()).unwrap_or(1);
                Kind::Op
            }
        };
        i = i.min(b.len());
        while !src.is_char_boundary(i) {
            i += 1;
        }
        out.push(Token { kind, range: s..i });
    }
    out
}

struct Tr<'a> {
    src: &'a str,
    t: Vec<Token>,
    edits: Vec<(Range<usize>, String)>,
}

impl Tr<'_> {
    fn s(&self, i: usize) -> &str {
        self.t.get(i).map(|t| &self.src[t.range.clone()]).unwrap_or("")
    }
    fn kind(&self, i: usize) -> Option<Kind> {
        self.t.get(i).map(|t| t.kind)
    }
    /// Index of the token that closes the bracket opened at `i`.
    fn close(&self, i: usize) -> Option<usize> {
        let mut depth = 0;
        for j in i..self.t.len() {
            if self.kind(j) != Some(Kind::Op) {
                continue;
            }
            match self.s(j) {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(j);
                    }
                }
                _ => {}
            }
        }
        None
    }
    fn open(&self, i: usize) -> Option<usize> {
        let mut depth = 0;
        for j in (0..=i).rev() {
            if self.kind(j) != Some(Kind::Op) {
                continue;
            }
            match self.s(j) {
                ")" | "]" | "}" => depth += 1,
                "(" | "[" | "{" => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(j);
                    }
                }
                _ => {}
            }
        }
        None
    }
    /// First token of the assignable expression that ends at `i`.
    fn lhs_start(&self, mut i: usize) -> Option<usize> {
        loop {
            match self.s(i) {
                "]" | ")" => {
                    let o = self.open(i)?;
                    let prev_is_expr =
                        o > 0 && (self.kind(o - 1) == Some(Kind::Name) || matches!(self.s(o - 1), "]" | ")"));
                    if !prev_is_expr {
                        return Some(o);
                    }
                    i = o - 1;
                }
                _ if self.kind(i) == Some(Kind::Name) => {
                    if i >= 2 && self.kind(i - 1) == Some(Kind::Op) && matches!(self.s(i - 1), "." | ":") {
                        i -= 2;
                    } else {
                        return Some(i);
                    }
                }
                _ => return None,
            }
        }
    }
    /// One past the last token of the expression starting at `i`.
    fn expr_end(&self, mut i: usize) -> Option<usize> {
        loop {
            while matches!(self.s(i), "not" | "-" | "#" | "~") {
                i += 1;
            }
            match (self.kind(i)?, self.s(i)) {
                (Kind::Keyword, "function") => {
                    let mut depth = 0;
                    loop {
                        if self.kind(i)? == Kind::Keyword {
                            match self.s(i) {
                                "function" | "do" | "if" | "repeat" => depth += 1,
                                "end" | "until" => depth -= 1,
                                _ => {}
                            }
                        }
                        i += 1;
                        if depth == 0 {
                            break;
                        }
                    }
                }
                (Kind::Keyword, "nil" | "true" | "false") | (Kind::Num, _) | (Kind::Op, "...") => i += 1,
                (Kind::Op, "{") => i = self.close(i)? + 1,
                (Kind::Str | Kind::Interp, _) => i += 1,
                (Kind::Name, _) | (Kind::Op, "(") => {
                    i = if self.kind(i) == Some(Kind::Name) { i + 1 } else { self.close(i)? + 1 };
                    loop {
                        match (self.kind(i), self.s(i)) {
                            (Some(Kind::Op), "." | ":") => i += 2,
                            (Some(Kind::Op), "[" | "{") => i = self.close(i)? + 1,
                            (Some(Kind::Op), "(") => i = self.close(i)? + 1,
                            (Some(Kind::Str | Kind::Interp), _) => i += 1,
                            _ => break,
                        }
                    }
                }
                _ => return None,
            }
            let bin = matches!(
                (self.kind(i), self.s(i)),
                (Some(Kind::Keyword), "and" | "or")
                    | (
                        Some(Kind::Op),
                        "+" | "-" | "*" | "/" | "//" | "%" | "^" | ".." | "==" | "~=" | "!=" | "<" | ">" | "<=" | ">=" | "&"
                            | "|" | "~" | "<<" | ">>"
                    )
            );
            if !bin {
                return Some(i);
            }
            i += 1;
        }
    }
}

fn interp(tok: &str) -> Result<String, String> {
    let inner = tok.strip_prefix('`').and_then(|t| t.strip_suffix('`')).filter(|_| tok.len() >= 2).ok_or("unfinished ` string")?;
    let mut parts: Vec<String> = vec![];
    let mut lit = String::new();
    let mut it = inner.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        match c {
            '\\' => match it.next() {
                Some((_, e @ ('`' | '{' | '}'))) => lit.push(e),
                Some((_, e)) => {
                    lit.push('\\');
                    lit.push(e);
                }
                None => {}
            },
            '"' => lit.push_str("\\\""),
            '\n' => lit.push_str("\\\n"),
            '{' => {
                let mut depth = 1;
                let mut end = None;
                let mut quote = None;
                while let Some((j, c)) = it.next() {
                    match (quote, c) {
                        (Some(_), '\\') => {
                            it.next();
                        }
                        (Some(q), c) if q == c => quote = None,
                        (Some(_), _) => {}
                        (None, '"' | '\'') => quote = Some(c),
                        (None, '{') => depth += 1,
                        (None, '}') => {
                            depth -= 1;
                            if depth == 0 {
                                end = Some(j);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                let end = end.ok_or("missing } in ` string")?;
                let e = &inner[i + 1..end];
                if e.trim().is_empty() {
                    return Err("empty {} in ` string".into());
                }
                parts.push(format!("\"{}\"", std::mem::take(&mut lit)));
                parts.push(format!("tostring({})", translate(e)?));
            }
            c => lit.push(c),
        }
    }
    parts.push(format!("\"{lit}\""));
    Ok(format!("({})", parts.join("..")))
}

/// Turns ThreeLua source into plain Lua 5.4.
pub fn translate(src: &str) -> Result<String, String> {
    let t: Vec<Token> = tokenize(src).into_iter().filter(|t| t.kind != Kind::Comment).collect();
    let mut tr = Tr { src, t, edits: vec![] };
    #[derive(PartialEq)]
    enum Block {
        Pending,
        Loop,
        Repeat,
        Function,
        Other,
    }
    // (kind, byte offset just after the body opens, label when `continue` was used)
    let mut stack: Vec<(Block, usize, Option<usize>)> = vec![];
    let mut labels = 0;
    let line = |at: usize| src[..at].matches('\n').count() + 1;
    for i in 0..tr.t.len() {
        let r = tr.t[i].range.clone();
        let text = tr.s(i).to_string();
        match tr.t[i].kind {
            Kind::Keyword => match text.as_str() {
                "while" | "for" => stack.push((Block::Pending, 0, None)),
                // `for k, v in list do` works on plain tables, like in Luau.
                "in" => {
                    if let Some(b) = stack.last_mut().filter(|b| b.0 == Block::Pending) {
                        b.1 = 1;
                        tr.edits.push((r.end..r.end, " __iter(".into()));
                    }
                }
                "do" => match stack.last_mut() {
                    Some(b) if b.0 == Block::Pending => {
                        if b.1 == 1 {
                            tr.edits.push((r.start..r.start, ") ".into()));
                        }
                        *b = (Block::Loop, r.end, None)
                    }
                    _ => stack.push((Block::Other, r.end, None)),
                },
                "function" => stack.push((Block::Function, r.end, None)),
                "if" => stack.push((Block::Other, r.end, None)),
                "repeat" => stack.push((Block::Repeat, r.end, None)),
                "end" | "until" => {
                    if let Some((kind, start, Some(l))) = stack.pop() {
                        if kind == Block::Loop {
                            tr.edits.push((start..start, " do".into()));
                            tr.edits.push((r.start..r.start, format!("end ::__cont_{l}:: ")));
                        } else {
                            tr.edits.push((r.start..r.start, format!("::__cont_{l}:: ")));
                        }
                    }
                }
                _ => {}
            },
            Kind::Name if text == "continue" => {
                let free = !matches!(tr.s(i + 1), "=" | "." | "(" | "[" | ":" | ",")
                    && (i == 0 || !matches!(tr.s(i - 1), "." | ":" | "local" | "," | "=" | "(" | "::" | "goto"));
                let target = stack
                    .iter_mut()
                    .rev()
                    .take_while(|b| b.0 != Block::Function)
                    .find(|b| matches!(b.0, Block::Loop | Block::Repeat));
                if let (true, Some(b)) = (free, target) {
                    let l = *b.2.get_or_insert_with(|| {
                        labels += 1;
                        labels
                    });
                    tr.edits.push((r, format!("goto __cont_{l}")));
                }
            }
            Kind::Op if text == "!=" => tr.edits.push((r, "~=".into())),
            Kind::Op if text.len() >= 2 && text.ends_with('=') && !matches!(text.as_str(), "==" | "~=" | "<=" | ">=") => {
                let op = &text[..text.len() - 1];
                let bad = || format!("line {}: cannot understand this `{text}`", line(r.start));
                let start = i.checked_sub(1).and_then(|p| tr.lhs_start(p)).ok_or_else(bad)?;
                let end = tr.expr_end(i + 1).ok_or_else(bad)?;
                let lhs: Vec<&str> = (start..i).map(|k| tr.s(k)).collect();
                let lhs = translate(&lhs.join(" "))?.replace('\n', " ");
                let at = tr.t[end - 1].range.end;
                tr.edits.push((r, format!("= {lhs} {op} (")));
                tr.edits.push((at..at, ")".into()));
            }
            Kind::Interp => {
                let s = interp(&text).map_err(|e| format!("line {}: {e}", line(r.start)))?;
                tr.edits.push((r, s));
            }
            _ => {}
        }
    }
    // Stable sort keeps the order of insertions made at the same position, except that closing
    // parentheses must come before whatever follows them.
    tr.edits.sort_by_key(|(r, s)| (r.start, r.end, s != ")"));
    let mut out = String::with_capacity(src.len() + 64);
    let mut at = 0;
    for (r, s) in &tr.edits {
        out.push_str(&src[at..r.start]);
        out.push_str(s);
        at = r.end;
    }
    out.push_str(&src[at..]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> String {
        let t = translate(src).unwrap();
        assert_eq!(t.matches('\n').count(), src.matches('\n').count(), "line count changed:\n{t}");
        let lua = mlua::Lua::new();
        lua.load("function __iter(a, ...) if type(a) == 'table' then return pairs(a) end return a, ... end").exec().unwrap();
        match lua.load(&t).eval::<mlua::Value>() {
            Ok(v) => v.to_string().unwrap(),
            Err(e) => panic!("{e}\n---\n{t}"),
        }
    }

    #[test]
    fn compound_assignment() {
        assert_eq!(run("local a = 2 a += 3 * 2 return a"), "8");
        assert_eq!(run("local a = 10 a -= 2 + 3 a *= 2 return a"), "10");
        assert_eq!(run("local t = {x={y=1}} t.x.y += 4 t['x'].y += 1 local s = 'n' s ..= t.x.y .. '!' return s"), "n6!");
        assert_eq!(run("local t = {1,2} local i = 1\nt[i + 1] += #t\nt[1] += -t[2]\nreturn t[1]"), "-3");
        assert_eq!(run("local f = nil local n = 0 n += (function() local k = 1 k += 1 return k end)() return n"), "2");
        assert_eq!(run("local function g(x) return {v=x} end local n = 1\nn += g(2).v\nlocal m = n return m"), "3");
        assert_eq!(run("local a, b = 1, 1 if a == 1 then a += 1 end b //= 1 b ^= 2 return a + b"), "3");
    }
    #[test]
    fn continue_statement() {
        assert_eq!(run("local n = 0\nfor i = 1, 10 do\n if i % 2 == 0 then continue end\n n += i\nend\nreturn n"), "25");
        assert_eq!(run("local n = 0 for i=1,3 do for j=1,3 do if j==2 then continue end n += 1 end if i==2 then continue end n += 10 end return n"), "26");
        assert_eq!(run("local i, n = 0, 0 repeat i += 1 if i == 2 then continue end n += i until i >= 4 return n"), "8");
        assert_eq!(run("local i = 0 while i < 5 do i += 1 if i < 3 then continue end return i end"), "3");
        assert_eq!(run("local continue = 5 return continue"), "5");
    }
    #[test]
    fn table_loops() {
        assert_eq!(run("local n = 0 for _, v in {1, 2, 3} do n += v end return n"), "6");
        assert_eq!(run("local n = 0 for i, v in ipairs({4, 5}) do if i == 1 then continue end n += v end return n"), "5");
        assert_eq!(run("local n = 0 for _, f in {function() for i = 1, 2 do n += i end end} do f() end return n"), "3");
    }
    #[test]
    fn strings() {
        assert_eq!(run("local n = 3 return `a {n + 1} \"b\" {n != 3 and 'x}' or `in {n}`} \\{c\\}`"), "a 4 \"b\" in 3 {c}");
        assert_eq!(run("return `two\nlines`"), "two\nlines");
        assert_eq!(run("return [[ += ` continue ]] -- += `"), " += ` continue ");
        assert!(translate("return `oops").is_err());
        assert!(translate("x = `{`").is_err());
        assert!(translate("+= 3").is_err());
    }
    #[test]
    fn never_panics_on_junk() {
        for s in ["`", "`\\", "\"\\", "[==[", "--[[", "a +=", "é += 1", "for", "end end", "x[", "0x", "'é", "(((", "function +="] {
            let _ = translate(s);
            let _ = tokenize(s);
        }
    }
}
