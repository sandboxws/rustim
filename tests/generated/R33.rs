fn pick(c: bool, a: i32, b: i32) -> i32 {
    clamp(if if c { a > b } else { b > a } { a } else { let d = b - a; d * 2 }, 100)
}
