//! Command lines: positionals, valued options (the last given wins), list options (one or more
//! values each) and switches. A token that starts with `-`, is not a number and names no option
//! is an error.

pub struct Args {
    pub pos: Vec<String>,
    opts: Vec<(String, String)>,
    on: Vec<String>,
}

fn option(x: &str) -> bool {
    x.len() > 1 && x.starts_with('-') && x.parse::<f64>().is_err()
}

impl Args {
    pub fn parse(argv: &[String], values: &[&str], lists: &[&str], switches: &[&str]) -> Result<Args, String> {
        let mut a = Args { pos: Vec::new(), opts: Vec::new(), on: Vec::new() };
        let mut it = argv.iter().peekable();
        while let Some(x) = it.next() {
            let k = x.as_str();
            if switches.contains(&k) {
                a.on.push(x.clone());
            } else if values.contains(&k) || lists.contains(&k) {
                let n = a.opts.len();
                while let Some(v) = it.next_if(|v| !option(v)) {
                    a.opts.push((x.clone(), v.clone()));
                    if !lists.contains(&k) {
                        break;
                    }
                }
                if a.opts.len() == n {
                    return Err(format!("{x} needs a value"));
                }
            } else if option(k) {
                return Err(format!("unknown option {x}"));
            } else {
                a.pos.push(x.clone());
            }
        }
        Ok(a)
    }

    pub fn get(&self, k: &str) -> Option<&str> {
        self.opts.iter().rev().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }

    pub fn all(&self, k: &str) -> Vec<String> {
        self.opts.iter().filter(|(n, _)| n == k).map(|(_, v)| v.clone()).collect()
    }

    /// A switch given, or an option given a value.
    pub fn has(&self, k: &str) -> bool {
        self.on.iter().any(|n| n == k) || self.get(k).is_some()
    }

    pub fn opt<T: std::str::FromStr>(&self, k: &str) -> Result<Option<T>, String> {
        self.get(k).map(|v| v.parse().map_err(|_| format!("{k}: invalid value {v:?}"))).transpose()
    }

    pub fn num<T: std::str::FromStr>(&self, k: &str, default: T) -> Result<T, String> {
        Ok(self.opt(k)?.unwrap_or(default))
    }
}

#[cfg(test)]
mod tests {
    use super::Args;

    fn parse(a: &[&str]) -> Result<Args, String> {
        let a: Vec<String> = a.iter().map(|s| s.to_string()).collect();
        Args::parse(&a, &["-t", "--out"], &["--sizes"], &["--check"])
    }

    #[test]
    fn grammar() {
        let a = parse(&["FILE", "-t", "5", "--sizes", "1", "2", "--check", "-t", "-1", "--out", "x"]).unwrap();
        assert_eq!(a.pos, ["FILE"]);
        assert_eq!(a.num("-t", 0.0), Ok(-1.0), "the last value wins and a negative number is a value");
        assert_eq!(a.all("--sizes"), ["1", "2"]);
        assert!(a.has("--check") && a.has("--out") && !a.has("--absent"));
        assert!(a.num::<f64>("--out", 0.0).is_err());
    }

    #[test]
    fn refusals() {
        assert_eq!(parse(&["--twin"]).err().unwrap(), "unknown option --twin");
        assert_eq!(parse(&["-t"]).err().unwrap(), "-t needs a value");
        assert_eq!(parse(&["--sizes", "--check"]).err().unwrap(), "--sizes needs a value");
    }
}
