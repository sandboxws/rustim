fn refs<'a, 'b: 'a>(x: &'a str, y: &'b mut Vec<u8>, z: &'static [u8]) -> &'a str {
    x
}
fn pointers(p: *const u8, q: *mut u8) -> *const u8 {
    p
}
fn sugar(
    a: Option<i32>,
    b: Option<&str>,
    c: &Option<String>,
    d: Result<Vec<u8>, String>,
    e: Result<Option<&str>, Box<dyn std::error::Error + Send + Sync>>,
) -> Option<Option<u8>> {
    None
}
fn objects(
    a: &dyn Debug,
    b: &(dyn Debug + Send),
    c: &mut (dyn Debug + Send),
    d: Box<dyn Fn(u8) -> u8 + Send>,
    e: impl Iterator<Item = u8> + Clone,
) -> impl Debug + Send {
    0u8
}
fn functions(
    f: fn(u8) -> u8,
    g: unsafe extern "C" fn(i32),
    h: fn(&str, &str) -> Option<bool>,
) -> fn() {
    todo!()
}
fn never() -> ! {
    panic!("no")
}
fn arrays(
    a: [u8; 4],
    b: [[f32; 3]; 3],
    c: &[(u8, char)],
    d: (),
    e: (u8,),
) -> [u8; LIMIT * 2] {
    todo!()
}
fn consts<const N: usize>(
    a: [u8; N],
    b: Buf<{ N + 1 }>,
    c: Buf<16>,
    d: Flag<true>,
) -> Buf<N> {
    todo!()
}
fn hrtb<F>(f: F)
where
    F: for<'x> Fn(&'x str) -> &'x str,
    for<'y> &'y F: Sized,
{
    ();
}
fn assoc<I: Iterator>(i: I) -> Option<I::Item>
where
    I::Item: Clone + 'static,
    <I as Iterator>::Item: Debug,
{
    None
}
fn nested(
    a: HashMap<String, Vec<(u8, &'static str)>>,
    b: std::rc::Rc<std::cell::RefCell<Node<'_>>>,
    c: Parser<'_, u8>,
) {
    ();
}
struct Node<'a, T: 'a + ?Sized = str, const N: usize = 4> {
    next: Option<&'a T>,
    slots: [u8; N],
    parent: Option<std::rc::Weak<Node<'a, T, N>>>,
}
fn locals() {
    let a: Vec<_> = Vec::new();
    let b: &dyn Fn(u8) -> u8 = &(|x| x);
    let c: Option<(u8, String)> = None;
    let d: Result<u8, String> = Ok(1);
    let e = 5 as u64 as f64;
    let f = <Vec<u8> as Default>::default();
}
type bytes4 = [u8; 4];
type twin<T> = (T, T);
struct Holder {
    bytes4: bytes4,
}
const SLOT: usize = 1;
fn first_byte(bytes4: &bytes4) -> u8 {
    bytes4[0]
}
fn second_byte(c: &Holder) -> u8 {
    c.bytes4[1]
}
fn byte_at(c: &Holder, i: usize) -> u8 {
    c.bytes4[i]
}
fn two_bytes() -> twin<u8> {
    (1, 2)
}
fn make_twin<T: Copy>(x: T) -> twin<T> {
    twin::<T>::from((x, x))
}
fn call_slot(fs: [fn() -> u8; 2]) -> u8 {
    fs[SLOT]()
}
pub fn sum_bytes() -> u8 {
    let c = Holder { bytes4: [1, 2, 3, 4] };
    first_byte(&c.bytes4) + second_byte(&c) + byte_at(&c, 2) + two_bytes().0
        + make_twin(1u8).1 + call_slot([|| 1, || 2])
}
pub struct Measured {
    len: usize,
}
impl<const M: usize> From<[u8; M]> for Measured {
    fn from(a: [u8; M]) -> Self {
        Measured { len: M.max(a.len()) }
    }
}
pub fn measured_len() -> usize {
    Measured::from([1u8, 2, 3]).len
}
pub fn below(x: u8, y: u8, z: u32) -> bool {
    (x as u32 + y as u32) < z
}
pub fn shifted(x: u32, y: u8) -> u32 {
    (x * y as u32) << 2
}
pub fn le(x: u8, z: u32) -> bool {
    (1 + x as u32) <= z
}
pub fn same(a: bool, b: bool, c: bool) -> bool {
    (a == b) == c
}
pub fn mixed(a: u8, b: u8, c: bool) -> bool {
    (a < b) == c
}
struct Generator {
    r#gen: u8,
    r#yield: u8,
}
fn add_reserved(r#gen: u8, r#try: u8) -> u8 {
    r#gen + r#try
}
fn reserved_names() {
    let m = Generator { r#gen: 1, r#yield: 2 };
    let r#box = add_reserved(m.r#gen, m.r#yield);
    println!("{box} {} {}", m.r#gen + 1, r#box);
}
macro_rules! same {
    ($e:expr) => {
        $e
    };
}
pub fn windows_dir() -> &'static str {
    same! {
        r"C:\temp\"
    }
}
pub fn quoted() -> &'static str {
    same! {
        r#"a "b"#
    }
}
pub fn commented_one() -> u8 {
    same! {
        1
    }
}
#[doc(alias = r"a\")]
pub fn raw_alias() {
    ();
}
pub fn local_union() -> u32 {
    union Bits {
        i: u32,
        f: f32,
    }
    let union = 2;
    let b = Bits { f: 1.0 };
    (unsafe { b.i }) + union
}
pub fn pick_arm(c: bool, a: u8, b: u8) -> u8 {
    ident8(
        match if c { a } else { b } {
            0 => 10,
            n => n,
        },
    )
}
fn ident8(x: u8) -> u8 {
    x
}
pub fn then_in_vec(c: bool) -> Vec<u8> {
    vec![if c { 1 } else { 2 }, 3]
}
macro_rules! getter {
    ($name:ident) => {
        pub fn $name (& self) -> u8 { self.$name }
    };
}
macro_rules! seven {
    () => {
        7
    };
}
pub struct Pair {
    a: u8,
    b: u8,
}
impl Pair {
    getter!(a);
    pub fn second(&self) -> u8 {
        self.b
    }
    pub fn sum(&self) -> u8 {
        self.a() + self.second() + seven!()
    }
}
pub trait Container {
    type Item<T>;
}
pub fn contained<C: Container<Item<u8> = bool>>(c: C) -> C {
    c
}
pub fn second_of(p: Pair) -> u8 {
    match p {
        Pair { #[cfg(all())] a, b } => a + b,
    }
}
pub type Callback = fn(#[cfg(unix)] code: i32);
/**A line,
and another.*/
pub fn documented() {
    ();
}
pub trait Lend {
    type Item<'a>: Sized where Self: 'a;
}
impl Lend for Pair {
    type Item<'a> = &'a u8 where Self: 'a;
}
