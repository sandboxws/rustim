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
