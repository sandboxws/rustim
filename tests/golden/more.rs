extern crate alloc;
pub extern crate self as me;
macro_rules! square {
    ($x:expr) => {
        $x * $x
    };
}
macro_rules! twice {
    ($x:expr) => {
        $x * 2
    };
}
#[repr(C)]
pub union IntOrFloat {
    i: u32,
    f: f32,
}
impl IntOrFloat {
    fn zero() -> Self {
        IntOrFloat { i: 0 }
    }
}
unsafe extern "C" {
    fn printf(format: *const u8, ...) -> i32;
}
fn raw_borrows(x: u8, mut y: u8) -> (*const u8, *mut u8) {
    (&raw const x, &raw mut y)
}
fn capture_bounds<'a, T>(x: &'a T) -> impl Sized + use<'a, T> {
    x
}
fn associated_type_bounds<I: Iterator<Item: Clone + Send>>(items: I) -> Vec<I::Item> {
    items.collect()
}
fn statement_attributes() -> u8 {
    #[allow(unused_variables)]
    let x = 1;
    #[cfg(debug_assertions)]
    println!("debug build");
    #[inline]
    fn inner() -> u8 {
        1
    }
    inner()
}
fn const_blocks() -> usize {
    let a = const { 1 + 2 };
    let b = const {
        let x = 4;
        x * 2
    };
    a + b
}
fn labelled_blocks(x: u8) -> u8 {
    let v = 'found: {
        if x > 3 {
            break 'found 1;
        }
        2
    };
    'outer: {
        if v > 0 {
            break 'outer;
        }
        println!("zero");
    }
    v
}
fn closure_return_types(v: Vec<u8>) -> u8 {
    let a = |x: u8| -> u8 { x + 1 };
    let b = || -> Result<u8, String> { Ok(1) };
    let c = move |x: u8| -> u8 {
        let y = x * 2;
        y
    };
    match v.first() {
        Some(n) if (*n > 3) => a(*n),
        Some(n) if (*n > 1) => v.iter().map(|x| x + n).sum(),
        _ => c(b().unwrap_or(0)),
    }
}
fn blocks_inside_brackets(n: u8, c: bool, xs: &[u8]) -> Result<u8, String> {
    let a = Some(
        match n {
            1 => 2,
            _ => 0,
        },
    );
    let b = wrap(
        if c {
            let t = n * 2;
            t
        } else {
            n
        },
        5,
    );
    let d = total(xs.iter().map(|x| if *x > 3 { 1 } else { 0 }));
    let e = first(unsafe { danger() });
    let g = pick(if c { 1 } else { 2 }, 3);
    let h = pick(if c { 1 } else { 2 }, 3);
    let k = Point {
        x: match n {
            0 => 1,
            _ => 2,
        },
        y: for_each(n),
    };
    Ok(
        match (a, b) {
            (Some(x), y) if x > y => x,
            _ => 0,
        },
    )
}
mod nested {
    pub const TEXT: &str = "line one
line two";
}
struct c_point {
    x: i32,
    y: i32,
}
impl c_point {
    fn origin() -> c_point {
        c_point { x: 0, y: 0 }
    }
}
type handle = Vec<c_point>;
const limit: u32 = 3;
struct Ring<const N: usize> {
    slots: [u8; N],
}
impl<const N: usize> Ring<N> {
    fn capacity(&self) -> usize {
        N.max(1)
    }
}
fn clamp<const N: usize>(x: usize) -> usize {
    N.min(x)
}
fn declared_names() -> u32 {
    let p = c_point::origin();
    let h = handle::with_capacity(2);
    let q = make::<c_point>();
    limit.pow(2) + c_point::default.len() as u32
}
