//! Items of every kind.
#![allow(unused)]
use std::collections::{HashMap, HashSet as Set};
use std::io::{self, Read, Write};
use std::fmt::*;
pub use crate::inner::helper as aid;
pub(crate) use inner::hidden;
pub const LIMIT: usize = 10;
static mut COUNT: u32 = 0;
pub static NAME: &str = "x";
pub type Pairs<K, V> = Vec<(K, V)>;
/// A header with attributes and mixed visibility.
#[derive(Debug, Clone)]
#[repr(C)]
pub struct Header {
    /// Magic number.
    pub magic: u32,
    pub(crate) flags: u8,
    #[allow(dead_code)]
    reserved: [u8; 3],
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Id(pub u64);
struct Unit;
struct Phantom<T>(std::marker::PhantomData<T>);
#[derive(Debug, PartialEq)]
pub enum Token<'a> {
    /// An identifier.
    Ident(&'a str),
    Number { value: f64, raw: &'a str },
    Eof,
}
impl<'a> Token<'a> {
    pub fn is_eof(&self) -> bool {
        matches!(self, Token::Eof)
    }
}
pub trait Visitor<T>: Debug + Send
where
    T: Clone,
{
    type Output: Default;
    const DEPTH: usize = 8;
    fn visit(&mut self, item: &T) -> Self::Output;
    fn done(self) -> bool {
        true
    }
    async fn later(&self) -> u8;
}
unsafe trait Marker {}
unsafe impl Marker for Unit {}
impl<T: Clone + Debug + Send> Visitor<T> for Vec<T> {
    type Output = usize;
    fn visit(&mut self, item: &T) -> usize {
        self.push(item.clone());
        self.len()
    }
    async fn later(&self) -> u8 {
        0
    }
}
impl Header {
    pub const fn empty() -> Self {
        Header {
            magic: 0,
            flags: 0,
            reserved: [0; 3],
        }
    }
    pub unsafe fn raw(&self) -> *const u8 {
        self as *const Header as *const u8
    }
    fn boxed(self: Box<Self>) -> u32 {
        self.magic
    }
}
pub extern "C" fn callback(code: i32) -> i32 {
    code + 1
}
unsafe extern "C" {
    fn strlen(s: *const u8) -> usize;
    pub static environ: *const *const u8;
}
pub mod inner {
    pub fn helper() -> u8 {
        1
    }
    pub(in crate::inner) fn hidden() {
        todo!();
    }
    #[cfg(test)]
    mod rim_tests {
        #[allow(unused_imports)]
        use super::*;
        #[test]
        fn helper_returns_one() {
            assert_eq!(helper(), 1);
        }
        #[test]
        fn helper_test() {
            assert_eq!(helper(), 1);
        }
    }
}
/// Loud strings.
pub trait Shout {
    /// The text in capitals.
    fn shout(&self) -> String;
}
impl Shout for str {
    #[inline]
    fn shout(&self) -> String {
        format!("{}!", self.to_uppercase())
    }
}
trait Minutes {
    fn minutes(self) -> Duration;
}
impl Minutes for u64 {
    fn minutes(self) -> Duration {
        Duration::from_secs(self * 60)
    }
}
trait Tally<T: Hash + Eq> {
    fn tally(&self) -> HashMap<&T, usize>;
}
impl<T: Hash + Eq> Tally<T> for Vec<T> {
    fn tally(&self) -> HashMap<&T, usize> {
        let mut counts = HashMap::new();
        for item in self {
            *counts.entry(item).or_insert(0) += 1;
        }
        counts
    }
}
unsafe trait Longest<'a, const N: usize = 4>: Sized
where
    Self: Copy,
{
    fn longest(self) -> Option<&'a str>;
}
unsafe impl<'a, const N: usize> Longest<'a, N> for &'a [&'a str; N]
where
    Self: Copy,
{
    fn longest(self) -> Option<&'a str> {
        self.iter().copied().max_by_key(|s| s.len())
    }
}
struct Vec2 {
    x: f64,
    y: f64,
}
impl core::ops::Add<Vec2> for Vec2 {
    type Output = Vec2;
    /// Adds two vectors.
    fn add(self, other: Vec2) -> Vec2 {
        Vec2::new(self.x + other.x, self.y + other.y)
    }
}
impl core::ops::Add<&Vec2> for &Vec2 {
    type Output = Vec2;
    fn add(self, other: &Vec2) -> Vec2 {
        Vec2::new(self.x + other.x, self.y + other.y)
    }
}
impl core::ops::Neg for Vec2 {
    type Output = Self;
    fn neg(self) -> Self {
        Self::new(-self.x, -self.y)
    }
}
impl<S: Into<f64>> core::ops::Mul<S> for Vec2
where
    S: Copy,
{
    type Output = Vec2;
    fn mul(self, k: S) -> Vec2 {
        let k = k.into();
        Vec2::new(self.x * k, self.y * k)
    }
}
impl core::ops::AddAssign<Vec2> for Vec2 {
    fn add_assign(&mut self, other: Vec2) {
        self.x += other.x;
    }
}
impl core::ops::Index<usize> for Vec2 {
    type Output = f64;
    fn index(&self, i: usize) -> &f64 {
        if i == 0 { &self.x } else { &self.y }
    }
}
impl core::ops::IndexMut<usize> for Vec2 {
    fn index_mut(&mut self, i: usize) -> &mut f64 {
        if i == 0 { &mut self.x } else { &mut self.y }
    }
}
impl core::cmp::PartialEq<Vec2> for Vec2 {
    fn eq(&self, other: &Vec2) -> bool {
        self.x == other.x && self.y == other.y
    }
}
impl Vec2 {
    fn new(x: f64, y: f64) -> Vec2 {
        Vec2 { x, y }
    }
}
struct Flags(u8);
impl core::ops::BitOr<Flags> for Flags {
    type Output = Flags;
    fn bitor(self, other: Flags) -> Flags {
        Flags(self.0 | other.0)
    }
}
impl core::ops::Not for Flags {
    type Output = Flags;
    fn not(self) -> Flags {
        Flags(!self.0)
    }
}
impl core::ops::ShlAssign<u32> for Flags {
    fn shl_assign(&mut self, n: u32) {
        self.0 <<= n;
    }
}
impl<T, const W: usize> Grid<T, W> {
    fn width(&self) -> usize {
        W
    }
}
impl<T, const W: usize> core::ops::Index<(usize, usize)> for Grid<T, W> {
    type Output = T;
    fn index(&self, (r, c): (usize, usize)) -> &T {
        &self.cells[r * W + c]
    }
}
/// Variants whose fields have docs or attributes take a line for each.
pub enum Command {
    Run {
        /// The file to run.
        #[arg(long)]
        file: PathBuf,
        release: bool,
    },
    Stop(
        /// The exit code.
        i32,
    ),
}
pub struct Cursor<'a> {
    text: &'a str,
}
impl<'a> Cursor<'a> {
    fn rest(&'a self) -> &'a str {
        self.text
    }
    fn advance(&'a mut self) -> &'a str {
        self.text = &self.text[1..];
        self.text
    }
}
struct Shown {
    n: u8,
}
/// Prints the number alone.
impl std::fmt::Display for Shown {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}", self.n)
    }
}
#[cfg(windows)]
#[derive(Debug)]
enum Handle {
    Raw(u64),
}
#[cfg(windows)]
impl core::cmp::PartialEq<Handle> for Handle {
    fn eq(&self, o: &Handle) -> bool {
        self.raw() == o.raw()
    }
}
#[cfg(windows)]
impl Handle {
    fn raw(&self) -> u64 {
        match self {
            Handle::Raw(n) => *n,
        }
    }
}
/// Shown.
#[cfg(windows)]
impl std::fmt::Display for Handle {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}", self.raw())
    }
}
#[cfg(windows)]
trait Bumped {
    fn bump(self) -> u32;
}
#[cfg(windows)]
impl Bumped for u32 {
    fn bump(self) -> u32 {
        self + 1
    }
}
struct Mx(u8);
#[cfg(unix)]
impl core::ops::Add<Mx> for Mx {
    type Output = Mx;
    fn add(self, o: Mx) -> Mx {
        Mx(self.0 + o.0)
    }
}
#[cfg(unix)]
impl core::ops::Sub<Mx> for Mx {
    type Output = Mx;
    fn sub(self, o: Mx) -> Mx {
        Mx(self.0 - o.0)
    }
}
#[cfg(not(unix))]
#[allow(dead_code)]
impl Mx {
    fn get(&self) -> u8 {
        self.0
    }
}
#[cfg(not(unix))]
#[allow(dead_code)]
impl core::ops::Add<Mx> for Mx {
    type Output = Mx;
    fn add(self, o: Mx) -> Mx {
        Mx(0)
    }
}
#[cfg(not(unix))]
#[allow(dead_code)]
impl core::ops::Sub<Mx> for Mx {
    type Output = Mx;
    fn sub(self, o: Mx) -> Mx {
        Mx(0)
    }
}
struct Bag<T = u8, const N: usize = 4> {
    items: [T; N],
}
impl<T, const N: usize> Bag<T, N> {
    fn first(&self) -> &T {
        &self.items[0]
    }
}
impl<T, const N: usize> Default for Bag<T, N> {
    fn default() -> Self {
        todo!()
    }
}
pub fn take(b: Bag) -> u8 {
    *b.first()
}
fn pick() -> u8 {
    1
}
fn pick_test() -> u8 {
    2
}
pub trait Grow {
    fn bump(self, by: u32) -> u32;
    fn shift(&mut self, _: (u32, u32));
    fn add_ref(&self, _: u32) -> u32;
}
impl Grow for u32 {
    fn bump(mut self, mut by: u32) -> u32 {
        by += 0;
        self += by;
        self
    }
    fn shift(&mut self, (a, b): (u32, u32)) {
        *self += a + b;
    }
    fn add_ref(&self, ref other: u32) -> u32 {
        self + other
    }
}
pub trait Hollers {
    /// Loud.
    #[must_use]
    fn shout(&self) -> String;
    #[cfg(windows)]
    fn crlf(&self) -> String;
    #[deprecated(note = "use shout")]
    fn yell(&self) -> String;
}
impl Hollers for str {
    #[inline]
    fn shout(&self) -> String {
        self.to_uppercase()
    }
    #[cfg(windows)]
    fn crlf(&self) -> String {
        format!("{self}\r\n")
    }
    fn yell(&self) -> String {
        self.shout()
    }
}
pub struct Vv(i32);
#[cfg(windows)]
impl core::ops::Add<Vv> for Vv {
    type Output = Vv;
    fn add(self, o: Vv) -> Vv {
        Vv(self.0 + o.0)
    }
}
impl core::ops::Sub<Vv> for Vv {
    type Output = Vv;
    #[inline]
    fn sub(self, o: Vv) -> Vv {
        Vv(self.0 - o.0)
    }
}
static SQUARES: std::sync::LazyLock<Vec<u32>> = std::sync::LazyLock::new(|| {
    (0..10).map(|n| n * n).collect::<Vec<_>>()
});
mod helpers {
    pub fn hello() -> u8 {
        7
    }
}
pub fn local_and_module() -> u8 {
    let helpers = 5;
    fn inner() -> u8 {
        helpers::hello()
    }
    helpers + inner()
}
mod settings {
    pub const limit: u32 = 3;
    pub static greeting: &str = "hi";
}
const fmt_level: u8 = 0;
pub fn lowercase_values() -> u32 {
    const base: u32 = 2;
    fn twice() -> u32 {
        base * 2
    }
    let s: &dyn std::fmt::Debug = &fmt_level;
    println!("{s:?}");
    base.pow(2) + settings::limit.pow(2) + settings::greeting.len() as u32 + twice()
}
#[cfg(test)]
mod rim_tests {
    #[allow(unused_imports)]
    use super::*;
    #[test]
    fn limit_is_ten() {
        assert_eq!(LIMIT, 10);
    }
    #[test]
    fn limit_is_ten_() {
        assert!(LIMIT > 9, "limit was {LIMIT}");
    }
    #[test]
    fn aid_test() {
        assert_eq!(aid(), 1);
    }
    #[test]
    fn io_test() {
        assert!(io::stdout().flush().is_ok());
    }
    /// Takes too long for every run.
    #[ignore]
    #[should_panic(expected = "slow")]
    #[test]
    fn slow_and_failing() {
        panic!("slow");
    }
    #[test]
    fn test_match() {
        assert!(true);
    }
    #[test]
    fn test_move() {
        assert!(true);
    }
    #[test]
    fn x() {
        assert!(true);
    }
    #[test]
    fn items() {
        assert!(true);
    }
    #[test]
    fn raw_name() {
        assert!(true);
    }
    #[test]
    fn a_quoted_one() {
        assert!(true);
    }
    #[test]
    fn pick_test_() {
        assert_eq!(pick_test(), 2);
    }
    #[test]
    fn pick_test_test() {
        assert_eq!(pick(), 1);
    }
    #[test]
    fn grows() {
        let mut n = 1u32;
        n.shift((1, 2));
        assert_eq!(n.bump(2), 6);
        assert_eq!(n.add_ref(1), 5);
    }
}
