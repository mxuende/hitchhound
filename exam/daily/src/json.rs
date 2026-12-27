//! Just enough JSON to write our own files and read the contestants' ones.

use std::fmt::Write;

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Int(i64),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

static NULL: Json = Json::Null;

impl Json {
    pub fn get(&self, key: &str) -> &Json {
        match self {
            Json::Obj(v) => v.iter().find(|(k, _)| k == key).map_or(&NULL, |(_, j)| j),
            _ => &NULL,
        }
    }
    pub fn str(&self) -> &str {
        if let Json::Str(s) = self {
            s
        } else {
            ""
        }
    }
    pub fn int(&self) -> i64 {
        match self {
            Json::Int(i) => *i,
            Json::Num(f) => *f as i64,
            _ => 0,
        }
    }
    pub fn num(&self) -> f64 {
        match self {
            Json::Int(i) => *i as f64,
            Json::Num(f) => *f,
            _ => 0.0,
        }
    }
    pub fn bool(&self) -> bool {
        matches!(self, Json::Bool(true))
    }
    pub fn is_null(&self) -> bool {
        matches!(self, Json::Null)
    }
    pub fn arr(&self) -> &[Json] {
        if let Json::Arr(v) = self {
            v
        } else {
            &[]
        }
    }
    pub fn obj<const N: usize>(items: [(&str, Json); N]) -> Json {
        Json::Obj(items.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    }

    /// Every text found anywhere inside, one per line.
    pub fn all_text(&self, out: &mut String) {
        match self {
            Json::Str(s) => {
                out.push_str(s);
                out.push('\n');
            }
            Json::Arr(v) => v.iter().for_each(|j| j.all_text(out)),
            Json::Obj(v) => v.iter().for_each(|(_, j)| j.all_text(out)),
            _ => {}
        }
    }

    /// Every number stored anywhere under a key that ends in "pid".
    pub fn all_pids(&self, out: &mut Vec<u32>) {
        match self {
            Json::Arr(v) => v.iter().for_each(|j| j.all_pids(out)),
            Json::Obj(v) => {
                for (k, j) in v {
                    if k.ends_with("pid") && j.int() > 0 {
                        out.push(j.int() as u32);
                    }
                    j.all_pids(out);
                }
            }
            _ => {}
        }
    }

    pub fn parse(text: &str) -> Result<Json, String> {
        let mut p = Parser { b: text.as_bytes(), i: 0, depth: 0 };
        let v = p.value()?;
        p.space();
        if p.i != p.b.len() {
            return Err(format!("unexpected text at byte {}", p.i));
        }
        Ok(v)
    }
}

impl From<&str> for Json {
    fn from(s: &str) -> Json {
        Json::Str(s.to_string())
    }
}
impl From<String> for Json {
    fn from(s: String) -> Json {
        Json::Str(s)
    }
}
impl From<i64> for Json {
    fn from(i: i64) -> Json {
        Json::Int(i)
    }
}
impl From<u32> for Json {
    fn from(i: u32) -> Json {
        Json::Int(i64::from(i))
    }
}
impl From<usize> for Json {
    fn from(i: usize) -> Json {
        Json::Int(i as i64)
    }
}
impl From<u64> for Json {
    fn from(i: u64) -> Json {
        Json::Int(i as i64)
    }
}
impl From<f64> for Json {
    fn from(f: f64) -> Json {
        Json::Num(f)
    }
}
impl From<bool> for Json {
    fn from(b: bool) -> Json {
        Json::Bool(b)
    }
}
impl From<Vec<Json>> for Json {
    fn from(v: Vec<Json>) -> Json {
        Json::Arr(v)
    }
}

impl std::fmt::Display for Json {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Json::Null => f.write_str("null"),
            Json::Bool(b) => write!(f, "{b}"),
            Json::Int(i) => write!(f, "{i}"),
            Json::Num(n) if n.is_finite() => write!(f, "{n}"),
            Json::Num(_) => f.write_str("null"),
            Json::Str(s) => {
                f.write_char('"')?;
                for c in s.chars() {
                    match c {
                        '"' => f.write_str("\\\"")?,
                        '\\' => f.write_str("\\\\")?,
                        '\n' => f.write_str("\\n")?,
                        '\r' => f.write_str("\\r")?,
                        '\t' => f.write_str("\\t")?,
                        c if (c as u32) < 32 => write!(f, "\\u{:04x}", c as u32)?,
                        c => f.write_char(c)?,
                    }
                }
                f.write_char('"')
            }
            Json::Arr(v) => {
                f.write_char('[')?;
                for (i, j) in v.iter().enumerate() {
                    if i > 0 {
                        f.write_char(',')?;
                    }
                    write!(f, "{j}")?;
                }
                f.write_char(']')
            }
            Json::Obj(v) => {
                f.write_char('{')?;
                for (i, (k, j)) in v.iter().enumerate() {
                    if i > 0 {
                        f.write_char(',')?;
                    }
                    write!(f, "{}:{j}", Json::Str(k.clone()))?;
                }
                f.write_char('}')
            }
        }
    }
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
    depth: u32,
}

