//! `--name value` and `--name` on the command line.

pub struct Options(pub Vec<String>);

impl Options {
    pub fn text(&self, name: &str) -> Option<&str> {
        let i = self.0.iter().position(|a| a.strip_prefix("--") == Some(name))?;
        self.0.get(i + 1).map(String::as_str).filter(|v| !v.starts_with("--"))
    }
    pub fn has(&self, name: &str) -> bool {
        self.0.iter().any(|a| a.strip_prefix("--") == Some(name))
    }
    pub fn number(&self, name: &str, or: u64) -> Result<u64, String> {
        match self.text(name) {
            None => Ok(or),
            Some(t) => t.parse().map_err(|_| format!("--{name}: {t} is not a number")),
        }
    }
    /// "7", "7,9" or "7-12".
    pub fn seeds(&self, name: &str) -> Result<Vec<u64>, String> {
        let text = self.text(name).ok_or(format!("--{name} is missing"))?;
        let bad = || format!("--{name}: {text} is neither a number, a list nor a range");
        let mut out = Vec::new();
        for part in text.split(',') {
            let (a, b) = part.split_once('-').unwrap_or((part, part));
            let (a, b): (u64, u64) = (a.parse().map_err(|_| bad())?, b.parse().map_err(|_| bad())?);
            if b < a || b - a > 10_000 {
                return Err(bad());
            }
            out.extend(a..=b);
        }
        Ok(out)
    }
    /// What is left when `--name value` pairs are taken out.
    pub fn plain(&self) -> Vec<&str> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < self.0.len() {
            if self.0[i].starts_with("--") {
                i += 2;
            } else {
                out.push(self.0[i].as_str());
                i += 1;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_values_lists_and_ranges() {
        let o = Options("a --out x --seeds 3-5,9 --nobody b".split(' ').map(String::from).collect());
        assert_eq!(o.text("out"), Some("x"));
        assert_eq!(o.seeds("seeds").unwrap(), [3, 4, 5, 9]);
        assert_eq!(o.number("stalls", 2), Ok(2));
        assert!(o.has("nobody") && !o.has("only") && o.seeds("out").is_err() && o.number("out", 1).is_err());
        let o = Options("--out d x y".split(' ').map(String::from).collect());
        assert_eq!(o.plain(), ["x", "y"]);
    }
}
