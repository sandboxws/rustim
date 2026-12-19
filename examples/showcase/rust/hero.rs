// Rust's runtime, with a syntax you can read at a glance.
use std::collections::BTreeMap;
use std::fmt;

/// Settings read from `key = value` lines, borrowed from the text.
struct Config<'a> {
    entries: BTreeMap<&'a str, &'a str>,
}

impl<'a> Config<'a> {
    fn parse(text: &'a str) -> Result<Self, String> {
        let mut entries = BTreeMap::new();
        for (n, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }

            let Some((key, value)) = line.split_once('=') else {
                return Err(format!("line {}: expected `key = value`", n + 1));
            };

            entries.insert(key.trim(), value.trim());
        }

        Ok(Config { entries })
    }

    fn get(&self, key: &str) -> Option<&'a str> {
        self.entries.get(key).copied()
    }

    fn port(&self) -> Result<u16, String> {
        let raw = self.get("port").ok_or("no port given")?;
        raw.parse().map_err(|e| format!("port `{raw}`: {e}"))
    }
}

impl<'a> fmt::Display for Config<'a> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        for (key, value) in &self.entries {
            writeln!(f, "{key:>5} = {value}")?;
        }

        Ok(())
    }
}

fn main() -> Result<(), String> {
    let text = "# server\nhost = localhost\nport = 8080\n";
    let config = Config::parse(text)?;
    print!("{config}");
    println!("host {:?}, port {}", config.get("host"), config.port()?);
    println!("{:?}", Config::parse("oops").err());
    Ok(())
}