impl Parser<'_> {
    fn space(&mut self) {
        while self.b.get(self.i).is_some_and(|c| matches!(c, b' ' | b'\n' | b'\r' | b'\t')) {
            self.i += 1;
        }
    }
    fn fail<T>(&self, what: &str) -> Result<T, String> {
        Err(format!("{what} at byte {}", self.i))
    }
    fn word(&mut self, w: &str, v: Json) -> Result<Json, String> {
        if self.b[self.i..].starts_with(w.as_bytes()) {
            self.i += w.len();
            Ok(v)
        } else {
            self.fail("unknown word")
        }
    }
    fn value(&mut self) -> Result<Json, String> {
        self.space();
        match self.b.get(self.i) {
            None => self.fail("text ends too early"),
            Some(b'n') => self.word("null", Json::Null),
            Some(b't') => self.word("true", Json::Bool(true)),
            Some(b'f') => self.word("false", Json::Bool(false)),
            Some(b'"') => Ok(Json::Str(self.string()?)),
            Some(b'[' | b'{') => {
                self.depth += 1;
                if self.depth > 64 {
                    return self.fail("too deeply nested");
                }
                let object = self.b[self.i] == b'{';
                let end = if object { b'}' } else { b']' };
                self.i += 1;
                let (mut list, mut fields) = (Vec::new(), Vec::new());
                self.space();
                if self.b.get(self.i) == Some(&end) {
                    self.i += 1;
                } else {
                    loop {
                        if object {
                            self.space();
                            let key = self.string()?;
                            self.space();
                            if self.b.get(self.i) != Some(&b':') {
                                return self.fail("missing ':'");
                            }
                            self.i += 1;
                            fields.push((key, self.value()?));
                        } else {
                            list.push(self.value()?);
                        }
                        self.space();
                        match self.b.get(self.i) {
                            Some(b',') => self.i += 1,
                            Some(c) if *c == end => {
                                self.i += 1;
                                break;
                            }
                            _ => return self.fail("missing ',' or end"),
                        }
                    }
                }
                self.depth -= 1;
                Ok(if object { Json::Obj(fields) } else { Json::Arr(list) })
            }
            Some(_) => {
                let start = self.i;
                while self.b.get(self.i).is_some_and(|c| c.is_ascii_digit() || b"+-.eE".contains(c)) {
                    self.i += 1;
                }
                let t = std::str::from_utf8(&self.b[start..self.i]).unwrap_or("");
                if let Ok(i) = t.parse::<i64>() {
                    return Ok(Json::Int(i));
                }
                t.parse::<f64>().map(Json::Num).or_else(|_| self.fail("not a number"))
            }
        }
    }
    fn string(&mut self) -> Result<String, String> {
        if self.b.get(self.i) != Some(&b'"') {
            return self.fail("missing '\"'");
        }
        self.i += 1;
        let mut out: Vec<u8> = Vec::new();
        loop {
            let Some(&c) = self.b.get(self.i) else { return self.fail("text not closed") };
            self.i += 1;
            match c {
                b'"' => return Ok(String::from_utf8_lossy(&out).into_owned()),
                b'\\' => {
                    let Some(&e) = self.b.get(self.i) else { return self.fail("text not closed") };
                    self.i += 1;
                    let ch = match e {
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'u' => {
                            let hex = self.b.get(self.i..self.i + 4).and_then(|h| std::str::from_utf8(h).ok());
                            let Some(n) = hex.and_then(|h| u32::from_str_radix(h, 16).ok()) else { return self.fail("bad \\u") };
                            self.i += 4;
                            char::from_u32(n).unwrap_or('\u{fffd}')
                        }
                        other => other as char,
                    };
                    out.extend(ch.to_string().as_bytes());
                }
                c => out.push(c),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let t = r#"{"a":[1,-2.5,"x\"\\\n\u00e9",null,true],"b":{},"q":9007199254740993}"#;
        let j = Json::parse(t).unwrap();
        assert_eq!(Json::parse(&j.to_string()).unwrap(), j);
        assert_eq!(j.get("q").int(), 9007199254740993, "clock values must not lose their last digits");
        assert_eq!(j.get("a").arr()[2].str(), "x\"\\\n\u{e9}");
        assert!(j.get("missing").is_null());
    }

    #[test]
    fn bad_text_is_an_error_not_a_crash() {
        for t in ["", "{", "[1,", "{\"a\"}", "\"abc", "nul", "1x", "[1]]", "\"\\u12\"", &"[".repeat(5000)] {
            assert!(Json::parse(t).is_err(), "{t:.20}");
        }
    }

    #[test]
    fn finds_every_pid() {
        let j = Json::parse(r#"{"pid":5,"evidence":[{"pid":7,"extra":"x"},{"target_pid":9,"tid":11}]}"#).unwrap();
        let mut v = Vec::new();
        j.all_pids(&mut v);
        assert_eq!(v, [5, 7, 9]);
    }
}
