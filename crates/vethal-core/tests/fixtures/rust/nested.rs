pub fn outer(values: &[i32]) -> i32 {
    fn square(x: i32) -> i32 {
        x * x
    }

    let total: i32 = values.iter().map(|v| square(*v)).sum();
    total + 1
}

pub fn sibling() -> i32 {
    fn level_one() -> i32 {
        fn level_two() -> i32 {
            2
        }
        level_two() + 1
    }
    level_one()
}
