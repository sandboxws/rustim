use std::fs::write as save;
use std::fmt::Write;
fn formatting(name: &str, n: usize, v: Vec<u8>) -> String {
    println!("plain");
    println!("{name} has {n} items");
    println!("{} {:>5} {v:?} {n:08.3}", name.len(), v.len() + 1);
    println!("{} and {}", name, n);
    println!("{} then {} then {}", n, name.to_uppercase(), v.len());
    println!("{{literal}} {n}");
    println!("{0} {0} {x}", n, x = 5);
    println!("{} {}", self_name("x"), std::env::consts::OS);
    eprintln!("warn: {:?}", v.first());
    print("no newline {n}");
    let s = format!("{name}-{}", n * 2);
    let t = format!("{name}-{}", n * 2);
    let plain = "{not interpolated}";
    let raw = r"\d{3}";
    let mut out = String::new();
    write!(out, "{}", name.trim()).unwrap();
    writeln!(out, "{n}").unwrap();
    assert!(n > 0);
    assert!(n > 0, "n was {} too small", n - 1);
    assert_eq!(n, v.len(), "lengths differ for {}", name.trim());
    assert_ne!(n, 0);
    debug_assert!(v.is_empty());
    dbg!(n);
    let xs = vec![1, 2, 3];
    let zeros = vec![0u8; n];
    let empty: Vec<u8> = vec![];
    if n > 100 {
        panic!("too many: {}", v.len());
    }
    if n > 50 {
        todo!();
    }
    if n > 25 {
        unreachable!("n = {n}");
    }
    s + &t
}
fn print(text: &str) -> usize {
    text.len()
}
fn shadowed(dbg: u8) -> usize {
    let format = |x: u8| x + 1;
    print("mine") + format(dbg) as usize
}
fn quotes_in_interpolation(m: &HashMap<&str, u32>, s: &str) -> String {
    println!("{:>4} {}", m.get("k").copied().unwrap_or(0), s.replace("{", "("));
    println!("{}{}", "{", "}");
    writeln!(out, "{} {}", s.split(':').count(), lookup("old")).unwrap();
    format!("{} {}", s.trim_matches('"'), "a\"b")
}
fn third_party(x: u32, items: Vec<u32>) -> u32 {
    log::info!("x = {}", x);
    let v = smallvec::smallvec![1, 2, x];
    let j = serde_json::json! {
        { "x" : x, "items" : items }
    };
    tokio::select! {
        v = async { 1 } => v, else => 0,
    };
    let same = matches!(x, 1 | 2 | 3);
    let big = matches!(items.first(), Some(n) if * n > 10);
    let w = stringify!(x + 1);
    let here = concat!(file!(), ":", line!());
    x
}
macro_rules! square {
    ($x:expr) => {
        $x * $x
    };
}
fn lifetimes<'a>(s: &'a str) -> &'a str {
    s
}
fn uses_raw() -> i32 {
    square!(4)
}
lazy_static::lazy_static! {
    static ref TABLE : Vec < u8 > = vec![1, 2, 3];
}
fn inline_raw() -> u8 {
    let a = 1;
    let b: u8 = { a + 1 };
    b
}
fn local_macro() -> u8 {
    macro_rules! two {
        () => {
            2
        };
    }
    two!()
}
fn type_macros(
    list: Punctuated<Expr, Token![,]>,
    arrow: Option<Token![=>]>,
) -> Vec<my::ty![u8]> {
    vec![]
}
fn places(x: u32, a: u32, v: f64, s: &str, name: &str) {
    println!("{1} {} {0}", x, a + 1);
    println!("[{:.*}] [{2}]", 2, v, v + 1.0);
    println!("[{2}] [{:>1$}]", s, 8, v + 1.0);
    println!("{1} {0} {w}", x, a + 1, w = 4);
    println!("{name} {}", a + 1);
}
