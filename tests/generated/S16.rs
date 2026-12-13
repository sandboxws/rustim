// S16: a test was named after its string as written, escapes and all:
// `test "caf\u{e9} au lait"` gave `fn caf_u_e9_au_lait`. It is named after
// what the string says; a raw string says what is written.
#[cfg(test)]
mod rim_tests {
    #[allow(unused_imports)]
    use super::*;

    #[test]
    fn café_au_lait() {
        assert!(true);
    }

    #[test]
    fn line_break_and_tab() {
        assert!(true);
    }

    #[test]
    fn raw_n_stays() {
        assert!(true);
    }

    #[test]
    fn say_hi_a() {
        assert!(true);
    }
}
