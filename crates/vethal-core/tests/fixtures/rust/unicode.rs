pub struct Größe {
    pub wert: f64,
}

impl Größe {
    pub fn verdoppeln(&self) -> Größe {
        Größe { wert: self.wert * 2.0 }
    }
}

pub fn 計算(数値: i32) -> i32 {
    数値 * 2
}

pub fn café_au_lait() -> &'static str {
    "☕ ünïcödé in a string"
}
