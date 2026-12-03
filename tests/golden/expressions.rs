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
        Point { mut x, ref y } => {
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
fn pipes(raw: &str, n: i32) -> Result<Config, Error> {
    let total = sum(0..n);
    let boxed = Box::new(Some(double(n + 1)));
    let seen = HashSet::<i32>::from_iter(items::iter().copied());
    if is_big(total) {
        dbg!(total);
    }
    let lens = words::iter().map(|w| double(w.len())).collect::<Vec<_>>();
    let page = (fetch(raw).await?).len();
    validate(Config::load(clean(raw), boxed)?, seen, lens)
}
fn comprehensions(
    users: &[User],
    words: &[&str],
    k: i32,
) -> Result<Vec<i32>, ParseIntError> {
    let names = {
        let mut out = Vec::new();
        for u in users {
            if u.age >= 18 {
                out.push(u.name.clone());
            }
        }
        out
    };
    let total = IntoIterator::into_iter(users).map(|u| u.age as u32 * 2).sum::<u32>();
    let lens = HashSet::<
        usize,
    >::from_iter(IntoIterator::into_iter(words).map(|w| w.len()));
    let pairs = {
        let mut out = Vec::new();
        for a in 0..3 {
            for b in "xy".chars() {
                if (a > 0) && (b == 'y') {
                    out.push((a, b));
                }
            }
        }
        out
    };
    let evens = IntoIterator::into_iter(1..)
        .filter_map(|x| if x % 2 == 0 { Some(x) } else { None })
        .take(3);
    let somes = {
        let mut out = Vec::new();
        for o in [Some(1), None] {
            if let Some(n) = o && (n > 0) {
                out.push(n + k);
            }
        }
        out
    };
    let scaled = IntoIterator::into_iter(0..k).map(move |x| x * k);
    let nested = {
        let iter2 = IntoIterator::into_iter(1..3);
        let mut out = Vec::with_capacity(iter2.size_hint().0);
        for i in iter2 {
            out.push({
                let iter2 = IntoIterator::into_iter(1..3);
                let mut out = Vec::with_capacity(iter2.size_hint().0);
                for j in iter2 {
                    out.push(i * j);
                }
                out
            });
        }
        out
    };
    let firsts = IntoIterator::into_iter(words)
        .map(|w| if w.len() > 2 { &w[..2] } else { w });
    let merged = zip(IntoIterator::into_iter(names).map(|x| x), lens);
    Ok({
        let mut out = Vec::new();
        for w in words {
            if !w.is_empty() {
                out.push(w.parse::<i32>()?);
            }
        }
        out
    })
}
fn closure_shorthand(users: &mut Vec<User>, pairs: &[(u8, &str)]) -> usize {
    users.sort_by_key(|it| it.name.len());
    let names = users.iter().map(|it| it.name.clone()).collect::<Vec<_>>();
    let adults = users.iter().filter(|it| it.age >= 18 && it.active).count();
    let firsts = pairs.iter().map(|it| it.0 * 2).max();
    let found = users.iter().find(|it| it.name.starts_with("b")).map(|it| it.age);
    let spans = fold(0, |it| it.checked_add(1)?, |it| it.get(0..it.len()));
    users.iter().map(|it| it.tags.iter().filter(|it| it.len() > 1).count()).sum()
}
fn trailing_closures(app: &mut App, items: &[u8]) -> i32 {
    app.get(
        "/users/:id",
        |req| {
            let id = req.param("id")?.parse::<u64>()?;
            db::find(id)
        },
    );
    let handle = thread::spawn(move || {
        let report = build();
        send(report)
    });
    items.iter().for_each(|x| println!("{x}"));
    let sum = fold(0, 1, |a, b| a + b);
    let typed = fold(0, 1, |a: i32, b: i32| -> i32 { a + b });
    let nested = twice(1, |x| twice(x, |y| y + 1));
    retry(3, move |attempt| { connect(attempt) })
}
fn crate_paths(a: &mut u8, b: &mut u8) -> ::core::primitive::usize {
    ::std::mem::swap(a, b);
    let big = ::core::cmp::max(*a, *b) as ::core::primitive::usize;
    match ::core::option::Option::Some(big) {
        ::core::option::Option::Some(n) => n + ::core::mem::size_of::<u8>(),
        ::core::option::Option::None => ::core::unreachable!(),
    }
}
fn chains(first: Option<i32>, second: Option<i32>) -> i32 {
    if let Some(a) = first && a > 0 && let Some(b) = second { a + b } else { 0 }
}
