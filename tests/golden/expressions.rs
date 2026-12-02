fn literals() {
    let a = (
        1,
        2.5,
        1_000u64,
        0xFF,
        1e-3,
        'c',
        '\n',
        b'x',
        "s",
        b"bytes",
        r"raw\d",
        r#"quote " inside"#,
        true,
    );
    let b = [1, 2, 3];
    let c = [0u8; 16];
    let d = ();
    let e = (1,);
}
fn operators(a: i32, b: i32, f: bool, g: bool) -> bool {
    let x = a + b * 2 - (a - b) / 3 % 4;
    let y = a << 2 | b >> 1 & 0xF ^ 1;
    let z = -a + *&b;
    let mut m = a;
    m += 1;
    m -= 1;
    m *= 2;
    m /= 2;
    m %= 3;
    m <<= 1;
    m >>= 1;
    m |= 1;
    m &= 3;
    m ^= 1;
    let r = 0..a;
    let s = 0..=b;
    let t = ..;
    let u = (a as i64 as f64) < 2.0;
    f && g || !f && !(a == b) || !(a < b)
}
fn calls(v: Vec<String>, m: HashMap<String, u32>) -> Option<usize> {
    let first = v.first()?.len();
    let n = v.iter().map(|s| s.len()).max().unwrap_or(0);
    let t = std::mem::size_of::<u64>();
    let u = Vec::<u8>::with_capacity(n);
    let w = v[0].as_str();
    let k = m["key"];
    let s = &v[1..];
    let d = String::new();
    let e: u8 = Default::default();
    let c = u32::MAX.min(u32::from(3u8));
    let p = std::f64::consts::PI.sqrt();
    let q = i32::from_str_radix("ff", 16).ok()?;
    let h = <String as Default>::default();
    let none = None.or(Some(1));
    let table = TABLE[0](n);
    let forced = make::<4>();
    Some(first + n + t + w.len() + k as usize + s.len())
}
fn control(xs: &[i32], opt: Option<i32>) -> i32 {
    let a = if xs.is_empty() { 0 } else { xs[0] };
    let b = match opt {
        Some(n) if n > 0 => n,
        Some(_) | None => 0,
    };
    let c = loop {
        break 7;
    };
    let mut i = 0;
    while i < 3 {
        i += 1;
    }
    for x in xs.iter().rev() {
        if *x == 0 {
            continue;
        }
        i += x;
    }
    'outer: for x in xs {
        for y in xs {
            if x == y {
                continue 'outer;
            }
            if x + y > 10 {
                break 'outer;
            }
        }
    }
    if let Some(n) = opt {
        return n;
    } else if a > b {
        return a;
    }
    let Some(n) = opt else {
        return c;
    };
    n + i
}
fn closures() -> i32 {
    let add = |a: i32, b: i32| a + b;
    let inc = |x: i32| x + 1;
    let unit = || 5;
    let block = |x: i32| {
        let y = x * 2;
        y + 1
    };
    let moved = move || add(1, 2);
    let ignore = |_: i32| 0;
    let mut total = 0;
    [1, 2, 3].iter().for_each(|x| total += x);
    add(1, 2) + inc(1) + unit() + block(3) + moved() + ignore(9) + total
}
fn structs(base: Point) -> Point {
    let p = Point { x: 1, y: 2 };
    let q = Point { x: 5, ..base };
    let Point { x, y: mut why } = p;
    why += x;
    let Line { start: Point { x: sx, .. }, .. } = Line { start: p, end: q };
    if p == (Point { x: 0, y: 0 }) || q == (Point { x: sx, y: why }) {
        return Point::origin();
    }
    while q != (Point { x: 0, y: 0 }) {
        break;
    }
    match q {
        Point { x: 0, y } => Point { x: y, y: 0 },
        Point { x: mut x, y: ref y } => {
            x += *y;
            Point { x, y: x }
        }
    }
}
fn patterns(v: Option<(i32, &str)>, bytes: &[u8], c: char) -> u8 {
    match v {
        Some((n @ 1..=9, _)) => {
            1;
        }
        Some((..=0, "zero")) => {
            2;
        }
        Some((MAX.., name)) if name.len() > 2 => {
            3;
        }
        Some((-5 | -6, _)) => {
            4;
        }
        Some(pair @ (_, _)) => {
            pair.0 as u8;
        }
        None => {
            0;
        }
    }
    match bytes {
        [] => {
            0;
        }
        [b'a', rest @ ..] => {
            rest.len() as u8;
        }
        [first, .., last] => {
            first + last;
        }
        [only] => {
            *only;
        }
    }
    match c {
        'a'..='z' | 'A'..='Z' => {
            1;
        }
        '0'..='9' => {
            2;
        }
        _ => {
            3;
        }
    }
    match &v {
        &Some((ref n, _)) => *n as u8,
        &None => 0,
    }
}
fn blocks(p: *const u8) -> u8 {
    let a = unsafe { *p };
    let b = unsafe {
        let q = p.add(1);
        *q
    };
    let fut = async move { a + b };
    let g = async |x| x;
    {
        let scoped = a;
        drop(scoped);
    }
    let c = {
        let t = a + b;
        t * 2
    };
    let d = 'search: loop {
        for i in 0..c {
            if i > 3 {
                break 'search i;
            }
        }
        break 0;
    };
    a + b
}
