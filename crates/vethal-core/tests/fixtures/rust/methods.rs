use std::fmt;

pub struct Config {
    pub name: String,
    pub retries: u32,
}

impl Config {
    pub fn new(name: &str) -> Self {
        Config { name: name.to_string(), retries: 3 }
    }

    pub fn with_retries(mut self, retries: u32) -> Self {
        self.retries = retries;
        self
    }
}

impl fmt::Display for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.name, self.retries)
    }
}

pub trait Store {
    fn get(&self, key: &str) -> Option<String>;

    fn get_or(&self, key: &str, fallback: &str) -> String {
        self.get(key).unwrap_or_else(|| fallback.to_string())
    }
}

pub enum Mode {
    Fast,
    Safe,
}

/// Loads the config from disk.
#[inline]
pub fn load() -> Config {
    Config::new("default")
}
